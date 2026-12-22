use super::nodes::AncestorRow;
use super::{BlockingReadDb, Database, SQLITE_IN_CHUNK_SIZE};
use crate::models::*;
use anyhow::Result;
use rusqlite::{params, Connection, OptionalExtension};
use std::collections::{HashMap, HashSet};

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

impl DuplicateMemberRow {
    fn is_zero_byte(&self) -> bool {
        !self.is_dir
            && self.size == 0
            && !self.mime_type.starts_with("application/vnd.google-apps.")
            && self.shortcut_target_id.is_empty()
    }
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

fn count_standalone_zero_byte_files(conn: &Connection, drive_id: &str) -> Result<usize> {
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
    Ok(cnt.max(0) as usize)
}

struct DriveActiveScan {
    root_node: Option<(String, String)>,
    dir_info: HashMap<String, (String, String)>,
    direct_child_counts: HashMap<String, usize>,
    file_bearing_parents: Vec<String>,
    duplicate_ids: Vec<String>,
}

fn scan_drive_active_index(conn: &Connection, drive_id: &str) -> Result<DriveActiveScan> {
    let mut stmt = conn.prepare_cached(
        "SELECT parent_id, name, is_dir, id
         FROM gd_nodes INDEXED BY idx_nodes_drive_active_parent_name_dir
         WHERE drive_id = ?1 AND trashed = 0
         ORDER BY parent_id, name, is_dir",
    )?;
    let mut rows = stmt.query(params![drive_id])?;

    let mut root_node: Option<(String, String)> = None;
    let mut dir_info: HashMap<String, (String, String)> = HashMap::new();
    let mut direct_child_counts: HashMap<String, usize> = HashMap::new();
    let mut file_bearing_parents: Vec<String> = Vec::new();
    let mut duplicate_ids: Vec<String> = Vec::new();

    let mut has_cur_parent = false;
    let mut cur_parent_id = String::new();
    let mut cur_parent_child_count = 0usize;
    let mut cur_parent_has_file = false;

    let mut has_prev = false;
    let mut prev_name = String::new();
    let mut prev_is_dir = false;
    let mut prev_id = String::new();
    let mut prev_pushed = false;

    while let Some(row) = rows.next()? {
        let parent_id = row.get_ref(0)?.as_str()?;
        let name = row.get_ref(1)?.as_str()?;
        let is_dir = row.get_ref(2)?.as_i64()? != 0;
        let id = row.get_ref(3)?.as_str()?;

        if id == drive_id {
            root_node = Some((parent_id.to_string(), name.to_string()));
            continue;
        }

        if !has_cur_parent || parent_id != cur_parent_id.as_str() {
            if has_cur_parent && !cur_parent_id.is_empty() {
                direct_child_counts.insert(cur_parent_id.clone(), cur_parent_child_count);
                if cur_parent_has_file {
                    file_bearing_parents.push(cur_parent_id.clone());
                }
            }
            cur_parent_id.clear();
            cur_parent_id.push_str(parent_id);
            cur_parent_child_count = 0;
            cur_parent_has_file = false;
            has_cur_parent = true;
            has_prev = false;
        }
        cur_parent_child_count += 1;
        if is_dir {
            dir_info.insert(id.to_string(), (parent_id.to_string(), name.to_string()));
        } else {
            cur_parent_has_file = true;
        }

        if has_prev && prev_is_dir == is_dir && prev_name.as_str() == name {
            if !prev_pushed {
                duplicate_ids.push(prev_id.clone());
                prev_pushed = true;
            }
            duplicate_ids.push(id.to_string());
        } else {
            prev_name.clear();
            prev_name.push_str(name);
            prev_is_dir = is_dir;
            prev_id.clear();
            prev_id.push_str(id);
            prev_pushed = false;
            has_prev = true;
        }
    }

    if has_cur_parent && !cur_parent_id.is_empty() {
        direct_child_counts.insert(cur_parent_id.clone(), cur_parent_child_count);
        if cur_parent_has_file {
            file_bearing_parents.push(cur_parent_id);
        }
    }

    Ok(DriveActiveScan {
        root_node,
        dir_info,
        direct_child_counts,
        file_bearing_parents,
        duplicate_ids,
    })
}

fn compute_empty_dirs(
    dir_info: &HashMap<String, (String, String)>,
    file_bearing_parents: &[String],
) -> usize {
    // Active non-root directories with no active file anywhere in subtree.
    // Walking upward with a visited HashSet guarantees termination even on cyclic parent_id rows.
    let mut non_empty_dirs: HashSet<&str> = HashSet::with_capacity(file_bearing_parents.len());
    for start_parent in file_bearing_parents {
        let mut cur = start_parent.as_str();
        while !cur.is_empty() {
            let Some((parent_id, _)) = dir_info.get(cur) else {
                break;
            };
            if !non_empty_dirs.insert(cur) {
                break;
            }
            cur = parent_id.as_str();
        }
    }
    dir_info.len().saturating_sub(non_empty_dirs.len())
}

fn load_duplicate_members_by_ids(
    conn: &Connection,
    duplicate_ids: &[String],
) -> Result<HashMap<(String, String, bool), Vec<DuplicateMemberRow>>> {
    if duplicate_ids.is_empty() {
        return Ok(HashMap::new());
    }
    let mut grouped: HashMap<(String, String, bool), Vec<DuplicateMemberRow>> = HashMap::new();
    for chunk in duplicate_ids.chunks(SQLITE_IN_CHUNK_SIZE) {
        let placeholders = (1..=chunk.len())
            .map(|i| format!("?{}", i))
            .collect::<Vec<_>>()
            .join(", ");
        let sql = format!(
            "SELECT id, parent_id, name, mime_type, is_dir,
                    size, md5_checksum, modified_time, shortcut_target_id
             FROM gd_nodes
             WHERE id IN ({})",
            placeholders
        );
        let mut stmt = conn.prepare(&sql)?;
        let rows = stmt.query_map(rusqlite::params_from_iter(chunk.iter()), |r| {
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
    Ok(grouped)
}

fn classify_duplicate_groups(
    grouped: HashMap<(String, String, bool), Vec<DuplicateMemberRow>>,
    summary: &mut DriveDuplicatesSummary,
) -> Vec<CandidateGroup> {
    let mut candidates: Vec<CandidateGroup> = Vec::with_capacity(grouped.len());
    for ((parent_id, name, is_dir), members) in grouped {
        if members.len() <= 1 {
            continue;
        }
        let (conflict_kind, prio) = if is_dir {
            summary.duplicate_dir_groups += 1;
            ("dir_duplicate", 0u8)
        } else {
            let has_zero = members.iter().any(DuplicateMemberRow::is_zero_byte);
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
    candidates
}

fn prune_candidate_groups(candidates: &mut Vec<CandidateGroup>) {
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
}

fn resolve_candidate_parent_paths(
    conn: &Connection,
    drive_id: &str,
    root_node: Option<&(String, String)>,
    dir_info: &HashMap<String, (String, String)>,
    candidates: &mut [CandidateGroup],
) -> Result<()> {
    if candidates.is_empty() {
        return Ok(());
    }
    let mut path_cache: HashMap<String, Option<String>> = HashMap::new();
    let mut ancestor_stmt: Option<rusqlite::CachedStatement<'_>> = None;
    let mut fetch_node = |id: &str| -> Result<Option<AncestorRow>> {
        if id == drive_id {
            if let Some((parent_id, name)) = root_node {
                return Ok(Some((
                    id.to_string(),
                    drive_id.to_string(),
                    parent_id.clone(),
                    name.clone(),
                    false,
                )));
            }
        } else if let Some((parent_id, name)) = dir_info.get(id) {
            return Ok(Some((
                id.to_string(),
                drive_id.to_string(),
                parent_id.clone(),
                name.clone(),
                false,
            )));
        }

        let stmt = match ancestor_stmt.as_mut() {
            Some(stmt) => stmt,
            None => ancestor_stmt.insert(conn.prepare_cached(
                "SELECT id, drive_id, parent_id, name, trashed FROM gd_nodes WHERE id = ?1",
            )?),
        };
        let row = stmt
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

    for group in candidates {
        let resolved = BlockingReadDb::resolve_ancestor_path_cached(
            &group.parent_id,
            &mut path_cache,
            &mut fetch_node,
        )?;
        group.parent_path = resolved.unwrap_or_else(|| format!("/_unresolved/{}", group.parent_id));
    }
    Ok(())
}

fn assemble_duplicate_groups(
    drive_id: &str,
    candidates: Vec<CandidateGroup>,
    dir_child_counts: &HashMap<String, usize>,
) -> Vec<DuplicateSiblingGroup> {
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
    out_groups
}

impl BlockingReadDb {
    pub fn inspect_duplicate_siblings_summary(
        &self,
        drive_id: &str,
        account_read_only: bool,
    ) -> Result<DriveDuplicatesSummary> {
        let conn = self.read_conn()?;
        let tx_guard = ReadSnapshotGuard::begin(&conn)?;

        let standalone_zero_byte_files = count_standalone_zero_byte_files(&conn, drive_id)?;
        let scan = scan_drive_active_index(&conn, drive_id)?;
        let empty_dirs = compute_empty_dirs(&scan.dir_info, &scan.file_bearing_parents);
        let grouped = load_duplicate_members_by_ids(&conn, &scan.duplicate_ids)?;

        let mut summary = DriveDuplicatesSummary {
            account_read_only,
            standalone_zero_byte_files,
            empty_dirs,
            ..Default::default()
        };

        let mut candidates = classify_duplicate_groups(grouped, &mut summary);
        prune_candidate_groups(&mut candidates);
        resolve_candidate_parent_paths(
            &conn,
            drive_id,
            scan.root_node.as_ref(),
            &scan.dir_info,
            &mut candidates,
        )?;
        tx_guard.commit()?;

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

        summary.groups = assemble_duplicate_groups(drive_id, candidates, &scan.direct_child_counts);
        Ok(summary)
    }
}

#[allow(dead_code)]
impl Database {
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
