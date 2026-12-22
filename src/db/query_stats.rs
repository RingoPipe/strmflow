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
        self.inner
            .query_stats
            .get_drive_calls
            .store(0, Ordering::Relaxed);
        self.inner
            .query_stats
            .list_drives_calls
            .store(0, Ordering::Relaxed);
        self.inner
            .query_stats
            .get_pool_calls
            .store(0, Ordering::Relaxed);
        self.inner
            .query_stats
            .get_account_calls
            .store(0, Ordering::Relaxed);
        self.inner
            .query_stats
            .get_accounts_by_ids_calls
            .store(0, Ordering::Relaxed);
        self.inner
            .query_stats
            .get_node_calls
            .store(0, Ordering::Relaxed);
        self.inner
            .query_stats
            .get_nodes_with_paths_batch_calls
            .store(0, Ordering::Relaxed);
        self.inner
            .query_stats
            .list_direct_children_alive_calls
            .store(0, Ordering::Relaxed);
        self.inner
            .query_stats
            .list_active_descendants_for_dirs_calls
            .store(0, Ordering::Relaxed);
        self.inner
            .query_stats
            .upsert_node_calls
            .store(0, Ordering::Relaxed);
        self.inner
            .query_stats
            .upsert_nodes_batch_calls
            .store(0, Ordering::Relaxed);
        self.inner
            .query_stats
            .commit_cloud_transfer_batch_calls
            .store(0, Ordering::Relaxed);
        self.inner
            .query_stats
            .blocking_write_calls
            .store(0, Ordering::Relaxed);
    }

    pub fn query_stats(&self) -> DatabaseQueryStats {
        DatabaseQueryStats {
            get_drive_calls: self
                .inner
                .query_stats
                .get_drive_calls
                .load(Ordering::Relaxed),
            list_drives_calls: self
                .inner
                .query_stats
                .list_drives_calls
                .load(Ordering::Relaxed),
            get_pool_calls: self
                .inner
                .query_stats
                .get_pool_calls
                .load(Ordering::Relaxed),
            get_account_calls: self
                .inner
                .query_stats
                .get_account_calls
                .load(Ordering::Relaxed),
            get_accounts_by_ids_calls: self
                .inner
                .query_stats
                .get_accounts_by_ids_calls
                .load(Ordering::Relaxed),
            get_node_calls: self
                .inner
                .query_stats
                .get_node_calls
                .load(Ordering::Relaxed),
            get_nodes_with_paths_batch_calls: self
                .inner
                .query_stats
                .get_nodes_with_paths_batch_calls
                .load(Ordering::Relaxed),
            list_direct_children_alive_calls: self
                .inner
                .query_stats
                .list_direct_children_alive_calls
                .load(Ordering::Relaxed),
            list_active_descendants_for_dirs_calls: self
                .inner
                .query_stats
                .list_active_descendants_for_dirs_calls
                .load(Ordering::Relaxed),
            upsert_node_calls: self
                .inner
                .query_stats
                .upsert_node_calls
                .load(Ordering::Relaxed),
            upsert_nodes_batch_calls: self
                .inner
                .query_stats
                .upsert_nodes_batch_calls
                .load(Ordering::Relaxed),
            commit_cloud_transfer_batch_calls: self
                .inner
                .query_stats
                .commit_cloud_transfer_batch_calls
                .load(Ordering::Relaxed),
            blocking_write_calls: self
                .inner
                .query_stats
                .blocking_write_calls
                .load(Ordering::Relaxed),
        }
    }
}
