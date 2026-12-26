use super::super::notifications::EmbyMediaNotifyCard;
use super::super::IntegrationDispatcher;
use super::emby_batch::{flush_pending_emby_batches, EmbyAggregateKey, PendingEmbyBatch};
use crate::models::{AppConfig, DownstreamChangeEvent, SyncExecutionStats};
use parking_lot::{Mutex, RwLock};
use reqwest::Client;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{mpsc, watch};

pub(super) const NOTIFY_QUEUE_CAPACITY: usize = 512;
pub(super) const MAX_PENDING_EMBY_BATCHES: usize = 256;
pub(super) const AGGREGATOR_MAX_WAIT: Duration = Duration::from_secs(45);
pub(super) const MAX_CONCURRENT_EMBY_BATCH_ENRICHMENTS: usize = 4;
pub(super) const MAX_EXTRA_ENRICHMENT_IDS: usize = 16;

pub struct DeferredEmbyBatchInput {
    pub cfg: AppConfig,
    pub proxy_client: Client,
    pub card: EmbyMediaNotifyCard,
    pub payload: serde_json::Value,
    pub uploaded_image: Option<(Vec<u8>, &'static str)>,
    pub db: Option<crate::db::Database>,
    pub blocking_fs_semaphore: Option<Arc<tokio::sync::Semaphore>>,
    pub local_cover_timeout: Option<Duration>,
    pub server_id_hint: Option<String>,
}

pub(crate) enum QueuedNotifyJob {
    Generic {
        cfg: AppConfig,
        proxy_client: Client,
        category: String,
        title: String,
        content: String,
    },
    Sync {
        cfg: AppConfig,
        proxy_client: Client,
        category: String,
        title: String,
        stats: Box<SyncExecutionStats>,
        events: Vec<DownstreamChangeEvent>,
    },
    EmbyMedia {
        cfg: AppConfig,
        proxy_client: Client,
        card: Box<EmbyMediaNotifyCard>,
    },
}

pub(super) struct NotifyWorkerState {
    pub(super) queue_tx: Option<mpsc::Sender<QueuedNotifyJob>>,
    pub(super) worker_handle: Option<tokio::task::JoinHandle<()>>,
    pub(super) closed: bool,
}

pub(crate) struct NotifyRuntime {
    pub(super) worker: Mutex<NotifyWorkerState>,
    pub(super) queue_depth: Arc<AtomicUsize>,
    pub(super) queue_capacity: usize,
    pub(super) next_batch_seq: AtomicU64,
    pub(super) max_pending_emby_batches: AtomicUsize,
    pub(super) emby_batches: Arc<Mutex<HashMap<EmbyAggregateKey, PendingEmbyBatch>>>,
    pub(super) debounce_tasks: Mutex<tokio::task::JoinSet<()>>,
    pub(super) enrichment_semaphore: Arc<tokio::sync::Semaphore>,
    pub(super) flush_tx: watch::Sender<bool>,
    shutdown_rx: RwLock<watch::Receiver<bool>>,
    _default_shutdown_tx: Mutex<Option<watch::Sender<bool>>>,
}

impl Default for NotifyRuntime {
    fn default() -> Self {
        Self::new()
    }
}

impl NotifyRuntime {
    pub(crate) fn new() -> Self {
        Self::with_capacity_and_state(NOTIFY_QUEUE_CAPACITY, false)
    }

    pub(crate) fn new_closed() -> Self {
        Self::with_capacity_and_state(NOTIFY_QUEUE_CAPACITY, true)
    }

    #[cfg(test)]
    pub(crate) fn with_capacity(queue_capacity: usize) -> Self {
        Self::with_capacity_and_state(queue_capacity.max(1), false)
    }

    #[cfg(test)]
    pub(crate) fn set_max_pending_emby_batches(&self, max_batches: usize) {
        self.max_pending_emby_batches
            .store(max_batches.max(1), Ordering::Release);
    }

    fn with_capacity_and_state(queue_capacity: usize, closed: bool) -> Self {
        let (default_shutdown_tx, shutdown_rx) = watch::channel(false);
        let (flush_tx, _) = watch::channel(closed);
        Self {
            worker: Mutex::new(NotifyWorkerState {
                queue_tx: None,
                worker_handle: None,
                closed,
            }),
            queue_depth: Arc::new(AtomicUsize::new(0)),
            queue_capacity,
            next_batch_seq: AtomicU64::new(1),
            max_pending_emby_batches: AtomicUsize::new(MAX_PENDING_EMBY_BATCHES),
            emby_batches: Arc::new(Mutex::new(HashMap::new())),
            debounce_tasks: Mutex::new(tokio::task::JoinSet::new()),
            enrichment_semaphore: Arc::new(tokio::sync::Semaphore::new(
                MAX_CONCURRENT_EMBY_BATCH_ENRICHMENTS,
            )),
            flush_tx,
            shutdown_rx: RwLock::new(shutdown_rx),
            _default_shutdown_tx: Mutex::new(Some(default_shutdown_tx)),
        }
    }

    pub(crate) fn set_shutdown_rx(&self, shutdown_rx: watch::Receiver<bool>) {
        *self.shutdown_rx.write() = shutdown_rx;
        *self._default_shutdown_tx.lock() = None;
    }

    pub(crate) fn shutdown_rx(&self) -> watch::Receiver<bool> {
        self.shutdown_rx.read().clone()
    }

    pub(crate) fn is_shutting_down(&self) -> bool {
        *self.shutdown_rx.read().borrow() || *self.flush_tx.borrow()
    }

    pub(crate) fn is_closed(&self) -> bool {
        self.worker.lock().closed
    }

    pub(crate) async fn shutdown_drain(
        &self,
        dispatcher: &IntegrationDispatcher,
        timeout: Duration,
    ) -> bool {
        let deadline = tokio::time::Instant::now() + timeout;

        // Wake any sleeping debounce timers and flush buffered batches before closing queue_tx.
        self.flush_tx.send_replace(true);
        flush_pending_emby_batches(dispatcher);

        let mut pending_timers = std::mem::take(&mut *self.debounce_tasks.lock());
        let timers_drained = crate::metrics::drain_join_set(
            &mut pending_timers,
            deadline.saturating_duration_since(tokio::time::Instant::now()),
            "notify_debounce",
            None,
        )
        .await;

        flush_pending_emby_batches(dispatcher);

        // Close the queue and drop the sender so the worker drains remaining jobs and exits.
        let worker_handle = {
            let mut state = self.worker.lock();
            state.closed = true;
            drop(state.queue_tx.take());
            state.worker_handle.take()
        };

        let worker_drained = match worker_handle {
            None => true,
            Some(mut handle) => {
                let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
                match tokio::time::timeout(remaining, &mut handle).await {
                    Ok(res) => {
                        crate::metrics::record_join_result("notify_worker", res, None);
                        true
                    }
                    Err(_) => {
                        tracing::warn!(
                            "Timed out waiting for notification worker to drain; aborting worker"
                        );
                        handle.abort();
                        let res = handle.await;
                        crate::metrics::record_join_result("notify_worker", res, None);
                        self.queue_depth.store(0, Ordering::Release);
                        crate::metrics::set_notify_queue_depth(0);
                        false
                    }
                }
            }
        };

        timers_drained && worker_drained
    }
}
