use super::super::types::DuplicateMemberRow;
use crate::db::SQLITE_IN_CHUNK_SIZE;
use anyhow::Result;
use rusqlite::{Connection, Row};
use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;

fn build_in_placeholders(count: usize) -> String {
    let mut out = String::with_capacity(count.saturating_mul(6));
    for i in 1..=count {
        if i > 1 {
            out.push_str(", ");
        }
        let _ = write!(&mut out, "?{i}");
    }
    out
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
    let mut unique_ids: Vec<&str> = Vec::with_capacity(duplicate_ids.len());
    let mut seen: HashSet<&str> = HashSet::with_capacity(duplicate_ids.len());
    for id in duplicate_ids {
        if !id.is_empty() && seen.insert(id.as_str()) {
            unique_ids.push(id.as_str());
        }
    }
    if unique_ids.is_empty() {
        return Ok(HashMap::new());
    }
    let mut grouped: HashMap<(String, String, bool), Vec<DuplicateMemberRow>> = HashMap::new();
    for chunk in unique_ids.chunks(SQLITE_IN_CHUNK_SIZE) {
        let placeholders = build_in_placeholders(chunk.len());
        let sql = format!(
            "SELECT id, parent_id, name, mime_type, is_dir,
                    size, md5_checksum, modified_time, shortcut_target_id
             FROM gd_nodes
             WHERE id IN ({placeholders})"
        );
        let mut stmt = conn.prepare(&sql)?;
        let rows = stmt.query_map(
            rusqlite::params_from_iter(chunk.iter().copied()),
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

    #[test]
    fn load_duplicate_members_by_ids_handles_empty_missing_and_multi_chunk() {
        use crate::db::test_helpers::{sample_drive, sample_node};
        use crate::db::Database;
        use tempfile::TempDir;

        let tmp = TempDir::new().expect("tempdir");
        let db = Database::open(&tmp.path().join("members_chunk.db")).expect("open db");
        let drive = sample_drive("drv_mem", "MemDrive");
        db.blocking().upsert_drive(&drive).expect("upsert drive");

        let conn = db.lock_writer_raw();
        let empty = load_duplicate_members_by_ids(&conn, &[]).expect("empty ids");
        assert!(empty.is_empty());
        drop(conn);

        // Insert > SQLITE_IN_CHUNK_SIZE (500) duplicate nodes so multiple chunks are exercised.
        let total_nodes = SQLITE_IN_CHUNK_SIZE + 5;
        let nodes: Vec<_> = (0..total_nodes)
            .map(|i| {
                let mut n = sample_node(
                    &format!("dup_{i}"),
                    "drv_mem",
                    "drv_mem",
                    "shared.mkv",
                    false,
                );
                n.size = (i as i64) + 1;
                n
            })
            .collect();
        db.blocking()
            .replace_drive_tree(&drive, &nodes)
            .expect("replace drive tree");

        let mut query_ids: Vec<String> = (0..total_nodes).map(|i| format!("dup_{i}")).collect();
        query_ids.push("nonexistent_id".to_string());
        query_ids.push(String::new());
        // Repeat IDs from the first chunk after the chunk boundary to verify deduplication.
        query_ids.push("dup_0".to_string());
        query_ids.push("dup_1".to_string());

        let conn = db.lock_writer_raw();
        let blank_only =
            load_duplicate_members_by_ids(&conn, &[String::new(), String::new()]).expect("blanks");
        assert!(blank_only.is_empty());

        let grouped = load_duplicate_members_by_ids(&conn, &query_ids).expect("load chunks");
        assert_eq!(grouped.len(), 1);
        let members = grouped
            .get(&("drv_mem".to_string(), "shared.mkv".to_string(), false))
            .expect("shared group present");
        assert_eq!(members.len(), total_nodes);
    }
}
