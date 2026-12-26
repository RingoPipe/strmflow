use super::super::types::DuplicateMemberRow;
use crate::db::SQLITE_IN_CHUNK_SIZE;
use anyhow::Result;
use rusqlite::{Connection, Row};
use std::collections::HashMap;

fn build_in_placeholders(count: usize) -> String {
    (1..=count)
        .map(|i| format!("?{}", i))
        .collect::<Vec<_>>()
        .join(", ")
}

fn map_duplicate_member_row(
    r: &Row<'_>,
) -> rusqlite::Result<(String, String, bool, DuplicateMemberRow)> {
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
}

pub(in super::super) fn load_duplicate_members_by_ids(
    conn: &Connection,
    duplicate_ids: &[String],
) -> Result<HashMap<(String, String, bool), Vec<DuplicateMemberRow>>> {
    if duplicate_ids.is_empty() {
        return Ok(HashMap::new());
    }
    let mut grouped: HashMap<(String, String, bool), Vec<DuplicateMemberRow>> = HashMap::new();
    for chunk in duplicate_ids.chunks(SQLITE_IN_CHUNK_SIZE) {
        let placeholders = build_in_placeholders(chunk.len());
        let sql = format!(
            "SELECT id, parent_id, name, mime_type, is_dir,
                    size, md5_checksum, modified_time, shortcut_target_id
             FROM gd_nodes
             WHERE id IN ({})",
            placeholders
        );
        let mut stmt = conn.prepare(&sql)?;
        let rows = stmt.query_map(
            rusqlite::params_from_iter(chunk.iter()),
            map_duplicate_member_row,
        )?;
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn build_in_placeholders_formats_numbered_binds() {
        assert_eq!(build_in_placeholders(0), "");
        assert_eq!(build_in_placeholders(1), "?1");
        assert_eq!(build_in_placeholders(3), "?1, ?2, ?3");
    }
}
