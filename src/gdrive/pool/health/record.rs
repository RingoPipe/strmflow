use super::super::{GdrivePoolClient, PoolErrorKind};
use super::cooldown::extend_cooldown_until;
use std::time::Duration;

impl GdrivePoolClient<'_> {
    pub fn record_pool_error(
        &self,
        account_id: &str,
        drive_id: &str,
        kind: PoolErrorKind,
        cooldown_base_secs: u64,
        raw_err: &str,
    ) {
        crate::metrics::record_gdrive_pool_error(kind.as_metric_label());
        {
            let denial_ttl = self.drive_denial_ttl();
            let now = self.inner.now();
            let mut pool = self.inner.pool.lock();
            let st = pool.health.entry(account_id.to_string()).or_default();
            let base = cooldown_base_secs.max(5);
            match kind {
                PoolErrorKind::RateLimited => {
                    let compute_default = || {
                        let shift = st.consecutive_failures.saturating_sub(1).min(2);
                        let secs = base.saturating_mul(1u64 << (shift * 2)).min(300);
                        Duration::from_secs(secs)
                    };
                    #[cfg(test)]
                    let dur = self
                        .inner
                        .test_rate_limit_cooldown()
                        .unwrap_or_else(compute_default);
                    #[cfg(not(test))]
                    let dur = compute_default();
                    if let Some(deadline) = now.checked_add(dur) {
                        extend_cooldown_until(st, deadline);
                    }
                }
                PoolErrorKind::DailyQuota => {
                    if let Some(deadline) = now.checked_add(Duration::from_secs(3600)) {
                        extend_cooldown_until(st, deadline);
                    }
                }
                PoolErrorKind::DownloadQuota => {
                    let dur = Duration::from_secs(base.saturating_mul(2).min(300));
                    if let Some(deadline) = now.checked_add(dur) {
                        extend_cooldown_until(st, deadline);
                    }
                }
                PoolErrorKind::AuthDead => {
                    st.dead_reason = Some(raw_err.chars().take(180).collect());
                }
                PoolErrorKind::DriveDenied => {
                    if !drive_id.is_empty() {
                        st.read_denied_drives.retain(|_, until| *until > now);
                        if let Some(deadline) = now.checked_add(denial_ttl) {
                            st.read_denied_drives.insert(drive_id.to_string(), deadline);
                        }
                    }
                }
                PoolErrorKind::WriteDenied => {
                    if !drive_id.is_empty() {
                        st.write_denied_drives.retain(|_, until| *until > now);
                        if let Some(deadline) = now.checked_add(denial_ttl) {
                            st.write_denied_drives
                                .insert(drive_id.to_string(), deadline);
                        }
                    }
                }
                PoolErrorKind::NotFound => {}
                PoolErrorKind::Transient => {
                    if st.consecutive_failures >= 3 {
                        if let Some(deadline) = now.checked_add(Duration::from_secs(30)) {
                            extend_cooldown_until(st, deadline);
                        }
                    }
                }
                PoolErrorKind::Fatal => {}
            }
        }
        if kind == PoolErrorKind::AuthDead {
            self.inner.tokens.write().remove(account_id);
            self.inner.sa_signing_keys.write().remove(account_id);
            self.inner.auth_backoffs.write().remove(account_id);
        }
        if matches!(kind, PoolErrorKind::AuthDead | PoolErrorKind::DailyQuota) {
            let hook = self.inner.pool_error_hook.read().clone();
            if let Some(hook) = hook {
                hook(
                    account_id.to_string(),
                    drive_id.to_string(),
                    kind,
                    raw_err.chars().take(180).collect(),
                );
            }
        }
    }
}
