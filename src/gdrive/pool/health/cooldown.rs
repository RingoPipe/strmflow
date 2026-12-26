use super::super::GdrivePoolClient;
use crate::gdrive::{AccountRuntimeState, HubInner};
use std::time::{Duration, Instant};

pub const DEFAULT_DRIVE_DENIAL_TTL: Duration = Duration::from_secs(15 * 60);

pub(super) fn extend_cooldown_until(st: &mut AccountRuntimeState, candidate: Instant) {
    st.cooldown_until = Some(match st.cooldown_until {
        Some(existing) => existing.max(candidate),
        None => candidate,
    });
}

impl HubInner {
    pub(in crate::gdrive) fn apply_retry_after_cooldown(
        &self,
        account_id: &str,
        retry_after: Duration,
    ) {
        if retry_after.is_zero() {
            return;
        }
        let Some(deadline) = self.now().checked_add(retry_after) else {
            return;
        };
        let mut pool = self.pool.lock();
        let st = pool.health.entry(account_id.to_string()).or_default();
        extend_cooldown_until(st, deadline);
    }
}

impl GdrivePoolClient<'_> {
    #[doc(hidden)]
    pub fn set_drive_denial_ttl(&self, ttl: Duration) {
        *self.inner.drive_denial_ttl.write() = ttl;
    }

    pub fn drive_denial_ttl(&self) -> Duration {
        *self.inner.drive_denial_ttl.read()
    }

    #[doc(hidden)]
    pub fn set_max_pool_cooldown_wait(&self, wait: Duration) {
        *self.inner.max_pool_cooldown_wait.write() = wait;
    }

    pub(in crate::gdrive) fn is_account_cooling(&self, account_id: &str) -> bool {
        let now = self.inner.now();
        self.inner
            .pool
            .lock()
            .health
            .get(account_id)
            .and_then(|s| s.cooldown_until)
            .is_some_and(|until| until > now)
    }

    pub(in crate::gdrive) fn clear_drive_denial(
        &self,
        account_id: &str,
        drive_id: &str,
        clear_write: bool,
    ) {
        if drive_id.is_empty() {
            return;
        }
        let mut pool = self.inner.pool.lock();
        if let Some(st) = pool.health.get_mut(account_id) {
            st.read_denied_drives.remove(drive_id);
            if clear_write {
                st.write_denied_drives.remove(drive_id);
            }
        }
    }
}
