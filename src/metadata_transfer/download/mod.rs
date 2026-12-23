mod batch;
mod feedback;
mod helpers;
mod transfer;

use super::{AdaptiveSlotLimiter, DownloadProgressCb, LocalMountResolver, RateLimitBackoffCb};
use crate::gdrive::GoogleDriveHub;
use crate::job_control::JobControl;
use crate::models::{GoogleAccount, PoolScheduleStrategy};
use std::sync::atomic::AtomicUsize;
use std::sync::Arc;

#[derive(Clone)]
struct DownloadTaskCtx {
    hub: GoogleDriveHub,
    accounts: Arc<Vec<GoogleAccount>>,
    pool_key: String,
    strategy: PoolScheduleStrategy,
    cooldown_base_secs: u64,
    drive_id: String,
    done_cnt: Arc<AtomicUsize>,
    total: usize,
    ctrl: Arc<JobControl>,
    limiter: AdaptiveSlotLimiter,
    stream_to_path: bool,
    local_mount_resolver: Option<LocalMountResolver>,
    on_rate_limit_backoff: Option<RateLimitBackoffCb>,
    on_progress: Option<DownloadProgressCb>,
}
