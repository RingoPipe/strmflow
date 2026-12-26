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
pub(crate) const MAX_SAFE_TIMER_BUDGET: Duration = Duration::from_secs(365 * 24 * 3600);

pub(crate) fn clamp_timer_budget(budget: Duration) -> Duration {
    budget.min(MAX_SAFE_TIMER_BUDGET)
}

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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ShutdownTeardownReport {
    pub(crate) scheduler_drained: bool,
    pub(crate) webhooks_drained: bool,
    pub(crate) background_tasks_drained: bool,
    pub(crate) coord_drained: bool,
    pub(crate) notify_drained: bool,
    pub(crate) log_writer_drained: bool,
    pub(crate) wal_checkpoint_ok: bool,
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) wal_checkpoint: Option<(i64, i64, i64)>,
}

#[cfg(test)]
mod tests {
    use super::{
        ShutdownBudgets, SHUTDOWN_DRAIN_TIMEOUT, SHUTDOWN_HTTP_DRAIN_CAP,
        SHUTDOWN_LOG_FLUSH_TIMEOUT, SHUTDOWN_WAL_CHECKPOINT_TIMEOUT,
    };
    use std::time::Duration;

    #[test]
    fn default_budgets_match_expected_constants_and_split() {
        let budgets = ShutdownBudgets::default();
        assert_eq!(budgets.total, SHUTDOWN_DRAIN_TIMEOUT);
        assert_eq!(budgets.http_drain_cap, SHUTDOWN_HTTP_DRAIN_CAP);
        assert_eq!(budgets.log_flush_timeout, SHUTDOWN_LOG_FLUSH_TIMEOUT);
        assert_eq!(
            budgets.wal_checkpoint_timeout,
            SHUTDOWN_WAL_CHECKPOINT_TIMEOUT
        );
        assert_eq!(budgets.finalization_reserve(), Duration::from_secs(6));
        assert_eq!(budgets.background_drain_budget(), Duration::from_secs(19));
    }

    #[test]
    fn finalization_reserve_and_background_budget_handle_boundaries_and_saturation() {
        // Reserve exceeding total clamps to total and leaves zero background budget.
        let oversubscribed = ShutdownBudgets {
            total: Duration::from_secs(4),
            http_drain_cap: Duration::from_secs(1),
            log_flush_timeout: Duration::from_secs(3),
            wal_checkpoint_timeout: Duration::from_secs(3),
        };
        assert_eq!(
            oversubscribed.finalization_reserve(),
            Duration::from_secs(4)
        );
        assert_eq!(oversubscribed.background_drain_budget(), Duration::ZERO);

        // Exact equality leaves zero background budget.
        let exact = ShutdownBudgets {
            total: Duration::from_secs(6),
            http_drain_cap: Duration::from_secs(1),
            log_flush_timeout: Duration::from_secs(2),
            wal_checkpoint_timeout: Duration::from_secs(4),
        };
        assert_eq!(exact.finalization_reserve(), Duration::from_secs(6));
        assert_eq!(exact.background_drain_budget(), Duration::ZERO);

        // Zero total clamps both reserve and background budget to zero.
        let zero_total = ShutdownBudgets {
            total: Duration::ZERO,
            http_drain_cap: Duration::from_secs(1),
            log_flush_timeout: Duration::from_secs(2),
            wal_checkpoint_timeout: Duration::from_secs(2),
        };
        assert_eq!(zero_total.finalization_reserve(), Duration::ZERO);
        assert_eq!(zero_total.background_drain_budget(), Duration::ZERO);

        // Zero reserve grants full total to background drain.
        let zero_reserve = ShutdownBudgets {
            total: Duration::from_secs(10),
            http_drain_cap: Duration::from_secs(2),
            log_flush_timeout: Duration::ZERO,
            wal_checkpoint_timeout: Duration::ZERO,
        };
        assert_eq!(zero_reserve.finalization_reserve(), Duration::ZERO);
        assert_eq!(
            zero_reserve.background_drain_budget(),
            Duration::from_secs(10)
        );

        // Saturating addition avoids overflow even at Duration::MAX.
        let max_overflow = ShutdownBudgets {
            total: Duration::from_secs(12),
            http_drain_cap: Duration::from_secs(1),
            log_flush_timeout: Duration::MAX,
            wal_checkpoint_timeout: Duration::MAX,
        };
        assert_eq!(max_overflow.finalization_reserve(), Duration::from_secs(12));
        assert_eq!(max_overflow.background_drain_budget(), Duration::ZERO);

        let all_max = ShutdownBudgets {
            total: Duration::MAX,
            http_drain_cap: Duration::from_secs(1),
            log_flush_timeout: Duration::MAX,
            wal_checkpoint_timeout: Duration::MAX,
        };
        assert_eq!(all_max.finalization_reserve(), Duration::MAX);
        assert_eq!(all_max.background_drain_budget(), Duration::ZERO);
    }
}
