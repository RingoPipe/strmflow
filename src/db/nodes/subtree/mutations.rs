use super::super::UPSERT_GD_NODE_SQL;
use crate::db::BlockingWriteDb;
use crate::models::CloudNode;
use anyhow::Result;
use rusqlite::{params, TransactionBehavior};
use std::collections::HashSet;

impl BlockingWriteDb {
    /// Reconciles live API direct children of a single folder into SQLite `gd_nodes`.
    /// Upserts all returned children, removes direct children that no longer exist in this folder,
    /// and updates `gd_drives.total_nodes` atomically inside one `Immediate` transaction.
    pub fn replace_folder_direct_children(
        &self,
        drive_id: &str,
        parent_id: &str,
        live_children: &[CloudNode],
    ) -> Result<()> {
        let pid = if parent_id.is_empty() {
            drive_id
        } else {
            parent_id
        };
        let live_ids: HashSet<&str> = live_children.iter().map(|n| n.id.as_str()).collect();
        let mut conn = self.lock_writer();
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;

        let existing_ids: Vec<String> = {
            let mut stmt = tx.prepare_cached(
                "SELECT id
                 FROM gd_nodes
                 WHERE drive_id = ?1 AND parent_id = ?2 AND id != ?1 AND trashed = 0",
            )?;
            let rows = stmt.query_map(params![drive_id, pid], |r| r.get::<_, String>(0))?;
            let mut ids = Vec::new();
            for r in rows {
                ids.push(r?);
            }
            ids
        };

        {
            let mut del_stmt = tx.prepare_cached(
                "DELETE FROM gd_nodes WHERE drive_id = ?1 AND id = ?2 AND parent_id = ?3",
            )?;
            for old_id in &existing_ids {
                if !live_ids.contains(old_id.as_str()) {
                    del_stmt.execute(params![drive_id, old_id, pid])?;
                }
            }
        }
        {
            let mut stmt = tx.prepare_cached(UPSERT_GD_NODE_SQL)?;
            for n in live_children {
                if n.id.is_empty() || n.id == drive_id {
                    continue;
                }
                stmt.execute(params![
                    n.id,
                    drive_id,
                    pid,
                    n.name,
                    n.mime_type,
                    i64::from(n.is_dir),
                    n.size,
                    n.md5_checksum,
                    n.modified_time,
                    n.shortcut_target_id,
                    n.shortcut_target_mime,
                    i64::from(n.trashed),
                ])?;
            }
        }
        {
            let mut count_upd_stmt = tx.prepare_cached(
                "UPDATE gd_drives
                 SET total_nodes = (
                     SELECT COUNT(*) FROM gd_nodes WHERE drive_id = ?1 AND id != ?1 AND trashed = 0
                 )
                 WHERE drive_id = ?1",
            )?;
            count_upd_stmt.execute(params![drive_id])?;
        }
        tx.commit()?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use crate::db::test_helpers::{sample_drive, sample_node};
    use crate::db::Database;
    use tempfile::TempDir;

    #[test]
    fn replace_folder_direct_children_updates_total_nodes_and_rolls_back_atomically() {
        let tmp = TempDir::new().expect("tempdir");
        let db = Database::open(&tmp.path().join("replace_children.db")).expect("open db");
        let drive = sample_drive("drv_rc", "ReplaceDrive");
        db.blocking().upsert_drive(&drive).expect("upsert drive");
        db.blocking()
            .replace_drive_tree(
                &drive,
                &[
                    sample_node("d1", "drv_rc", "drv_rc", "Folder", true),
                    sample_node("f_old", "drv_rc", "d1", "old.mkv", false),
                ],
            )
            .expect("seed drive tree");
        assert_eq!(
            db.blocking()
                .get_drive("drv_rc")
                .expect("get drive")
                .expect("drive exists")
                .total_nodes,
            2
        );

        // Inject a failure on gd_drives update so the entire folder reconciliation must roll back.
        {
            let conn = db.lock_writer_raw();
            conn.execute_batch(
                "CREATE TRIGGER fail_drive_total_nodes_update
                 BEFORE UPDATE ON gd_drives
                 BEGIN
                     SELECT RAISE(ABORT, 'injected drive count update failure');
                 END;",
            )
            .expect("create fault trigger");
        }

        let live = [
            sample_node("f_new_1", "drv_rc", "d1", "new1.mkv", false),
            sample_node("f_new_2", "drv_rc", "d1", "new2.mkv", false),
        ];
        let err = db
            .blocking()
            .replace_folder_direct_children("drv_rc", "d1", &live)
            .expect_err("trigger failure must roll back transaction");
        assert!(err
            .to_string()
            .contains("injected drive count update failure"));

        assert!(db.blocking().get_node("f_old").expect("get old").is_some());
        assert!(db
            .blocking()
            .get_node("f_new_1")
            .expect("get new")
            .is_none());

        {
            let conn = db.lock_writer_raw();
            conn.execute_batch("DROP TRIGGER fail_drive_total_nodes_update;")
                .expect("drop fault trigger");
        }

        db.blocking()
            .replace_folder_direct_children("drv_rc", "d1", &live)
            .expect("reconcile children");
        assert!(db.blocking().get_node("f_old").expect("get old").is_none());
        assert!(db
            .blocking()
            .get_node("f_new_1")
            .expect("get new1")
            .is_some());
        assert!(db
            .blocking()
            .get_node("f_new_2")
            .expect("get new2")
            .is_some());
        assert_eq!(
            db.blocking()
                .get_drive("drv_rc")
                .expect("get drive")
                .expect("drive exists")
                .total_nodes,
            3
        );

        // Empty IDs and entries whose id equals drive_id must be ignored so the root cannot self-loop.
        let corrupt_live = [
            sample_node("", "drv_rc", "d1", "BlankId.mkv", false),
            sample_node("drv_rc", "drv_rc", "d1", "CorruptRoot", true),
            sample_node("f_new_1", "drv_rc", "d1", "new1.mkv", false),
        ];
        db.blocking()
            .replace_folder_direct_children("drv_rc", "d1", &corrupt_live)
            .expect("reconcile ignoring corrupt entries");
        let root = db
            .blocking()
            .get_node("drv_rc")
            .expect("get root")
            .expect("root exists");
        assert!(root.parent_id.is_empty());
        assert_eq!(root.name, "ReplaceDrive");
        assert!(db.blocking().get_node("").expect("get empty id").is_none());
    }
}
