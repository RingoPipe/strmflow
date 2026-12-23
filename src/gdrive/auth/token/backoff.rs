use super::state::AuthBackoffState;
use crate::gdrive::auth::GdriveAuthClient;
use crate::gdrive::{AbortReason, RequestAbortCtx};
use anyhow::{bail, Result};
use std::time::{Duration, Instant};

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
            let now = Instant::now();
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
                .is_some_and(|cur| cur.until <= Instant::now())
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
        if status == reqwest::StatusCode::TOO_MANY_REQUESTS {
            let backoff = retry_after.filter(|d| !d.is_zero()).unwrap_or_else(|| {
                self.inner
                    .compute_backoff_duration(DEFAULT_AUTH_429_BACKOFF_MS)
            });
            if !backoff.is_zero() {
                self.inner.apply_retry_after_cooldown(account_id, backoff);
                if let Some(until) = Instant::now().checked_add(backoff) {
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
                if let Some(until) = Instant::now().checked_add(backoff) {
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
