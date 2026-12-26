use super::super::PoolErrorKind;
use super::options::{PooledCallOptions, SINGLE_ACCOUNT_MAX_ATTEMPTS};
use anyhow::anyhow;
use std::collections::HashSet;

pub(super) struct PooledExecutionState {
    pub(super) tried: HashSet<String>,
    pub(super) failure_counted_accounts: HashSet<String>,
    pub(super) download_quota_hits: usize,
    pub(super) rate_limit_hits: usize,
    pub(super) read_not_found_hits: usize,
    pub(super) first_not_found: Option<(String, String)>,
    pub(super) write_not_found_hits: usize,
    pub(super) cooldown_waits: usize,
    pub(super) same_account_retries: usize,
    pub(super) last_error_kind: Option<PoolErrorKind>,
    pub(super) attempts: usize,
    pub(super) max_attempts: usize,
    pub(super) last_err: anyhow::Error,
}

impl PooledExecutionState {
    pub(super) fn new(candidate_count: usize, opts: &PooledCallOptions<'_>) -> Self {
        let max_attempts = candidate_count
            .max(SINGLE_ACCOUNT_MAX_ATTEMPTS)
            .min(opts.max_attempt_cap.max(1));
        Self {
            tried: HashSet::new(),
            failure_counted_accounts: HashSet::new(),
            download_quota_hits: 0,
            rate_limit_hits: 0,
            read_not_found_hits: 0,
            first_not_found: None,
            write_not_found_hits: 0,
            cooldown_waits: 0,
            same_account_retries: 0,
            last_error_kind: None,
            attempts: 0,
            max_attempts,
            last_err: anyhow!("{}", opts.empty_pool_msg),
        }
    }
}
