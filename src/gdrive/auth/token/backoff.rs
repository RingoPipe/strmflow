use super::state::AuthBackoffState;
use crate::gdrive::auth::GdriveAuthClient;
use crate::gdrive::{AbortReason, RequestAbortCtx};
use anyhow::{bail, Result};
use std::time::Duration;

const DEFAULT_AUTH_429_BACKOFF_MS: u64 = 5_000;
const DEFAULT_AUTH_5XX_BACKOFF_MS: u64 = 200;

impl GdriveAuthClient<'_> {
    pub(super) async fn check_auth_backoff_locked(
        &self,
        account_id: &str,
        abort_ctx: Option<RequestAbortCtx<'_>>,
    ) -> Result<Option<AbortReason>> {
        let active = {
            let mut backoffs = self.inner.auth_backoffs.write();
            let now = self.inner.now();
            match backoffs.get(account_id).copied() {
                Some(entry) if entry.until > now => Some((entry, entry.until - now)),
                Some(_) => {
                    backoffs.remove(account_id);
                    None
                }
                None => None,
            }
        };
        if let Some((entry, remaining)) = active {
            if entry.rate_limited {
                bail!("OAuth2 令牌刷新失败 (HTTP 429)");
            }
            if let Some(reason) = self.inner.sleep_retry_backoff(remaining, abort_ctx).await {
                return Ok(Some(reason));
            }
            let mut backoffs = self.inner.auth_backoffs.write();
            if backoffs
                .get(account_id)
                .is_some_and(|cur| cur.until <= self.inner.now())
            {
                backoffs.remove(account_id);
            }
        }
        Ok(None)
    }

    pub(super) fn record_auth_failure_backoff(
        &self,
        account_id: &str,
        status: reqwest::StatusCode,
        retry_after: Option<Duration>,
    ) {
        let now = self.inner.now();
        if status == reqwest::StatusCode::TOO_MANY_REQUESTS {
            let cap = self.inner.retry_after_cap();
            let backoff = retry_after
                .filter(|d| !d.is_zero())
                .map(|d| d.min(cap))
                .unwrap_or_else(|| {
                    self.inner
                        .compute_backoff_duration(DEFAULT_AUTH_429_BACKOFF_MS)
                });
            if !backoff.is_zero() {
                self.inner.apply_retry_after_cooldown(account_id, backoff);
                if let Some(until) = now.checked_add(backoff) {
                    self.inner.auth_backoffs.write().insert(
                        account_id.to_string(),
                        AuthBackoffState {
                            until,
                            rate_limited: true,
                        },
                    );
                }
            }
        } else if status.is_server_error() {
            let backoff = self
                .inner
                .compute_backoff_duration(DEFAULT_AUTH_5XX_BACKOFF_MS);
            if !backoff.is_zero() {
                if let Some(until) = now.checked_add(backoff) {
                    self.inner.auth_backoffs.write().insert(
                        account_id.to_string(),
                        AuthBackoffState {
                            until,
                            rate_limited: false,
                        },
                    );
                }
            }
        }
    }

    pub(super) fn clear_auth_backoff(&self, account_id: &str) {
        self.inner.auth_backoffs.write().remove(account_id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gdrive::GoogleDriveHub;
    use reqwest::StatusCode;
    use std::time::Instant;

    #[tokio::test]
    async fn test_auth_failure_backoff_429_5xx_400_and_clear() {
        let hub = GoogleDriveHub::new("", 50.0).unwrap();
        hub.set_retry_backoff_ms(10);
        let auth = hub.auth();

        // Non-429 / non-5xx statuses must not record an auth backoff entry.
        auth.record_auth_failure_backoff("acc-400", StatusCode::BAD_REQUEST, None);
        assert!(!hub.inner.auth_backoffs.read().contains_key("acc-400"));
        assert!(auth
            .check_auth_backoff_locked("acc-400", None)
            .await
            .unwrap()
            .is_none());

        // 5xx records a non-rate-limited backoff that sleeps briefly and clears upon expiry.
        auth.record_auth_failure_backoff("acc-503", StatusCode::SERVICE_UNAVAILABLE, None);
        assert!(hub
            .inner
            .auth_backoffs
            .read()
            .get("acc-503")
            .is_some_and(|st| !st.rate_limited));
        assert!(auth
            .check_auth_backoff_locked("acc-503", None)
            .await
            .unwrap()
            .is_none());
        assert!(!hub.inner.auth_backoffs.read().contains_key("acc-503"));

        // 429 records a rate-limited backoff, sets pool cooldown, and bails immediately on check.
        auth.record_auth_failure_backoff(
            "acc-429",
            StatusCode::TOO_MANY_REQUESTS,
            Some(Duration::from_secs(30)),
        );
        assert!(hub.pool().is_account_cooling("acc-429"));
        let err = auth
            .check_auth_backoff_locked("acc-429", None)
            .await
            .unwrap_err();
        assert!(err.to_string().contains("HTTP 429"));

        // Clearing removes the backoff so subsequent checks succeed.
        auth.clear_auth_backoff("acc-429");
        assert!(auth
            .check_auth_backoff_locked("acc-429", None)
            .await
            .unwrap()
            .is_none());

        // Zero Retry-After on 429 falls back to default backoff rather than skipping cooldown.
        auth.record_auth_failure_backoff(
            "acc-429-zero",
            StatusCode::TOO_MANY_REQUESTS,
            Some(Duration::ZERO),
        );
        assert!(hub
            .inner
            .auth_backoffs
            .read()
            .get("acc-429-zero")
            .is_some_and(|st| st.rate_limited));
        assert!(hub.pool().is_account_cooling("acc-429-zero"));

        // Expired backoff entries are cleaned up without sleeping or bailing.
        let past = Instant::now()
            .checked_sub(Duration::from_secs(1))
            .unwrap_or_else(Instant::now);
        hub.inner.auth_backoffs.write().insert(
            "acc-expired".to_string(),
            AuthBackoffState {
                until: past,
                rate_limited: true,
            },
        );
        assert!(auth
            .check_auth_backoff_locked("acc-expired", None)
            .await
            .unwrap()
            .is_none());
        assert!(!hub.inner.auth_backoffs.read().contains_key("acc-expired"));
    }

    #[tokio::test]
    async fn test_auth_5xx_backoff_aborts_when_cancelled() {
        let hub = GoogleDriveHub::new("", 50.0).unwrap();
        let ctrl = crate::job_control::JobControl::new();
        ctrl.cancel();
        let abort_ctx = RequestAbortCtx::from_control(Some(&ctrl));

        hub.inner.auth_backoffs.write().insert(
            "acc-cancel".to_string(),
            AuthBackoffState {
                until: Instant::now() + Duration::from_secs(30),
                rate_limited: false,
            },
        );
        let reason = hub
            .auth()
            .check_auth_backoff_locked("acc-cancel", Some(abort_ctx))
            .await
            .unwrap();
        assert_eq!(reason, Some(AbortReason::UserCancelled));
    }
}
