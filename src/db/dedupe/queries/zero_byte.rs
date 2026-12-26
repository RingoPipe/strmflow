use anyhow::Result;
use rusqlite::{params, Connection};

pub(in super::super) fn count_standalone_zero_byte_files(
    conn: &Connection,
    drive_id: &str,
) -> Result<usize> {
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
