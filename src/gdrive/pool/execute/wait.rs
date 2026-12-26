use super::super::{format_all_cooling_error, GdrivePoolClient, PoolErrorKind};
use super::options::{PooledCallOptions, MAX_POOL_COOLDOWN_WAITS, MAX_SINGLE_ACCOUNT_RETRIES};
use super::state::PooledExecutionState;
use crate::job_control::JobControl;
use anyhow::{anyhow, Result};
use std::time::{Duration, Instant};

pub(super) enum WaitDecision {
    Continue,
    Break,
}

async fn sleep_cancellable(duration: Duration, control: Option<&JobControl>) -> Result<()> {
    if control.is_some_and(JobControl::is_cancelled) {
        return Err(anyhow!("任务已取消"));
    }
    if duration.is_zero() {
        return Ok(());
    }
    let sleep_fut = tokio::time::sleep(duration);
    if let Some(ctrl) = control {
        tokio::select! {
            biased;
            _ = ctrl.cancelled() => return Err(anyhow!("任务已取消")),
            _ = sleep_fut => {}
        }
    } else {
        sleep_fut.await;
    }
    Ok(())
}

impl GdrivePoolClient<'_> {
    pub(super) async fn handle_all_cooling(
        &self,
        earliest_until: Instant,
        opts: &PooledCallOptions<'_>,
        state: &mut PooledExecutionState,
    ) -> Result<WaitDecision> {
        let remaining = earliest_until.saturating_duration_since(self.inner.now());
        if state.cooldown_waits < MAX_POOL_COOLDOWN_WAITS
            && remaining <= self.inner.max_pool_cooldown_wait()
        {
            state.cooldown_waits += 1;
            sleep_cancellable(remaining, opts.control).await?;
            return Ok(WaitDecision::Continue);
        }
        if state.attempts == 0 {
            state.last_err = format_all_cooling_error(remaining);
        }
        Ok(WaitDecision::Break)
    }

    pub(super) async fn handle_unavailable(
        &self,
        opts: &PooledCallOptions<'_>,
        state: &mut PooledExecutionState,
    ) -> Result<WaitDecision> {
        // Allow bounded re-selection on the same eligible account(s) after a transient
        // or rate-limit failure when no untried candidate remains.
        let can_retry_same = state.attempts > 0
            && state.same_account_retries < MAX_SINGLE_ACCOUNT_RETRIES
            && matches!(
                state.last_error_kind,
                Some(PoolErrorKind::RateLimited | PoolErrorKind::Transient)
            );
        if can_retry_same {
            state.same_account_retries += 1;
            state.tried.clear();
            if state.last_error_kind == Some(PoolErrorKind::Transient) {
                let backoff = self.inner.compute_backoff_duration(250);
                sleep_cancellable(backoff, opts.control).await?;
            }
            return Ok(WaitDecision::Continue);
        }
        Ok(WaitDecision::Break)
    }
}
