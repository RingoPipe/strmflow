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
                    let dur = {
                        #[cfg(test)]
                        {
                            self.inner.test_rate_limit_cooldown().unwrap_or_else(|| {
                                let shift = st.consecutive_failures.saturating_sub(1).min(2);
                                let secs = (base * (1u64 << (shift * 2))).min(300);
                                Duration::from_secs(secs)
                            })
                        }
                        #[cfg(not(test))]
                        {
                            let shift = st.consecutive_failures.saturating_sub(1).min(2);
                            let secs = (base * (1u64 << (shift * 2))).min(300);
                            Duration::from_secs(secs)
                        }
                    };
                    extend_cooldown_until(st, now + dur);
                }
                PoolErrorKind::DailyQuota => {
                    extend_cooldown_until(st, now + Duration::from_secs(3600));
                }
                PoolErrorKind::DownloadQuota => {
                    extend_cooldown_until(st, now + Duration::from_secs(base * 2));
                }
                PoolErrorKind::AuthDead => {
                    st.dead_reason = Some(raw_err.chars().take(180).collect());
                }
                PoolErrorKind::DriveDenied => {
                    if !drive_id.is_empty() {
                        st.read_denied_drives.retain(|_, until| *until > now);
                        st.read_denied_drives
                            .insert(drive_id.to_string(), now + denial_ttl);
                    }
                }
                PoolErrorKind::WriteDenied => {
                    if !drive_id.is_empty() {
                        st.write_denied_drives.retain(|_, until| *until > now);
                        st.write_denied_drives
                            .insert(drive_id.to_string(), now + denial_ttl);
                    }
                }
                PoolErrorKind::NotFound => {}
                PoolErrorKind::Transient => {
                    if st.consecutive_failures >= 3 {
                        extend_cooldown_until(st, now + Duration::from_secs(30));
                    }
                }
                PoolErrorKind::Fatal => {}
            }
        }
        if kind == PoolErrorKind::AuthDead {
            self.inner.tokens.write().remove(account_id);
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
