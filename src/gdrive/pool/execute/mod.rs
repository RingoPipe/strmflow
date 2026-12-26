mod failover;
mod options;
mod state;
mod wait;

pub(in crate::gdrive) use options::{
    PooledCallOptions, DEFAULT_MAX_POOL_COOLDOWN_WAIT, MAX_RATE_LIMIT_FAILOVER_HITS,
};

use super::{GdrivePoolClient, PoolBeginOutcome};
use crate::job_control::JobControl;
use crate::models::GoogleAccount;
use anyhow::{anyhow, Result};
use failover::ErrorDisposition;
use state::PooledExecutionState;
use wait::WaitDecision;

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
        let mut state = PooledExecutionState::new(candidates.len(), &opts);

        while state.attempts < state.max_attempts {
            if opts.control.is_some_and(JobControl::is_cancelled) {
                return Err(anyhow!("任务已取消"));
            }
            let (idx, guard) = match self.select_and_begin_from_pool(
                opts.pool_key,
                opts.strategy,
                candidates,
                opts.drive_id,
                &state.tried,
                opts.require_writable,
            ) {
                PoolBeginOutcome::Ready(idx, guard) => (idx, guard),
                PoolBeginOutcome::AllCooling { earliest_until } => {
                    match self
                        .handle_all_cooling(earliest_until, &opts, &mut state)
                        .await?
                    {
                        WaitDecision::Continue => continue,
                        WaitDecision::Break => break,
                    }
                }
                PoolBeginOutcome::Unavailable => {
                    match self.handle_unavailable(&opts, &mut state).await? {
                        WaitDecision::Continue => continue,
                        WaitDecision::Break => break,
                    }
                }
            };
            state.attempts += 1;
            let acc_id = &candidates[idx].id;
            state.tried.insert(acc_id.clone());
            match op(candidates[idx].clone()).await {
                Ok(val) => {
                    self.record_pooled_success(acc_id, guard, &opts, &mut state);
                    return Ok(val);
                }
                Err(e) => match self.handle_pooled_error(acc_id, e, guard, &opts, &mut state) {
                    ErrorDisposition::Continue => {}
                    ErrorDisposition::ReturnLast => return Err(state.last_err),
                    ErrorDisposition::Return(err) => return Err(err),
                },
            }
        }
        Err(state.last_err)
    }
}
