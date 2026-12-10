use super::{BlockingReadDb, Database};
use crate::models::*;
use anyhow::Result;
use rusqlite::params;

impl BlockingReadDb {
    fn escape_fts5_trigram_query(kw: &str) -> String {
        format!("\"{}\"", kw.replace('"', "\"\""))
    }

    pub(super) fn map_cloud_node_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<CloudNode> {
        Ok(CloudNode {
            id: r.get(0)?,
            drive_id: r.get(1)?,
            parent_id: r.get(2)?,
            name: r.get(3)?,
            mime_type: r.get(4)?,
            is_dir: r.get::<_, i64>(5)? != 0,
            size: r.get(6)?,
            md5_checksum: r.get(7)?,
            modified_time: r.get(8)?,
            shortcut_target_id: r.get(9)?,
            shortcut_target_mime: r.get(10)?,
            trashed: r.get::<_, i64>(11)? != 0,
        })
    }

    /// Fast indexed search across `gd_nodes` inside a drive.
    /// `kind_filter`: "all" | "dir" | "video" | "subtitle" | "meta" | "image"
    pub fn search_drive_nodes(
        &self,
        drive_id: &str,
        keyword: &str,
        kind_filter: &str,
        limit: usize,
    ) -> Result<Vec<(CloudNode, String)>> {
        let kw = keyword.trim();
        if kw.is_empty() {
            return Ok(Vec::new());
        }
        let pattern = format!(
            "%{}%",
            kw.replace('\\', "\\\\")
                .replace('%', "\\%")
                .replace('_', "\\_")
        );
        let cap_usize = limit.clamp(1, 500);
        let cap = cap_usize as i64;
        let dir_only = kind_filter == "dir";
        let fetch_cap = if kind_filter == "all" || kind_filter.is_empty() || dir_only {
            cap
        } else {
            (cap * 4).min(2000)
        };
        const FTS5_BROAD_MATCH_THRESHOLD: i64 = 2000;
        let use_fts5 = self.inner.fts5_trigram_enabled
            && !dir_only
            && kw.chars().count() >= 3
            && !kw.contains('\0');

        let conn = self.read_conn();
        let fts_query = if use_fts5 {
            let candidate = Self::escape_fts5_trigram_query(kw);
            let mut probe_stmt = conn.prepare_cached(
                "SELECT EXISTS(SELECT 1 FROM gd_nodes_fts WHERE name MATCH ?1 LIMIT 1 OFFSET ?2)",
            )?;
            let is_broad: bool =
                probe_stmt.query_row(params![&candidate, FTS5_BROAD_MATCH_THRESHOLD], |r| {
                    r.get::<_, i64>(0)
                })? != 0;
            if is_broad {
                None
            } else {
                Some(candidate)
            }
        } else {
            None
        };

        let nodes: Vec<CloudNode> = if let Some(fts_query) = fts_query {
            let sql = "SELECT g.id, g.drive_id, g.parent_id, g.name, g.mime_type, g.is_dir, g.size,
                              g.md5_checksum, g.modified_time, g.shortcut_target_id, g.shortcut_target_mime, g.trashed
                       FROM gd_nodes_fts f
                       CROSS JOIN gd_nodes g ON g.rowid = f.rowid
                       WHERE f.name MATCH ?1
                         AND g.drive_id = ?2 AND g.id != ?2 AND g.trashed = 0
                         AND g.name LIKE ?3 ESCAPE '\\'
                       ORDER BY g.is_dir DESC, g.name ASC
                       LIMIT ?4";
            let mut stmt = conn.prepare_cached(sql)?;
            let rows = stmt.query_map(
                params![fts_query, drive_id, pattern, fetch_cap],
                Self::map_cloud_node_row,
            )?;
            let mut v = Vec::new();
            for r in rows {
                v.push(r?);
            }
            v
        } else {
            let sql = if dir_only {
                "SELECT id, drive_id, parent_id, name, mime_type, is_dir, size,
                        md5_checksum, modified_time, shortcut_target_id, shortcut_target_mime, trashed
                 FROM gd_nodes
                 WHERE drive_id = ?1 AND id != ?1 AND trashed = 0 AND is_dir = 1
                   AND name LIKE ?2 ESCAPE '\\'
                 ORDER BY is_dir DESC, name ASC
                 LIMIT ?3"
            } else {
                "SELECT id, drive_id, parent_id, name, mime_type, is_dir, size,
                        md5_checksum, modified_time, shortcut_target_id, shortcut_target_mime, trashed
                 FROM gd_nodes
                 WHERE drive_id = ?1 AND id != ?1 AND trashed = 0
                   AND name LIKE ?2 ESCAPE '\\'
                 ORDER BY is_dir DESC, name ASC
                 LIMIT ?3"
            };
            let mut stmt = conn.prepare_cached(sql)?;
            let rows = stmt.query_map(
                params![drive_id, pattern, fetch_cap],
                Self::map_cloud_node_row,
            )?;
            let mut v = Vec::new();
            for r in rows {
                v.push(r?);
            }
            v
        };

        let video_exts = [
            ".mkv", ".mp4", ".avi", ".ts", ".m2ts", ".iso", ".mov", ".wmv", ".flv", ".rmvb",
            ".webm",
        ];
        let sub_exts = [".ass", ".srt", ".ssa", ".sup", ".sub", ".vtt"];
        let img_exts = [".jpg", ".jpeg", ".png", ".webp", ".tbn", ".svg", ".gif"];
        let meta_exts = [".nfo", ".xml", ".json", ".txt"];

        let mut matched: Vec<CloudNode> = Vec::new();
        for n in nodes {
            let lower = n.name.to_lowercase();
            let keep = match kind_filter {
                "dir" => n.is_dir,
                "video" => !n.is_dir && video_exts.iter().any(|e| lower.ends_with(e)),
                "subtitle" => !n.is_dir && sub_exts.iter().any(|e| lower.ends_with(e)),
                "image" => !n.is_dir && img_exts.iter().any(|e| lower.ends_with(e)),
                "meta" => !n.is_dir && meta_exts.iter().any(|e| lower.ends_with(e)),
                _ => true,
            };
            if !keep {
                continue;
            }
            matched.push(n);
            if matched.len() >= cap_usize {
                break;
            }
        }

        let paths = Self::resolve_nodes_paths_on_conn(&conn, &matched)?;
        Ok(matched.into_iter().zip(paths).collect())
    }
}

#[allow(dead_code)]
impl Database {
    pub async fn search_drive_nodes(
        &self,
        drive_id: &str,
        keyword: &str,
        kind_filter: &str,
        limit: usize,
    ) -> Result<Vec<(CloudNode, String)>> {
        let drive_id = drive_id.to_string();
        let keyword = keyword.to_string();
        let kind_filter = kind_filter.to_string();
        self.run_blocking(move |db| db.search_drive_nodes(&drive_id, &keyword, &kind_filter, limit))
            .await
    }
}
