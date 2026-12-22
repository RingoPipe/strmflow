use super::http::{read_bounded_bytes, BoundedBodyError, MAX_GDRIVE_JSON_RESPONSE_BYTES};
use super::{
    AbortReason, AuthBackoffState, CachedSigningKey, CachedToken, ControlledTokenOutcome, HubInner,
    RequestAbortCtx, DEFAULT_TOKEN_TTL_SECS, TOKEN_EXPIRY_SAFETY_MARGIN_SECS,
};
use crate::models::GoogleAccount;
use anyhow::{anyhow, bail, Context, Result};
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine as _;
use chrono::Utc;
use rsa::pkcs1v15::SigningKey;
use rsa::pkcs8::DecodePrivateKey;
use rsa::signature::{SignatureEncoding, Signer};
use rsa::RsaPrivateKey;
use serde::Deserialize;
use serde_json::json;
use sha2::{Digest, Sha256};
use std::sync::Arc;
use std::time::{Duration, Instant};

const DEFAULT_AUTH_429_BACKOFF_MS: u64 = 5_000;
const DEFAULT_AUTH_5XX_BACKOFF_MS: u64 = 200;

#[derive(Debug, Clone, Deserialize)]
pub struct ParsedServiceAccountJson {
    #[serde(default)]
    pub client_email: String,
    #[serde(default)]
    pub private_key: String,
    #[serde(default)]
    pub project_id: String,
    #[serde(default)]
    pub token_uri: String,
    #[serde(default)]
    pub client_id: String,
}

fn sign_service_account_jwt_with_key(
    signing_key: &SigningKey<Sha256>,
    email: &str,
    scope: &str,
    aud: &str,
    now_unix: i64,
) -> Result<String> {
    let header = URL_SAFE_NO_PAD.encode(r#"{"alg":"RS256","typ":"JWT"}"#);
    let claims = json!({
        "iss": email,
        "scope": scope,
        "aud": aud,
        "iat": now_unix,
        "exp": now_unix + 3600,
    });
    let payload = URL_SAFE_NO_PAD.encode(serde_json::to_vec(&claims)?);
    let signing_input = format!("{}.{}", header, payload);
    let sig = signing_key.sign(signing_input.as_bytes());
    let sig_b64 = URL_SAFE_NO_PAD.encode(sig.to_bytes());
    Ok(format!("{}.{}", signing_input, sig_b64))
}

/// Pure-Rust RS256 JWT builder for Google Service Accounts (PKCS#8 PEM).
pub fn sign_service_account_jwt(acc: &GoogleAccount, now_unix: i64) -> Result<String> {
    let email = acc.email.trim();
    let pk_pem = acc.sa_private_key.trim();
    if email.is_empty() || pk_pem.is_empty() {
        bail!("Service Account 缺少 client_email 或 private_key");
    }
    let private_key = RsaPrivateKey::from_pkcs8_pem(pk_pem)
        .context("解析 Service Account PKCS#8 私钥失败，请检查 private_key 格式")?;
    let signing_key = SigningKey::<Sha256>::new(private_key);

    let scope = if acc.read_only_lock {
        "https://www.googleapis.com/auth/drive.readonly"
    } else {
        "https://www.googleapis.com/auth/drive"
    };
    let aud = acc.effective_token_uri();

    sign_service_account_jwt_with_key(&signing_key, email, scope, aud, now_unix)
}

/// Parses one JSON object, a JSON array, or multiple concatenated SA JSON objects.
pub fn parse_service_account_jsons(raw: &str) -> Result<Vec<ParsedServiceAccountJson>> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        bail!("未提供 Service Account JSON 内容");
    }
    let mut results = Vec::new();
    let stream = serde_json::Deserializer::from_str(trimmed).into_iter::<serde_json::Value>();
    for item in stream {
        let val = item.context("Service Account JSON 格式无效")?;
        match val {
            serde_json::Value::Array(arr) => {
                for elem in arr {
                    let parsed: ParsedServiceAccountJson =
                        serde_json::from_value(elem).context("SA 数组条目结构无效")?;
                    if !parsed.client_email.trim().is_empty()
                        && !parsed.private_key.trim().is_empty()
                    {
                        results.push(parsed);
                    }
                }
            }
            serde_json::Value::Object(_) => {
                let parsed: ParsedServiceAccountJson =
                    serde_json::from_value(val).context("SA JSON 字段缺失")?;
                if !parsed.client_email.trim().is_empty() && !parsed.private_key.trim().is_empty() {
                    results.push(parsed);
                }
            }
            _ => {}
        }
    }
    if results.is_empty() {
        bail!("未在输入中解析出有效的 Service Account（需包含 client_email 与 private_key）");
    }
    Ok(results)
}

pub fn oauth_scope_for_mode(scope_mode: &str) -> &'static str {
    match scope_mode {
        "readwrite" => "https://www.googleapis.com/auth/drive",
        "gcp_sa_builder" => {
            "https://www.googleapis.com/auth/cloud-platform https://www.googleapis.com/auth/userinfo.email"
        }
        "org_group_admin" => {
            "https://www.googleapis.com/auth/admin.directory.group https://www.googleapis.com/auth/apps.groups.settings https://www.googleapis.com/auth/cloud-identity.groups https://www.googleapis.com/auth/userinfo.email"
        }
        "full_admin_all" => {
            "https://www.googleapis.com/auth/drive https://www.googleapis.com/auth/cloud-platform https://www.googleapis.com/auth/admin.directory.group https://www.googleapis.com/auth/apps.groups.settings https://www.googleapis.com/auth/cloud-identity.groups https://www.googleapis.com/auth/userinfo.email"
        }
        _ => "https://www.googleapis.com/auth/drive.readonly",
    }
}

/// Resolves final space-delimited Google OAuth2 scope string from either an explicit
/// `custom_scopes` list (used by composable re-authorization in Edit Account) or legacy `scope_mode`.
pub fn resolve_oauth_scopes(scope_mode: &str, custom_scopes: &[String]) -> String {
    let mut scopes: Vec<String> = Vec::new();
    for raw in custom_scopes {
        for tok in raw.split_whitespace() {
            let t = tok.trim();
            if t.is_empty() {
                continue;
            }
            if !scopes.iter().any(|s| s.eq_ignore_ascii_case(t)) {
                scopes.push(t.to_string());
            }
        }
    }
    if !scopes.is_empty() {
        const EMAIL_SCOPE: &str = "https://www.googleapis.com/auth/userinfo.email";
        if !scopes.iter().any(|s| s.eq_ignore_ascii_case(EMAIL_SCOPE)) {
            scopes.push(EMAIL_SCOPE.to_string());
        }
        return scopes.join(" ");
    }
    oauth_scope_for_mode(scope_mode).to_string()
}

/// Generates Google OAuth2 online authorization URL.
pub fn build_oauth_authorize_url(
    client_id: &str,
    redirect_uri: &str,
    scope_mode: &str,
    state_token: &str,
) -> Result<String> {
    build_oauth_authorize_url_with_options(
        client_id,
        redirect_uri,
        scope_mode,
        &[],
        "",
        state_token,
    )
}

/// Generates Google OAuth2 authorization URL with optional custom scopes and `login_hint`.
pub fn build_oauth_authorize_url_with_options(
    client_id: &str,
    redirect_uri: &str,
    scope_mode: &str,
    custom_scopes: &[String],
    login_hint: &str,
    state_token: &str,
) -> Result<String> {
    let scope = resolve_oauth_scopes(scope_mode, custom_scopes);
    let mut u = url::Url::parse("https://accounts.google.com/o/oauth2/v2/auth")?;
    {
        let mut qp = u.query_pairs_mut();
        qp.append_pair("client_id", client_id.trim())
            .append_pair("redirect_uri", redirect_uri.trim())
            .append_pair("response_type", "code")
            .append_pair("scope", &scope)
            .append_pair("access_type", "offline")
            .append_pair("prompt", "consent")
            .append_pair("state", state_token);
        if !login_hint.trim().is_empty() {
            qp.append_pair("login_hint", login_hint.trim());
        }
    }
    Ok(u.to_string())
}

fn token_ttl_from_response(val: &serde_json::Value) -> Duration {
    let expires_in = val.get("expires_in").and_then(|v| {
        v.as_u64()
            .or_else(|| v.as_str().and_then(|s| s.trim().parse::<u64>().ok()))
    });
    match expires_in {
        Some(secs) => {
            let clamped = secs.min(super::MAX_TOKEN_TTL_SECS);
            Duration::from_secs(clamped.saturating_sub(TOKEN_EXPIRY_SAFETY_MARGIN_SECS))
        }
        None => Duration::from_secs(DEFAULT_TOKEN_TTL_SECS),
    }
}

/// Borrowed authentication sub-client for OAuth2 / Service Account token management.
#[derive(Clone, Copy)]
pub struct GdriveAuthClient<'a> {
    pub(in crate::gdrive) inner: &'a HubInner,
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

    /// Exchanges OAuth2 authorization `code` for `(access_token, refresh_token, granted_scope)`
    pub async fn exchange_oauth_code(
        &self,
        client_id: &str,
        client_secret: &str,
        redirect_uri: &str,
        code: &str,
    ) -> Result<(String, String, String)> {
        let client = self.inner.get_client();
        let token_url = self.inner.oauth_url("/token");
        let resp = client
            .post(&token_url)
            .form(&[
                ("client_id", client_id.trim()),
                ("client_secret", client_secret.trim()),
                ("code", code.trim()),
                ("grant_type", "authorization_code"),
                ("redirect_uri", redirect_uri.trim()),
            ])
            .send()
            .await
            .context(
                "连接 Google OAuth2 令牌交换端点失败（若在国内网络请先在系统设置配置 Google 代理）",
            )?;

        let status = resp.status();
        let body = resp.text().await?;
        if !status.is_success() {
            tracing::warn!(
                status = status.as_u16(),
                body_snippet = %crate::outbound::truncate_body_for_log(&body, 256),
                "OAuth2 authorization code exchange returned non-success status"
            );
            let oauth_code = serde_json::from_str::<serde_json::Value>(&body)
                .ok()
                .and_then(|v| {
                    v.get("error")
                        .and_then(|e| e.as_str())
                        .map(|s| s.trim().to_string())
                })
                .filter(|s| !s.is_empty());
            match oauth_code {
                Some(code) => bail!(
                    "OAuth2 授权码换取令牌失败 (HTTP {}, 错误码 {})",
                    status.as_u16(),
                    code
                ),
                None => bail!("OAuth2 授权码换取令牌失败 (HTTP {})", status.as_u16()),
            }
        }
        let val: serde_json::Value = serde_json::from_str(&body)?;
        let access = val
            .get("access_token")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .to_string();
        let refresh = val
            .get("refresh_token")
            .and_then(|v| v.as_str())
            .ok_or_else(|| anyhow!("Google 未返回 refresh_token，请在授权页确保同意离线访问权限"))?
            .to_string();
        let granted_scope = val
            .get("scope")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .to_string();
        Ok((access, refresh, granted_scope))
    }

    fn resolve_sa_token_uri(&self, acc: &GoogleAccount) -> Result<String> {
        #[cfg(test)]
        let override_uri = self.inner.test_overrides.read().token_uri_override.clone();
        #[cfg(not(test))]
        let override_uri: Option<String> = None;

        if let Some(u) = override_uri {
            Ok(u)
        } else {
            Ok(crate::models::validate_google_token_uri(&acc.sa_token_uri)
                .map_err(|msg| anyhow!(msg))?
                .to_string())
        }
    }

    async fn build_sa_jwt_assertion(&self, acc: &GoogleAccount, token_uri: &str) -> Result<String> {
        let email = acc.email.trim().to_string();
        let pk_pem = acc.sa_private_key.trim().to_string();
        if email.is_empty() || pk_pem.is_empty() {
            bail!("Service Account 缺少 client_email 或 private_key");
        }
        let key_hash: [u8; 32] = Sha256::digest(pk_pem.as_bytes()).into();
        let cached_key = {
            let keys = self.inner.sa_signing_keys.read();
            keys.get(&acc.id)
                .filter(|k| k.key_hash == key_hash)
                .map(|k| k.signing_key.clone())
        };
        let scope = if acc.read_only_lock {
            "https://www.googleapis.com/auth/drive.readonly"
        } else {
            "https://www.googleapis.com/auth/drive"
        };
        let aud = token_uri.to_string();
        let now_unix = Utc::now().timestamp();

        let (assertion, newly_parsed_key) = tokio::task::spawn_blocking(
            move || -> Result<(String, Option<Arc<SigningKey<Sha256>>>)> {
                let (signing_key, newly_parsed) = if let Some(cached) = cached_key {
                    (cached, None)
                } else {
                    let private_key = RsaPrivateKey::from_pkcs8_pem(&pk_pem)
                        .context("解析 Service Account PKCS#8 私钥失败，请检查 private_key 格式")?;
                    let key = Arc::new(SigningKey::<Sha256>::new(private_key));
                    (key.clone(), Some(key))
                };
                let jwt =
                    sign_service_account_jwt_with_key(&signing_key, &email, scope, &aud, now_unix)?;
                Ok((jwt, newly_parsed))
            },
        )
        .await
        .context("Service Account JWT 签名任务执行失败")??;

        if let Some(signing_key) = newly_parsed_key {
            self.inner.sa_signing_keys.write().insert(
                acc.id.clone(),
                CachedSigningKey {
                    key_hash,
                    signing_key,
                },
            );
        }

        Ok(assertion)
    }

    async fn exchange_sa_jwt_token(
        &self,
        client: &reqwest::Client,
        acc: &GoogleAccount,
    ) -> Result<reqwest::Response> {
        let token_uri = self.resolve_sa_token_uri(acc)?;
        let assertion = self.build_sa_jwt_assertion(acc, &token_uri).await?;
        client
            .post(&token_uri)
            .form(&[
                ("grant_type", "urn:ietf:params:oauth:grant-type:jwt-bearer"),
                ("assertion", assertion.as_str()),
            ])
            .send()
            .await
            .context("连接 Google Service Account 令牌端点失败")
    }

    async fn refresh_oauth_token(
        &self,
        client: &reqwest::Client,
        acc: &GoogleAccount,
    ) -> Result<reqwest::Response> {
        #[cfg(test)]
        let oauth_token_uri = {
            let override_uri = self.inner.test_overrides.read().token_uri_override.clone();
            override_uri.unwrap_or_else(|| self.inner.oauth_url("/token"))
        };
        #[cfg(not(test))]
        let oauth_token_uri = self.inner.oauth_url("/token");

        client
            .post(&oauth_token_uri)
            .form(&[
                ("client_id", acc.client_id.as_str()),
                ("client_secret", acc.client_secret.as_str()),
                ("refresh_token", acc.refresh_token.as_str()),
                ("grant_type", "refresh_token"),
            ])
            .send()
            .await
            .context("连接 Google OAuth2 令牌端点失败")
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

    pub async fn fetch_account_email(&self, acc: &GoogleAccount) -> Result<String> {
        let about_url = self.inner.api_url("/drive/v3/about");
        match self
            .inner
            .get_json_with_retry(
                acc,
                &about_url,
                &[("fields", "user(emailAddress,displayName)".to_string())],
            )
            .await
        {
            Ok(val) => {
                let email = val
                    .pointer("/user/emailAddress")
                    .and_then(|v| v.as_str())
                    .unwrap_or_default()
                    .to_string();
                if !email.is_empty() {
                    return Ok(email);
                }
            }
            Err(e) => {
                if super::classify_error(&e.to_string()) == super::PoolErrorKind::RateLimited {
                    return Err(e);
                }
            }
        }
        // Fallback for non-Drive scopes (e.g. gcp_sa_builder / org_group_admin with userinfo.email)
        let userinfo_url = self.inner.api_url("/oauth2/v2/userinfo");
        let val = self
            .inner
            .get_json_with_retry(acc, &userinfo_url, &[])
            .await?;
        Ok(val
            .get("email")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .to_string())
    }
}
