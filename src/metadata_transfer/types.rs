use crate::job_control::JobControl;
use crate::models::{CloudNode, DownstreamChangeEvent, GoogleAccount, PoolScheduleStrategy};
use anyhow::Result;
use std::path::{Path, PathBuf};
use std::sync::Arc;

#[derive(Clone)]
pub struct MetaReadPool {
    pub accounts: Arc<Vec<GoogleAccount>>,
    pub pool_key: String,
    pub strategy: PoolScheduleStrategy,
    pub cooldown_base_secs: u64,
}

#[derive(Clone)]
pub struct MetaWritePool {
    pub accounts: Arc<Vec<GoogleAccount>>,
    pub pool_key: String,
    pub strategy: PoolScheduleStrategy,
    pub cooldown_base_secs: u64,
}

#[derive(Clone)]
pub struct MetaDownloadItem {
    pub node: CloudNode,
    pub full_cp: String,
    pub rel_path: String,
    pub dst: PathBuf,
    pub dst_display: String,
    pub local_mount_root: String,
    pub use_local_mount: bool,
    pub is_overwrite: bool,
}

pub type LocalMountResolver = Arc<dyn Fn(&Path) -> Result<PathBuf> + Send + Sync>;
pub type RateLimitBackoffCb = Arc<dyn Fn(usize, usize) + Send + Sync>;
pub type DownloadProgressCb = Arc<dyn Fn(usize, usize, usize) + Send + Sync>;

pub struct MetaDownloadOptions {
    pub drive_id: String,
    pub concurrency: usize,
    pub control: Option<Arc<JobControl>>,
    pub stream_to_path: bool,
    pub local_mount_resolver: Option<LocalMountResolver>,
    pub on_rate_limit_backoff: Option<RateLimitBackoffCb>,
    pub on_progress: Option<DownloadProgressCb>,
}

pub struct MetaDownloadOutcome {
    pub was_cancelled: bool,
    pub downloaded: usize,
    pub events: Vec<Option<DownstreamChangeEvent>>,
    pub succeeded_items: Vec<(usize, MetaDownloadItem)>,
    pub errors: Vec<(String, String)>,
}

#[derive(Clone)]
pub struct MetaUploadItem {
    pub drive_id: String,
    pub parent_id: String,
    pub existing_file_id: Option<String>,
    pub file_name: String,
    pub rel_path: String,
    pub src: PathBuf,
    pub preloaded_bytes: Option<Vec<u8>>,
}

pub struct MetaUploadOptions {
    pub concurrency: usize,
    pub use_resumable: bool,
    pub upsert_node_immediately: bool,
    pub control: Option<Arc<JobControl>>,
}

pub struct MetaUploadOutcome {
    pub was_cancelled: bool,
    pub uploaded_items: Vec<(String, CloudNode)>,
    pub errors: Vec<(String, String)>,
}
