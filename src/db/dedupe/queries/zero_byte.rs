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
    Ok(usize::try_from(cnt.max(0)).unwrap_or(usize::MAX))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::test_helpers::{sample_drive, sample_node};
    use crate::db::Database;
    use tempfile::TempDir;

    #[test]
    fn count_standalone_zero_byte_files_applies_all_exclusions_and_drive_scoping() {
        let tmp = TempDir::new().expect("tempdir");
        let db = Database::open(&tmp.path().join("zero_byte.db")).expect("open db");

        let drv1 = sample_drive("drv1", "DriveOne");
        let drv2 = sample_drive("drv2", "DriveTwo");
        db.blocking().upsert_drive(&drv1).expect("upsert drv1");
        db.blocking().upsert_drive(&drv2).expect("upsert drv2");

        let mut valid_zero = sample_node("z_ok", "drv1", "drv1", "empty.mkv", false);
        valid_zero.size = 0;

        let mut trashed_zero = sample_node("z_trash", "drv1", "drv1", "trashed.mkv", false);
        trashed_zero.size = 0;
        trashed_zero.trashed = true;

        let mut non_zero = sample_node("z_nonzero", "drv1", "drv1", "video.mkv", false);
        non_zero.size = 128;

        let mut shortcut_zero = sample_node("z_shortcut", "drv1", "drv1", "link.mkv", false);
        shortcut_zero.size = 0;
        shortcut_zero.shortcut_target_id = "target_1".to_string();

        let mut gdoc_zero = sample_node("z_gdoc", "drv1", "drv1", "Notes", false);
        gdoc_zero.size = 0;
        gdoc_zero.mime_type = "application/vnd.google-apps.document".to_string();

        let dir_zero = sample_node("z_dir", "drv1", "drv1", "Folder", true);

        let mut other_drive_zero = sample_node("z_other", "drv2", "drv2", "other.mkv", false);
        other_drive_zero.size = 0;

        db.blocking()
            .replace_drive_tree(
                &drv1,
                &[
                    valid_zero,
                    trashed_zero,
                    non_zero,
                    shortcut_zero,
                    gdoc_zero,
                    dir_zero,
                ],
            )
            .expect("replace drv1");
        db.blocking()
            .replace_drive_tree(&drv2, &[other_drive_zero])
            .expect("replace drv2");

        let conn = db.lock_writer_raw();
        assert_eq!(
            count_standalone_zero_byte_files(&conn, "drv1").expect("count drv1"),
            1
        );
        assert_eq!(
            count_standalone_zero_byte_files(&conn, "drv2").expect("count drv2"),
            1
        );
        assert_eq!(
            count_standalone_zero_byte_files(&conn, "missing_drv").expect("count missing"),
            0
        );
    }
}
