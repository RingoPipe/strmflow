use super::ShardedPullRuntime;
use crate::gdrive::tree::shard::{ShardSplitCtx, TimeShard};
use crate::models::CloudNode;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

struct ActiveWorkerGuard(Arc<AtomicUsize>, Arc<tokio::sync::Notify>);
impl Drop for ActiveWorkerGuard {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
        self.1.notify_waiters();
    }
}

impl ShardedPullRuntime {
    pub(in crate::gdrive::tree) fn spawn_worker(self: &Arc<Self>, worker_idx: usize) {
        let rt = self.clone();
        let jh = tokio::spawn(async move {
            rt.run_worker_loop(worker_idx).await;
        });
        self.register_worker_handle(jh);
    }

    async fn run_worker_loop(self: Arc<Self>, worker_idx: usize) {
        let split_ctx = ShardSplitCtx {
            queue: self.queue.clone(),
            active_workers: self.active_workers.clone(),
            target_workers: self.target_workers.clone(),
            lo_hint: self.lo_hint,
        };
        let shard_progress = {
            let cb = self.progress_cb.clone();
            let tw = self.target_workers.clone();
            let cf = self.calibrating_flag.clone();
            move |p: usize, n: usize| {
                cb(p, n, tw.load(Ordering::Relaxed), cf.load(Ordering::Relaxed));
            }
        };

        while let Some(shard) = self.pop_next_shard(worker_idx).await {
            let _worker_guard = ActiveWorkerGuard(self.active_workers.clone(), self.notify.clone());
            if !self
                .execute_shard_with_failover(&shard, &split_ctx, &shard_progress)
                .await
            {
                break;
            }
        }
    }

    async fn pop_next_shard(&self, worker_idx: usize) -> Option<TimeShard> {
        loop {
            if self.is_stopping() {
                return None;
            }
            // Graceful scale-down: workers above target_workers exit cleanly between shards
            if worker_idx >= self.target_workers.load(Ordering::SeqCst) {
                return None;
            }
            if let Some(ref c) = self.control {
                if c.wait_if_paused_or_cancelled().await {
                    self.signal_cancelled();
                    return None;
                }
            }
            let popped = {
                let mut ql = self.queue.lock();
                if let Some(s) = ql.pop_front() {
                    self.active_workers.fetch_add(1, Ordering::SeqCst);
                    Some(s)
                } else {
                    None
                }
            };
            if popped.is_some() {
                return popped;
            }
            if self.active_workers.load(Ordering::SeqCst) == 0 {
                self.signal_done();
                return None;
            }
            let _ = tokio::time::timeout(Duration::from_millis(200), self.notify.notified()).await;
        }
    }

    pub(super) fn merge_shard_results(
        &self,
        batch: Vec<CloudNode>,
        split_subs: Option<Vec<TimeShard>>,
    ) {
        {
            let mut map = self.collected.lock();
            for n in batch {
                map.insert(n.id.clone(), n);
            }
        }
        if let Some(subs) = split_subs {
            {
                let mut ql = self.queue.lock();
                for sub in subs {
                    ql.push_back(sub);
                }
            }
            self.notify.notify_waiters();
        }
    }
}
