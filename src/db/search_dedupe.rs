use super::nodes::AncestorRow;
use super::{BlockingReadDb, Database};
use crate::models::*;
use anyhow::Result;
use rusqlite::{params, Connection, OptionalExtension};
use std::collections::HashMap;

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

    pub fn inspect_duplicate_siblings_summary(
        &self,
        drive_id: &str,
        account_read_only: bool,
    ) -> Result<DriveDuplicatesSummary> {
        const MAX_RETURNED_GROUPS: usize = 500;

        struct ReadSnapshotGuard<'a> {
            conn: &'a Connection,
            finished: bool,
        }
        impl<'a> ReadSnapshotGuard<'a> {
            fn begin(conn: &'a Connection) -> Result<Self> {
                conn.execute_batch("BEGIN DEFERRED")?;
                Ok(Self {
                    conn,
                    finished: false,
                })
            }
            fn commit(mut self) -> Result<()> {
                self.finished = true;
                self.conn.execute_batch("COMMIT")?;
                Ok(())
            }
        }
        impl Drop for ReadSnapshotGuard<'_> {
            fn drop(&mut self) {
                if !self.finished {
                    let _ = self.conn.execute_batch("ROLLBACK");
                }
            }
        }

        struct DuplicateMemberRow {
            id: String,
            mime_type: String,
            is_dir: bool,
            size: i64,
            md5_checksum: String,
            modified_time: i64,
            shortcut_target_id: String,
        }

        struct CandidateGroup {
            parent_id: String,
            name: String,
            is_dir: bool,
            conflict_kind: &'static str,
            prio: u8,
            count: usize,
            parent_path: String,
            members: Vec<DuplicateMemberRow>,
        }

        let is_zero_byte_member = |m: &DuplicateMemberRow| -> bool {
            !m.is_dir
                && m.size == 0
                && !m.mime_type.starts_with("application/vnd.google-apps.")
                && m.shortcut_target_id.is_empty()
        };

        let conn = self.read_conn();
        let tx_guard = ReadSnapshotGuard::begin(&conn)?;

        // 1. Standalone zero-byte files (mirrors is_truly_zero_byte_file)
        let standalone_zero_byte_files: usize = {
            let mut stmt = conn.prepare_cached(
                "SELECT COUNT(*)
                 FROM gd_nodes
                 WHERE drive_id = ?1
                   AND trashed = 0
                   AND id != ?1
                   AND is_dir = 0
                   AND size = 0
                   AND shortcut_target_id = ''
                   AND mime_type NOT GLOB 'application/vnd.google-apps.*'",
            )?;
            let cnt: i64 = stmt.query_row(params![drive_id], |r| r.get(0))?;
            cnt.max(0) as usize
        };

        // 2. Empty directories (active non-root directories with no active file anywhere in subtree).
        // UNION deduplicates visited directory IDs, guaranteeing termination even on cyclic parent_id rows.
        let empty_dirs: usize = {
            let mut stmt = conn.prepare_cached(
                "WITH RECURSIVE non_empty(id) AS (
                    SELECT DISTINCT parent_id
                    FROM gd_nodes
                    WHERE drive_id = ?1
                      AND trashed = 0
                      AND id != ?1
                      AND is_dir = 0
                      AND parent_id != ''
                    UNION
                    SELECT g.parent_id
                    FROM non_empty ne
                    CROSS JOIN gd_nodes g ON g.id = ne.id
                    WHERE g.drive_id = ?1
                      AND g.trashed = 0
                      AND g.is_dir = 1
                      AND g.id != ?1
                      AND g.parent_id != ''
                 )
                 SELECT COUNT(*)
                 FROM gd_nodes d
                 LEFT JOIN non_empty ne ON ne.id = d.id
                 WHERE d.drive_id = ?1
                   AND d.trashed = 0
                   AND d.is_dir = 1
                   AND d.id != ?1
                   AND ne.id IS NULL",
            )?;
            let cnt: i64 = stmt.query_row(params![drive_id], |r| r.get(0))?;
            cnt.max(0) as usize
        };

        // 3. Query only member rows belonging to duplicate sibling groups (COUNT(*) > 1).
        let mut grouped: HashMap<(String, String, bool), Vec<DuplicateMemberRow>> = HashMap::new();
        {
            let mut stmt = conn.prepare_cached(
                "WITH dup_groups AS (
                    SELECT parent_id, name, is_dir
                    FROM gd_nodes
                    WHERE drive_id = ?1 AND trashed = 0 AND id != ?1
                    GROUP BY parent_id, name, is_dir
                    HAVING COUNT(*) > 1
                 )
                 SELECT g.id, g.parent_id, g.name, g.mime_type, g.is_dir,
                        g.size, g.md5_checksum, g.modified_time, g.shortcut_target_id
                 FROM dup_groups d
                 CROSS JOIN gd_nodes g INDEXED BY idx_nodes_drive_active_parent_name_dir
                   ON g.drive_id = ?1
                  AND g.trashed = 0
                  AND g.id != ?1
                  AND g.parent_id = d.parent_id
                  AND g.name = d.name
                  AND g.is_dir = d.is_dir",
            )?;
            let rows = stmt.query_map(params![drive_id], |r| {
                let id: String = r.get(0)?;
                let parent_id: String = r.get(1)?;
                let name: String = r.get(2)?;
                let mime_type: String = r.get(3)?;
                let is_dir = r.get::<_, i64>(4)? != 0;
                let size: i64 = r.get(5)?;
                let md5_checksum: String = r.get(6)?;
                let modified_time: i64 = r.get(7)?;
                let shortcut_target_id: String = r.get(8)?;
                Ok((
                    parent_id,
                    name,
                    is_dir,
                    DuplicateMemberRow {
                        id,
                        mime_type,
                        is_dir,
                        size,
                        md5_checksum,
                        modified_time,
                        shortcut_target_id,
                    },
                ))
            })?;
            for row in rows {
                let (parent_id, name, is_dir, member) = row?;
                grouped
                    .entry((parent_id, name, is_dir))
                    .or_default()
                    .push(member);
            }
        }

        let mut summary = DriveDuplicatesSummary {
            account_read_only,
            standalone_zero_byte_files,
            empty_dirs,
            ..Default::default()
        };

        // 4. Classify matched groups and compute exact summary totals.
        let mut candidates: Vec<CandidateGroup> = Vec::with_capacity(grouped.len());
        for ((parent_id, name, is_dir), members) in grouped {
            if members.len() <= 1 {
                continue;
            }
            let (conflict_kind, prio) = if is_dir {
                summary.duplicate_dir_groups += 1;
                ("dir_duplicate", 0u8)
            } else {
                let has_zero = members.iter().any(&is_zero_byte_member);
                if has_zero {
                    summary.duplicate_file_zero_groups += 1;
                    ("file_has_zero_byte", 2u8)
                } else {
                    let first_size = members[0].size;
                    let same_size = members.iter().all(|n| n.size == first_size);
                    let first_md5 = members
                        .iter()
                        .map(|n| n.md5_checksum.as_str())
                        .find(|m| !m.is_empty())
                        .unwrap_or("");
                    let same_md5 = first_md5.is_empty()
                        || members
                            .iter()
                            .all(|n| n.md5_checksum.is_empty() || n.md5_checksum == first_md5);
                    if same_size && same_md5 {
                        summary.duplicate_file_identical_groups += 1;
                        ("file_identical", 3u8)
                    } else {
                        summary.duplicate_file_mismatch_groups += 1;
                        ("file_size_mismatch", 1u8)
                    }
                }
            };

            let count = members.len();
            candidates.push(CandidateGroup {
                parent_id,
                name,
                is_dir,
                conflict_kind,
                prio,
                count,
                parent_path: String::new(),
                members,
            });
        }

        summary.total_duplicate_groups = candidates.len();

        // When more than MAX_RETURNED_GROUPS exist, prune groups strictly below the
        // 500th (prio, count DESC) cutoff before resolving parent paths so we still
        // preserve exact tie-breaking by (parent_path, name) while bounding path lookups.
        if candidates.len() > MAX_RETURNED_GROUPS {
            candidates.select_nth_unstable_by(MAX_RETURNED_GROUPS - 1, |a, b| {
                a.prio.cmp(&b.prio).then_with(|| b.count.cmp(&a.count))
            });
            let cutoff_prio = candidates[MAX_RETURNED_GROUPS - 1].prio;
            let cutoff_count = candidates[MAX_RETURNED_GROUPS - 1].count;
            candidates.retain(|g| {
                g.prio
                    .cmp(&cutoff_prio)
                    .then_with(|| cutoff_count.cmp(&g.count))
                    != std::cmp::Ordering::Greater
            });
        }

        // 5. Resolve parent_path only for unique parent IDs of surviving duplicate groups
        // using the shared cached ancestor path resolver.
        {
            let mut path_cache: HashMap<String, Option<String>> = HashMap::new();
            let mut ancestor_stmt = conn.prepare_cached(
                "SELECT id, drive_id, parent_id, name, trashed FROM gd_nodes WHERE id = ?1",
            )?;
            let mut fetch_node = |id: &str| -> Result<Option<AncestorRow>> {
                let row = ancestor_stmt
                    .query_row(params![id], |r| {
                        Ok((
                            r.get::<_, String>(0)?,
                            r.get::<_, String>(1)?,
                            r.get::<_, String>(2)?,
                            r.get::<_, String>(3)?,
                            r.get::<_, i64>(4)? != 0,
                        ))
                    })
                    .optional()?;
                Ok(row.filter(|(_, node_drive_id, _, _, _)| node_drive_id == drive_id))
            };

            for group in &mut candidates {
                let resolved = Self::resolve_ancestor_path_cached(
                    &group.parent_id,
                    &mut path_cache,
                    &mut fetch_node,
                )?;
                group.parent_path =
                    resolved.unwrap_or_else(|| format!("/_unresolved/{}", group.parent_id));
            }
        }

        // 6. Final priority ordering and truncation to 500 groups.
        candidates.sort_by(|a, b| {
            a.prio
                .cmp(&b.prio)
                .then_with(|| b.count.cmp(&a.count))
                .then_with(|| a.parent_path.cmp(&b.parent_path))
                .then_with(|| a.name.cmp(&b.name))
        });
        if candidates.len() > MAX_RETURNED_GROUPS {
            candidates.truncate(MAX_RETURNED_GROUPS);
        }

        // 7. Fetch direct child counts only for duplicate directory IDs in the returned groups.
        let mut dir_child_counts: HashMap<String, usize> = HashMap::new();
        {
            let mut child_cnt_stmt = conn.prepare_cached(
                "SELECT COUNT(*)
                 FROM gd_nodes
                 WHERE drive_id = ?1 AND parent_id = ?2 AND trashed = 0 AND id != ?1",
            )?;
            for group in &candidates {
                if !group.is_dir {
                    continue;
                }
                for m in &group.members {
                    if !dir_child_counts.contains_key(&m.id) {
                        let cnt: i64 =
                            child_cnt_stmt.query_row(params![drive_id, &m.id], |r| r.get(0))?;
                        dir_child_counts.insert(m.id.clone(), cnt.max(0) as usize);
                    }
                }
            }
        }

        tx_guard.commit()?;

        // 8. Sort members within each returned group and materialize final response structs.
        let mut out_groups: Vec<DuplicateSiblingGroup> = Vec::with_capacity(candidates.len());
        for mut group in candidates {
            if group.is_dir {
                group.members.sort_by(|a, b| {
                    let ca = dir_child_counts.get(&a.id).copied().unwrap_or(0);
                    let cb = dir_child_counts.get(&b.id).copied().unwrap_or(0);
                    cb.cmp(&ca)
                        .then_with(|| b.modified_time.cmp(&a.modified_time))
                        .then_with(|| a.id.cmp(&b.id))
                });
            } else {
                group.members.sort_by(|a, b| {
                    b.size
                        .cmp(&a.size)
                        .then_with(|| b.modified_time.cmp(&a.modified_time))
                        .then_with(|| a.id.cmp(&b.id))
                });
            }

            let node_ids: Vec<String> = group.members.iter().map(|n| n.id.clone()).collect();
            let briefs: Vec<DuplicateNodeBrief> = group
                .members
                .into_iter()
                .map(|n| {
                    let child_count = if n.is_dir {
                        dir_child_counts.get(&n.id).copied().unwrap_or(0)
                    } else {
                        0
                    };
                    DuplicateNodeBrief {
                        id: n.id,
                        size: n.size,
                        md5_checksum: n.md5_checksum,
                        modified_time: n.modified_time,
                        mime_type: n.mime_type,
                        child_count,
                    }
                })
                .collect();

            out_groups.push(DuplicateSiblingGroup {
                drive_id: drive_id.to_string(),
                parent_id: group.parent_id,
                parent_path: group.parent_path,
                name: group.name,
                is_dir: group.is_dir,
                count: briefs.len(),
                node_ids,
                conflict_kind: group.conflict_kind.to_string(),
                nodes: briefs,
            });
        }

        summary.groups = out_groups;
        Ok(summary)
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

    #[allow(dead_code)]
    pub async fn inspect_duplicate_siblings_summary(
        &self,
        drive_id: &str,
        account_read_only: bool,
    ) -> Result<DriveDuplicatesSummary> {
        let drive_id = drive_id.to_string();
        self.run_blocking(move |db| {
            db.inspect_duplicate_siblings_summary(&drive_id, account_read_only)
        })
        .await
    }
}
