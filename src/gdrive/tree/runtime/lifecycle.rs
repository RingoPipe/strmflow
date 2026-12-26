use super::ShardedPullRuntime;
use crate::gdrive::tree::PooledPullResult;
use crate::gdrive::RampUpCalibrator;
use crate::models::CloudNode;
use anyhow::Result;
use parking_lot::Mutex;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, Instant};

impl ShardedPullRuntime {
    pub(in crate::gdrive::tree) fn abort_all_tasks(&self) {
        self.signal_done();
        let handles: Vec<tokio::task::JoinHandle<()>> = self.handles.lock().drain(..).collect();
        for jh in handles {
            jh.abort();
        }
    }

    pub(in crate::gdrive) async fn drain_workers(
        &self,
        supervisor_handle: Option<tokio::task::JoinHandle<()>>,
    ) {
        loop {
            let batch: Vec<tokio::task::JoinHandle<()>> = self.handles.lock().drain(..).collect();
            if batch.is_empty() {
                if self.is_stopping() {
                    break;
                }
                let _ =
                    tokio::time::timeout(Duration::from_millis(100), self.done_notify.notified())
                        .await;
                let still_empty = self.handles.lock().is_empty();
                if still_empty
                    && self.active_workers.load(Ordering::SeqCst) == 0
                    && self.queue.lock().is_empty()
                {
                    self.signal_done();
                    break;
                }
                continue;
            }
            for jh in batch {
                let _ = jh.await;
            }
            if self.active_workers.load(Ordering::SeqCst) == 0 && self.queue.lock().is_empty() {
                self.signal_done();
                break;
            }
        }

        if let Some(sup) = supervisor_handle {
            self.signal_done();
            let _ = sup.await;
        }
        // Await any straggler worker handle spawned right before done_flag
        let leftovers: Vec<_> = self.handles.lock().drain(..).collect();
        for jh in leftovers {
            let _ = jh.await;
        }
    }

    pub(in crate::gdrive) fn finalize_pull_result(
        self: Arc<Self>,
        start_token: String,
        calibrator_state: &Mutex<RampUpCalibrator>,
        calibrate: bool,
        pull_started: Instant,
    ) -> Result<Option<PooledPullResult>> {
        if self.cancelled_flag.load(Ordering::Relaxed)
            || self.control.as_deref().is_some_and(|c| c.is_cancelled())
        {
            return Ok(None);
        }
        if let Some(err) = self.first_err.lock().take() {
            return Err(err);
        }

        let nodes: Vec<CloudNode> = std::mem::take(&mut *self.collected.lock())
            .into_values()
            .collect();
        let pull_elapsed = pull_started.elapsed().as_secs_f64();
        let (final_calibrated, calibration_finalized) = if calibrate {
            let (w, fin) = calibrator_state
                .lock()
                .finalize_calibration(nodes.len(), pull_elapsed);
            (Some(w), fin)
        } else {
            (None, true)
        };
        let used_workers =
            final_calibrated.unwrap_or_else(|| self.target_workers.load(Ordering::Relaxed));
        Ok(Some(PooledPullResult {
            start_token,
            nodes,
            used_workers,
            calibrated_workers: final_calibrated,
            calibration_finalized,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gdrive::tree::{PooledPullPlan, ShardedPullCallbacks, ShardedPullConfig};
    use crate::gdrive::GoogleDriveHub;
    use crate::models::PoolScheduleStrategy;

    #[tokio::test]
    async fn abort_all_tasks_marks_stopping_and_aborts_pending_handles() {
        let rt = ShardedPullRuntime::new(
            GoogleDriveHub::new("", 0.0).expect("hub"),
            Vec::new(),
            Vec::new(),
            1,
            0,
            ShardedPullConfig {
                pool_key: "pool-test".to_string(),
                drive_id: "drive-test".to_string(),
                is_team_drive: true,
                strategy: PoolScheduleStrategy::RoundRobin,
                plan: PooledPullPlan {
                    fixed_workers: 1,
                    max_streams: 1,
                    calibrate: false,
                },
                cooldown_base_secs: 60,
                control: None,
            },
            ShardedPullCallbacks {
                on_progress: Arc::new(|_, _, _, _| {}),
                on_calibration_log: Arc::new(|_| {}),
            },
        );

        let (tx, mut rx) = tokio::sync::oneshot::channel::<()>();
        let jh = tokio::spawn(async move {
            let _tx = tx;
            futures::future::pending::<()>().await;
        });
        rt.handles.lock().push(jh);

        rt.abort_all_tasks();

        assert!(rt.is_stopping());
        assert!(rt.handles.lock().is_empty());
        // Dropping the aborted task drops `tx`, closing the oneshot channel.
        let closed = tokio::time::timeout(Duration::from_secs(1), &mut rx).await;
        assert!(matches!(closed, Ok(Err(_))));
    }
}
