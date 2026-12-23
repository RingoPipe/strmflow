use super::run::FullSyncRules;
use crate::engine::SyncCoordinator;
use crate::job_control::JobControl;
use crate::models::*;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

pub(in super::super) struct FullSyncRunCtx<'a> {
    pub(in super::super) mode: SyncTriggerMode,
    pub(in super::super) mode_label: &'a str,
    pub(in super::super) friendly_action: &'a str,
    pub(in super::super) dry_run: bool,
    pub(in super::super) duplicate_policy: DuplicateStrmPolicy,
    pub(in super::super) skip_empty_history: bool,
    pub(in super::super) drive_lock_held: bool,
    pub(in super::super) rules: &'a FullSyncRules,
    pub(in super::super) task_job_id: &'a str,
    pub(in super::super) task_ctrl: &'a Arc<JobControl>,
}

pub(in super::super) struct TreeMappingTarget<'a> {
    pub(in super::super) drive: &'a DriveRecord,
    pub(in super::super) mapping: &'a TaskFolderMapping,
    pub(in super::super) m_strm_root: &'a Path,
}

pub(in super::super) struct LocalScanCtx {
    pub(in super::super) coord: SyncCoordinator,
    pub(in super::super) ctrl: Arc<JobControl>,
    pub(in super::super) job_id: String,
    pub(in super::super) task_name: String,
    pub(in super::super) scoped_task: SyncTask,
    pub(in super::super) mount_root: PathBuf,
    pub(in super::super) m_strm_root: PathBuf,
    pub(in super::super) rules: FullSyncRules,
    pub(in super::super) dry_run: bool,
    pub(in super::super) skip_empty_history: bool,
    pub(in super::super) cur_scanned: usize,
    pub(in super::super) cur_last_report: Instant,
    pub(in super::super) base_strm_created: usize,
    pub(in super::super) sample_room: usize,
}

pub(in super::super) struct TreeReconcileCtx {
    pub(in super::super) coord: SyncCoordinator,
    pub(in super::super) ctrl: Arc<JobControl>,
    pub(in super::super) job_id: String,
    pub(in super::super) scoped_task: SyncTask,
    pub(in super::super) m_strm_root: PathBuf,
    pub(in super::super) monitor_prefix: String,
    pub(in super::super) root_folder_id: String,
    pub(in super::super) rules: FullSyncRules,
    pub(in super::super) dry_run: bool,
    pub(in super::super) duplicate_policy: DuplicateStrmPolicy,
    pub(in super::super) base_strm_created: usize,
    pub(in super::super) sample_room: usize,
    pub(in super::super) conflict_room: usize,
}

pub(in super::super) struct MetaUploadBatchCfg<'a> {
    pub(in super::super) drive: &'a DriveRecord,
    pub(in super::super) acc: &'a GoogleAccount,
    pub(in super::super) meta_upload_streams: usize,
    pub(in super::super) meta_upload_cap: usize,
    pub(in super::super) drive_lock_held: bool,
    pub(in super::super) task_ctrl: &'a Arc<JobControl>,
    pub(in super::super) empty_pool_error: &'a str,
    pub(in super::super) record_sample_actions: bool,
}
