use crate::models::{CloudNode, PendingApprovalBatch};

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
