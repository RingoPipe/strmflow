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

    fn map_cloud_node_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<CloudNode> {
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::test_helpers::*;
    use crate::db::READER_POOL_SIZE;
    use tempfile::TempDir;

    fn reference_baseline_search(
        db: &BlockingReadDb,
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
        let cap = limit.clamp(1, 500) as i64;
        let conn = db.read_conn();
        let nodes: Vec<CloudNode> = {
            let mut stmt = conn.prepare(
                "SELECT id, drive_id, parent_id, name, mime_type, is_dir, size,
                        md5_checksum, modified_time, shortcut_target_id, shortcut_target_mime, trashed
                 FROM gd_nodes
                 WHERE drive_id = ?1 AND id != ?1 AND trashed = 0
                   AND name LIKE ?2 ESCAPE '\\'
                 ORDER BY is_dir DESC, name ASC
                 LIMIT ?3",
            )?;
            let fetch_cap = if kind_filter == "all" || kind_filter.is_empty() {
                cap
            } else {
                (cap * 4).min(2000)
            };
            let rows = stmt.query_map(
                params![drive_id, pattern, fetch_cap],
                BlockingReadDb::map_cloud_node_row,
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

        let mut out = Vec::new();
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
            let full_path = BlockingReadDb::resolve_node_path_on_conn(&conn, &n.id)?
                .unwrap_or_else(|| format!("/{}", n.name));
            out.push((n, full_path));
            if out.len() >= limit.clamp(1, 500) {
                break;
            }
        }
        Ok(out)
    }

    #[test]
    fn test_search_drive_nodes_parity_across_queries_and_filters() {
        let tmp = TempDir::new().unwrap();
        let db = Database::open(&tmp.path().join("search_parity.db"))
            .unwrap()
            .blocking();
        assert!(
            db.inner.fts5_trigram_enabled,
            "bundled SQLite should support FTS5 trigram"
        );

        let drive = sample_drive("drv1", "MediaDrive");
        let other_drive = sample_drive("drv2", "OtherDrive");
        db.upsert_drive(&drive).unwrap();
        db.upsert_drive(&other_drive).unwrap();

        let mut trashed_dir = sample_node("d_trashed", "drv1", "drv1", "TrashedSeason", true);
        trashed_dir.trashed = true;
        let mut trashed_file =
            sample_node("f_trashed", "drv1", "d_shows", "Episode_Trashed.mkv", false);
        trashed_file.trashed = true;

        let nodes = vec![
            sample_node("d_shows", "drv1", "drv1", "Shows", true),
            sample_node("d_ep_dir", "drv1", "d_shows", "Episode Specials", true),
            sample_node("d_slash", "drv1", "d_shows", "AC/DC Live", true),
            sample_node("d_cjk", "drv1", "drv1", "流浪地球合集", true),
            trashed_dir,
            // Under trashed ancestor (node itself is not trashed -> fallback /{name})
            sample_node(
                "f_under_trashed",
                "drv1",
                "d_trashed",
                "Episode_OrphanTrashed.mkv",
                false,
            ),
            // Under missing ancestor -> fallback /{name}
            sample_node(
                "f_missing_parent",
                "drv1",
                "nonexistent_dir",
                "Episode_MissingParent.mkv",
                false,
            ),
            // Cycle: cyc_a <-> cyc_b -> fallback /{name}
            sample_node("cyc_a", "drv1", "cyc_b", "CycleDirA", true),
            sample_node("cyc_b", "drv1", "cyc_a", "CycleDirB", true),
            sample_node("f_in_cycle", "drv1", "cyc_a", "Episode_Cycle.mkv", false),
            // Regular files covering all kinds, CJK, wildcards, special FTS5 chars, slash in name
            sample_node("f_ep1", "drv1", "d_ep_dir", "Episode 01 - Pilot.mkv", false),
            sample_node(
                "f_ep2",
                "drv1",
                "d_ep_dir",
                "episode 02 - sequel.MP4",
                false,
            ),
            sample_node("f_ep_sub", "drv1", "d_ep_dir", "Episode 01.zh.srt", false),
            sample_node(
                "f_ep_img",
                "drv1",
                "d_ep_dir",
                "Episode 01-thumb.jpg",
                false,
            ),
            sample_node("f_ep_nfo", "drv1", "d_ep_dir", "Episode 01.nfo", false),
            sample_node(
                "f_slash_file",
                "drv1",
                "d_slash",
                "Part 1/2 Episode.mkv",
                false,
            ),
            sample_node("f_cjk_vid", "drv1", "d_cjk", "流浪地球2.2023.mkv", false),
            sample_node(
                "f_cjk_sub",
                "drv1",
                "d_cjk",
                "流浪地球2.中文字幕.ass",
                false,
            ),
            sample_node(
                "f_wild_pct",
                "drv1",
                "d_shows",
                "100% Pure Episode.mkv",
                false,
            ),
            sample_node("f_wild_und", "drv1", "d_shows", "foo_bar_baz.mkv", false),
            sample_node(
                "f_wild_both",
                "drv1",
                "d_shows",
                "100%_test_file.txt",
                false,
            ),
            sample_node(
                "f_wild_bs",
                "drv1",
                "d_shows",
                r"path\with\slash.txt",
                false,
            ),
            sample_node(
                "f_quote",
                "drv1",
                "d_shows",
                "Director\"Cut\" (2024) [S01-E02].mkv",
                false,
            ),
            sample_node("f_star", "drv1", "d_shows", "Star*Wars Re:Zero.mp4", false),
            sample_node("f_short_a", "drv1", "d_shows", "A.mkv", false),
            sample_node("f_short_ab", "drv1", "d_shows", "AB.srt", false),
            trashed_file,
        ];
        db.replace_drive_tree(&drive, &nodes).unwrap();
        db.replace_drive_tree(
            &other_drive,
            &[sample_node(
                "other_ep",
                "drv2",
                "drv2",
                "Episode 99 Other.mkv",
                false,
            )],
        )
        .unwrap();

        let queries = [
            "e",             // 1-char ASCII
            "A",             // 1-char ASCII
            "Ep",            // 2-char ASCII
            "AB",            // 2-char ASCII
            "Episode",       // 3+ char ASCII
            "episode",       // case-insensitive ASCII
            "流",            // 1-char CJK (3 UTF-8 bytes!)
            "流浪",          // 2-char CJK (6 UTF-8 bytes!)
            "流浪地",        // 3-char CJK
            "中文字幕",      // 4-char CJK
            "%",             // 1-char wildcard
            "_",             // 1-char wildcard
            "100%",          // 3+ char with %
            "foo_bar",       // 3+ char with _
            "100%_test",     // 3+ char with % and _
            r"a\b",          // backslash non-match
            r"with\slash",   // 3+ char with literal backslash
            "Director\"Cut", // FTS5 double quote
            "S01-E02",       // FTS5 hyphen
            "(2024)",        // FTS5 parens
            "Star*Wars",     // FTS5 asterisk
            "Re:Zero",       // FTS5 colon
            "AC/DC",         // literal slash in folder name
            "Cycle",         // cycle fallback
            "MediaDrive",    // drive root name must be excluded (id != drive_id)
        ];
        let kinds = ["all", "", "dir", "video", "subtitle", "image", "meta"];
        let limits = [2usize, 5, 50];

        for &q in &queries {
            for &kind in &kinds {
                for &lim in &limits {
                    let expected = reference_baseline_search(&db, "drv1", q, kind, lim).unwrap();
                    let actual = db.search_drive_nodes("drv1", q, kind, lim).unwrap();
                    let exp_pairs: Vec<(&str, &str)> = expected
                        .iter()
                        .map(|(n, p)| (n.id.as_str(), p.as_str()))
                        .collect();
                    let act_pairs: Vec<(&str, &str)> = actual
                        .iter()
                        .map(|(n, p)| (n.id.as_str(), p.as_str()))
                        .collect();
                    assert_eq!(
                        act_pairs, exp_pairs,
                        "mismatch for query={:?}, kind={:?}, limit={}",
                        q, kind, lim
                    );
                }
            }
        }

        // Verify specific edge-case path expectations directly.
        let slash_res = db
            .search_drive_nodes("drv1", "Part 1/2", "all", 10)
            .unwrap();
        assert_eq!(slash_res.len(), 1);
        assert_eq!(
            slash_res[0].1,
            "/MediaDrive/Shows/AC\u{FF0F}DC Live/Part 1\u{FF0F}2 Episode.mkv"
        );

        let orphan_res = db
            .search_drive_nodes("drv1", "OrphanTrashed", "all", 10)
            .unwrap();
        assert_eq!(orphan_res.len(), 1);
        assert_eq!(orphan_res[0].1, "/Episode_OrphanTrashed.mkv");

        let cycle_res = db
            .search_drive_nodes("drv1", "Episode_Cycle", "all", 10)
            .unwrap();
        assert_eq!(cycle_res.len(), 1);
        assert_eq!(cycle_res[0].1, "/Episode_Cycle.mkv");

        // Verify truncation behavior (limit + 1 pattern used by filemanager::search_files).
        let trunc_check = db.search_drive_nodes("drv1", "Episode", "all", 4).unwrap();
        assert_eq!(trunc_check.len(), 4);
        assert_fts5_integrity(&db);
    }

    #[test]
    fn test_search_drive_nodes_50k_benchmark() {
        let tmp = TempDir::new().unwrap();
        let db = Database::open(&tmp.path().join("bench_50k.db"))
            .unwrap()
            .blocking();
        let drive = sample_drive("bench_drive", "BenchDrive");
        db.upsert_drive(&drive).unwrap();

        // Build a 50,000-node tree: 50 shows x 5 seasons = 250 season folders, ~199 files per season.
        let mut nodes = Vec::with_capacity(50_000);
        let mut idx = 0usize;
        for s in 0..50 {
            let show_id = format!("show_{:03}", s);
            nodes.push(sample_node(
                &show_id,
                "bench_drive",
                "bench_drive",
                &format!("Series {:03}", s),
                true,
            ));
            idx += 1;
            for sea in 0..5 {
                let sea_id = format!("show_{:03}_s{:02}", s, sea);
                nodes.push(sample_node(
                    &sea_id,
                    "bench_drive",
                    &show_id,
                    &format!("Season {:02}", sea + 1),
                    true,
                ));
                idx += 1;
                for f in 0..199 {
                    if idx >= 50_000 {
                        break;
                    }
                    // ~1% (~500 files) match "Episode", rest are non-matching media/meta files.
                    let name = if f % 100 == 0 || (s < 10 && f == 50) {
                        format!("Show{:03}.S{:02}.Episode.{:03}.1080p.mkv", s, sea + 1, f)
                    } else {
                        format!("Clip_{:03}_{:02}_{:03}.mkv", s, sea + 1, f)
                    };
                    nodes.push(sample_node(
                        &format!("f_{:05}", idx),
                        "bench_drive",
                        &sea_id,
                        &name,
                        false,
                    ));
                    idx += 1;
                }
            }
        }
        assert!(nodes.len() >= 49_500);
        db.replace_drive_tree(&drive, &nodes).unwrap();

        // Warmup + parity check
        let baseline_res =
            reference_baseline_search(&db, "bench_drive", "Episode", "all", 201).unwrap();
        let optimized_res = db
            .search_drive_nodes("bench_drive", "Episode", "all", 201)
            .unwrap();
        assert_eq!(optimized_res.len(), 201);
        let base_pairs: Vec<(&str, &str)> = baseline_res
            .iter()
            .map(|(n, p)| (n.id.as_str(), p.as_str()))
            .collect();
        let opt_pairs: Vec<(&str, &str)> = optimized_res
            .iter()
            .map(|(n, p)| (n.id.as_str(), p.as_str()))
            .collect();
        assert_eq!(opt_pairs, base_pairs);

        let rounds = 11usize;
        let mut baseline_us = Vec::with_capacity(rounds);
        let mut optimized_us = Vec::with_capacity(rounds);
        for _ in 0..rounds {
            let t0 = std::time::Instant::now();
            let r = reference_baseline_search(&db, "bench_drive", "Episode", "all", 201).unwrap();
            assert_eq!(r.len(), 201);
            baseline_us.push(t0.elapsed().as_micros());

            let t1 = std::time::Instant::now();
            let r2 = db
                .search_drive_nodes("bench_drive", "Episode", "all", 201)
                .unwrap();
            assert_eq!(r2.len(), 201);
            optimized_us.push(t1.elapsed().as_micros());
        }
        baseline_us.sort_unstable();
        optimized_us.sort_unstable();
        let base_med_ms = baseline_us[rounds / 2] as f64 / 1000.0;
        let opt_med_ms = optimized_us[rounds / 2] as f64 / 1000.0;
        eprintln!(
            "[50k search bench] baseline LIKE+uncached median = {:.2} ms | FTS5+cached median = {:.2} ms ({:.1}x faster)",
            base_med_ms,
            opt_med_ms,
            base_med_ms / opt_med_ms.max(0.001)
        );
        assert!(
            optimized_us[rounds / 2] < baseline_us[rounds / 2],
            "FTS5 + cached batch path resolution ({:.2} ms) should beat baseline ({:.2} ms)",
            opt_med_ms,
            base_med_ms
        );
    }

    #[test]
    fn test_search_drive_nodes_50k_broad_match_parity_and_latency() {
        let tmp = TempDir::new().unwrap();
        let db = Database::open(&tmp.path().join("bench_50k_broad.db"))
            .unwrap()
            .blocking();
        let drive = sample_drive("bench_broad_drive", "BenchBroadDrive");
        db.upsert_drive(&drive).unwrap();

        // Build a 50,000+ node tree where ~50,000 files match "Episode" (broad match).
        let mut nodes = Vec::with_capacity(50_300);
        let mut idx = 0usize;
        for s in 0..50 {
            let show_id = format!("show_{:03}", s);
            nodes.push(sample_node(
                &show_id,
                "bench_broad_drive",
                "bench_broad_drive",
                &format!("Series {:03}", s),
                true,
            ));
            for sea in 0..5 {
                let sea_id = format!("show_{:03}_s{:02}", s, sea);
                nodes.push(sample_node(
                    &sea_id,
                    "bench_broad_drive",
                    &show_id,
                    &format!("Season {:02}", sea + 1),
                    true,
                ));
                for f in 0..200 {
                    let name = format!("Show{:03}.S{:02}.Episode.{:03}.1080p.mkv", s, sea + 1, f);
                    nodes.push(sample_node(
                        &format!("f_{:05}", idx),
                        "bench_broad_drive",
                        &sea_id,
                        &name,
                        false,
                    ));
                    idx += 1;
                }
            }
        }
        assert!(nodes.len() >= 50_000);
        db.replace_drive_tree(&drive, &nodes).unwrap();

        // Also add a second small drive to verify multi-drive selectivity fallback parity.
        let small_drive = sample_drive("small_drive", "SmallDrive");
        db.upsert_drive(&small_drive).unwrap();
        db.replace_drive_tree(
            &small_drive,
            &[
                sample_node("sd_dir", "small_drive", "small_drive", "Episodes", true),
                sample_node(
                    "sd_f1",
                    "small_drive",
                    "sd_dir",
                    "Pilot.Episode.01.mkv",
                    false,
                ),
                sample_node("sd_f2", "small_drive", "sd_dir", "Bonus.mkv", false),
            ],
        )
        .unwrap();

        // Warmup + exact parity check against reference_baseline_search on broad drive.
        for kind in ["all", "video", "dir"] {
            let baseline_res =
                reference_baseline_search(&db, "bench_broad_drive", "Episode", kind, 201).unwrap();
            let optimized_res = db
                .search_drive_nodes("bench_broad_drive", "Episode", kind, 201)
                .unwrap();
            let base_pairs: Vec<(&str, &str)> = baseline_res
                .iter()
                .map(|(n, p)| (n.id.as_str(), p.as_str()))
                .collect();
            let opt_pairs: Vec<(&str, &str)> = optimized_res
                .iter()
                .map(|(n, p)| (n.id.as_str(), p.as_str()))
                .collect();
            assert_eq!(
                opt_pairs, base_pairs,
                "broad-match parity mismatch for kind={}",
                kind
            );
        }

        // Verify parity on the second small drive even when global FTS5 matches exceed threshold.
        let small_base =
            reference_baseline_search(&db, "small_drive", "Episode", "all", 50).unwrap();
        let small_opt = db
            .search_drive_nodes("small_drive", "Episode", "all", 50)
            .unwrap();
        let small_base_pairs: Vec<(&str, &str)> = small_base
            .iter()
            .map(|(n, p)| (n.id.as_str(), p.as_str()))
            .collect();
        let small_opt_pairs: Vec<(&str, &str)> = small_opt
            .iter()
            .map(|(n, p)| (n.id.as_str(), p.as_str()))
            .collect();
        assert_eq!(small_opt_pairs, small_base_pairs);
        assert_eq!(small_opt.len(), 2);

        let rounds = 11usize;
        let mut optimized_us = Vec::with_capacity(rounds);
        for _ in 0..rounds {
            let t0 = std::time::Instant::now();
            let r = db
                .search_drive_nodes("bench_broad_drive", "Episode", "all", 201)
                .unwrap();
            assert_eq!(r.len(), 201);
            optimized_us.push(t0.elapsed().as_micros());
        }
        optimized_us.sort_unstable();
        let opt_med_ms = optimized_us[rounds / 2] as f64 / 1000.0;
        eprintln!(
            "[50k broad search bench] selectivity-gated median = {:.2} ms",
            opt_med_ms
        );
        assert!(
            opt_med_ms < 20.0,
            "broad 50k search median ({:.2} ms) should stay below 20 ms target",
            opt_med_ms
        );
    }

    #[test]
    fn test_inspect_duplicate_siblings_summary_accuracy_all_categories() {
        let tmp = TempDir::new().unwrap();
        let db = Database::open(&tmp.path().join("dup_accuracy.db"))
            .unwrap()
            .blocking();

        let drive = sample_drive("drv_dup", "MediaDrive");
        db.upsert_drive(&drive).unwrap();

        let other_drive = sample_drive("drv_other", "OtherDrive");
        db.upsert_drive(&other_drive).unwrap();

        let mut nodes: Vec<CloudNode> = Vec::new();

        // Top-level directories under root
        nodes.push(sample_node(
            "dir_movies",
            "drv_dup",
            "drv_dup",
            "Movies",
            true,
        ));
        nodes.push(sample_node(
            "dir_empty_parent",
            "drv_dup",
            "drv_dup",
            "EmptyParent",
            true,
        ));
        nodes.push(sample_node(
            "dir_empty_child",
            "drv_dup",
            "dir_empty_parent",
            "EmptyChild",
            true,
        ));

        // 1. Duplicate directories under /MediaDrive/Movies:
        //    dup_dir_b has 2 direct children, dup_dir_a has 1 direct child, dup_dir_c has 1 direct child + newer mtime
        let mut dup_dir_a = sample_node("dup_dir_a", "drv_dup", "dir_movies", "Season 1", true);
        dup_dir_a.modified_time = 100;
        let mut dup_dir_b = sample_node("dup_dir_b", "drv_dup", "dir_movies", "Season 1", true);
        dup_dir_b.modified_time = 50;
        let mut dup_dir_c = sample_node("dup_dir_c", "drv_dup", "dir_movies", "Season 1", true);
        dup_dir_c.modified_time = 200;
        nodes.push(dup_dir_a);
        nodes.push(dup_dir_b);
        nodes.push(dup_dir_c);

        // Children of duplicate directories (making all 3 non-empty, plus testing direct_child_count)
        nodes.push(sample_node(
            "f_b1",
            "drv_dup",
            "dup_dir_b",
            "ep1.mkv",
            false,
        ));
        nodes.push(sample_node(
            "f_b2",
            "drv_dup",
            "dup_dir_b",
            "ep2.mkv",
            false,
        ));
        nodes.push(sample_node(
            "f_a1",
            "drv_dup",
            "dup_dir_a",
            "ep1.mkv",
            false,
        ));
        nodes.push(sample_node(
            "f_c1",
            "drv_dup",
            "dup_dir_c",
            "ep1.mkv",
            false,
        ));
        // Trashed child of dup_dir_a must NOT count toward direct_child_count
        let mut trashed_child =
            sample_node("f_a_trashed", "drv_dup", "dup_dir_a", "old.mkv", false);
        trashed_child.trashed = true;
        nodes.push(trashed_child);

        // 2. Identical duplicate files (same size, matching MD5 / one empty MD5)
        let mut id_f1 = sample_node("id_f1", "drv_dup", "dir_movies", "Same.mkv", false);
        id_f1.size = 5000;
        id_f1.md5_checksum = "abc123".to_string();
        id_f1.modified_time = 300;
        let mut id_f2 = sample_node("id_f2", "drv_dup", "dir_movies", "Same.mkv", false);
        id_f2.size = 5000;
        id_f2.md5_checksum = String::new();
        id_f2.modified_time = 400;
        nodes.push(id_f1);
        nodes.push(id_f2);

        // 3. Size mismatch duplicate files
        let mut mm_f1 = sample_node("mm_f1", "drv_dup", "dir_movies", "DiffSize.mkv", false);
        mm_f1.size = 2000;
        mm_f1.modified_time = 100;
        let mut mm_f2 = sample_node("mm_f2", "drv_dup", "dir_movies", "DiffSize.mkv", false);
        mm_f2.size = 8000;
        mm_f2.modified_time = 50;
        nodes.push(mm_f1);
        nodes.push(mm_f2);

        // 4. Same size, different MD5 -> also file_size_mismatch
        let mut md5_f1 = sample_node("md5_f1", "drv_dup", "dir_movies", "DiffMd5.mkv", false);
        md5_f1.size = 4096;
        md5_f1.md5_checksum = "aaa".to_string();
        md5_f1.modified_time = 200;
        let mut md5_f2 = sample_node("md5_f2", "drv_dup", "dir_movies", "DiffMd5.mkv", false);
        md5_f2.size = 4096;
        md5_f2.md5_checksum = "bbb".to_string();
        md5_f2.modified_time = 200;
        nodes.push(md5_f1);
        nodes.push(md5_f2);

        // 5. Duplicate file group with a truly zero-byte file -> file_has_zero_byte
        let mut zb_f1 = sample_node("zb_f1", "drv_dup", "dir_movies", "Broken.mkv", false);
        zb_f1.size = 0;
        let mut zb_f2 = sample_node("zb_f2", "drv_dup", "dir_movies", "Broken.mkv", false);
        zb_f2.size = 1024;
        nodes.push(zb_f1);
        nodes.push(zb_f2);

        // 6. Standalone truly zero-byte file (counted in standalone_zero_byte_files along with zb_f1)
        let mut zb_solo = sample_node("zb_solo", "drv_dup", "dir_movies", "Empty.bin", false);
        zb_solo.size = 0;
        nodes.push(zb_solo);

        // 7. Google Docs (size=0, mime application/vnd.google-apps.document) -> NOT zero-byte!
        let mut gdoc1 = sample_node("gdoc_1", "drv_dup", "dir_movies", "Notes", false);
        gdoc1.size = 0;
        gdoc1.mime_type = "application/vnd.google-apps.document".to_string();
        let mut gdoc2 = sample_node("gdoc_2", "drv_dup", "dir_movies", "Notes", false);
        gdoc2.size = 0;
        gdoc2.mime_type = "application/vnd.google-apps.document".to_string();
        nodes.push(gdoc1);
        nodes.push(gdoc2);

        // 8. Shortcut (size=0, shortcut_target_id != "") -> NOT zero-byte!
        let mut sc = sample_node("sc_1", "drv_dup", "dir_movies", "Link", false);
        sc.size = 0;
        sc.mime_type = "application/octet-stream".to_string();
        sc.shortcut_target_id = "f_a1".to_string();
        nodes.push(sc);

        // 9. Trashed zero-byte file and trashed duplicate must be ignored
        let mut zb_trashed = sample_node("zb_trashed", "drv_dup", "dir_movies", "Dead.bin", false);
        zb_trashed.size = 0;
        zb_trashed.trashed = true;
        nodes.push(zb_trashed);

        db.replace_drive_tree(&drive, &nodes).unwrap();

        // Insert duplicate nodes in another drive to verify drive isolation
        db.replace_drive_tree(
            &other_drive,
            &[
                sample_node("o_f1", "drv_other", "drv_other", "Dup.mkv", false),
                sample_node("o_f2", "drv_other", "drv_other", "Dup.mkv", false),
            ],
        )
        .unwrap();

        let summary = db
            .inspect_duplicate_siblings_summary("drv_dup", true)
            .unwrap();
        assert!(summary.account_read_only);
        assert_eq!(summary.total_duplicate_groups, 6);
        assert_eq!(summary.duplicate_dir_groups, 1);
        assert_eq!(summary.duplicate_file_mismatch_groups, 2); // DiffSize.mkv, DiffMd5.mkv
        assert_eq!(summary.duplicate_file_zero_groups, 1); // Broken.mkv
        assert_eq!(summary.duplicate_file_identical_groups, 2); // Notes (gdoc), Same.mkv
        assert_eq!(summary.standalone_zero_byte_files, 2); // zb_f1 + zb_solo (excludes gdoc, shortcut, trashed)
        assert_eq!(summary.empty_dirs, 2); // dir_empty_parent + dir_empty_child

        // Verify exact group ordering: dir_duplicate -> file_size_mismatch -> file_has_zero_byte -> file_identical
        let kinds_and_names: Vec<(&str, &str, &str)> = summary
            .groups
            .iter()
            .map(|g| {
                (
                    g.conflict_kind.as_str(),
                    g.parent_path.as_str(),
                    g.name.as_str(),
                )
            })
            .collect();
        assert_eq!(
            kinds_and_names,
            vec![
                ("dir_duplicate", "/MediaDrive/Movies", "Season 1"),
                ("file_size_mismatch", "/MediaDrive/Movies", "DiffMd5.mkv"),
                ("file_size_mismatch", "/MediaDrive/Movies", "DiffSize.mkv"),
                ("file_has_zero_byte", "/MediaDrive/Movies", "Broken.mkv"),
                ("file_identical", "/MediaDrive/Movies", "Notes"),
                ("file_identical", "/MediaDrive/Movies", "Same.mkv"),
            ]
        );

        // Verify duplicate dir member sorting: direct_child_count DESC, modified_time DESC, id ASC
        let dir_grp = &summary.groups[0];
        assert_eq!(
            dir_grp.node_ids,
            vec!["dup_dir_b", "dup_dir_c", "dup_dir_a"]
        );
        assert_eq!(dir_grp.nodes[0].child_count, 2);
        assert_eq!(dir_grp.nodes[1].child_count, 1);
        assert_eq!(dir_grp.nodes[2].child_count, 1);

        // Verify file member sorting: size DESC, modified_time DESC, id ASC
        let diff_size_grp = &summary.groups[2];
        assert_eq!(diff_size_grp.node_ids, vec!["mm_f2", "mm_f1"]);
        let same_grp = &summary.groups[5];
        assert_eq!(same_grp.node_ids, vec!["id_f2", "id_f1"]);
    }

    #[test]
    fn test_inspect_duplicate_siblings_summary_cycles_and_unresolved_ancestors() {
        let tmp = TempDir::new().unwrap();
        let db = Database::open(&tmp.path().join("dup_cycles.db"))
            .unwrap()
            .blocking();

        let drive = sample_drive("drv_cyc", "CycleDrive");
        db.upsert_drive(&drive).unwrap();

        let mut trashed_anc = sample_node("trashed_anc", "drv_cyc", "drv_cyc", "TrashedAnc", true);
        trashed_anc.trashed = true;

        let nodes = vec![
            // Empty 2-node cycle: cyc_a <-> cyc_b (2 empty dirs)
            sample_node("cyc_a", "drv_cyc", "cyc_b", "CycA", true),
            sample_node("cyc_b", "drv_cyc", "cyc_a", "CycB", true),
            // Duplicate dirs inside cyc_a (also empty -> +2 empty dirs)
            sample_node("cyc_dup_1", "drv_cyc", "cyc_a", "DupInCyc", true),
            sample_node("cyc_dup_2", "drv_cyc", "cyc_a", "DupInCyc", true),
            // Non-empty 2-node cycle: cyc_c <-> cyc_d with a file in cyc_d (0 empty dirs)
            sample_node("cyc_c", "drv_cyc", "cyc_d", "CycC", true),
            sample_node("cyc_d", "drv_cyc", "cyc_c", "CycD", true),
            sample_node("cyc_file", "drv_cyc", "cyc_d", "movie.mkv", false),
            // Self-loop directory without files (1 empty dir)
            sample_node("self_empty", "drv_cyc", "self_empty", "SelfEmpty", true),
            // Self-loop directory with a file (0 empty dirs)
            sample_node("self_full", "drv_cyc", "self_full", "SelfFull", true),
            sample_node("self_file", "drv_cyc", "self_full", "video.mkv", false),
            // Missing parent_id ("ghost_parent") with duplicate files
            sample_node("ghost_f1", "drv_cyc", "ghost_parent", "Orphan.mkv", false),
            sample_node("ghost_f2", "drv_cyc", "ghost_parent", "Orphan.mkv", false),
            // Trashed ancestor -> active child dir with duplicate files
            trashed_anc,
            sample_node(
                "under_trashed",
                "drv_cyc",
                "trashed_anc",
                "UnderTrashed",
                true,
            ),
            sample_node("ut_f1", "drv_cyc", "under_trashed", "Clip.mkv", false),
            sample_node("ut_f2", "drv_cyc", "under_trashed", "Clip.mkv", false),
        ];

        db.replace_drive_tree(&drive, &nodes).unwrap();

        let summary = db
            .inspect_duplicate_siblings_summary("drv_cyc", false)
            .unwrap();
        assert!(!summary.account_read_only);
        // Empty dirs: cyc_a, cyc_b, cyc_dup_1, cyc_dup_2, self_empty = 5
        assert_eq!(summary.empty_dirs, 5);
        assert_eq!(summary.total_duplicate_groups, 3);

        let paths: HashMap<(String, String), String> = summary
            .groups
            .iter()
            .map(|g| ((g.parent_id.clone(), g.name.clone()), g.parent_path.clone()))
            .collect();
        assert_eq!(
            paths
                .get(&("cyc_a".to_string(), "DupInCyc".to_string()))
                .map(String::as_str),
            Some("/_unresolved/cyc_a")
        );
        assert_eq!(
            paths
                .get(&("ghost_parent".to_string(), "Orphan.mkv".to_string()))
                .map(String::as_str),
            Some("/_unresolved/ghost_parent")
        );
        assert_eq!(
            paths
                .get(&("under_trashed".to_string(), "Clip.mkv".to_string()))
                .map(String::as_str),
            Some("/_unresolved/under_trashed")
        );
    }

    #[test]
    fn test_inspect_duplicate_siblings_summary_ordering_and_500_truncation() {
        let tmp = TempDir::new().unwrap();
        let db = Database::open(&tmp.path().join("dup_500.db"))
            .unwrap()
            .blocking();

        let drive = sample_drive("drv_500", "BigDrive");
        db.upsert_drive(&drive).unwrap();

        let mut nodes = vec![
            sample_node("dir_a", "drv_500", "drv_500", "Alpha", true),
            sample_node("dir_b", "drv_500", "drv_500", "Beta", true),
        ];

        // 10 dir_duplicate groups (prio 0)
        for i in 0..10usize {
            let name = format!("DupDir_{:03}", i);
            nodes.push(sample_node(
                &format!("dd_{}_1", i),
                "drv_500",
                "dir_a",
                &name,
                true,
            ));
            nodes.push(sample_node(
                &format!("dd_{}_2", i),
                "drv_500",
                "dir_a",
                &name,
                true,
            ));
        }
        // 15 file_size_mismatch groups (prio 1)
        for i in 0..15usize {
            let name = format!("Mismatch_{:03}.mkv", i);
            let mut f1 = sample_node(&format!("mm_{}_1", i), "drv_500", "dir_a", &name, false);
            f1.size = 100;
            let mut f2 = sample_node(&format!("mm_{}_2", i), "drv_500", "dir_a", &name, false);
            f2.size = 200;
            nodes.push(f1);
            nodes.push(f2);
        }
        // 20 file_has_zero_byte groups (prio 2)
        for i in 0..20usize {
            let name = format!("Zero_{:03}.mkv", i);
            let mut f1 = sample_node(&format!("zb_{}_1", i), "drv_500", "dir_a", &name, false);
            f1.size = 0;
            let f2 = sample_node(&format!("zb_{}_2", i), "drv_500", "dir_a", &name, false);
            nodes.push(f1);
            nodes.push(f2);
        }
        // 515 file_identical groups (prio 3): 5 with count=3, 510 with count=2 split across Alpha and Beta
        for i in 0..5usize {
            let name = format!("Ident3_{:03}.mkv", i);
            for k in 0..3usize {
                nodes.push(sample_node(
                    &format!("id3_{}_{}", i, k),
                    "drv_500",
                    "dir_b",
                    &name,
                    false,
                ));
            }
        }
        for i in 0..510usize {
            let parent = if i % 2 == 0 { "dir_a" } else { "dir_b" };
            let name = format!("Ident2_{:03}.mkv", i);
            nodes.push(sample_node(
                &format!("id2_{}_1", i),
                "drv_500",
                parent,
                &name,
                false,
            ));
            nodes.push(sample_node(
                &format!("id2_{}_2", i),
                "drv_500",
                parent,
                &name,
                false,
            ));
        }

        db.replace_drive_tree(&drive, &nodes).unwrap();

        let summary = db
            .inspect_duplicate_siblings_summary("drv_500", false)
            .unwrap();
        assert_eq!(summary.total_duplicate_groups, 560);
        assert_eq!(summary.duplicate_dir_groups, 10);
        assert_eq!(summary.duplicate_file_mismatch_groups, 15);
        assert_eq!(summary.duplicate_file_zero_groups, 20);
        assert_eq!(summary.duplicate_file_identical_groups, 515);
        assert_eq!(summary.groups.len(), 500);

        // First 10 must be dir_duplicate
        assert!(summary.groups[..10]
            .iter()
            .all(|g| g.conflict_kind == "dir_duplicate"));
        // Next 15 must be file_size_mismatch
        assert!(summary.groups[10..25]
            .iter()
            .all(|g| g.conflict_kind == "file_size_mismatch"));
        // Next 20 must be file_has_zero_byte
        assert!(summary.groups[25..45]
            .iter()
            .all(|g| g.conflict_kind == "file_has_zero_byte"));
        // Next 5 must be the count=3 file_identical groups
        assert!(summary.groups[45..50]
            .iter()
            .all(|g| g.conflict_kind == "file_identical" && g.count == 3));
        // Remaining 450 must be count=2 file_identical groups sorted by (parent_path ASC, name ASC):
        // All 255 Alpha groups first, then the first 195 Beta groups!
        assert!(summary.groups[50..305]
            .iter()
            .all(|g| g.parent_path == "/BigDrive/Alpha" && g.count == 2));
        assert!(summary.groups[305..500]
            .iter()
            .all(|g| g.parent_path == "/BigDrive/Beta" && g.count == 2));
        assert_eq!(summary.groups[305].name, "Ident2_001.mkv");
        assert_eq!(summary.groups[499].name, "Ident2_389.mkv");
    }

    #[test]
    fn test_inspect_duplicate_siblings_summary_query_plans_use_covering_indexes() {
        let tmp = TempDir::new().unwrap();
        let db_path = tmp.path().join("dup_eqp.db");
        let db = Database::open(&db_path).unwrap();
        // Verify idempotent re-open with CREATE INDEX IF NOT EXISTS
        drop(db);
        let db = Database::open(&db_path).unwrap().blocking();

        let drive = sample_drive("drv_eqp", "PlanDrive");
        db.upsert_drive(&drive).unwrap();
        db.replace_drive_tree(
            &drive,
            &[
                sample_node("p1", "drv_eqp", "drv_eqp", "Dir", true),
                sample_node("f1", "drv_eqp", "p1", "dup.mkv", false),
                sample_node("f2", "drv_eqp", "p1", "dup.mkv", false),
            ],
        )
        .unwrap();

        let conn = db.read_conn();

        let explain = |sql: &str| -> Vec<String> {
            let mut stmt = conn
                .prepare(&format!("EXPLAIN QUERY PLAN {}", sql))
                .unwrap();
            stmt.query_map(params!["drv_eqp"], |r| r.get::<_, String>(3))
                .unwrap()
                .map(|r| r.unwrap())
                .collect()
        };

        // 1. Duplicate group aggregation must use covering partial index without table scan or temp B-tree
        let dup_plan = explain(
            "SELECT parent_id, name, is_dir
             FROM gd_nodes
             WHERE drive_id = ?1 AND trashed = 0 AND id != ?1
             GROUP BY parent_id, name, is_dir
             HAVING COUNT(*) > 1",
        );
        let dup_plan_joined = dup_plan.join(" | ");
        assert!(
            dup_plan_joined.contains("USING COVERING INDEX idx_nodes_drive_active_parent_name_dir"),
            "duplicate aggregation should use covering partial index; plan was: {}",
            dup_plan_joined
        );
        assert!(
            !dup_plan_joined.contains("SCAN gd_nodes")
                && !dup_plan_joined.contains("USE TEMP B-TREE FOR GROUP BY"),
            "duplicate aggregation must avoid full table scan and temp B-tree; plan was: {}",
            dup_plan_joined
        );

        // 2. Standalone zero-byte count must use partial zero-byte index
        let zb_plan = explain(
            "SELECT COUNT(*)
             FROM gd_nodes
             WHERE drive_id = ?1
               AND trashed = 0
               AND id != ?1
               AND is_dir = 0
               AND size = 0
               AND shortcut_target_id = ''
               AND mime_type NOT GLOB 'application/vnd.google-apps.*'",
        );
        let zb_plan_joined = zb_plan.join(" | ");
        assert!(
            zb_plan_joined.contains("USING COVERING INDEX idx_nodes_drive_active_zero_files"),
            "zero-byte count should use covering partial index; plan was: {}",
            zb_plan_joined
        );

        // 3. Direct child count for matched duplicate dir IDs must use covering partial index
        let mut child_stmt = conn
            .prepare(
                "EXPLAIN QUERY PLAN
                 SELECT COUNT(*)
                 FROM gd_nodes
                 WHERE drive_id = ?1 AND parent_id = ?2 AND trashed = 0 AND id != ?1",
            )
            .unwrap();
        let child_plan: Vec<String> = child_stmt
            .query_map(params!["drv_eqp", "p1"], |r| r.get::<_, String>(3))
            .unwrap()
            .map(|r| r.unwrap())
            .collect();
        let child_plan_joined = child_plan.join(" | ");
        assert!(
            child_plan_joined
                .contains("USING COVERING INDEX idx_nodes_drive_active_parent_name_dir"),
            "direct child count should use covering partial index; plan was: {}",
            child_plan_joined
        );

        // 4. Full recursive non_empty CTE query must drive from `ne` and seek `gd_nodes` by primary key
        let non_empty_plan = explain(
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
        );
        let non_empty_plan_joined = non_empty_plan.join(" | ");
        let scan_ne_pos = non_empty_plan_joined.find("SCAN ne");
        let search_g_pk_pos =
            non_empty_plan_joined.find("SEARCH g USING INDEX sqlite_autoindex_gd_nodes_1 (id=?)");
        assert!(
            matches!((scan_ne_pos, search_g_pk_pos), (Some(a), Some(b)) if a < b),
            "recursive non_empty CTE must SCAN ne before seeking g by primary key; plan was: {}",
            non_empty_plan_joined
        );

        // 5. Full dup_groups member join must drive from `d` and seek `g` via idx_nodes_drive_active_parent_name_dir
        let dup_join_plan = explain(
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
        );
        let dup_join_plan_joined = dup_join_plan.join(" | ");
        let scan_d_pos = dup_join_plan_joined.find("SCAN d");
        let search_g_idx_pos = dup_join_plan_joined
            .find("SEARCH g USING INDEX idx_nodes_drive_active_parent_name_dir");
        assert!(
            matches!((scan_d_pos, search_g_idx_pos), (Some(a), Some(b)) if a < b),
            "dup_groups join must SCAN d before seeking g via idx_nodes_drive_active_parent_name_dir; plan was: {}",
            dup_join_plan_joined
        );
        assert!(
            !dup_join_plan_joined.contains("AUTOMATIC COVERING INDEX"),
            "dup_groups join must not create an automatic covering index; plan was: {}",
            dup_join_plan_joined
        );

        // 6. browse_children must use parent-scoped partial index with no temporary B-tree
        let mut browse_stmt = conn
            .prepare(
                "EXPLAIN QUERY PLAN
                 SELECT id, drive_id, parent_id, name, mime_type, is_dir, size,
                        md5_checksum, modified_time, shortcut_target_id, shortcut_target_mime, trashed
                 FROM gd_nodes INDEXED BY idx_nodes_drive_parent_dir_name
                 WHERE drive_id = ?1 AND parent_id = ?2 AND id != ?1 AND trashed = 0
                 ORDER BY is_dir DESC, name ASC
                 LIMIT 1000",
            )
            .unwrap();
        let browse_plan: Vec<String> = browse_stmt
            .query_map(params!["drv_eqp", "p1"], |r| r.get::<_, String>(3))
            .unwrap()
            .map(|r| r.unwrap())
            .collect();
        let browse_plan_joined = browse_plan.join(" | ");
        assert!(
            browse_plan_joined.contains("USING INDEX idx_nodes_drive_parent_dir_name (drive_id=? AND parent_id=?)"),
            "browse_children should use idx_nodes_drive_parent_dir_name with (drive_id=? AND parent_id=?); plan was: {}",
            browse_plan_joined
        );
        assert!(
            !browse_plan_joined.contains("USE TEMP B-TREE"),
            "browse_children must avoid temporary B-tree; plan was: {}",
            browse_plan_joined
        );

        // 7. list_subtree_files_with_rel_path must use parent-scoped partial index with no temporary B-tree
        let mut subtree_stmt = conn
            .prepare(
                "EXPLAIN QUERY PLAN
                 WITH RECURSIVE sub(id, drive_id, parent_id, name, mime_type, is_dir, size,
                                    md5_checksum, modified_time, shortcut_target_id, shortcut_target_mime, trashed) AS (
                     SELECT g.id, g.drive_id, g.parent_id, g.name, g.mime_type, g.is_dir, g.size,
                            g.md5_checksum, g.modified_time, g.shortcut_target_id, g.shortcut_target_mime, g.trashed
                     FROM gd_nodes g
                     WHERE g.drive_id = ?1 AND g.parent_id = ?2 AND g.trashed = 0
                     UNION ALL
                     SELECT c.id, c.drive_id, c.parent_id, c.name, c.mime_type, c.is_dir, c.size,
                            c.md5_checksum, c.modified_time, c.shortcut_target_id, c.shortcut_target_mime, c.trashed
                     FROM gd_nodes c
                     JOIN sub s ON c.parent_id = s.id
                     WHERE c.trashed = 0
                 )
                 SELECT id, drive_id, parent_id, name, mime_type, is_dir, size,
                        md5_checksum, modified_time, shortcut_target_id, shortcut_target_mime, trashed
                 FROM sub",
            )
            .unwrap();
        let subtree_plan: Vec<String> = subtree_stmt
            .query_map(params!["drv_eqp", "p1"], |r| r.get::<_, String>(3))
            .unwrap()
            .map(|r| r.unwrap())
            .collect();
        let subtree_plan_joined = subtree_plan.join(" | ");
        assert!(
            subtree_plan_joined.contains("USING INDEX idx_nodes_drive_parent_dir_name (drive_id=? AND parent_id=?)"),
            "list_subtree_files_with_rel_path should use idx_nodes_drive_parent_dir_name with (drive_id=? AND parent_id=?); plan was: {}",
            subtree_plan_joined
        );
        assert!(
            !subtree_plan_joined.contains("USE TEMP B-TREE"),
            "list_subtree_files_with_rel_path must avoid temporary B-tree; plan was: {}",
            subtree_plan_joined
        );
    }

    #[tokio::test]
    async fn test_inspect_duplicate_siblings_summary_concurrent_run_blocking() {
        let tmp = TempDir::new().unwrap();
        let db = Database::open(&tmp.path().join("dup_concurrent.db")).unwrap();
        let drive = sample_drive("drv_conc", "ConcDrive");
        db.upsert_drive(&drive).await.unwrap();

        let mut nodes = vec![sample_node(
            "dir_root_c",
            "drv_conc",
            "drv_conc",
            "Media",
            true,
        )];
        for i in 0..50usize {
            nodes.push(sample_node(
                &format!("unique_{}", i),
                "drv_conc",
                "dir_root_c",
                &format!("Unique_{}.mkv", i),
                false,
            ));
        }
        nodes.push(sample_node(
            "dup_1",
            "drv_conc",
            "dir_root_c",
            "Clash.mkv",
            false,
        ));
        nodes.push(sample_node(
            "dup_2",
            "drv_conc",
            "dir_root_c",
            "Clash.mkv",
            false,
        ));
        db.replace_drive_tree(&drive, &nodes).await.unwrap();

        let concurrency = READER_POOL_SIZE * 3; // 18 concurrent requests > 6 reader pool connections
        let mut join_set = tokio::task::JoinSet::new();
        for _ in 0..concurrency {
            let db_c = db.clone();
            join_set.spawn(async move {
                let summary = db_c
                    .run_blocking(|db| db.inspect_duplicate_siblings_summary("drv_conc", false))
                    .await
                    .unwrap();
                assert_eq!(summary.total_duplicate_groups, 1);
                assert_eq!(summary.groups.len(), 1);
                assert_eq!(summary.groups[0].parent_path, "/ConcDrive/Media");
            });
        }

        // Concurrent writer updating unrelated kv entries while duplicate inspections run
        let db_w = db.clone();
        join_set.spawn(async move {
            db_w.run_blocking_write(|db| {
                for i in 0..20 {
                    db.set_kv("dup_conc_tick", &format!("{}", i))?;
                }
                Ok(())
            })
            .await
            .unwrap();
        });

        while let Some(res) = join_set.join_next().await {
            res.expect("concurrent duplicate inspection task must succeed");
        }
    }
}
