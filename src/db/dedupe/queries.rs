use super::types::{CandidateGroup, DriveActiveScan, DuplicateMemberRow};
use crate::db::nodes::AncestorRow;
use crate::db::{BlockingReadDb, SQLITE_IN_CHUNK_SIZE};
use anyhow::Result;
use rusqlite::{params, Connection, OptionalExtension};
use std::collections::HashMap;

pub(super) fn count_standalone_zero_byte_files(conn: &Connection, drive_id: &str) -> Result<usize> {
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

pub(super) fn scan_drive_active_index(
    conn: &Connection,
    drive_id: &str,
) -> Result<DriveActiveScan> {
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

pub(super) fn load_duplicate_members_by_ids(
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

pub(super) fn resolve_candidate_parent_paths(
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
