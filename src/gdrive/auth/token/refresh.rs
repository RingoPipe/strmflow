use super::super::oauth::extract_sanitized_oauth_error_code;
use super::state::{token_ttl_from_response, CachedToken};
use crate::gdrive::auth::GdriveAuthClient;
use crate::gdrive::http::{read_bounded_bytes, BoundedBodyError, MAX_OAUTH_TOKEN_RESPONSE_BYTES};
use crate::gdrive::{AbortReason, ControlledTokenOutcome, RequestAbortCtx};
use crate::models::GoogleAccount;
use anyhow::{anyhow, bail, Result};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, Instant};

enum TokenExchangeResponse {
    Response(reqwest::Response),
    Aborted(AbortReason),
}

impl GdriveAuthClient<'_> {
    async fn send_token_exchange_request(
        &self,
        client: &reqwest::Client,
        acc: &GoogleAccount,
        abort_ctx: Option<RequestAbortCtx<'_>>,
    ) -> Result<TokenExchangeResponse> {
        if acc.is_service_account() {
            let req_fut = self.exchange_sa_jwt_token(client, acc);
            if let Some(ctx) = abort_ctx.filter(|c| c.is_active()) {
                tokio::select! {
                    biased;
                    reason = ctx.wait_aborted() => Ok(TokenExchangeResponse::Aborted(reason)),
                    res = req_fut => Ok(TokenExchangeResponse::Response(res?)),
                }
            } else {
                Ok(TokenExchangeResponse::Response(req_fut.await?))
            }
        } else {
            let req_fut = self.refresh_oauth_token(client, acc);
            if let Some(ctx) = abort_ctx.filter(|c| c.is_active()) {
                tokio::select! {
                    biased;
                    reason = ctx.wait_aborted() => Ok(TokenExchangeResponse::Aborted(reason)),
                    res = req_fut => Ok(TokenExchangeResponse::Response(res?)),
                }
            } else {
                Ok(TokenExchangeResponse::Response(req_fut.await?))
            }
        }
    }

    pub(super) async fn refresh_access_token_controlled(
        &self,
        acc: &GoogleAccount,
        force_refresh: bool,
        fingerprint: [u8; 32],
        prev_generation: Option<u64>,
        abort_ctx: Option<RequestAbortCtx<'_>>,
    ) -> Result<ControlledTokenOutcome> {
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
        let rotated = {
            let tokens = self.inner.tokens.read();
            match tokens.get(&acc.id) {
                Some(tok) if !tok.matches_fingerprint(fingerprint) => true,
                Some(tok) => {
                    let fresh = tok.is_fresh(Instant::now());
                    let refreshed_by_peer = if force_refresh {
                        prev_generation.is_none_or(|prev| tok.generation > prev)
                    } else {
                        true
                    };
                    if fresh && refreshed_by_peer {
                        return Ok(ControlledTokenOutcome::Token(tok.access_token.clone()));
                    }
                    false
                }
                None => false,
            }
        };
        if rotated {
            self.inner.tokens.write().remove(&acc.id);
            self.inner.sa_signing_keys.write().remove(&acc.id);
            self.clear_auth_backoff(&acc.id);
        }

        if let Some(reason) = self.check_auth_backoff_locked(&acc.id, abort_ctx).await? {
            return Ok(ControlledTokenOutcome::Aborted(reason));
        }

        let client = self.inner.get_client();
        let resp = match self
            .send_token_exchange_request(&client, acc, abort_ctx)
            .await?
        {
            TokenExchangeResponse::Response(resp) => resp,
            TokenExchangeResponse::Aborted(reason) => {
                return Ok(ControlledTokenOutcome::Aborted(reason));
            }
        };

        let status = resp.status();
        let retry_after = if status == reqwest::StatusCode::TOO_MANY_REQUESTS {
            self.inner.parse_retry_after_headers(resp.headers())
        } else {
            None
        };
        let bytes = match read_bounded_bytes(resp, MAX_OAUTH_TOKEN_RESPONSE_BYTES, abort_ctx).await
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
            if matches!(
                status,
                reqwest::StatusCode::BAD_REQUEST | reqwest::StatusCode::UNAUTHORIZED
            ) {
                self.inner.tokens.write().remove(&acc.id);
            }
            self.record_auth_failure_backoff(&acc.id, status, retry_after);
            let oauth_error = extract_sanitized_oauth_error_code(&body);
            tracing::warn!(
                account_id = %acc.id,
                status = status.as_u16(),
                retry_after_secs = retry_after.map(|d| d.as_secs()),
                oauth_error = oauth_error.as_deref().unwrap_or("unknown"),
                "OAuth2 token refresh returned non-success status"
            );
            bail!("OAuth2 令牌刷新失败 (HTTP {})", status.as_u16());
        }

        let (token, ttl) = parse_token_response(&bytes)?;
        let generation = self
            .inner
            .token_generation
            .fetch_add(1, Ordering::AcqRel)
            .saturating_add(1);
        self.clear_auth_backoff(&acc.id);
        self.inner.tokens.write().insert(
            acc.id.clone(),
            CachedToken::new_with_metadata(
                token.clone(),
                Instant::now(),
                ttl,
                Some(fingerprint),
                generation,
            ),
        );
        Ok(ControlledTokenOutcome::Token(token))
    }
}

fn parse_token_response(bytes: &[u8]) -> Result<(String, Duration)> {
    let val: serde_json::Value = serde_json::from_slice(bytes)?;
    let token = val
        .get("access_token")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| anyhow!("OAuth2 响应缺少 access_token"))?
        .to_string();
    let ttl = token_ttl_from_response(&val);
    Ok((token, ttl))
}
