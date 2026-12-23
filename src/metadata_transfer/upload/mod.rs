mod batch;
mod payload;
mod transfer;

use crate::gdrive::GoogleDriveHub;
use crate::job_control::JobControl;
use crate::models::{GoogleAccount, PoolScheduleStrategy};
use std::sync::Arc;

#[derive(Clone)]
struct UploadTaskCtx {
    hub: GoogleDriveHub,
    accounts: Arc<Vec<GoogleAccount>>,
    pool_key: String,
    strategy: PoolScheduleStrategy,
    cooldown_base_secs: u64,
    use_resumable: bool,
    ctrl: Arc<JobControl>,
}
