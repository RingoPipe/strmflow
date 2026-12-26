use crate::engine::pool::ResolvedReadPool;
use crate::job_control::JobControl;
use crate::models::{CloudNode, DownstreamChangeEvent, DriveRecord};
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub(in crate::engine) struct StagedMetaDownloadReq<'a> {
    pub(in crate::engine) stage_parent: &'a Path,
    pub(in crate::engine) lock_roots: Option<&'a [PathBuf]>,
    pub(in crate::engine) drive_id: &'a str,
    pub(in crate::engine) drive: Option<&'a DriveRecord>,
    pub(in crate::engine) read_pool: &'a ResolvedReadPool,
    pub(in crate::engine) num_threads: usize,
    pub(in crate::engine) meta_download_cap: usize,
    pub(in crate::engine) job_id: Option<&'a str>,
    pub(in crate::engine) task_ctrl: Option<&'a Arc<JobControl>>,
}

pub(in crate::engine) struct PendingMetaDl {
    pub(in crate::engine) node: CloudNode,
    pub(in crate::engine) full_cp: String,
    pub(in crate::engine) rel_path: String,
    pub(in crate::engine) dst: PathBuf,
    pub(in crate::engine) local_mount_root: String,
    pub(in crate::engine) use_local_mount: bool,
    pub(in crate::engine) is_overwrite: bool,
    pub(in crate::engine) require_existing_parent: bool,
}

pub(in crate::engine) struct MetaDownloadBatchOutcome {
    pub(in crate::engine) was_cancelled: bool,
    pub(in crate::engine) downloaded: usize,
    pub(in crate::engine) events: Vec<Option<DownstreamChangeEvent>>,
    pub(in crate::engine) errors: Vec<String>,
}

pub(in crate::engine::full_sync) struct ConcurrentMetaDownloadReq<'a> {
    pub(in crate::engine::full_sync) drive_id: &'a str,
    pub(in crate::engine::full_sync) drive: Option<&'a DriveRecord>,
    pub(in crate::engine::full_sync) read_pool: &'a ResolvedReadPool,
    pub(in crate::engine::full_sync) num_threads: usize,
    pub(in crate::engine::full_sync) meta_download_cap: usize,
    pub(in crate::engine::full_sync) job_id: Option<&'a str>,
    pub(in crate::engine::full_sync) task_ctrl: Option<&'a Arc<JobControl>>,
}

pub(super) struct StagedItemMeta {
    pub(super) orig_idx: usize,
    pub(super) staged_path: PathBuf,
    pub(super) final_dst: PathBuf,
    pub(super) rel_path: String,
    pub(super) require_existing_parent: bool,
}
