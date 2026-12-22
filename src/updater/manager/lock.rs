use super::super::types::{UpdateApplyResult, UpdateCapability};
use super::UpdateManager;
use anyhow::Result;
use parking_lot::Mutex;
use std::time::{Duration, Instant};

pub(super) const DEFAULT_RESTART_LEASE: Duration = Duration::from_secs(120);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ApplyLockState {
    Idle,
    InFlight,
    RestartPending { expires_at: Instant },
}

pub(in crate::updater) struct ApplyFailure {
    pub(in crate::updater) capability: UpdateCapability,
    pub(in crate::updater) outcome: &'static str,
    pub(in crate::updater) err: anyhow::Error,
}

pub(in crate::updater) struct ApplyGuard<'a> {
    state: &'a Mutex<ApplyLockState>,
    armed: bool,
}

impl ApplyGuard<'_> {
    fn enter_restart_pending(mut self, now: Instant, lease: Duration) -> Instant {
        let expires_at = now + lease;
        let mut state = self.state.lock();
        *state = ApplyLockState::RestartPending { expires_at };
        self.armed = false;
        expires_at
    }
}

impl Drop for ApplyGuard<'_> {
    fn drop(&mut self) {
        if !self.armed {
            return;
        }
        let mut state = self.state.lock();
        if *state == ApplyLockState::InFlight {
            *state = ApplyLockState::Idle;
        }
    }
}

impl UpdateManager {
    fn now(&self) -> Instant {
        #[cfg(test)]
        {
            Self::now_with_offset(&self.test_clock_offset)
        }
        #[cfg(not(test))]
        {
            Instant::now()
        }
    }

    #[cfg(test)]
    pub(super) fn now_with_offset(test_clock_offset: &Mutex<Duration>) -> Instant {
        let offset = *test_clock_offset.lock();
        let base = Instant::now();
        if offset.is_zero() {
            base
        } else {
            base.checked_add(offset).unwrap_or(base)
        }
    }

    fn expire_stale_restart_lease(state: &mut ApplyLockState, now: Instant) -> bool {
        if let ApplyLockState::RestartPending { expires_at } = *state {
            if now >= expires_at {
                *state = ApplyLockState::Idle;
                return true;
            }
        }
        false
    }

    pub(in crate::updater) fn try_acquire_apply_guard(&self) -> Option<ApplyGuard<'_>> {
        let expired = {
            let mut state = self.apply_state.lock();
            let expired = Self::expire_stale_restart_lease(&mut state, self.now());
            if *state != ApplyLockState::Idle {
                return None;
            }
            *state = ApplyLockState::InFlight;
            expired
        };
        if expired {
            crate::metrics::record_updater_restart_lease_expiration();
            tracing::warn!(
                component = "updater",
                "Previous update restart lease expired without process exit; releasing update lock"
            );
        }
        Some(ApplyGuard {
            state: &self.apply_state,
            armed: true,
        })
    }

    #[cfg(test)]
    pub(in crate::updater) fn finish_apply(
        &self,
        guard: ApplyGuard<'_>,
        res: Result<UpdateApplyResult>,
    ) -> Result<UpdateApplyResult> {
        self.finish_apply_with_helper(guard, res, None)
    }

    #[cfg(test)]
    pub(in crate::updater) fn finish_apply_with_helper(
        &self,
        guard: ApplyGuard<'_>,
        res: Result<UpdateApplyResult>,
        helper_id: Option<String>,
    ) -> Result<UpdateApplyResult> {
        let mapped = res.map_err(|err| ApplyFailure {
            capability: UpdateCapability::NativeBinary,
            outcome: "error",
            err,
        });
        self.finish_apply_with_helper_timed(guard, mapped, helper_id, Instant::now())
    }

    pub(in crate::updater) fn finish_apply_with_helper_timed(
        &self,
        guard: ApplyGuard<'_>,
        res: std::result::Result<UpdateApplyResult, ApplyFailure>,
        helper_id: Option<String>,
        started: Instant,
    ) -> Result<UpdateApplyResult> {
        let elapsed = started.elapsed();
        match res {
            Ok(ok) => {
                let outcome = if ok.started { "started" } else { "noop" };
                let capability_label = ok.capability.as_metric_label();
                crate::metrics::record_updater_apply(capability_label, outcome, elapsed);
                tracing::info!(
                    component = "updater",
                    capability = capability_label,
                    outcome = outcome,
                    target_version = %ok.target_version,
                    will_restart = ok.will_restart,
                    duration_ms = elapsed.as_millis() as u64,
                    "Self-update apply completed"
                );
                if ok.will_restart {
                    let expires_at = guard.enter_restart_pending(self.now(), self.restart_lease);
                    if let Some(hid) = helper_id {
                        self.spawn_helper_exit_monitor(hid, expires_at);
                    }
                } else {
                    drop(guard);
                }
                *self.last_error.write() = None;
                Ok(ok)
            }
            Err(failure) => {
                let capability_label = failure.capability.as_metric_label();
                crate::metrics::record_updater_apply(capability_label, failure.outcome, elapsed);
                tracing::warn!(
                    component = "updater",
                    capability = capability_label,
                    outcome = failure.outcome,
                    duration_ms = elapsed.as_millis() as u64,
                    error = %failure.err,
                    "Self-update apply did not start"
                );
                drop(guard);
                *self.last_error.write() = Some(failure.err.to_string());
                Err(failure.err)
            }
        }
    }

    pub fn is_applying(&self) -> bool {
        let (applying, expired) = {
            let mut state = self.apply_state.lock();
            let expired = Self::expire_stale_restart_lease(&mut state, self.now());
            (*state != ApplyLockState::Idle, expired)
        };
        if expired {
            crate::metrics::record_updater_restart_lease_expiration();
            tracing::warn!(
                component = "updater",
                "Previous update restart lease expired without process exit; releasing update lock"
            );
        }
        applying
    }
}
