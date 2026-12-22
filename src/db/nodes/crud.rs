use super::{map_cloud_node_row, UPSERT_GD_NODE_SQL};
use crate::db::tasks_logs::{
    record_task_delete_event_on_tx, refresh_pending_approval_metrics_on_conn,
    save_pending_approval_on_tx,
};
use crate::db::{BlockingReadDb, BlockingWriteDb};
use crate::models::{CloudNode, PendingApprovalBatch};
use anyhow::Result;
use chrono::Utc;
use rusqlite::{params, TransactionBehavior};
use std::collections::{HashMap, HashSet};
#[cfg(test)]
use std::sync::atomic::Ordering;

const DELETE_NODE_SUBTREE_SQL: &str = "WITH RECURSIVE sub(id, is_dir) AS (
        SELECT id, is_dir FROM gd_nodes WHERE id = ?1
        UNION
        SELECT g.id, g.is_dir
        FROM sub s
        CROSS JOIN gd_nodes g
        WHERE s.is_dir = 1 AND g.parent_id = s.id
     )
     DELETE FROM gd_nodes WHERE id IN (SELECT id FROM sub)";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IncrementalDeleteEvent {
    pub task_id: String,
    pub net_deletes: usize,
    pub recorded_at: i64,
    pub window_secs: i64,
}

#[derive(Debug, Default, Clone, Copy)]
pub struct IncrementalCommitSideEffects<'a> {
    pub pending_approvals: &'a [PendingApprovalBatch],
    pub delete_events: &'a [IncrementalDeleteEvent],
}

#[derive(Debug, Default, Clone)]
pub struct CloudTransferDbBatch {
    pub upserts: Vec<CloudNode>,
    pub parent_updates: Vec<(String, String)>,
    pub deleted_dir_ids: Vec<String>,
    pub deleted_file_ids: Vec<String>,
    pub refresh_drive_ids: Vec<String>,
    pub resolve_path_ids: Vec<String>,
}

impl CloudTransferDbBatch {
    pub fn is_empty(&self) -> bool {
        self.upserts.is_empty()
            && self.parent_updates.is_empty()
            && self.deleted_dir_ids.is_empty()
            && self.deleted_file_ids.is_empty()
            && self.refresh_drive_ids.is_empty()
            && self.resolve_path_ids.is_empty()
    }
}

impl BlockingWriteDb {
    pub fn upsert_node(&self, n: &CloudNode) -> Result<()> {
        #[cfg(test)]
        self.read
            .inner
            .query_stats
            .upsert_node_calls
            .fetch_add(1, Ordering::Relaxed);
        let conn = self.lock_writer();
        conn.execute(
            UPSERT_GD_NODE_SQL,
            params![
                n.id,
                n.drive_id,
                n.parent_id,
                n.name,
                n.mime_type,
                if n.is_dir { 1 } else { 0 },
                n.size,
                n.md5_checksum,
                n.modified_time,
                n.shortcut_target_id,
                n.shortcut_target_mime,
                if n.trashed { 1 } else { 0 },
            ],
        )?;
        Ok(())
    }

    pub fn upsert_nodes_batch(&self, nodes: &[CloudNode]) -> Result<()> {
        if nodes.is_empty() {
            return Ok(());
        }
        #[cfg(test)]
        self.read
            .inner
            .query_stats
            .upsert_nodes_batch_calls
            .fetch_add(1, Ordering::Relaxed);
        let mut conn = self.lock_writer();
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        {
            let mut stmt = tx.prepare_cached(UPSERT_GD_NODE_SQL)?;
            for n in nodes {
                stmt.execute(params![
                    n.id,
                    n.drive_id,
                    n.parent_id,
                    n.name,
                    n.mime_type,
                    if n.is_dir { 1 } else { 0 },
                    n.size,
                    n.md5_checksum,
                    n.modified_time,
                    n.shortcut_target_id,
                    n.shortcut_target_mime,
                    if n.trashed { 1 } else { 0 },
                ])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    pub fn delete_node_subtree(&self, folder_id: &str) -> Result<usize> {
        let conn = self.lock_writer();
        let mut stmt = conn.prepare_cached(
            "WITH RECURSIVE sub(id, is_dir) AS (
                SELECT id, is_dir FROM gd_nodes WHERE id = ?1
                UNION
                SELECT g.id, g.is_dir
                FROM sub s
                CROSS JOIN gd_nodes g
                WHERE s.is_dir = 1 AND g.parent_id = s.id
             )
             DELETE FROM gd_nodes WHERE id IN (SELECT id FROM sub)
             RETURNING is_dir",
        )?;
        let mut file_count = 0usize;
        let rows = stmt.query_map(params![folder_id], |r| r.get::<_, i64>(0))?;
        for is_dir in rows {
            if is_dir? == 0 {
                file_count += 1;
            }
        }
        Ok(file_count)
    }

    pub fn delete_single_node(&self, file_id: &str) -> Result<()> {
        let conn = self.lock_writer();
        conn.execute("DELETE FROM gd_nodes WHERE id = ?1", params![file_id])?;
        Ok(())
    }

    pub fn update_node_parent(&self, file_id: &str, new_parent_id: &str) -> Result<()> {
        let conn = self.lock_writer();
        conn.execute(
            "UPDATE gd_nodes SET parent_id = ?2 WHERE id = ?1",
            params![file_id, new_parent_id],
        )?;
        Ok(())
    }

    pub fn update_node_name(&self, file_id: &str, new_name: &str) -> Result<()> {
        let conn = self.lock_writer();
        conn.execute(
            "UPDATE gd_nodes SET name = ?2 WHERE id = ?1",
            params![file_id, new_name],
        )?;
        Ok(())
    }

    pub fn update_nodes_name_and_resolve_paths_batch(
        &self,
        updates: &[(String, String)],
    ) -> Result<HashMap<String, Option<String>>> {
        if updates.is_empty() {
            return Ok(HashMap::new());
        }
        let mut conn = self.lock_writer();
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let mut ids = Vec::with_capacity(updates.len());
        {
            let mut stmt = tx.prepare_cached("UPDATE gd_nodes SET name = ?2 WHERE id = ?1")?;
            for (file_id, new_name) in updates {
                stmt.execute(params![file_id, new_name])?;
                ids.push(file_id.clone());
            }
        }
        let paths = BlockingReadDb::resolve_node_paths_by_ids_on_conn(&tx, &ids)?;
        tx.commit()?;
        Ok(paths)
    }

    pub fn update_nodes_parent_and_resolve_paths_batch(
        &self,
        updates: &[(String, String)],
    ) -> Result<HashMap<String, Option<String>>> {
        if updates.is_empty() {
            return Ok(HashMap::new());
        }
        let mut conn = self.lock_writer();
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let mut ids = Vec::with_capacity(updates.len());
        {
            let mut stmt = tx.prepare_cached("UPDATE gd_nodes SET parent_id = ?2 WHERE id = ?1")?;
            for (file_id, new_parent_id) in updates {
                stmt.execute(params![file_id, new_parent_id])?;
                ids.push(file_id.clone());
            }
        }
        let paths = BlockingReadDb::resolve_node_paths_by_ids_on_conn(&tx, &ids)?;
        tx.commit()?;
        Ok(paths)
    }

    pub fn refresh_drive_node_count(&self, drive_id: &str) -> Result<()> {
        let conn = self.lock_writer();
        let alive_count: i64 = conn.query_row(
            "SELECT COUNT(*) FROM gd_nodes WHERE drive_id = ?1 AND id != ?1 AND trashed = 0",
            params![drive_id],
            |r| r.get(0),
        )?;
        conn.execute(
            "UPDATE gd_drives SET total_nodes = ?2 WHERE drive_id = ?1",
            params![drive_id, alive_count],
        )?;
        Ok(())
    }
}

impl BlockingReadDb {
    pub(super) fn list_all_drive_nodes_on_conn(
        conn: &rusqlite::Connection,
        drive_id: &str,
    ) -> Result<Vec<CloudNode>> {
        let mut stmt = conn.prepare(
            "SELECT id, drive_id, parent_id, name, mime_type, is_dir, size,
                    md5_checksum, modified_time, shortcut_target_id, shortcut_target_mime, trashed
             FROM gd_nodes
             WHERE drive_id = ?1 AND trashed = 0",
        )?;
        let rows = stmt.query_map(params![drive_id], map_cloud_node_row)?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    pub fn list_all_drive_nodes(&self, drive_id: &str) -> Result<Vec<CloudNode>> {
        let conn = self.read_conn()?;
        Self::list_all_drive_nodes_on_conn(&conn, drive_id)
    }
}

impl BlockingWriteDb {
    pub fn refresh_drive_stats_and_token(&self, drive_id: &str, new_token: &str) -> Result<()> {
        let conn = self.lock_writer();
        let alive_count: i64 = conn.query_row(
            "SELECT COUNT(*) FROM gd_nodes WHERE drive_id = ?1 AND id != ?1 AND trashed = 0",
            params![drive_id],
            |r| r.get(0),
        )?;
        conn.execute(
            "UPDATE gd_drives SET start_page_token = ?2, total_nodes = ?3, last_inc_sync_at = ?4
             WHERE drive_id = ?1",
            params![drive_id, new_token, alive_count, Utc::now().to_rfc3339()],
        )?;
        Ok(())
    }

    /// Atomically applies all staged incremental node mutations (upserts, subtree deletes,
    /// single-node deletes), optionally advances `start_page_token`, and persists any
    /// `pending_approvals` and `task_delete_events` inside ONE `TransactionBehavior::Immediate`
    /// SQLite transaction. Eliminates split-brain state across cursor, approvals, and ledger.
    pub fn commit_incremental_batch(
        &self,
        drive_id: &str,
        upserts: &[CloudNode],
        deleted_dir_ids: &[String],
        deleted_file_ids: &[String],
        new_token: Option<&str>,
        side_effects: &IncrementalCommitSideEffects<'_>,
    ) -> Result<()> {
        let mut conn = self.lock_writer();
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;

        if !upserts.is_empty() {
            let mut stmt = tx.prepare_cached(UPSERT_GD_NODE_SQL)?;
            for n in upserts {
                stmt.execute(params![
                    n.id,
                    n.drive_id,
                    n.parent_id,
                    n.name,
                    n.mime_type,
                    if n.is_dir { 1 } else { 0 },
                    n.size,
                    n.md5_checksum,
                    n.modified_time,
                    n.shortcut_target_id,
                    n.shortcut_target_mime,
                    if n.trashed { 1 } else { 0 },
                ])?;
            }
        }

        if !deleted_dir_ids.is_empty() {
            let mut del_dir_stmt = tx.prepare_cached(DELETE_NODE_SUBTREE_SQL)?;
            for folder_id in deleted_dir_ids {
                del_dir_stmt.execute(params![folder_id])?;
            }
        }

        if !deleted_file_ids.is_empty() {
            let mut del_stmt = tx.prepare_cached("DELETE FROM gd_nodes WHERE id = ?1")?;
            for fid in deleted_file_ids {
                del_stmt.execute(params![fid])?;
            }
        }

        let alive_count: i64 = tx.query_row(
            "SELECT COUNT(*) FROM gd_nodes WHERE drive_id = ?1 AND id != ?1 AND trashed = 0",
            params![drive_id],
            |r| r.get(0),
        )?;
        if let Some(tok) = new_token {
            tx.execute(
                "UPDATE gd_drives SET start_page_token = ?2, total_nodes = ?3, last_inc_sync_at = ?4
                 WHERE drive_id = ?1",
                params![drive_id, tok, alive_count, Utc::now().to_rfc3339()],
            )?;
        } else {
            tx.execute(
                "UPDATE gd_drives SET total_nodes = ?2 WHERE drive_id = ?1",
                params![drive_id, alive_count],
            )?;
        }

        for batch in side_effects.pending_approvals {
            save_pending_approval_on_tx(&tx, batch)?;
        }

        for ev in side_effects.delete_events {
            record_task_delete_event_on_tx(
                &tx,
                &ev.task_id,
                ev.net_deletes,
                ev.recorded_at,
                ev.window_secs,
            )?;
        }

        tx.commit()?;
        if !side_effects.pending_approvals.is_empty() {
            refresh_pending_approval_metrics_on_conn(&conn);
        }
        Ok(())
    }

    /// Atomically applies all cloud transfer node mutations (upserts, parent updates,
    /// subtree deletes, single-node deletes), refreshes affected drive node counts,
    /// and resolves destination paths inside ONE SQLite transaction.
    pub fn commit_cloud_transfer_batch(
        &self,
        batch: &CloudTransferDbBatch,
    ) -> Result<HashMap<String, Option<String>>> {
        if batch.is_empty() {
            return Ok(HashMap::new());
        }
        #[cfg(test)]
        self.read
            .inner
            .query_stats
            .commit_cloud_transfer_batch_calls
            .fetch_add(1, Ordering::Relaxed);

        let mut conn = self.lock_writer();
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;

        if !batch.upserts.is_empty() {
            let mut stmt = tx.prepare_cached(UPSERT_GD_NODE_SQL)?;
            for n in &batch.upserts {
                stmt.execute(params![
                    n.id,
                    n.drive_id,
                    n.parent_id,
                    n.name,
                    n.mime_type,
                    if n.is_dir { 1 } else { 0 },
                    n.size,
                    n.md5_checksum,
                    n.modified_time,
                    n.shortcut_target_id,
                    n.shortcut_target_mime,
                    if n.trashed { 1 } else { 0 },
                ])?;
            }
        }

        if !batch.parent_updates.is_empty() {
            let mut stmt = tx.prepare_cached("UPDATE gd_nodes SET parent_id = ?2 WHERE id = ?1")?;
            for (file_id, new_parent_id) in &batch.parent_updates {
                stmt.execute(params![file_id, new_parent_id])?;
            }
        }

        if !batch.deleted_dir_ids.is_empty() {
            let mut del_dir_stmt = tx.prepare_cached(DELETE_NODE_SUBTREE_SQL)?;
            for folder_id in &batch.deleted_dir_ids {
                del_dir_stmt.execute(params![folder_id])?;
            }
        }

        if !batch.deleted_file_ids.is_empty() {
            let mut del_stmt = tx.prepare_cached("DELETE FROM gd_nodes WHERE id = ?1")?;
            for fid in &batch.deleted_file_ids {
                del_stmt.execute(params![fid])?;
            }
        }

        if !batch.refresh_drive_ids.is_empty() {
            let mut seen_drives = HashSet::with_capacity(batch.refresh_drive_ids.len());
            let mut count_stmt = tx.prepare_cached(
                "SELECT COUNT(*) FROM gd_nodes WHERE drive_id = ?1 AND id != ?1 AND trashed = 0",
            )?;
            let mut upd_stmt =
                tx.prepare_cached("UPDATE gd_drives SET total_nodes = ?2 WHERE drive_id = ?1")?;
            for drive_id in &batch.refresh_drive_ids {
                if drive_id.is_empty() || !seen_drives.insert(drive_id.as_str()) {
                    continue;
                }
                let alive_count: i64 = count_stmt.query_row(params![drive_id], |r| r.get(0))?;
                upd_stmt.execute(params![drive_id, alive_count])?;
            }
        }

        let resolved_paths = if batch.resolve_path_ids.is_empty() {
            HashMap::new()
        } else {
            BlockingReadDb::resolve_node_paths_by_ids_on_conn(&tx, &batch.resolve_path_ids)?
        };

        tx.commit()?;
        Ok(resolved_paths)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::Database;
    use crate::models::{ApprovalBatchKind, DriveRecord, PendingApprovalBatch};
    use tempfile::TempDir;

    fn sample_drive(drive_id: &str, token: &str) -> DriveRecord {
        DriveRecord {
            drive_id: drive_id.into(),
            account_id: "acc-atomic".into(),
            watch_account_id: String::new(),
            pool_id: String::new(),
            pull_concurrency_mode: "auto".into(),
            pull_concurrency: 0,
            pull_stream_cap: 0,
            pull_calibrated_at: None,
            drive_name: "AtomicDrive".into(),
            remark: String::new(),
            is_team_drive: true,
            start_page_token: token.into(),
            last_full_sync_at: None,
            last_inc_sync_at: None,
            watch_channel_id: String::new(),
            watch_resource_id: String::new(),
            watch_expiration: None,
            total_nodes: 0,
        }
    }

    fn sample_node(id: &str, drive_id: &str, parent_id: &str, name: &str) -> CloudNode {
        CloudNode {
            id: id.into(),
            drive_id: drive_id.into(),
            parent_id: parent_id.into(),
            name: name.into(),
            mime_type: "video/x-matroska".into(),
            is_dir: false,
            size: 1024,
            md5_checksum: "md5".into(),
            modified_time: 100,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
            trashed: false,
        }
    }

    fn sample_approval(id: &str, task_id: &str) -> PendingApprovalBatch {
        PendingApprovalBatch {
            id: id.into(),
            kind: ApprovalBatchKind::DeleteCircuitBreaker,
            task_id: task_id.into(),
            task_name: "AtomicTask".into(),
            created_at: Utc::now(),
            reason: "delete guard triggered".into(),
            breaker_meta: None,
            delete_strm_paths: vec!["/tmp/a.strm".into()],
            delete_folder_paths: Vec::new(),
            delete_meta_paths: Vec::new(),
            oversized_meta_items: Vec::new(),
        }
    }

    #[test]
    fn test_commit_incremental_batch_rolls_back_all_tables_atomically_on_error() {
        let tmp = TempDir::new().unwrap();
        let db = Database::open(&tmp.path().join("atomic_rollback.db"))
            .unwrap()
            .blocking();
        let drive = sample_drive("drv_atomic", "tok_1");
        db.upsert_drive(&drive).unwrap();
        db.upsert_node(&sample_node(
            "f_existing",
            "drv_atomic",
            "drv_atomic",
            "Old.mkv",
        ))
        .unwrap();

        // Inject a failure on the final statement in the transaction (`task_delete_events`).
        {
            let conn = db.lock_writer();
            conn.execute_batch(
                "CREATE TRIGGER fail_task_delete_events_insert
                 BEFORE INSERT ON task_delete_events
                 BEGIN
                     SELECT RAISE(ABORT, 'injected delete ledger failure');
                 END;",
            )
            .unwrap();
        }

        let upserts = [sample_node("f_new", "drv_atomic", "drv_atomic", "New.mkv")];
        let deleted_files = vec!["f_existing".to_string()];
        let approvals = [sample_approval("appr_rollback", "task_atomic")];
        let now_ts = Utc::now().timestamp();
        let delete_events = [IncrementalDeleteEvent {
            task_id: "task_atomic".into(),
            net_deletes: 3,
            recorded_at: now_ts,
            window_secs: 3600,
        }];
        let side_effects = IncrementalCommitSideEffects {
            pending_approvals: &approvals,
            delete_events: &delete_events,
        };

        let err = db
            .commit_incremental_batch(
                "drv_atomic",
                &upserts,
                &[],
                &deleted_files,
                Some("tok_2"),
                &side_effects,
            )
            .expect_err("injected trigger failure must abort transaction");
        assert!(err.to_string().contains("injected delete ledger failure"));

        // All four tables must be completely unchanged after rollback.
        assert_eq!(
            db.get_drive("drv_atomic")
                .unwrap()
                .unwrap()
                .start_page_token,
            "tok_1",
            "start_page_token must roll back"
        );
        assert!(
            db.get_node("f_new").unwrap().is_none(),
            "gd_nodes upsert must roll back"
        );
        assert!(
            db.get_node("f_existing").unwrap().is_some(),
            "gd_nodes delete must roll back"
        );
        assert!(
            db.list_pending_approvals().unwrap().is_empty(),
            "pending_approvals insert must roll back"
        );
        assert_eq!(
            db.sum_recent_task_deletes_at("task_atomic", now_ts, 3600)
                .unwrap(),
            0,
            "task_delete_events insert must roll back"
        );

        // Dropping the fault trigger allows all four tables to commit together atomically.
        {
            let conn = db.lock_writer();
            conn.execute_batch("DROP TRIGGER fail_task_delete_events_insert;")
                .unwrap();
        }
        db.commit_incremental_batch(
            "drv_atomic",
            &upserts,
            &[],
            &deleted_files,
            Some("tok_2"),
            &side_effects,
        )
        .unwrap();

        assert_eq!(
            db.get_drive("drv_atomic")
                .unwrap()
                .unwrap()
                .start_page_token,
            "tok_2"
        );
        assert!(db.get_node("f_new").unwrap().is_some());
        assert!(db.get_node("f_existing").unwrap().is_none());
        assert_eq!(db.list_pending_approvals().unwrap().len(), 1);
        assert_eq!(
            db.sum_recent_task_deletes_at("task_atomic", now_ts, 3600)
                .unwrap(),
            3
        );
    }
}
