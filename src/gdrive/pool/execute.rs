use super::classify::{classify_error_for_op, is_not_found_error};
use super::{format_all_cooling_error, GdrivePoolClient, PoolBeginOutcome, PoolErrorKind};
use crate::job_control::JobControl;
use crate::models::{GoogleAccount, PoolScheduleStrategy};
use anyhow::{anyhow, bail, Result};
use std::collections::HashSet;
use std::time::Duration;

pub(in crate::gdrive) const DEFAULT_MAX_POOL_COOLDOWN_WAIT: Duration = Duration::from_secs(15);
pub(in crate::gdrive) const MAX_RATE_LIMIT_FAILOVER_HITS: usize = 2;
const SINGLE_ACCOUNT_MAX_ATTEMPTS: usize = 3;
const MAX_SINGLE_ACCOUNT_RETRIES: usize = 2;
const MAX_POOL_COOLDOWN_WAITS: usize = 2;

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

impl GdrivePoolClient<'_> {
    pub(in crate::gdrive) async fn execute_pooled<T, F, Fut>(
        &self,
        candidates: &[GoogleAccount],
        opts: PooledCallOptions<'_>,
        mut op: F,
    ) -> Result<T>
    where
        F: FnMut(GoogleAccount) -> Fut,
        Fut: std::future::Future<Output = Result<T>>,
    {
        let mut tried = HashSet::new();
        let mut failure_counted_accounts = HashSet::new();
        let mut download_quota_hits = 0usize;
        let mut rate_limit_hits = 0usize;
        let mut read_not_found_hits = 0usize;
        let mut first_not_found: Option<(String, String)> = None;
        let mut write_not_found_hits = 0usize;
        let mut cooldown_waits = 0usize;
        let mut same_account_retries = 0usize;
        let mut last_error_kind: Option<PoolErrorKind> = None;
        let mut attempts = 0usize;
        let max_attempts = candidates
            .len()
            .max(SINGLE_ACCOUNT_MAX_ATTEMPTS)
            .min(opts.max_attempt_cap.max(1));
        let mut last_err = anyhow!("{}", opts.empty_pool_msg);

        while attempts < max_attempts {
            if opts.control.is_some_and(JobControl::is_cancelled) {
                return Err(anyhow!("任务已取消"));
            }
            let (idx, guard) = match self.select_and_begin_from_pool(
                opts.pool_key,
                opts.strategy,
                candidates,
                opts.drive_id,
                &tried,
                opts.require_writable,
            ) {
                PoolBeginOutcome::Ready(idx, guard) => (idx, guard),
                PoolBeginOutcome::AllCooling { earliest_until } => {
                    let remaining = earliest_until.saturating_duration_since(self.inner.now());
                    if cooldown_waits < MAX_POOL_COOLDOWN_WAITS
                        && remaining <= self.inner.max_pool_cooldown_wait()
                    {
                        cooldown_waits += 1;
                        if !remaining.is_zero() {
                            let sleep_fut = tokio::time::sleep(remaining);
                            if let Some(ctrl) = opts.control {
                                tokio::select! {
                                    biased;
                                    _ = ctrl.cancelled() => return Err(anyhow!("任务已取消")),
                                    _ = sleep_fut => {}
                                }
                            } else {
                                sleep_fut.await;
                            }
                        }
                        continue;
                    }
                    if attempts == 0 {
                        last_err = format_all_cooling_error(remaining);
                    }
                    break;
                }
                PoolBeginOutcome::Unavailable => {
                    // Allow bounded re-selection on the same eligible account(s) after a transient
                    // or rate-limit failure when no untried candidate remains.
                    let can_retry_same = attempts > 0
                        && same_account_retries < MAX_SINGLE_ACCOUNT_RETRIES
                        && matches!(
                            last_error_kind,
                            Some(PoolErrorKind::RateLimited | PoolErrorKind::Transient)
                        );
                    if can_retry_same {
                        same_account_retries += 1;
                        tried.clear();
                        if last_error_kind == Some(PoolErrorKind::Transient) {
                            let backoff = self.inner.compute_backoff_duration(250);
                            if !backoff.is_zero() {
                                if let Some(ctrl) = opts.control {
                                    tokio::select! {
                                        biased;
                                        _ = ctrl.cancelled() => return Err(anyhow!("任务已取消")),
                                        _ = tokio::time::sleep(backoff) => {}
                                    }
                                } else {
                                    tokio::time::sleep(backoff).await;
                                }
                            }
                        }
                        continue;
                    }
                    break;
                }
            };
            attempts += 1;
            let acc_id = &candidates[idx].id;
            tried.insert(acc_id.clone());
            match op(candidates[idx].clone()).await {
                Ok(val) => {
                    guard.mark_success();
                    self.clear_drive_denial(acc_id, opts.drive_id, opts.require_writable);
                    if !opts.require_writable
                        && opts.record_drive_denied
                        && !opts.drive_id.is_empty()
                    {
                        if let Some((denied_acc_id, denied_msg)) = first_not_found {
                            if denied_acc_id != *acc_id {
                                self.record_pool_error(
                                    &denied_acc_id,
                                    opts.drive_id,
                                    PoolErrorKind::DriveDenied,
                                    opts.cooldown_base_secs,
                                    &denied_msg,
                                );
                            }
                        }
                    }
                    return Ok(val);
                }
                Err(e) => {
                    if opts.control.is_some_and(JobControl::is_cancelled) {
                        drop(guard);
                        return Err(e);
                    }
                    let msg = format!("{:#}", e);
                    let kind = classify_error_for_op(&msg, opts.require_writable);
                    last_error_kind = Some(kind);
                    // Count at most one consecutive-failure increment per account per pooled call
                    // so internal single-account retries do not self-trip the 3-failure cooldown.
                    let count_streak = failure_counted_accounts.insert(acc_id.clone());
                    guard.mark_error_with_streak(count_streak);
                    let error_drive_id = if opts.record_drive_denied {
                        opts.drive_id
                    } else {
                        ""
                    };
                    self.record_pool_error(
                        acc_id,
                        error_drive_id,
                        kind,
                        opts.cooldown_base_secs,
                        &msg,
                    );
                    last_err = e;
                    if let Some(file_id) = opts.download_quota_file_id {
                        if kind == PoolErrorKind::DownloadQuota {
                            download_quota_hits += 1;
                            if download_quota_hits >= 2 {
                                bail!(
                                    "文件 {} 触发单文件下载配额限制（已由 2 个账号确认）: {}",
                                    file_id,
                                    msg
                                );
                            }
                            continue;
                        }
                    }
                    if kind == PoolErrorKind::RateLimited {
                        rate_limit_hits += 1;
                        if rate_limit_hits >= MAX_RATE_LIMIT_FAILOVER_HITS {
                            return Err(last_err);
                        }
                    }
                    if kind == PoolErrorKind::NotFound {
                        read_not_found_hits += 1;
                        if first_not_found.is_none() {
                            first_not_found = Some((acc_id.clone(), msg));
                        }
                        if read_not_found_hits < 2 {
                            continue;
                        }
                        return Err(last_err);
                    }
                    if opts.require_writable
                        && kind == PoolErrorKind::Fatal
                        && is_not_found_error(&msg)
                    {
                        write_not_found_hits += 1;
                        if write_not_found_hits < 2 {
                            continue;
                        }
                        return Err(last_err);
                    }
                    if kind == PoolErrorKind::Fatal {
                        return Err(last_err);
                    }
                }
            }
        }
        Err(last_err)
    }
}
