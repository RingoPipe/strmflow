mod dedupe;
mod emby_delete;
mod full_sync;
mod full_sync_exec;
mod health_monitor;
mod helpers;
mod incremental;
mod lifecycle;
mod locks;
mod logging;
pub mod media_migrate;
mod overlay;
mod pool;
mod task_apply;
mod tree_pull;
mod watch;

#[cfg(test)]
mod tests;

pub use crate::job_control::JobControl;
#[cfg(test)]
pub(crate) use crate::metadata_transfer::AdaptiveSlotLimiter;
pub use emby_delete::EmbyDeleteOutcome;
pub use full_sync::{
    cleanup_orphaned_strm_artifacts, collect_task_strm_roots, StrmArtifactCleanupReport,
};
pub use health_monitor::{HealthMonitor, HealthTransition, MountProbeStatus, WatchHealthSummary};
pub use helpers::CircuitBreakerScanRequirement;
#[allow(unused_imports)]
pub(crate) use helpers::{is_pure_attribute_touch, should_use_sync_rclone_barrier};
pub use helpers::{CircuitBreakerReason, CircuitBreakerTrigger};
pub use incremental::ReconcileOutcome;
pub use lifecycle::{ActiveJobGuard, ShutdownControlGuard};
#[allow(unused_imports)]
pub(crate) use locks::StrmDirLockGuard;
#[allow(unused_imports)]
pub(crate) use overlay::{ResolvedCloudChange, StagedTreeOverlay};
pub use watch::{
    clear_watch_renewal_throttle, prune_watch_renewal_throttles, reconcile_active_watch_channels,
    renew_drive_watch_channel, renew_drive_watch_channel_scheduled, renew_expiring_watch_channels,
    schedule_watch_reconciliation, should_renew_watch_channel, try_renew_drive_watch_channel,
    try_renew_drive_watch_channel_scheduled, WatchReconcileReport, WatchRenewalOutcome,
    WATCH_RECONCILE_CONCURRENCY, WATCH_RENEW_WINDOW_MS,
};

use crate::db::Database;
use crate::gdrive::GoogleDriveHub;
use crate::integrations::IntegrationDispatcher;
use crate::logging::{AsyncLogWriter, LogFilterReloader, LOG_WRITER_CHANNEL_CAPACITY};
use crate::models::*;
use lifecycle::ActiveJobsState;
use locks::StrmDirLockManager;
use logging::LoggingRuntimeState;
use parking_lot::{Mutex, RwLock};
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::{broadcast, Semaphore};

pub const DEFAULT_WORKFLOW_EXECUTION_CONCURRENCY: usize = 16;
pub const DEFAULT_BLOCKING_FS_CONCURRENCY: usize = 8;
pub const DEFAULT_BLOCKING_FS_INTERACTIVE_TIMEOUT: Duration = Duration::from_secs(12);
pub const DEFAULT_BLOCKING_FS_BULK_TIMEOUT: Duration = Duration::from_secs(60);
const MIN_BLOCKING_FS_TIMEOUT: Duration = Duration::from_millis(10);
pub(super) const INCREMENTAL_DELETE_WINDOW: Duration = Duration::from_secs(15 * 60);
pub(super) const INCREMENTAL_DELETE_WINDOW_MINS: u16 = 15;
pub(super) const MAX_SAMPLE_ACTIONS: usize = 100;
pub(super) const MAX_CONSECUTIVE_TOKEN_DEFERRALS: usize = 3;

/// Callback injected at startup (e.g. from `main.rs`) to forward internal engine events
/// (`drive_push_completed`, `task_completed`, `circuit_breaker_triggered`,
/// `pool_degraded`, `watch_renewal_failed`, `mount_dropped`) to the workflow
/// engine without introducing a compile-time dependency from `engine` to `workflow`.
pub type InternalEventSink = Arc<
    dyn Fn(SyncCoordinator, String, Option<String>, Option<String>, serde_json::Value)
        + Send
        + Sync,
>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShutdownReason {
    Terminate,
    UpdateRestart,
}

#[derive(Debug, Default)]
struct RuntimePolicyApplyState {
    last_full_seq: u64,
    last_log_level_seq: u64,
}

#[derive(Clone)]
pub struct SyncCoordinator {
    pub db: Database,
    pub gdrive: GoogleDriveHub,
    pub dispatcher: IntegrationDispatcher,
    pub openlist_limiters: Arc<crate::cloud_source::RateLimiterRegistry>,
    pub updater: Arc<crate::updater::UpdateManager>,
    pub log_tx: broadcast::Sender<RealtimeLogEvent>,
    pub log_ring: Arc<Mutex<VecDeque<RealtimeLogEvent>>>,
    log_seq: Arc<AtomicU64>,
    config_commit_seq: Arc<AtomicU64>,
    runtime_policy_apply_state: Arc<Mutex<RuntimePolicyApplyState>>,
    log_writer: AsyncLogWriter,
    logging_state: Arc<RwLock<LoggingRuntimeState>>,
    log_dir_warning_emitted: Arc<AtomicBool>,
    log_filter_reloader: Arc<Mutex<Option<LogFilterReloader>>>,
    log_level_override: Option<String>,
    block_default_log_dir: bool,
    pub started_at: Instant,
    drive_locks: Arc<Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>>,
    drive_maintenance_locks: Arc<Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>>,
    drive_incremental_locks: Arc<Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>>,
    consecutive_token_deferrals: Arc<Mutex<HashMap<String, (String, usize)>>>,
    strm_dir_locks: StrmDirLockManager,
    active_jobs: Arc<Mutex<ActiveJobsState>>,
    in_flight_approvals: Arc<Mutex<HashSet<String>>>,
    running_workflows: Arc<Mutex<HashSet<String>>>,
    workflow_semaphore: Arc<Semaphore>,
    blocking_fs_semaphore: Arc<Semaphore>,
    blocking_fs_interactive_timeout: Duration,
    blocking_fs_bulk_timeout: Duration,
    drain_notify: Arc<tokio::sync::Notify>,
    _default_shutdown_tx: Option<Arc<tokio::sync::watch::Sender<bool>>>,
    restart_shutdown_tx: Option<Arc<tokio::sync::watch::Sender<bool>>>,
    shutdown_reason: Arc<Mutex<ShutdownReason>>,
    shutdown_rx: tokio::sync::watch::Receiver<bool>,
    background_tasks: Arc<Mutex<tokio::task::JoinSet<()>>>,
    watch_reconcile_state: Arc<Mutex<watch::WatchReconcileLoopState>>,
    health_monitor: HealthMonitor,
    internal_event_sink: Option<InternalEventSink>,
    pub allowed_local_roots: Vec<PathBuf>,
    #[cfg(test)]
    test_post_token_check_notify: Arc<Mutex<Option<Arc<tokio::sync::Notify>>>>,
}

pub use crate::job_control::wait_for_shutdown;

impl crate::metrics::BackgroundPanicLogSink for SyncCoordinator {
    fn emit_background_panic_log(&self, pool: &'static str, message: &str) {
        self.emit_log(
            "ERROR",
            "BackgroundTask",
            format!("后台任务池 '{}' 发生 panic: {}", pool, message),
        );
    }
}

impl crate::path_confinement::LocalConfinementPolicy {
    pub fn from_coordinator(coord: &SyncCoordinator) -> Self {
        Self::new(
            coord.db.data_dir().map(std::path::Path::to_path_buf),
            coord.allowed_local_roots.clone(),
        )
    }
}

impl crate::path_confinement::MountSignFilePolicy {
    pub fn from_coordinator(coord: &SyncCoordinator) -> Self {
        Self::new(
            coord.db.data_dir().map(std::path::Path::to_path_buf),
            coord.db.raw_data_dir().map(std::path::Path::to_path_buf),
            coord.allowed_local_roots.clone(),
        )
    }
}

impl SyncCoordinator {
    pub fn new(db: Database, gdrive: GoogleDriveHub, dispatcher: IntegrationDispatcher) -> Self {
        let (log_tx, _) = broadcast::channel(512);
        let loaded_cfg = db.load_config().ok();
        #[cfg_attr(not(test), allow(unused_mut))]
        let mut initial_logging = loaded_cfg
            .as_ref()
            .map(|c| c.logging.clone())
            .unwrap_or_default();
        if let Some(cfg) = loaded_cfg.as_ref() {
            gdrive.set_list_delay_ms(cfg.google.list_delay_ms);
        }
        // Prevent parallel unit tests from contending on the shared workspace `./logs`
        // directory while preserving explicit TempDir log_dir configurations.
        #[cfg(test)]
        if initial_logging.log_dir == "./logs" {
            initial_logging.log_save_enabled = false;
        }
        let log_writer = AsyncLogWriter::spawn(LOG_WRITER_CHANNEL_CAPACITY);
        let (default_shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
        let health_monitor = HealthMonitor::new();
        let hook_monitor = health_monitor.clone();
        gdrive.set_pool_error_hook(Some(Arc::new(
            move |account_id, drive_id, kind, raw_err| {
                hook_monitor.enqueue_pool_error(health_monitor::PoolErrorSignal {
                    account_id,
                    drive_id,
                    kind,
                    raw_err,
                });
            },
        )));
        let coord = Self {
            db,
            gdrive,
            dispatcher,
            openlist_limiters: Arc::new(crate::cloud_source::RateLimiterRegistry::new()),
            updater: Arc::new(crate::updater::UpdateManager::new()),
            log_tx,
            log_ring: Arc::new(Mutex::new(VecDeque::with_capacity(600))),
            log_seq: Arc::new(AtomicU64::new(1)),
            config_commit_seq: Arc::new(AtomicU64::new(0)),
            runtime_policy_apply_state: Arc::new(Mutex::new(RuntimePolicyApplyState::default())),
            log_writer,
            logging_state: Arc::new(RwLock::new(LoggingRuntimeState {
                config: initial_logging,
                validated_log_dir: Err("uninitialized".to_string()),
            })),
            log_dir_warning_emitted: Arc::new(AtomicBool::new(false)),
            log_filter_reloader: Arc::new(Mutex::new(None)),
            log_level_override: None,
            block_default_log_dir: cfg!(test),
            started_at: Instant::now(),
            drive_locks: Arc::new(Mutex::new(HashMap::new())),
            drive_maintenance_locks: Arc::new(Mutex::new(HashMap::new())),
            drive_incremental_locks: Arc::new(Mutex::new(HashMap::new())),
            consecutive_token_deferrals: Arc::new(Mutex::new(HashMap::new())),
            strm_dir_locks: StrmDirLockManager::new(),
            active_jobs: Arc::new(Mutex::new(ActiveJobsState::default())),
            in_flight_approvals: Arc::new(Mutex::new(HashSet::new())),
            running_workflows: Arc::new(Mutex::new(HashSet::new())),
            workflow_semaphore: Arc::new(Semaphore::new(DEFAULT_WORKFLOW_EXECUTION_CONCURRENCY)),
            blocking_fs_semaphore: Arc::new(Semaphore::new(DEFAULT_BLOCKING_FS_CONCURRENCY)),
            blocking_fs_interactive_timeout: DEFAULT_BLOCKING_FS_INTERACTIVE_TIMEOUT,
            blocking_fs_bulk_timeout: DEFAULT_BLOCKING_FS_BULK_TIMEOUT,
            drain_notify: Arc::new(tokio::sync::Notify::new()),
            _default_shutdown_tx: Some(Arc::new(default_shutdown_tx)),
            restart_shutdown_tx: None,
            shutdown_reason: Arc::new(Mutex::new(ShutdownReason::Terminate)),
            shutdown_rx,
            background_tasks: Arc::new(Mutex::new(tokio::task::JoinSet::new())),
            watch_reconcile_state: Arc::new(Mutex::new(watch::WatchReconcileLoopState::default())),
            health_monitor,
            internal_event_sink: None,
            allowed_local_roots: Vec::new(),
            #[cfg(test)]
            test_post_token_check_notify: Arc::new(Mutex::new(None)),
        };
        coord.refresh_validated_log_dir();
        coord
    }

    pub fn gdrive_provider(&self) -> crate::cloud_source::GoogleDriveProvider {
        crate::cloud_source::GoogleDriveProvider::new(self.gdrive.clone())
    }

    pub fn openlist_provider(&self) -> crate::cloud_source::OpenListProvider {
        crate::cloud_source::OpenListProvider::new(
            self.dispatcher.clone(),
            Arc::clone(&self.openlist_limiters),
        )
    }

    #[cfg(any(test, debug_assertions))]
    pub fn with_updater(mut self, updater: crate::updater::UpdateManager) -> Self {
        updater.set_shutdown_rx(self.shutdown_rx.clone());
        self.updater = Arc::new(updater);
        self
    }

    pub fn next_config_commit_seq(&self) -> u64 {
        self.config_commit_seq
            .fetch_add(1, std::sync::atomic::Ordering::AcqRel)
            + 1
    }

    #[allow(clippy::too_many_arguments)]
    pub fn apply_committed_runtime_policies(
        &self,
        commit_seq: u64,
        prepared_gdrive: Option<crate::gdrive::PreparedGDriveReconfigure>,
        list_delay_ms: u64,
        block_private_outbound: bool,
        outbound_allowlist: &[String],
        mut logging: LoggingConfig,
        validated_log_dir: Result<PathBuf, String>,
    ) -> bool {
        let mut state = self.runtime_policy_apply_state.lock();
        if commit_seq <= state.last_full_seq {
            return false;
        }
        if let Some(prepared) = prepared_gdrive {
            self.gdrive.apply_reconfigured(prepared);
        }
        self.gdrive.set_list_delay_ms(list_delay_ms);
        self.dispatcher
            .update_outbound_policy(block_private_outbound, outbound_allowlist);
        if commit_seq <= state.last_log_level_seq {
            logging.log_level = self.logging_state.read().config.log_level.clone();
        } else {
            state.last_log_level_seq = commit_seq;
        }
        self.update_logging_config_with_validated(logging, validated_log_dir);
        state.last_full_seq = commit_seq;
        true
    }

    pub fn apply_committed_log_level(&self, commit_seq: u64, new_level: String) -> bool {
        let mut state = self.runtime_policy_apply_state.lock();
        if commit_seq <= state.last_log_level_seq {
            return false;
        }
        self.update_log_level_only(new_level);
        state.last_log_level_seq = commit_seq;
        true
    }

    pub fn with_shutdown_rx(mut self, shutdown_rx: tokio::sync::watch::Receiver<bool>) -> Self {
        self._default_shutdown_tx = None;
        self.dispatcher.set_shutdown_rx(shutdown_rx.clone());
        self.updater.set_shutdown_rx(shutdown_rx.clone());
        self.shutdown_rx = shutdown_rx;
        self
    }

    pub fn with_shutdown_tx(mut self, shutdown_tx: tokio::sync::watch::Sender<bool>) -> Self {
        self.restart_shutdown_tx = Some(Arc::new(shutdown_tx));
        self
    }

    #[cfg(test)]
    pub(crate) fn set_test_post_token_check_notify(&self, notify: Arc<tokio::sync::Notify>) {
        *self.test_post_token_check_notify.lock() = Some(notify);
    }

    pub fn request_graceful_shutdown(&self) {
        if let Some(tx) = &self.restart_shutdown_tx {
            let _ = tx.send(true);
        }
    }

    pub fn request_update_restart(&self) {
        *self.shutdown_reason.lock() = ShutdownReason::UpdateRestart;
        self.request_graceful_shutdown();
    }

    pub fn shutdown_reason(&self) -> ShutdownReason {
        *self.shutdown_reason.lock()
    }

    pub fn shutdown_rx(&self) -> tokio::sync::watch::Receiver<bool> {
        self.shutdown_rx.clone()
    }

    pub fn is_shutting_down(&self) -> bool {
        *self.shutdown_rx.borrow()
    }

    pub fn spawn_background_task<F>(&self, fut: F) -> bool
    where
        F: std::future::Future<Output = ()> + Send + 'static,
    {
        let mut tasks = self.background_tasks.lock();
        if self.is_shutting_down() {
            return false;
        }
        crate::metrics::reap_join_set_finished(&mut tasks, "background", Some(self));
        tasks.spawn(fut);
        true
    }

    pub fn with_internal_event_sink(mut self, sink: InternalEventSink) -> Self {
        self.internal_event_sink = Some(sink);
        self
    }

    pub(super) fn emit_internal_event(
        &self,
        event_type: &str,
        drive_id: Option<String>,
        task_id: Option<String>,
        payload: serde_json::Value,
    ) {
        if let Some(ref sink) = self.internal_event_sink {
            sink(
                self.clone(),
                event_type.to_string(),
                drive_id,
                task_id,
                payload,
            );
        }
    }

    pub fn with_allowed_local_roots(mut self, roots: Vec<PathBuf>) -> Self {
        self.allowed_local_roots = roots;
        self.refresh_validated_log_dir();
        self
    }

    #[allow(dead_code)]
    pub fn with_workflow_concurrency(mut self, max_concurrent: usize) -> Self {
        self.workflow_semaphore = Arc::new(Semaphore::new(max_concurrent.max(1)));
        self
    }

    pub fn workflow_semaphore(&self) -> Arc<Semaphore> {
        Arc::clone(&self.workflow_semaphore)
    }

    pub fn with_blocking_fs_semaphore(mut self, semaphore: Arc<Semaphore>) -> Self {
        self.blocking_fs_semaphore = semaphore;
        self
    }

    pub fn blocking_fs_semaphore(&self) -> Arc<Semaphore> {
        Arc::clone(&self.blocking_fs_semaphore)
    }

    pub fn blocking_fs_interactive_timeout(&self) -> Duration {
        self.blocking_fs_interactive_timeout
    }

    pub fn blocking_fs_bulk_timeout(&self) -> Duration {
        self.blocking_fs_bulk_timeout
    }

    #[doc(hidden)]
    pub fn with_blocking_fs_timeouts(mut self, interactive: Duration, bulk: Duration) -> Self {
        self.blocking_fs_interactive_timeout = interactive.max(MIN_BLOCKING_FS_TIMEOUT);
        self.blocking_fs_bulk_timeout = bulk.max(MIN_BLOCKING_FS_TIMEOUT);
        self
    }

    pub fn try_mark_workflow_running(&self, wf_id: &str) -> bool {
        self.running_workflows.lock().insert(wf_id.to_string())
    }

    pub fn unmark_workflow_running(&self, wf_id: &str) {
        self.running_workflows.lock().remove(wf_id);
        self.drain_notify.notify_waiters();
    }

    pub fn try_reserve_workflow_run(&self, wf_id: &str) -> Option<WorkflowRunGuard> {
        if self.running_workflows.lock().insert(wf_id.to_string()) {
            Some(WorkflowRunGuard {
                running_workflows: Arc::clone(&self.running_workflows),
                drain_notify: Arc::clone(&self.drain_notify),
                wf_id: wf_id.to_string(),
            })
        } else {
            None
        }
    }

    pub(crate) fn try_claim_pending_approval(
        &self,
        batch_id: &str,
    ) -> Option<InFlightApprovalGuard> {
        let mut active = self.in_flight_approvals.lock();
        if active.insert(batch_id.to_string()) {
            Some(InFlightApprovalGuard {
                set: Arc::clone(&self.in_flight_approvals),
                batch_id: batch_id.to_string(),
            })
        } else {
            None
        }
    }

    pub(super) fn consecutive_token_deferral_count(
        &self,
        drive_id: &str,
        base_token: &str,
    ) -> usize {
        let map = self.consecutive_token_deferrals.lock();
        match map.get(drive_id) {
            Some((tok, count)) if tok == base_token => *count,
            _ => 0,
        }
    }

    pub(super) fn record_token_deferral(&self, drive_id: &str, base_token: &str) -> usize {
        let mut map = self.consecutive_token_deferrals.lock();
        match map.get_mut(drive_id) {
            Some((tok, count)) if tok == base_token => {
                *count = count.saturating_add(1);
                *count
            }
            _ => {
                map.insert(drive_id.to_string(), (base_token.to_string(), 1));
                1
            }
        }
    }

    pub(super) fn clear_token_deferral(&self, drive_id: &str) {
        self.consecutive_token_deferrals.lock().remove(drive_id);
    }

    pub(super) async fn recent_task_delete_count(&self, task_id: &str) -> anyhow::Result<usize> {
        self.recent_task_delete_count_at(task_id, chrono::Utc::now().timestamp())
            .await
    }

    pub(super) async fn recent_task_delete_count_at(
        &self,
        task_id: &str,
        now_epoch_secs: i64,
    ) -> anyhow::Result<usize> {
        self.db
            .sum_recent_task_deletes_at(
                task_id,
                now_epoch_secs,
                INCREMENTAL_DELETE_WINDOW.as_secs() as i64,
            )
            .await
    }

    pub(super) async fn record_task_deletes(
        &self,
        task_id: &str,
        count: usize,
    ) -> anyhow::Result<()> {
        self.record_task_deletes_at(task_id, count, chrono::Utc::now().timestamp())
            .await
    }

    pub(super) async fn record_task_deletes_at(
        &self,
        task_id: &str,
        count: usize,
        now_epoch_secs: i64,
    ) -> anyhow::Result<()> {
        if count == 0 {
            return Ok(());
        }
        self.db
            .record_task_delete_event_at(
                task_id,
                count,
                now_epoch_secs,
                INCREMENTAL_DELETE_WINDOW.as_secs() as i64,
            )
            .await
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApprovalBatchInFlightError {
    pub batch_id: String,
}

impl ApprovalBatchInFlightError {
    pub fn new(batch_id: impl Into<String>) -> Self {
        Self {
            batch_id: batch_id.into(),
        }
    }
}

impl std::fmt::Display for ApprovalBatchInFlightError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "待审批批次 '{}' 正在处理中", self.batch_id)
    }
}

impl std::error::Error for ApprovalBatchInFlightError {}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApprovalBatchNotFoundError {
    pub batch_id: String,
}

impl ApprovalBatchNotFoundError {
    pub fn new(batch_id: impl Into<String>) -> Self {
        Self {
            batch_id: batch_id.into(),
        }
    }
}

impl std::fmt::Display for ApprovalBatchNotFoundError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "待审批批次 '{}' 不存在", self.batch_id)
    }
}

impl std::error::Error for ApprovalBatchNotFoundError {}

pub(crate) struct InFlightApprovalGuard {
    set: Arc<Mutex<HashSet<String>>>,
    batch_id: String,
}

impl Drop for InFlightApprovalGuard {
    fn drop(&mut self) {
        self.set.lock().remove(&self.batch_id);
    }
}

pub struct WorkflowRunGuard {
    running_workflows: Arc<Mutex<HashSet<String>>>,
    drain_notify: Arc<tokio::sync::Notify>,
    wf_id: String,
}

impl Drop for WorkflowRunGuard {
    fn drop(&mut self) {
        self.running_workflows.lock().remove(&self.wf_id);
        self.drain_notify.notify_waiters();
    }
}
