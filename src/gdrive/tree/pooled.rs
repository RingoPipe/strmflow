use super::shard::{PooledPullPlan, PooledPullResult};
use super::{GdriveTreeClient, ShardedPullRuntime};
use crate::gdrive::{
    count_distinct_projects, hard_tree_stream_cap, recommended_tree_stream_cap, RampUpCalibrator,
};
use crate::models::{GoogleAccount, PoolScheduleStrategy};
use anyhow::Result;
use parking_lot::Mutex;
use std::sync::Arc;
use std::time::Instant;

/// Configuration for a sharded pooled full-tree pull.
#[derive(Clone)]
pub struct ShardedPullConfig {
    pub pool_key: String,
    pub drive_id: String,
    pub is_team_drive: bool,
    pub strategy: PoolScheduleStrategy,
    pub plan: PooledPullPlan,
    pub cooldown_base_secs: u64,
    pub control: Option<Arc<crate::job_control::JobControl>>,
}

/// Progress and calibration log callbacks for a sharded pooled full-tree pull.
pub struct ShardedPullCallbacks<F, L> {
    pub on_progress: F,
    pub on_calibration_log: L,
}

/// Returns the empirical sweet-spot stream cap for a warm drive with `known_nodes > 0`.
/// Cold drives (`known_nodes <= 0`) return `None` so full carrier stream cap is used.
/// Empirically calibrated from Group D end-to-end pulls across 16k / 44k / 415k drives.
pub fn recommended_workers_for_nodes(known_nodes: i64) -> Option<usize> {
    if known_nodes <= 0 {
        return None;
    }
    let n = known_nodes as usize;
    let cap = match n {
        1..=19_999 => 8,
        20_000..=99_999 => n.div_ceil(3_000).clamp(12, 32),
        100_000..=299_999 => n.div_ceil(5_000).clamp(32, 64),
        300_000..=599_999 => 120,
        600_000..=1_199_999 => 160,
        _ => 200,
    };
    Some(cap)
}

impl GdriveTreeClient<'_> {
    /// Stream-oriented concurrent time-sharded full-tree pull.
    /// Decouples stream count from carrier size: even a single-account Shared Drive carrier
    /// can execute multi-stream sharded pulls (recommended cap 16 streams, override up to 36),
    /// while multi-account pools scale cleanly up to `min(N*8, P*200, 512)` streams.
    pub async fn pull_full_drive_tree_pooled<F, L>(
        &self,
        primary_acc: &GoogleAccount,
        pool_accounts: &[GoogleAccount],
        config: ShardedPullConfig,
        callbacks: ShardedPullCallbacks<F, L>,
    ) -> Result<Option<PooledPullResult>>
    where
        F: Fn(usize, usize, usize, bool) + Send + Sync + 'static,
        L: Fn(String) + Send + Sync + 'static,
    {
        let active_pool: Vec<GoogleAccount> = pool_accounts
            .iter()
            .filter(|a| a.enabled)
            .cloned()
            .collect();
        let n_accounts = active_pool.len();
        let n_projects = count_distinct_projects(&active_pool);
        let stream_cap = if config.plan.max_streams > 0 {
            config
                .plan
                .max_streams
                .clamp(1, hard_tree_stream_cap(n_accounts))
        } else {
            recommended_tree_stream_cap(n_accounts, n_projects)
        };
        let effective_initial = if config.plan.calibrate {
            config.plan.fixed_workers.max(2).min(stream_cap).max(1)
        } else {
            config.plan.fixed_workers.max(1).min(stream_cap)
        };

        // Fallback to single stream only for personal My Drive, empty pool, or explicit 1-stream manual mode
        if active_pool.is_empty()
            || (!config.plan.calibrate && effective_initial <= 1)
            || !config.is_team_drive
            || config.drive_id == "root"
        {
            let acc = active_pool.first().unwrap_or(primary_acc);
            return self
                .pull_single_stream_fallback(
                    acc,
                    &config.drive_id,
                    config.is_team_drive,
                    config.control.as_deref(),
                    config.plan.calibrate,
                    callbacks.on_progress,
                )
                .await;
        }

        if let Some(ref ctrl) = config.control {
            if ctrl.wait_if_paused_or_cancelled().await {
                return Ok(None);
            }
        }

        let Some((start_token, probe_acc)) = self
            .probe_start_page_token_pooled(primary_acc, &active_pool, &config)
            .await?
        else {
            return Ok(None);
        };

        let Some((lo, shards)) = self
            .init_sharded_pull_shards(&probe_acc, &config, effective_initial)
            .await?
        else {
            if config.control.as_deref().is_some_and(|c| c.is_cancelled()) {
                return Ok(None);
            }
            return self
                .pull_single_stream_fallback(
                    &probe_acc,
                    &config.drive_id,
                    config.is_team_drive,
                    config.control.as_deref(),
                    config.plan.calibrate,
                    callbacks.on_progress,
                )
                .await;
        };

        let calibrate = config.plan.calibrate;
        let runtime = Arc::new(ShardedPullRuntime::new(
            self.hub.clone(),
            active_pool,
            shards,
            effective_initial,
            lo,
            config,
            ShardedPullCallbacks {
                on_progress: Arc::new(callbacks.on_progress),
                on_calibration_log: Arc::new(callbacks.on_calibration_log),
            },
        ));

        let mut drop_guard = ShardedPullDropGuard::new(runtime.clone());
        let pull_started = Instant::now();
        for idx in 0..effective_initial {
            runtime.spawn_worker(idx);
        }

        let calibrator_state = Arc::new(Mutex::new(RampUpCalibrator::new_with_start(
            effective_initial,
            stream_cap,
        )));
        let supervisor_handle = if calibrate && stream_cap > effective_initial {
            Some(runtime.spawn_calibration_supervisor(calibrator_state.clone(), effective_initial))
        } else {
            None
        };

        runtime.drain_workers(supervisor_handle).await;
        drop_guard.disarm();
        runtime.finalize_pull_result(start_token, &calibrator_state, calibrate, pull_started)
    }
}

struct ShardedPullDropGuard {
    runtime: Option<Arc<ShardedPullRuntime>>,
}

impl ShardedPullDropGuard {
    fn new(runtime: Arc<ShardedPullRuntime>) -> Self {
        Self {
            runtime: Some(runtime),
        }
    }

    fn disarm(&mut self) {
        self.runtime = None;
    }
}

impl Drop for ShardedPullDropGuard {
    fn drop(&mut self) {
        if let Some(rt) = self.runtime.take() {
            rt.abort_all_tasks();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        recommended_workers_for_nodes, ShardedPullCallbacks, ShardedPullConfig,
        ShardedPullDropGuard, ShardedPullRuntime,
    };
    use crate::gdrive::tree::shard::PooledPullPlan;
    use crate::gdrive::{GoogleDriveHub, RampUpCalibrator};
    use crate::job_control::JobControl;
    use crate::models::PoolScheduleStrategy;
    use parking_lot::Mutex;
    use std::sync::Arc;
    use std::time::Duration;

    #[test]
    fn test_recommended_workers_for_nodes_boundaries() {
        assert_eq!(recommended_workers_for_nodes(-10), None);
        assert_eq!(recommended_workers_for_nodes(0), None);
        assert_eq!(recommended_workers_for_nodes(1), Some(8));
        assert_eq!(recommended_workers_for_nodes(19_999), Some(8));
        assert_eq!(recommended_workers_for_nodes(20_000), Some(12));
        assert_eq!(recommended_workers_for_nodes(99_999), Some(32));
        assert_eq!(recommended_workers_for_nodes(100_000), Some(32));
        assert_eq!(recommended_workers_for_nodes(299_999), Some(60));
        assert_eq!(recommended_workers_for_nodes(300_000), Some(120));
        assert_eq!(recommended_workers_for_nodes(599_999), Some(120));
        assert_eq!(recommended_workers_for_nodes(600_000), Some(160));
        assert_eq!(recommended_workers_for_nodes(1_199_999), Some(160));
        assert_eq!(recommended_workers_for_nodes(1_200_000), Some(200));
    }

    #[tokio::test]
    async fn dropping_paused_drain_workers_aborts_workers_and_supervisor() {
        let control = Arc::new(JobControl::new());
        control.pause();

        let runtime = Arc::new(ShardedPullRuntime::new(
            GoogleDriveHub::new("", 0.0).expect("hub"),
            Vec::new(),
            Vec::new(),
            2,
            0,
            ShardedPullConfig {
                pool_key: "pool-drop-test".to_string(),
                drive_id: "drive-drop-test".to_string(),
                is_team_drive: true,
                strategy: PoolScheduleStrategy::RoundRobin,
                plan: PooledPullPlan {
                    fixed_workers: 2,
                    max_streams: 4,
                    calibrate: true,
                },
                cooldown_base_secs: 60,
                control: Some(control),
            },
            ShardedPullCallbacks {
                on_progress: Arc::new(|_, _, _, _| {}),
                on_calibration_log: Arc::new(|_| {}),
            },
        ));
        let weak_runtime = Arc::downgrade(&runtime);

        // Run the guarded drain inside a timed-out future so drain_workers drains
        // self.handles into its local batch and awaits the paused workers before drop.
        let timed_out = tokio::time::timeout(Duration::from_millis(50), async move {
            let mut drop_guard = ShardedPullDropGuard::new(runtime.clone());
            for idx in 0..2 {
                runtime.spawn_worker(idx);
            }
            let calibrator_state = Arc::new(Mutex::new(RampUpCalibrator::new_with_start(2, 4)));
            let supervisor_handle = runtime.spawn_calibration_supervisor(calibrator_state, 2);

            runtime.drain_workers(Some(supervisor_handle)).await;
            drop_guard.disarm();
        })
        .await;
        assert!(
            timed_out.is_err(),
            "paused drain_workers should not complete before timeout"
        );

        // Once the future is dropped, ShardedPullDropGuard must abort both paused
        // workers and the calibration supervisor so all Arc<ShardedPullRuntime>
        // clones are released promptly.
        let deadline = tokio::time::Instant::now() + Duration::from_secs(1);
        while weak_runtime.strong_count() > 0 && tokio::time::Instant::now() < deadline {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert_eq!(
            weak_runtime.strong_count(),
            0,
            "paused workers and calibration supervisor should be aborted on drop"
        );
    }
}
