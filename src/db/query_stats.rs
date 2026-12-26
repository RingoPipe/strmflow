use super::Database;
use std::sync::atomic::{AtomicUsize, Ordering};

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct DatabaseQueryStats {
    pub get_drive_calls: usize,
    pub list_drives_calls: usize,
    pub get_pool_calls: usize,
    pub get_account_calls: usize,
    pub get_accounts_by_ids_calls: usize,
    pub get_node_calls: usize,
    pub get_nodes_with_paths_batch_calls: usize,
    pub list_direct_children_alive_calls: usize,
    pub list_active_descendants_for_dirs_calls: usize,
    pub upsert_node_calls: usize,
    pub upsert_nodes_batch_calls: usize,
    pub commit_cloud_transfer_batch_calls: usize,
    pub blocking_write_calls: usize,
}

#[derive(Default)]
pub(super) struct QueryStatsInner {
    pub(super) get_drive_calls: AtomicUsize,
    pub(super) list_drives_calls: AtomicUsize,
    pub(super) get_pool_calls: AtomicUsize,
    pub(super) get_account_calls: AtomicUsize,
    pub(super) get_accounts_by_ids_calls: AtomicUsize,
    pub(super) get_node_calls: AtomicUsize,
    pub(super) get_nodes_with_paths_batch_calls: AtomicUsize,
    pub(super) list_direct_children_alive_calls: AtomicUsize,
    pub(super) list_active_descendants_for_dirs_calls: AtomicUsize,
    pub(super) upsert_node_calls: AtomicUsize,
    pub(super) upsert_nodes_batch_calls: AtomicUsize,
    pub(super) commit_cloud_transfer_batch_calls: AtomicUsize,
    pub(super) blocking_write_calls: AtomicUsize,
}

impl Database {
    pub fn reset_query_stats(&self) {
        let stats = &self.inner.query_stats;
        stats.get_drive_calls.store(0, Ordering::Relaxed);
        stats.list_drives_calls.store(0, Ordering::Relaxed);
        stats.get_pool_calls.store(0, Ordering::Relaxed);
        stats.get_account_calls.store(0, Ordering::Relaxed);
        stats.get_accounts_by_ids_calls.store(0, Ordering::Relaxed);
        stats.get_node_calls.store(0, Ordering::Relaxed);
        stats
            .get_nodes_with_paths_batch_calls
            .store(0, Ordering::Relaxed);
        stats
            .list_direct_children_alive_calls
            .store(0, Ordering::Relaxed);
        stats
            .list_active_descendants_for_dirs_calls
            .store(0, Ordering::Relaxed);
        stats.upsert_node_calls.store(0, Ordering::Relaxed);
        stats.upsert_nodes_batch_calls.store(0, Ordering::Relaxed);
        stats
            .commit_cloud_transfer_batch_calls
            .store(0, Ordering::Relaxed);
        stats.blocking_write_calls.store(0, Ordering::Relaxed);
    }

    pub fn query_stats(&self) -> DatabaseQueryStats {
        let stats = &self.inner.query_stats;
        DatabaseQueryStats {
            get_drive_calls: stats.get_drive_calls.load(Ordering::Relaxed),
            list_drives_calls: stats.list_drives_calls.load(Ordering::Relaxed),
            get_pool_calls: stats.get_pool_calls.load(Ordering::Relaxed),
            get_account_calls: stats.get_account_calls.load(Ordering::Relaxed),
            get_accounts_by_ids_calls: stats.get_accounts_by_ids_calls.load(Ordering::Relaxed),
            get_node_calls: stats.get_node_calls.load(Ordering::Relaxed),
            get_nodes_with_paths_batch_calls: stats
                .get_nodes_with_paths_batch_calls
                .load(Ordering::Relaxed),
            list_direct_children_alive_calls: stats
                .list_direct_children_alive_calls
                .load(Ordering::Relaxed),
            list_active_descendants_for_dirs_calls: stats
                .list_active_descendants_for_dirs_calls
                .load(Ordering::Relaxed),
            upsert_node_calls: stats.upsert_node_calls.load(Ordering::Relaxed),
            upsert_nodes_batch_calls: stats.upsert_nodes_batch_calls.load(Ordering::Relaxed),
            commit_cloud_transfer_batch_calls: stats
                .commit_cloud_transfer_batch_calls
                .load(Ordering::Relaxed),
            blocking_write_calls: stats.blocking_write_calls.load(Ordering::Relaxed),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::test_helpers::{sample_drive, sample_node};
    use tempfile::TempDir;

    #[test]
    fn query_stats_starts_zeroed_tracks_all_fields_and_resets_cleanly() {
        let tmp = TempDir::new().expect("tempdir");
        let db = Database::open(&tmp.path().join("query_stats.db")).expect("open db");

        assert_eq!(db.query_stats(), DatabaseQueryStats::default());

        let inner = &db.inner.query_stats;
        inner.get_drive_calls.fetch_add(1, Ordering::Relaxed);
        inner.list_drives_calls.fetch_add(2, Ordering::Relaxed);
        inner.get_pool_calls.fetch_add(3, Ordering::Relaxed);
        inner.get_account_calls.fetch_add(4, Ordering::Relaxed);
        inner
            .get_accounts_by_ids_calls
            .fetch_add(5, Ordering::Relaxed);
        inner.get_node_calls.fetch_add(6, Ordering::Relaxed);
        inner
            .get_nodes_with_paths_batch_calls
            .fetch_add(7, Ordering::Relaxed);
        inner
            .list_direct_children_alive_calls
            .fetch_add(8, Ordering::Relaxed);
        inner
            .list_active_descendants_for_dirs_calls
            .fetch_add(9, Ordering::Relaxed);
        inner.upsert_node_calls.fetch_add(10, Ordering::Relaxed);
        inner
            .upsert_nodes_batch_calls
            .fetch_add(11, Ordering::Relaxed);
        inner
            .commit_cloud_transfer_batch_calls
            .fetch_add(12, Ordering::Relaxed);
        inner.blocking_write_calls.fetch_add(13, Ordering::Relaxed);

        assert_eq!(
            db.query_stats(),
            DatabaseQueryStats {
                get_drive_calls: 1,
                list_drives_calls: 2,
                get_pool_calls: 3,
                get_account_calls: 4,
                get_accounts_by_ids_calls: 5,
                get_node_calls: 6,
                get_nodes_with_paths_batch_calls: 7,
                list_direct_children_alive_calls: 8,
                list_active_descendants_for_dirs_calls: 9,
                upsert_node_calls: 10,
                upsert_nodes_batch_calls: 11,
                commit_cloud_transfer_batch_calls: 12,
                blocking_write_calls: 13,
            }
        );

        db.reset_query_stats();
        assert_eq!(db.query_stats(), DatabaseQueryStats::default());
    }

    #[tokio::test]
    async fn query_stats_records_real_db_operations_and_concurrent_updates() {
        let tmp = TempDir::new().expect("tempdir");
        let db = Database::open(&tmp.path().join("query_stats_live.db")).expect("open db");
        db.reset_query_stats();

        let drive = sample_drive("drv_qs", "StatsDrive");
        db.run_blocking_write({
            let drive = drive.clone();
            move |w| {
                w.upsert_drive(&drive)?;
                w.upsert_node(&sample_node("n1", "drv_qs", "drv_qs", "a.mkv", false))
            }
        })
        .await
        .expect("write ops");

        let _ = db.blocking().get_drive("drv_qs").expect("get_drive");
        let _ = db.blocking().list_drives().expect("list_drives");
        let _ = db.blocking().get_node("n1").expect("get_node");

        let snap = db.query_stats();
        assert_eq!(snap.blocking_write_calls, 1);
        assert_eq!(snap.upsert_node_calls, 1);
        assert_eq!(snap.get_drive_calls, 1);
        assert_eq!(snap.list_drives_calls, 1);
        assert_eq!(snap.get_node_calls, 1);

        db.reset_query_stats();

        let mut handles = Vec::new();
        for _ in 0..8 {
            let db_clone = db.clone();
            handles.push(std::thread::spawn(move || {
                for _ in 0..25 {
                    db_clone
                        .inner
                        .query_stats
                        .get_node_calls
                        .fetch_add(1, Ordering::Relaxed);
                }
            }));
        }
        for handle in handles {
            handle.join().expect("thread join");
        }
        assert_eq!(db.query_stats().get_node_calls, 200);
    }

    #[test]
    fn query_stats_records_batch_and_subtree_operations() {
        use crate::db::CloudTransferDbBatch;

        let tmp = TempDir::new().expect("tempdir");
        let db = Database::open(&tmp.path().join("query_stats_batch.db")).expect("open db");
        let drive = sample_drive("drv_qsb", "BatchStatsDrive");
        db.blocking().upsert_drive(&drive).expect("upsert drive");
        db.reset_query_stats();

        let dir = sample_node("d1", "drv_qsb", "drv_qsb", "Movies", true);
        let file = sample_node("f1", "drv_qsb", "d1", "clip.mkv", false);
        db.blocking()
            .upsert_nodes_batch(&[dir, file])
            .expect("upsert_nodes_batch");
        // Empty batches must not increment counters.
        db.blocking()
            .upsert_nodes_batch(&[])
            .expect("empty upsert_nodes_batch");

        let _ = db
            .blocking()
            .get_nodes_with_paths_batch(&["f1"])
            .expect("get_nodes_with_paths_batch");
        let _ = db
            .blocking()
            .get_nodes_with_paths_batch(&[""])
            .expect("empty get_nodes_with_paths_batch");
        let _ = db
            .blocking()
            .list_direct_children_alive("drv_qsb", "d1")
            .expect("list_direct_children_alive");
        let _ = db
            .blocking()
            .list_active_descendants_for_dirs("drv_qsb", &["d1".to_string()])
            .expect("list_active_descendants_for_dirs");
        let _ = db
            .blocking()
            .list_active_descendants_for_dirs("drv_qsb", &[])
            .expect("empty list_active_descendants_for_dirs");

        let batch = CloudTransferDbBatch {
            refresh_drive_ids: vec!["drv_qsb".to_string()],
            ..Default::default()
        };
        let _ = db
            .blocking()
            .commit_cloud_transfer_batch(&batch)
            .expect("commit_cloud_transfer_batch");
        let _ = db
            .blocking()
            .commit_cloud_transfer_batch(&CloudTransferDbBatch::default())
            .expect("empty commit_cloud_transfer_batch");

        let snap = db.query_stats();
        assert_eq!(snap.upsert_nodes_batch_calls, 1);
        assert_eq!(snap.get_nodes_with_paths_batch_calls, 1);
        assert_eq!(snap.list_direct_children_alive_calls, 1);
        assert_eq!(snap.list_active_descendants_for_dirs_calls, 1);
        assert_eq!(snap.commit_cloud_transfer_batch_calls, 1);

        db.reset_query_stats();
        assert_eq!(db.query_stats(), DatabaseQueryStats::default());
    }
}
