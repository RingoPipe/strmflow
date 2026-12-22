use crate::integrations::http::{
    classify_reqwest_error, compute_backoff_delay, drain_and_discard, is_retryable_reqwest_error,
    is_retryable_status, join_url, read_bounded_text, resolve_retry_delay, send_measured_deferred,
    validate_target_url, CancelSignal, IntegrationOutcome, IntegrationTarget, RetryPolicy,
    MAX_CONTROL_RESPONSE_BYTES, MAX_DRAIN_BYTES,
};
use crate::integrations::IntegrationDispatcher;
use crate::outbound::truncate_body_for_log;
use anyhow::{anyhow, bail, Result};
use chrono::Utc;
use serde_json::Value;
use std::sync::Arc;
use std::time::{Duration, Instant};

const WECHAT_TOKEN_REFRESH_MARGIN_SECS: u64 = 300;
const WECHAT_TOKEN_DEFAULT_EXPIRES_IN_SECS: u64 = 7200;
pub(in crate::integrations) const WECHAT_TOKEN_CACHE_MAX_ENTRIES: usize = 64;
const WECHAT_TOKEN_TIMEOUT: Duration = Duration::from_secs(15);

#[derive(Clone, PartialEq, Eq, Hash)]
pub(in crate::integrations) struct WeChatTokenKey {
    pub(in crate::integrations) proxy: String,
    pub(in crate::integrations) corpid: String,
    pub(in crate::integrations) appsecret: String,
}

impl std::fmt::Debug for WeChatTokenKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WeChatTokenKey")
            .field("proxy", &self.proxy)
            .field("corpid", &self.corpid)
            .field("appsecret", &"[REDACTED]")
            .finish()
    }
}

#[derive(Clone)]
pub(in crate::integrations) struct CachedWeChatToken {
    pub(in crate::integrations) access_token: String,
    pub(in crate::integrations) expires_at: Instant,
}

impl std::fmt::Debug for CachedWeChatToken {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CachedWeChatToken")
            .field("access_token", &"[REDACTED]")
            .field("expires_at", &self.expires_at)
            .finish()
    }
}

fn get_wechat_token_lock(
    dispatcher: &IntegrationDispatcher,
    key: &WeChatTokenKey,
) -> Arc<tokio::sync::Mutex<()>> {
    let mut locks = dispatcher.wechat_token_locks.lock();
    if locks.len() >= WECHAT_TOKEN_CACHE_MAX_ENTRIES {
        locks.retain(|_, lock| Arc::strong_count(lock) > 1);
    }
    Arc::clone(
        locks
            .entry(key.clone())
            .or_insert_with(|| Arc::new(tokio::sync::Mutex::new(()))),
    )
}

fn read_cached_wechat_token(
    dispatcher: &IntegrationDispatcher,
    key: &WeChatTokenKey,
    failed_token: Option<&str>,
) -> Option<String> {
    let now = Instant::now();
    let guard = dispatcher.wechat_token_cache.read();
    guard.get(key).and_then(|entry| {
        if now < entry.expires_at && failed_token.is_none_or(|failed| entry.access_token != failed)
        {
            Some(entry.access_token.clone())
        } else {
            None
        }
    })
}

pub(in crate::integrations) fn invalidate_wechat_token(
    dispatcher: &IntegrationDispatcher,
    proxy: &str,
    corpid: &str,
    appsecret: &str,
    failed_token: &str,
) {
    let key = WeChatTokenKey {
        proxy: proxy.to_string(),
        corpid: corpid.to_string(),
        appsecret: appsecret.to_string(),
    };
    let mut guard = dispatcher.wechat_token_cache.write();
    if guard
        .get(&key)
        .is_some_and(|entry| entry.access_token == failed_token)
    {
        guard.remove(&key);
    }
}

pub(super) fn is_wechat_rate_limit_errcode(errcode: i64) -> bool {
    matches!(errcode, 45009 | 45033)
}

pub(super) fn is_wechat_token_expired_errcode(errcode: i64) -> bool {
    matches!(errcode, 40001 | 40014 | 42001)
}

pub(super) async fn get_wechat_access_token(
    dispatcher: &IntegrationDispatcher,
    proxy: &str,
    corpid: &str,
    appsecret: &str,
    failed_token: Option<&str>,
    policy: RetryPolicy,
    cancel: &mut CancelSignal<'_>,
) -> Result<String> {
    let key = WeChatTokenKey {
        proxy: proxy.to_string(),
        corpid: corpid.to_string(),
        appsecret: appsecret.to_string(),
    };
    let tok_url = join_url(proxy, "/cgi-bin/gettoken");
    validate_target_url(dispatcher, IntegrationTarget::Wechat, &tok_url)?;

    if let Some(token) = read_cached_wechat_token(dispatcher, &key, failed_token) {
        return Ok(token);
    }
    if cancel.is_cancelled() {
        bail!("企微推送已取消");
    }
    let key_lock = get_wechat_token_lock(dispatcher, &key);
    let _flight_guard = tokio::select! {
        biased;
        _ = cancel.cancelled() => bail!("企微推送已取消"),
        guard = key_lock.lock() => guard,
    };
    if let Some(token) = read_cached_wechat_token(dispatcher, &key, failed_token) {
        return Ok(token);
    }

    let max_attempts = policy.max_attempts.max(1);
    let mut access_token = None;
    let mut tok_val = Value::Null;

    for attempt in 1..=max_attempts {
        if cancel.is_cancelled() {
            bail!("企微推送已取消");
        }
        let tok_req = dispatcher
            .lan_client
            .get(&tok_url)
            .timeout(WECHAT_TOKEN_TIMEOUT)
            .query(&[("corpid", corpid), ("corpsecret", appsecret)]);
        let send_res = tokio::select! {
            biased;
            _ = cancel.cancelled() => bail!("企微推送已取消"),
            res = send_measured_deferred(IntegrationTarget::Wechat, tok_req) => res,
        };
        let (tok_resp, mut pending_metric) = match send_res {
            Ok(res) => res,
            Err(e) => {
                if attempt < max_attempts && is_retryable_reqwest_error(&e) {
                    let delay = compute_backoff_delay(policy, attempt);
                    if !cancel.sleep_cancellable(delay).await {
                        bail!("企微推送已取消");
                    }
                    continue;
                }
                return Err(anyhow!(
                    "获取企微 access_token 请求失败: {}",
                    e.without_url()
                ));
            }
        };
        let tok_status = tok_resp.status();
        if is_retryable_status(tok_status) && attempt < max_attempts {
            if let Some(delay) =
                resolve_retry_delay(policy, attempt, Some(tok_resp.headers()), Utc::now())
            {
                tokio::select! {
                    biased;
                    _ = cancel.cancelled() => bail!("企微推送已取消"),
                    _ = drain_and_discard(tok_resp, MAX_DRAIN_BYTES) => {}
                }
                if !cancel.sleep_cancellable(delay).await {
                    bail!("企微推送已取消");
                }
                continue;
            }
        }
        let tok_body = match read_bounded_text(tok_resp, MAX_CONTROL_RESPONSE_BYTES).await {
            Ok(text) => text,
            Err(e) => {
                if let Some(m) = pending_metric.take() {
                    m.record(classify_reqwest_error(&e));
                }
                return Err(anyhow!("读取企微 access_token 响应失败: {}", e));
            }
        };
        if !tok_status.is_success() {
            tracing::warn!(
                status = tok_status.as_u16(),
                body_snippet = %truncate_body_for_log(&tok_body, 256),
                "WeChat gettoken returned non-success status"
            );
            bail!("获取企微 access_token 失败 (HTTP {})", tok_status.as_u16());
        }
        let parsed_val: Value = match serde_json::from_str(&tok_body) {
            Ok(val) => val,
            Err(_) => {
                if let Some(m) = pending_metric.take() {
                    m.record(IntegrationOutcome::AppError);
                }
                tracing::warn!(
                    status = tok_status.as_u16(),
                    body_snippet = %truncate_body_for_log(&tok_body, 256),
                    "WeChat gettoken returned non-JSON response"
                );
                bail!("获取企微 access_token 失败 (HTTP {})", tok_status.as_u16());
            }
        };
        let tok_errcode = parsed_val.get("errcode").and_then(|v| v.as_i64());
        match parsed_val
            .get("access_token")
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
        {
            Some(token) => {
                if let Some(m) = pending_metric.take() {
                    m.record(IntegrationOutcome::Success);
                }
                access_token = Some(token.to_string());
                tok_val = parsed_val;
                break;
            }
            None => {
                if let Some(m) = pending_metric.take() {
                    m.record(IntegrationOutcome::AppError);
                }
                if tok_errcode.is_some_and(is_wechat_rate_limit_errcode) && attempt < max_attempts {
                    let delay = compute_backoff_delay(policy, attempt);
                    if !cancel.sleep_cancellable(delay).await {
                        bail!("企微推送已取消");
                    }
                    continue;
                }
                tracing::warn!(
                    status = tok_status.as_u16(),
                    errcode = ?tok_errcode,
                    body_snippet = %truncate_body_for_log(&tok_body, 256),
                    "WeChat gettoken response missing access_token"
                );
                match tok_errcode {
                    Some(code) => bail!(
                        "获取企微 access_token 失败 (HTTP {}, 错误码 {})",
                        tok_status.as_u16(),
                        code
                    ),
                    None => bail!("获取企微 access_token 失败 (HTTP {})", tok_status.as_u16()),
                }
            }
        }
    }

    let access_token = access_token.ok_or_else(|| anyhow!("获取企微 access_token 失败"))?;

    let expires_in_secs = tok_val
        .get("expires_in")
        .and_then(|v| v.as_u64())
        .unwrap_or(WECHAT_TOKEN_DEFAULT_EXPIRES_IN_SECS);
    let effective_ttl = expires_in_secs.saturating_sub(WECHAT_TOKEN_REFRESH_MARGIN_SECS);
    if effective_ttl > 0 {
        let now = Instant::now();
        let expires_at = now + Duration::from_secs(effective_ttl);
        let mut guard = dispatcher.wechat_token_cache.write();
        guard.retain(|_, entry| now < entry.expires_at);
        while !guard.contains_key(&key) && guard.len() >= WECHAT_TOKEN_CACHE_MAX_ENTRIES {
            let Some(oldest_key) = guard
                .iter()
                .min_by_key(|(_, entry)| entry.expires_at)
                .map(|(k, _)| k.clone())
            else {
                break;
            };
            guard.remove(&oldest_key);
        }
        guard.insert(
            key,
            CachedWeChatToken {
                access_token: access_token.clone(),
                expires_at,
            },
        );
    }

    Ok(access_token)
}
