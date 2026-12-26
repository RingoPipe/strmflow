use super::super::classify::{classify_error_for_op, is_not_found_error};
use super::super::{AccountCallGuard, GdrivePoolClient, PoolErrorKind};
use super::options::{PooledCallOptions, MAX_RATE_LIMIT_FAILOVER_HITS};
use super::state::PooledExecutionState;
use crate::job_control::JobControl;
use anyhow::anyhow;

pub(super) enum ErrorDisposition {
    Continue,
    ReturnLast,
    Return(anyhow::Error),
}

impl GdrivePoolClient<'_> {
    pub(super) fn record_pooled_success(
        &self,
        acc_id: &str,
        guard: AccountCallGuard,
        opts: &PooledCallOptions<'_>,
        state: &mut PooledExecutionState,
    ) {
        guard.mark_success();
        self.clear_drive_denial(acc_id, opts.drive_id, opts.require_writable);
        if !opts.require_writable && opts.record_drive_denied && !opts.drive_id.is_empty() {
            if let Some((denied_acc_id, denied_msg)) = state.first_not_found.take() {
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
    }

    pub(super) fn handle_pooled_error(
        &self,
        acc_id: &str,
        err: anyhow::Error,
        guard: AccountCallGuard,
        opts: &PooledCallOptions<'_>,
        state: &mut PooledExecutionState,
    ) -> ErrorDisposition {
        if opts.control.is_some_and(JobControl::is_cancelled) {
            drop(guard);
            return ErrorDisposition::Return(err);
        }
        let msg = format!("{:#}", err);
        let kind = classify_error_for_op(&msg, opts.require_writable);
        state.last_error_kind = Some(kind);
        // Count at most one consecutive-failure increment per account per pooled call
        // so internal single-account retries do not self-trip the 3-failure cooldown.
        let count_streak = state.failure_counted_accounts.insert(acc_id.to_string());
        guard.mark_error_with_streak(count_streak);
        let error_drive_id = if opts.record_drive_denied {
            opts.drive_id
        } else {
            ""
        };
        self.record_pool_error(acc_id, error_drive_id, kind, opts.cooldown_base_secs, &msg);
        state.last_err = err;
        if let Some(file_id) = opts.download_quota_file_id {
            if kind == PoolErrorKind::DownloadQuota {
                state.download_quota_hits += 1;
                if state.download_quota_hits >= 2 {
                    return ErrorDisposition::Return(anyhow!(
                        "文件 {} 触发单文件下载配额限制（已由 2 个账号确认）: {}",
                        file_id,
                        msg
                    ));
                }
                return ErrorDisposition::Continue;
            }
        }
        if kind == PoolErrorKind::RateLimited {
            state.rate_limit_hits += 1;
            if state.rate_limit_hits >= MAX_RATE_LIMIT_FAILOVER_HITS {
                return ErrorDisposition::ReturnLast;
            }
        }
        if kind == PoolErrorKind::NotFound {
            state.read_not_found_hits += 1;
            if state.first_not_found.is_none() {
                state.first_not_found = Some((acc_id.to_string(), msg));
            }
            if state.read_not_found_hits < 2 {
                return ErrorDisposition::Continue;
            }
            return ErrorDisposition::ReturnLast;
        }
        if opts.require_writable && kind == PoolErrorKind::Fatal && is_not_found_error(&msg) {
            state.write_not_found_hits += 1;
            if state.write_not_found_hits < 2 {
                return ErrorDisposition::Continue;
            }
            return ErrorDisposition::ReturnLast;
        }
        if kind == PoolErrorKind::Fatal {
            return ErrorDisposition::ReturnLast;
        }
        ErrorDisposition::Continue
    }
}
