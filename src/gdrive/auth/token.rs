use super::super::http::{read_bounded_bytes, BoundedBodyError, MAX_GDRIVE_JSON_RESPONSE_BYTES};
use super::super::{AbortReason, ControlledTokenOutcome, RequestAbortCtx};
use super::GdriveAuthClient;
use crate::models::GoogleAccount;
use anyhow::{anyhow, bail, Result};
use rsa::pkcs1v15::SigningKey;
use sha2::Sha256;
use std::sync::Arc;
use std::time::{Duration, Instant};

pub(in crate::gdrive) const DEFAULT_TOKEN_TTL_SECS: u64 = 2400;
pub(in crate::gdrive) const MAX_TOKEN_TTL_SECS: u64 = 86_400;
pub(in crate::gdrive) const TOKEN_EXPIRY_SAFETY_MARGIN_SECS: u64 = 120;

const DEFAULT_AUTH_429_BACKOFF_MS: u64 = 5_000;
const DEFAULT_AUTH_5XX_BACKOFF_MS: u64 = 200;

pub(in crate::gdrive) struct CachedSigningKey {
    pub(in crate::gdrive) key_hash: [u8; 32],
    pub(in crate::gdrive) signing_key: Arc<SigningKey<Sha256>>,
}

#[derive(Clone, Copy)]
pub(in crate::gdrive) struct AuthBackoffState {
    pub(in crate::gdrive) until: Instant,
    pub(in crate::gdrive) rate_limited: bool,
}

#[derive(Clone)]
pub(in crate::gdrive) struct CachedToken {
    pub(in crate::gdrive) access_token: String,
    pub(in crate::gdrive) obtained_at: Instant,
    pub(in crate::gdrive) expires_at: Instant,
}

impl CachedToken {
    pub(in crate::gdrive) fn new(
        access_token: String,
        obtained_at: Instant,
        ttl: Duration,
    ) -> Self {
        let expires_at = obtained_at
            .checked_add(ttl)
            .or_else(|| obtained_at.checked_add(Duration::from_secs(DEFAULT_TOKEN_TTL_SECS)))
            .unwrap_or(obtained_at);
        Self {
            access_token,
            obtained_at,
            expires_at,
        }
    }

    pub(in crate::gdrive) fn is_fresh(&self, now: Instant) -> bool {
        now < self.expires_at
    }
}

fn token_ttl_from_response(val: &serde_json::Value) -> Duration {
    let expires_in = val.get("expires_in").and_then(|v| {
        v.as_u64()
            .or_else(|| v.as_str().and_then(|s| s.trim().parse::<u64>().ok()))
    });
    match expires_in {
        Some(secs) => {
            let clamped = secs.min(MAX_TOKEN_TTL_SECS);
            Duration::from_secs(clamped.saturating_sub(TOKEN_EXPIRY_SAFETY_MARGIN_SECS))
        }
        None => Duration::from_secs(DEFAULT_TOKEN_TTL_SECS),
    }
}

impl GdriveAuthClient<'_> {
    /// Pre-seeds a cached OAuth access token for an account so integration tests can exercise
    /// Drive HTTP serialization, pagination, and retry paths without external OAuth signing.
    pub fn seed_access_token(&self, account_id: &str, access_token: &str) {
        self.inner.tokens.write().insert(
            account_id.to_string(),
            CachedToken::new(
                access_token.to_string(),
                Instant::now(),
                Duration::from_secs(DEFAULT_TOKEN_TTL_SECS),
            ),
        );
    }

    async fn check_auth_backoff_locked(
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

    pub async fn get_access_token(
        &self,
        acc: &GoogleAccount,
        force_refresh: bool,
    ) -> Result<String> {
        match self
            .get_access_token_controlled(acc, force_refresh, None)
            .await?
        {
            ControlledTokenOutcome::Token(token) => Ok(token),
            ControlledTokenOutcome::Aborted(_) => bail!("OAuth2 令牌刷新已取消"),
        }
    }

    pub(in crate::gdrive) async fn get_access_token_controlled(
        &self,
        acc: &GoogleAccount,
        force_refresh: bool,
        abort_ctx: Option<RequestAbortCtx<'_>>,
    ) -> Result<ControlledTokenOutcome> {
        if let Some(ctx) = abort_ctx {
            if let Some(reason) = ctx.check_aborted() {
                return Ok(ControlledTokenOutcome::Aborted(reason));
            }
        }
        let now = Instant::now();
        let prev_obtained_at = {
            let tokens = self.inner.tokens.read();
            if !force_refresh {
                if let Some(tok) = tokens.get(&acc.id) {
                    if tok.is_fresh(now) {
                        return Ok(ControlledTokenOutcome::Token(tok.access_token.clone()));
                    }
                }
            }
            tokens.get(&acc.id).map(|t| t.obtained_at)
        };
        Box::pin(self.refresh_access_token_controlled(
            acc,
            force_refresh,
            prev_obtained_at,
            abort_ctx,
        ))
        .await
    }

    async fn refresh_access_token_controlled(
        &self,
        acc: &GoogleAccount,
        force_refresh: bool,
        prev_obtained_at: Option<Instant>,
        abort_ctx: Option<RequestAbortCtx<'_>>,
    ) -> Result<ControlledTokenOutcome> {
        let before_lock = Instant::now();
        let lock = {
            let mut locks = self.inner.token_locks.lock();
            locks
                .entry(acc.id.clone())
                .or_insert_with(|| Arc::new(tokio::sync::Mutex::new(())))
                .clone()
        };

        let _refresh_guard = if let Some(ctx) = abort_ctx.filter(|c| c.is_active()) {
            tokio::select! {
                biased;
                reason = ctx.wait_aborted() => return Ok(ControlledTokenOutcome::Aborted(reason)),
                guard = lock.lock() => guard,
            }
        } else {
            lock.lock().await
        };
        if let Some(ctx) = abort_ctx {
            if let Some(reason) = ctx.check_aborted() {
                return Ok(ControlledTokenOutcome::Aborted(reason));
            }
        }
        {
            let tokens = self.inner.tokens.read();
            if let Some(tok) = tokens.get(&acc.id) {
                let fresh = tok.is_fresh(Instant::now());
                let refreshed_by_peer = if force_refresh {
                    tok.obtained_at > before_lock
                        || prev_obtained_at.is_none_or(|prev| tok.obtained_at > prev)
                } else {
                    true
                };
                if fresh && refreshed_by_peer {
                    return Ok(ControlledTokenOutcome::Token(tok.access_token.clone()));
                }
            }
        }

        if let Some(reason) = self.check_auth_backoff_locked(&acc.id, abort_ctx).await? {
            return Ok(ControlledTokenOutcome::Aborted(reason));
        }

        let client = self.inner.get_client();
        let resp = if acc.is_service_account() {
            let req_fut = self.exchange_sa_jwt_token(&client, acc);
            if let Some(ctx) = abort_ctx.filter(|c| c.is_active()) {
                tokio::select! {
                    biased;
                    reason = ctx.wait_aborted() => return Ok(ControlledTokenOutcome::Aborted(reason)),
                    res = req_fut => res?,
                }
            } else {
                req_fut.await?
            }
        } else {
            let req_fut = self.refresh_oauth_token(&client, acc);
            if let Some(ctx) = abort_ctx.filter(|c| c.is_active()) {
                tokio::select! {
                    biased;
                    reason = ctx.wait_aborted() => return Ok(ControlledTokenOutcome::Aborted(reason)),
                    res = req_fut => res?,
                }
            } else {
                req_fut.await?
            }
        };

        let status = resp.status();
        let retry_after = if status == reqwest::StatusCode::TOO_MANY_REQUESTS {
            self.inner.parse_retry_after_headers(resp.headers())
        } else {
            None
        };
        let bytes = match read_bounded_bytes(resp, MAX_GDRIVE_JSON_RESPONSE_BYTES, abort_ctx).await
        {
            Ok(b) => b,
            Err(BoundedBodyError::Aborted(reason)) => {
                return Ok(ControlledTokenOutcome::Aborted(reason));
            }
            Err(BoundedBodyError::TooLarge { max_bytes, actual }) => {
                bail!(
                    "OAuth2 令牌响应异常: {}",
                    BoundedBodyError::format_too_large(max_bytes, actual)
                );
            }
            Err(BoundedBodyError::Transport(e)) => {
                return Err(anyhow::Error::new(e).context("读取 OAuth2 令牌响应失败"));
            }
        };
        let body = String::from_utf8_lossy(&bytes);
        if !status.is_success() {
            if status == reqwest::StatusCode::TOO_MANY_REQUESTS {
                let backoff = retry_after.filter(|d| !d.is_zero()).unwrap_or_else(|| {
                    self.inner
                        .compute_backoff_duration(DEFAULT_AUTH_429_BACKOFF_MS)
                });
                if !backoff.is_zero() {
                    self.inner.apply_retry_after_cooldown(&acc.id, backoff);
                    if let Some(until) = Instant::now().checked_add(backoff) {
                        self.inner.auth_backoffs.write().insert(
                            acc.id.clone(),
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
                            acc.id.clone(),
                            AuthBackoffState {
                                until,
                                rate_limited: false,
                            },
                        );
                    }
                }
            }
            tracing::warn!(
                account_id = %acc.id,
                status = status.as_u16(),
                retry_after_secs = retry_after.map(|d| d.as_secs()),
                body_snippet = %crate::outbound::truncate_body_for_log(&body, 256),
                "OAuth2 token refresh returned non-success status"
            );
            bail!("OAuth2 令牌刷新失败 (HTTP {})", status.as_u16());
        }
        let val: serde_json::Value = serde_json::from_slice(&bytes)?;
        let token = val
            .get("access_token")
            .and_then(|v| v.as_str())
            .ok_or_else(|| anyhow!("OAuth2 响应缺少 access_token"))?
            .to_string();
        let ttl = token_ttl_from_response(&val);

        self.inner.auth_backoffs.write().remove(&acc.id);
        self.inner.tokens.write().insert(
            acc.id.clone(),
            CachedToken::new(token.clone(), Instant::now(), ttl),
        );
        Ok(ControlledTokenOutcome::Token(token))
    }
}
