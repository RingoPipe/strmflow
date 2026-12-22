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
                    self.done_flag.store(true, Ordering::SeqCst);
                    self.done_notify.notify_waiters();
                    break;
                }
                continue;
            }
            for jh in batch {
                let _ = jh.await;
            }
            if self.active_workers.load(Ordering::SeqCst) == 0 && self.queue.lock().is_empty() {
                self.done_flag.store(true, Ordering::SeqCst);
                self.done_notify.notify_waiters();
                break;
            }
        }

        if let Some(sup) = supervisor_handle {
            self.done_flag.store(true, Ordering::SeqCst);
            self.done_notify.notify_waiters();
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
            || self
                .control
                .as_deref()
                .map(|c| c.is_cancelled())
                .unwrap_or(false)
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
