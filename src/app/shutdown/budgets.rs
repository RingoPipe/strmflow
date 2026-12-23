use parking_lot::Mutex;
use std::sync::Arc;
use std::time::Duration;
use strmflow::db::Database;
use strmflow::engine::SyncCoordinator;
use tokio::time::Instant;

pub(crate) const SHUTDOWN_DRAIN_TIMEOUT: Duration = Duration::from_secs(25);
const SHUTDOWN_HTTP_DRAIN_CAP: Duration = Duration::from_secs(5);
const SHUTDOWN_LOG_FLUSH_TIMEOUT: Duration = Duration::from_secs(3);
const SHUTDOWN_WAL_CHECKPOINT_TIMEOUT: Duration = Duration::from_secs(3);
pub(crate) const SHUTDOWN_RUNTIME_TEARDOWN_BUFFER: Duration = Duration::from_secs(2);

#[derive(Debug, Clone, Copy)]
pub(crate) struct ShutdownBudgets {
    pub(crate) total: Duration,
    pub(crate) http_drain_cap: Duration,
    pub(crate) log_flush_timeout: Duration,
    pub(crate) wal_checkpoint_timeout: Duration,
}

impl Default for ShutdownBudgets {
    fn default() -> Self {
        Self {
            total: SHUTDOWN_DRAIN_TIMEOUT,
            http_drain_cap: SHUTDOWN_HTTP_DRAIN_CAP,
            log_flush_timeout: SHUTDOWN_LOG_FLUSH_TIMEOUT,
            wal_checkpoint_timeout: SHUTDOWN_WAL_CHECKPOINT_TIMEOUT,
        }
    }
}

impl ShutdownBudgets {
    pub(crate) fn finalization_reserve(&self) -> Duration {
        self.log_flush_timeout
            .saturating_add(self.wal_checkpoint_timeout)
            .min(self.total)
    }

    pub(crate) fn background_drain_budget(&self) -> Duration {
        self.total.saturating_sub(self.finalization_reserve())
    }
}

pub(crate) struct ShutdownTeardownContext {
    pub(crate) shutdown_tx: tokio::sync::watch::Sender<bool>,
    pub(crate) coord: SyncCoordinator,
    pub(crate) db: Database,
    pub(crate) scheduler_handle: tokio::task::JoinHandle<()>,
    pub(crate) webhook_tasks: Arc<Mutex<tokio::task::JoinSet<()>>>,
    pub(crate) shutdown_started_at: Option<Instant>,
    pub(crate) budgets: ShutdownBudgets,
}

#[cfg_attr(not(test), allow(dead_code))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ShutdownTeardownReport {
    pub(crate) scheduler_drained: bool,
    pub(crate) webhooks_drained: bool,
    pub(crate) background_tasks_drained: bool,
    pub(crate) coord_drained: bool,
    pub(crate) notify_drained: bool,
    pub(crate) log_writer_drained: bool,
    pub(crate) wal_checkpoint_ok: bool,
    pub(crate) wal_checkpoint: Option<(i64, i64, i64)>,
}
