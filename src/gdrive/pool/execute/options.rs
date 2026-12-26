use crate::job_control::JobControl;
use crate::models::PoolScheduleStrategy;
use std::time::Duration;

pub(in crate::gdrive) const DEFAULT_MAX_POOL_COOLDOWN_WAIT: Duration = Duration::from_secs(15);
pub(in crate::gdrive) const MAX_RATE_LIMIT_FAILOVER_HITS: usize = 2;
pub(super) const SINGLE_ACCOUNT_MAX_ATTEMPTS: usize = 3;
pub(super) const MAX_SINGLE_ACCOUNT_RETRIES: usize = 2;
pub(super) const MAX_POOL_COOLDOWN_WAITS: usize = 2;

pub(in crate::gdrive) struct PooledCallOptions<'a> {
    pub pool_key: &'a str,
    pub strategy: PoolScheduleStrategy,
    pub cooldown_base_secs: u64,
    pub drive_id: &'a str,
    pub max_attempt_cap: usize,
    pub require_writable: bool,
    pub record_drive_denied: bool,
    pub empty_pool_msg: &'a str,
    pub download_quota_file_id: Option<&'a str>,
    pub control: Option<&'a JobControl>,
}
