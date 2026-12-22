use crate::models::{DownstreamChangeEvent, SyncExecutionStats, WeChatChannelConfig};
use crate::outbound::truncate_body_for_log;
use anyhow::{anyhow, bail, Result};
use chrono::{Local, Utc};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use super::http::{
    classify_reqwest_error, compute_backoff_delay, drain_and_discard, is_retryable_reqwest_error,
    is_retryable_status, join_url, normalize_base_url, read_bounded_text, resolve_retry_delay,
    send_measured_deferred, validate_target_url, CancelSignal, IntegrationOutcome,
    IntegrationTarget, RetryPolicy, MAX_CONTROL_RESPONSE_BYTES, MAX_DRAIN_BYTES,
};
use super::notifications::{
    build_emby_header_parts, format_emby_rating, truncate_chars_with_ellipsis, EmbyMediaNotifyCard,
};
use super::telegram_fmt::{
    format_compact_stats, format_duration_compact, format_sync_folder_label,
    friendly_sync_mode_label,
};
use super::IntegrationDispatcher;

const WECHAT_TOKEN_REFRESH_MARGIN_SECS: u64 = 300;
const WECHAT_TOKEN_DEFAULT_EXPIRES_IN_SECS: u64 = 7200;
pub(super) const WECHAT_TOKEN_CACHE_MAX_ENTRIES: usize = 64;
const WECHAT_APP_SAFE_BYTES: usize = 1950;
const WECHAT_BOT_TEXT_SAFE_BYTES: usize = 1950;
const WECHAT_BOT_MD_SAFE_BYTES: usize = 3900;
const WECHAT_TOKEN_TIMEOUT: Duration = Duration::from_secs(15);
const WECHAT_SEND_TIMEOUT: Duration = Duration::from_secs(20);

#[derive(Clone, PartialEq, Eq, Hash)]
pub(super) struct WeChatTokenKey {
    pub(super) proxy: String,
    pub(super) corpid: String,
    pub(super) appsecret: String,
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
pub(super) struct CachedWeChatToken {
    pub(super) access_token: String,
    pub(super) expires_at: Instant,
}

impl std::fmt::Debug for CachedWeChatToken {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CachedWeChatToken")
            .field("access_token", &"[REDACTED]")
            .field("expires_at", &self.expires_at)
            .finish()
    }
}

#[derive(Debug, Clone)]
pub(super) enum WeChatPayload {
    Text(String),
    Markdown(String),
    News {
        title: String,
        description: String,
        url: String,
        picurl: String,
    },
}

fn split_utf8_by_bytes(raw: &str, max_bytes: usize) -> Vec<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return vec![String::new()];
    }
    if trimmed.len() <= max_bytes {
        return vec![trimmed.to_string()];
    }
    let mut chunks: Vec<String> = Vec::new();
    let mut cur = String::new();
    for line in trimmed.lines() {
        let add_len = if cur.is_empty() {
            line.len()
        } else {
            1 + line.len()
        };
        if !cur.is_empty() && cur.len() + add_len > max_bytes {
            chunks.push(cur);
            cur = String::new();
        }
        if line.len() > max_bytes {
            let mut rem = line;
            while !rem.is_empty() {
                if !cur.is_empty() {
                    chunks.push(cur);
                    cur = String::new();
                }
                let mut end = rem.len().min(max_bytes);
                while end > 0 && !rem.is_char_boundary(end) {
                    end -= 1;
                }
                if end == 0 {
                    end = rem
                        .chars()
                        .next()
                        .map(|c| c.len_utf8())
                        .unwrap_or(rem.len());
                }
                chunks.push(rem[..end].to_string());
                rem = &rem[end..];
            }
        } else {
            if !cur.is_empty() {
                cur.push('\n');
            }
            cur.push_str(line);
        }
    }
    if !cur.is_empty() {
        chunks.push(cur);
    }
    chunks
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

pub(super) fn invalidate_wechat_token(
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

fn is_wechat_rate_limit_errcode(errcode: i64) -> bool {
    matches!(errcode, 45009 | 45033)
}

fn is_wechat_token_expired_errcode(errcode: i64) -> bool {
    matches!(errcode, 40001 | 40014 | 42001)
}

async fn get_wechat_access_token(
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

fn truncate_utf8_bytes_with_ellipsis(text: &str, max_bytes: usize) -> String {
    let trimmed = text.trim();
    if trimmed.len() <= max_bytes {
        return trimmed.to_string();
    }
    if max_bytes <= 3 {
        return ".".repeat(max_bytes);
    }
    let budget = max_bytes - 3;
    let mut end = 0usize;
    for (idx, ch) in trimmed.char_indices() {
        let next = idx + ch.len_utf8();
        if next > budget {
            break;
        }
        end = next;
    }
    format!("{}...", &trimmed[..end])
}

fn build_wechat_body_chunks(
    payload: &WeChatPayload,
    is_bot: bool,
    touser: &str,
    agent_id: i64,
) -> Vec<Value> {
    match payload {
        WeChatPayload::Text(text) => {
            let limit = if is_bot {
                WECHAT_BOT_TEXT_SAFE_BYTES
            } else {
                WECHAT_APP_SAFE_BYTES
            };
            split_utf8_by_bytes(text, limit)
                .into_iter()
                .map(|chunk| {
                    if is_bot {
                        json!({ "msgtype": "text", "text": { "content": chunk } })
                    } else {
                        json!({
                            "touser": touser,
                            "msgtype": "text",
                            "agentid": agent_id,
                            "text": { "content": chunk }
                        })
                    }
                })
                .collect()
        }
        WeChatPayload::Markdown(md) => {
            let limit = if is_bot {
                WECHAT_BOT_MD_SAFE_BYTES
            } else {
                WECHAT_APP_SAFE_BYTES
            };
            split_utf8_by_bytes(md, limit)
                .into_iter()
                .map(|chunk| {
                    if is_bot {
                        json!({ "msgtype": "markdown", "markdown": { "content": chunk } })
                    } else {
                        json!({
                            "touser": touser,
                            "msgtype": "markdown",
                            "agentid": agent_id,
                            "markdown": { "content": chunk }
                        })
                    }
                })
                .collect()
        }
        WeChatPayload::News {
            title,
            description,
            url,
            picurl,
        } => {
            let mut article = json!({
                "title": truncate_utf8_bytes_with_ellipsis(title, 128),
                "description": truncate_utf8_bytes_with_ellipsis(description, 512),
                "url": if url.trim().is_empty() { "https://github.com/RingoPipe/strmflow" } else { url.trim() },
            });
            if !picurl.trim().is_empty() {
                article["picurl"] = json!(picurl.trim());
            }
            if is_bot {
                vec![json!({ "msgtype": "news", "news": { "articles": [article] } })]
            } else {
                vec![json!({
                    "touser": touser,
                    "msgtype": "news",
                    "agentid": agent_id,
                    "news": { "articles": [article] }
                })]
            }
        }
    }
}

pub(super) async fn send_wechat_payload(
    dispatcher: &IntegrationDispatcher,
    wc: &WeChatChannelConfig,
    payload: &WeChatPayload,
) -> Result<String> {
    send_wechat_payload_with_policy(dispatcher, wc, payload, RetryPolicy::outbound_default()).await
}

pub(super) async fn send_wechat_payload_with_policy(
    dispatcher: &IntegrationDispatcher,
    wc: &WeChatChannelConfig,
    payload: &WeChatPayload,
    policy: RetryPolicy,
) -> Result<String> {
    let mut cancel = CancelSignal::from_dispatcher(dispatcher, None);
    let proxy = if wc.proxy_url.trim().is_empty() {
        "https://qyapi.weixin.qq.com"
    } else {
        normalize_base_url(&wc.proxy_url)
    };
    if wc.mode == "webhook_bot" {
        if wc.bot_webhook_key.trim().is_empty() {
            bail!("未填写企业微信群机器人 Webhook Key");
        }
        let url = join_url(proxy, "/cgi-bin/webhook/send");
        if let Err(e) = validate_target_url(dispatcher, IntegrationTarget::Wechat, &url) {
            tracing::warn!(
                mode = "webhook_bot",
                error = %e,
                "WeChat webhook_bot target URL validation failed"
            );
            return Err(e);
        }
        let bodies = build_wechat_body_chunks(payload, true, "", 0);
        let max_attempts = policy.max_attempts.max(1);
        for body_json in bodies {
            let mut delivered = false;
            for attempt in 1..=max_attempts {
                if cancel.is_cancelled() {
                    bail!("企微推送已取消");
                }
                let req = dispatcher
                    .lan_client
                    .post(&url)
                    .timeout(WECHAT_SEND_TIMEOUT)
                    .query(&[("key", wc.bot_webhook_key.trim())])
                    .json(&body_json);
                let send_res = tokio::select! {
                    biased;
                    _ = cancel.cancelled() => bail!("企微推送已取消"),
                    res = send_measured_deferred(IntegrationTarget::Wechat, req) => res,
                };
                let (r, mut pending_metric) = match send_res {
                    Ok(res) => res,
                    Err(e) => {
                        if attempt < max_attempts && is_retryable_reqwest_error(&e) {
                            let delay = compute_backoff_delay(policy, attempt);
                            if !cancel.sleep_cancellable(delay).await {
                                bail!("企微推送已取消");
                            }
                            continue;
                        }
                        let safe_err = e.without_url();
                        tracing::warn!(
                            mode = "webhook_bot",
                            error = %safe_err,
                            "WeChat webhook_bot request failed"
                        );
                        return Err(anyhow!("企微机器人请求失败: {}", safe_err));
                    }
                };
                let status = r.status();
                if is_retryable_status(status) && attempt < max_attempts {
                    if let Some(delay) =
                        resolve_retry_delay(policy, attempt, Some(r.headers()), Utc::now())
                    {
                        tokio::select! {
                            biased;
                            _ = cancel.cancelled() => bail!("企微推送已取消"),
                            _ = drain_and_discard(r, MAX_DRAIN_BYTES) => {}
                        }
                        if !cancel.sleep_cancellable(delay).await {
                            bail!("企微推送已取消");
                        }
                        continue;
                    }
                }
                let body = match read_bounded_text(r, MAX_CONTROL_RESPONSE_BYTES).await {
                    Ok(text) => text,
                    Err(e) => {
                        if let Some(m) = pending_metric.take() {
                            m.record(classify_reqwest_error(&e));
                        }
                        let safe_err = e.without_url();
                        tracing::warn!(
                            mode = "webhook_bot",
                            status = status.as_u16(),
                            error = %safe_err,
                            "Failed to read WeChat webhook_bot response body"
                        );
                        return Err(anyhow!("读取企微机器人响应失败: {}", safe_err));
                    }
                };
                if !status.is_success() {
                    tracing::warn!(
                        mode = "webhook_bot",
                        status = status.as_u16(),
                        body_snippet = %truncate_body_for_log(&body, 256),
                        "WeChat webhook_bot returned non-success status"
                    );
                    bail!("企微机器人返回错误 (HTTP {})", status.as_u16());
                }
                let val: Value = match serde_json::from_str(&body) {
                    Ok(val) => val,
                    Err(e) => {
                        if let Some(m) = pending_metric.take() {
                            m.record(IntegrationOutcome::AppError);
                        }
                        tracing::warn!(
                            mode = "webhook_bot",
                            status = status.as_u16(),
                            error = %e,
                            body_snippet = %truncate_body_for_log(&body, 256),
                            "WeChat webhook_bot returned invalid JSON response"
                        );
                        bail!("企微机器人返回无效响应 (HTTP {})", status.as_u16());
                    }
                };
                let errcode = val.get("errcode").and_then(|v| v.as_i64()).unwrap_or(-1);
                if errcode == 0 {
                    if let Some(m) = pending_metric.take() {
                        m.record(IntegrationOutcome::Success);
                    }
                    delivered = true;
                    break;
                }
                if let Some(m) = pending_metric.take() {
                    m.record(IntegrationOutcome::AppError);
                }
                if is_wechat_rate_limit_errcode(errcode) && attempt < max_attempts {
                    let delay = compute_backoff_delay(policy, attempt);
                    if !cancel.sleep_cancellable(delay).await {
                        bail!("企微推送已取消");
                    }
                    continue;
                }
                tracing::warn!(
                    mode = "webhook_bot",
                    status = status.as_u16(),
                    errcode,
                    body_snippet = %truncate_body_for_log(&body, 256),
                    "WeChat webhook_bot returned API error"
                );
                bail!(
                    "企微机器人返回错误 (HTTP {}, 错误码 {})",
                    status.as_u16(),
                    errcode
                );
            }
            if !delivered {
                bail!("企微机器人返回错误");
            }
        }
        return Ok("企业微信群机器人推送成功".to_string());
    }

    let corpid = wc.corpid.trim();
    let appsecret = wc.appsecret.trim();
    if corpid.is_empty() || appsecret.is_empty() {
        bail!("未完整填写企业微信 CorpID 与 AppSecret");
    }
    let agent_id: i64 = wc.agentid.trim().parse().unwrap_or(1000002);
    let touser = if wc.touser.trim().is_empty() {
        "@all"
    } else {
        wc.touser.trim()
    };
    let send_url = join_url(proxy, "/cgi-bin/message/send");
    if let Err(e) = validate_target_url(dispatcher, IntegrationTarget::Wechat, &send_url) {
        tracing::warn!(
            mode = "app",
            error = %e,
            "WeChat app target URL validation failed"
        );
        return Err(e);
    }

    let bodies = build_wechat_body_chunks(payload, false, touser, agent_id);
    let max_attempts = policy.max_attempts.max(1);
    for body_json in bodies {
        let mut access_token = get_wechat_access_token(
            dispatcher,
            proxy,
            corpid,
            appsecret,
            None,
            policy,
            &mut cancel,
        )
        .await?;
        let mut token_refreshed = false;
        let mut transient_attempt = 0usize;
        loop {
            if cancel.is_cancelled() {
                bail!("企微推送已取消");
            }
            let send_req = dispatcher
                .lan_client
                .post(&send_url)
                .timeout(WECHAT_SEND_TIMEOUT)
                .query(&[("access_token", access_token.as_str())])
                .json(&body_json);
            let send_res = tokio::select! {
                biased;
                _ = cancel.cancelled() => bail!("企微推送已取消"),
                res = send_measured_deferred(IntegrationTarget::Wechat, send_req) => res,
            };
            let (send_resp, mut pending_metric) = match send_res {
                Ok(res) => res,
                Err(e) => {
                    transient_attempt += 1;
                    if transient_attempt < max_attempts && is_retryable_reqwest_error(&e) {
                        let delay = compute_backoff_delay(policy, transient_attempt);
                        if !cancel.sleep_cancellable(delay).await {
                            bail!("企微推送已取消");
                        }
                        continue;
                    }
                    let safe_err = e.without_url();
                    tracing::warn!(
                        mode = "app",
                        attempt = transient_attempt,
                        error = %safe_err,
                        "WeChat app message request failed"
                    );
                    return Err(anyhow!("企微消息请求失败: {}", safe_err));
                }
            };
            let send_status = send_resp.status();
            if is_retryable_status(send_status) {
                transient_attempt += 1;
                if transient_attempt < max_attempts {
                    if let Some(delay) = resolve_retry_delay(
                        policy,
                        transient_attempt,
                        Some(send_resp.headers()),
                        Utc::now(),
                    ) {
                        tokio::select! {
                            biased;
                            _ = cancel.cancelled() => bail!("企微推送已取消"),
                            _ = drain_and_discard(send_resp, MAX_DRAIN_BYTES) => {}
                        }
                        if !cancel.sleep_cancellable(delay).await {
                            bail!("企微推送已取消");
                        }
                        continue;
                    }
                }
            }
            let send_body = match read_bounded_text(send_resp, MAX_CONTROL_RESPONSE_BYTES).await {
                Ok(text) => text,
                Err(e) => {
                    if let Some(m) = pending_metric.take() {
                        m.record(classify_reqwest_error(&e));
                    }
                    let safe_err = e.without_url();
                    tracing::warn!(
                        mode = "app",
                        attempt = transient_attempt,
                        status = send_status.as_u16(),
                        error = %safe_err,
                        "Failed to read WeChat app message response body"
                    );
                    return Err(anyhow!("读取企微消息响应失败: {}", safe_err));
                }
            };
            if !send_status.is_success() {
                tracing::warn!(
                    mode = "app",
                    attempt = transient_attempt,
                    status = send_status.as_u16(),
                    body_snippet = %truncate_body_for_log(&send_body, 256),
                    "WeChat app message returned non-success status"
                );
                bail!("企微发送失败 (HTTP {})", send_status.as_u16());
            }
            let send_val: Value = match serde_json::from_str(&send_body) {
                Ok(val) => val,
                Err(e) => {
                    if let Some(m) = pending_metric.take() {
                        m.record(IntegrationOutcome::AppError);
                    }
                    tracing::warn!(
                        mode = "app",
                        attempt = transient_attempt,
                        status = send_status.as_u16(),
                        error = %e,
                        body_snippet = %truncate_body_for_log(&send_body, 256),
                        "WeChat app message returned invalid JSON response"
                    );
                    bail!("企微发送失败 (HTTP {})", send_status.as_u16());
                }
            };
            let errcode = send_val
                .get("errcode")
                .and_then(|v| v.as_i64())
                .unwrap_or(-1);
            if errcode == 0 {
                if let Some(m) = pending_metric.take() {
                    m.record(IntegrationOutcome::Success);
                }
                break;
            }
            if let Some(m) = pending_metric.take() {
                m.record(IntegrationOutcome::AppError);
            }
            if is_wechat_token_expired_errcode(errcode) {
                invalidate_wechat_token(dispatcher, proxy, corpid, appsecret, &access_token);
                if !token_refreshed {
                    token_refreshed = true;
                    access_token = get_wechat_access_token(
                        dispatcher,
                        proxy,
                        corpid,
                        appsecret,
                        Some(&access_token),
                        policy,
                        &mut cancel,
                    )
                    .await?;
                    continue;
                }
            } else if is_wechat_rate_limit_errcode(errcode) {
                transient_attempt += 1;
                if transient_attempt < max_attempts {
                    let delay = compute_backoff_delay(policy, transient_attempt);
                    if !cancel.sleep_cancellable(delay).await {
                        bail!("企微推送已取消");
                    }
                    continue;
                }
            }
            tracing::warn!(
                mode = "app",
                attempt = transient_attempt,
                status = send_status.as_u16(),
                errcode,
                body_snippet = %truncate_body_for_log(&send_body, 256),
                "WeChat app message returned API error"
            );
            bail!(
                "企微发送失败 (HTTP {}, 错误码 {})",
                send_status.as_u16(),
                errcode
            );
        }
    }

    Ok("企业微信应用消息推送成功".to_string())
}

pub(super) async fn send_wechat(
    dispatcher: &IntegrationDispatcher,
    wc: &WeChatChannelConfig,
    text: &str,
) -> Result<String> {
    send_wechat_payload(dispatcher, wc, &WeChatPayload::Text(text.to_string())).await
}

fn wechat_mode_kind(wc: &WeChatChannelConfig) -> &str {
    match wc.msg_type.trim().to_ascii_lowercase().as_str() {
        "text" => "text",
        "markdown" => "markdown",
        "news" => "news",
        _ => "auto",
    }
}

pub(super) fn build_wechat_sync_payload(
    wc: &WeChatChannelConfig,
    category: &str,
    stats: &SyncExecutionStats,
    events: &[DownstreamChangeEvent],
    plain_fallback: &str,
) -> WeChatPayload {
    let kind = wechat_mode_kind(wc);
    if kind == "text" {
        return WeChatPayload::Text(plain_fallback.to_string());
    }
    let is_realtime = category == "realtime_strm";
    let icon = if is_realtime { "⚡" } else { "📦" };
    let label = if is_realtime {
        "实时同步"
    } else {
        "同步完成"
    };
    let mode_cn = friendly_sync_mode_label(&stats.mode);
    let dur = format_duration_compact(stats.duration_ms);
    let stats_line = format_compact_stats(stats);
    let ts = Local::now().format("%Y-%m-%d %H:%M:%S").to_string();

    if kind == "news" {
        let desc = format!(
            "模式：{} · 耗时：{}\n统计：{}\n时间：{}",
            mode_cn, dur, stats_line, ts
        );
        return WeChatPayload::News {
            title: format!("{} {} · {}", icon, label, stats.task_name),
            description: desc,
            url: wc.default_link_url.trim().to_string(),
            picurl: wc.default_pic_url.trim().to_string(),
        };
    }

    let mut grouped: BTreeMap<String, Vec<(&'static str, String)>> = BTreeMap::new();
    for ev in events.iter().take(24) {
        let folder = format_sync_folder_label(&ev.local_path);
        let norm = ev.local_path.replace('\\', "/");
        let name = Path::new(&norm)
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| ev.local_path.clone());
        let badge = match ev.action.as_str() {
            "create" => "+",
            "delete" => "-",
            _ => "~",
        };
        grouped.entry(folder).or_default().push((badge, name));
    }

    let mut lines = vec![
        format!("### {} {} · {}", icon, label, stats.task_name),
        format!(
            "> 模式：**{}** · 耗时：<font color=\"info\">{}</font>",
            mode_cn, dur
        ),
        format!("> 统计：<font color=\"info\">{}</font>", stats_line),
    ];
    if !grouped.is_empty() {
        lines.push(String::new());
        for (folder, items) in grouped.into_iter().take(6) {
            lines.push(format!("**📁 {}**", folder));
            for (badge, name) in items.into_iter().take(6) {
                let color = if badge == "-" { "warning" } else { "info" };
                lines.push(format!(
                    "> <font color=\"{}\">{}</font> `{}`",
                    color, badge, name
                ));
            }
        }
    }
    lines.push(String::new());
    lines.push(format!(
        "<font color=\"comment\">🕒 {} · StrmFlow</font>",
        ts
    ));
    WeChatPayload::Markdown(lines.join("\n"))
}

#[cfg(test)]
pub(super) fn build_wechat_emby_payload(
    wc: &WeChatChannelConfig,
    card: &EmbyMediaNotifyCard,
    plain_fallback: &str,
) -> WeChatPayload {
    build_wechat_emby_payload_with_mp(wc, card, plain_fallback, None)
}

pub(super) fn build_wechat_emby_payload_with_mp(
    wc: &WeChatChannelConfig,
    card: &EmbyMediaNotifyCard,
    plain_fallback: &str,
    mp: Option<&crate::models::MoviePilotConfig>,
) -> WeChatPayload {
    let kind = wechat_mode_kind(wc);
    if kind == "text" {
        return WeChatPayload::Text(plain_fallback.to_string());
    }
    let (icon, kind_cn, header_name) = build_emby_header_parts(card);
    let rating = card.rating.and_then(format_emby_rating).unwrap_or_default();
    let ts = if card.timestamp.trim().is_empty() {
        Local::now().format("%Y-%m-%d %H:%M:%S").to_string()
    } else {
        card.timestamp.trim().to_string()
    };
    let (link, link_label) = {
        let pub_link = card.public_link.trim().trim_end_matches('/');
        if pub_link.starts_with("http://") || pub_link.starts_with("https://") {
            let target_id = if !card.item_id.trim().is_empty() {
                card.item_id.trim()
            } else {
                card.series_id.trim()
            };
            let u = if !target_id.is_empty() && !pub_link.contains("#!/item") {
                format!("{}/web/index.html#!/item?id={}", pub_link, target_id)
            } else {
                pub_link.to_string()
            };
            (u, "▶️ 在 Emby 中查看")
        } else if !card.tmdb_id.trim().is_empty() {
            let k = if card.media_kind == "movie" {
                "movie"
            } else {
                "tv"
            };
            (
                format!("https://www.themoviedb.org/{}/{}", k, card.tmdb_id.trim()),
                "🎬 查看 TMDB 详情",
            )
        } else {
            (wc.default_link_url.trim().to_string(), "🔗 查看详情")
        }
    };

    let mut specs = crate::models::ParsedMediaSpecs {
        resolution: card.resolution.trim().to_string(),
        source: card.media_source.trim().to_string(),
        video_codec: card.video_codec.trim().to_string(),
        hdr_range: card.hdr_range.trim().to_string(),
        bit_depth: card.bit_depth.trim().to_string(),
        audio_codec: card.audio_codec.trim().to_string(),
        release_group: card.release_group.trim().to_string(),
        language: card.language.trim().to_string(),
    };
    if !card.suppress_path_spec_fallback && !card.item_path.trim().is_empty() {
        let parsed = match mp {
            Some(cfg) => {
                crate::models::parse_media_specs_with_templates(
                    &card.item_path,
                    &card.media_kind,
                    &cfg.movie_rename_format,
                    &cfg.tv_rename_format,
                )
                .specs
            }
            None => crate::models::parse_media_specs(&card.item_path),
        };
        specs.merge_fallback(parsed);
    }
    let quality_line = specs.quality_label();
    let spec_badge = match (quality_line.is_empty(), specs.release_group.is_empty()) {
        (false, false) => format!("{} · {}", quality_line, specs.release_group),
        (false, true) => quality_line.clone(),
        (true, false) => specs.release_group.clone(),
        (true, true) => String::new(),
    };

    if kind == "news"
        || (kind == "auto" && (!link.is_empty() || !wc.default_pic_url.trim().is_empty()))
    {
        let mut desc_parts: Vec<String> = Vec::new();
        let mut meta = Vec::new();
        if !card.library_name.trim().is_empty() {
            meta.push(format!("媒体库：{}", card.library_name.trim()));
        }
        meta.push(format!("类型：{}", kind_cn));
        if !rating.is_empty() {
            meta.push(format!("评分：{}", rating));
        }
        desc_parts.push(meta.join(" · "));
        if !spec_badge.is_empty() {
            desc_parts.push(format!("质量：{}", spec_badge));
        }
        if !card.overview.trim().is_empty() {
            desc_parts.push(truncate_chars_with_ellipsis(card.overview.trim(), 140));
        }
        return WeChatPayload::News {
            title: format!("{} {} · 新入库", icon, header_name),
            description: desc_parts.join("\n"),
            url: link,
            picurl: wc.default_pic_url.trim().to_string(),
        };
    }

    let mut lines = vec![format!("### {} {} · 新入库", icon, header_name)];
    if !card.library_name.trim().is_empty() {
        lines.push(format!(
            "> 📂 媒体库：**{}** · {}",
            card.library_name.trim(),
            kind_cn
        ));
    } else {
        lines.push(format!("> 📂 分类：**{}**", kind_cn));
    }
    if !rating.is_empty() {
        lines.push(format!("> ⭐ 评分：<font color=\"info\">{}</font>", rating));
    }
    if !quality_line.is_empty() {
        lines.push(format!("> 💎 质量：`{}`", quality_line));
    }
    if !specs.release_group.is_empty() {
        lines.push(format!("> 🏷️ 制作组：**{}**", specs.release_group));
    }
    if !specs.language.is_empty() {
        lines.push(format!("> 🌐 语言：{}", specs.language));
    }
    if !card.tmdb_id.trim().is_empty() {
        lines.push(format!("> 🔗 TMDB：`{}`", card.tmdb_id.trim()));
    }
    if !card.overview.trim().is_empty() {
        lines.push(String::new());
        lines.push(truncate_chars_with_ellipsis(card.overview.trim(), 180));
    }
    if !link.is_empty() {
        lines.push(String::new());
        lines.push(format!("[{}]({})", link_label, link));
    }
    lines.push(format!("<font color=\"comment\">🕒 {} · Emby</font>", ts));
    WeChatPayload::Markdown(lines.join("\n"))
}

pub(super) fn build_wechat_generic_payload(
    wc: &WeChatChannelConfig,
    category: &str,
    title: &str,
    content: &str,
    plain_fallback: &str,
) -> WeChatPayload {
    let kind = wechat_mode_kind(wc);
    if kind == "text" {
        return WeChatPayload::Text(plain_fallback.to_string());
    }
    let icon = if category == "circuit_breaker" {
        "🚨"
    } else {
        "🔔"
    };
    let ts = Local::now().format("%Y-%m-%d %H:%M:%S").to_string();
    if kind == "news" {
        return WeChatPayload::News {
            title: format!("{} {}", icon, title.trim()),
            description: content.trim().to_string(),
            url: wc.default_link_url.trim().to_string(),
            picurl: wc.default_pic_url.trim().to_string(),
        };
    }
    let color = if category == "circuit_breaker" {
        "warning"
    } else {
        "info"
    };
    let quoted = content
        .trim()
        .lines()
        .map(|l| format!("> {}", l.trim()))
        .collect::<Vec<_>>()
        .join("\n");
    let md = format!(
        "### {} <font color=\"{}\">{}</font>\n{}\n\n<font color=\"comment\">🕒 {} · StrmFlow</font>",
        icon,
        color,
        title.trim(),
        quoted,
        ts
    );
    WeChatPayload::Markdown(md)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_wechat_utf8_byte_chunking_never_splits_multibyte_chars() {
        let s = "中文测试行内容\n".repeat(400);
        let chunks = split_utf8_by_bytes(&s, 300);
        assert!(chunks.len() > 2);
        for c in chunks {
            assert!(c.len() <= 300);
        }
    }

    #[test]
    fn test_wechat_auto_mode_builds_emby_news_and_sync_markdown() {
        let wc = WeChatChannelConfig::default();
        let card = EmbyMediaNotifyCard {
            media_kind: "episode".into(),
            title: "葬送的芙莉莲".into(),
            episode_label: "S01 E09".into(),
            rating: Some(8.9),
            library_name: "动漫番剧".into(),
            public_link: "https://emby.example.com".into(),
            item_id: "100".into(),
            ..Default::default()
        };
        let emby_p = build_wechat_emby_payload(&wc, &card, "plain");
        assert!(matches!(emby_p, WeChatPayload::News { .. }));

        let stats = SyncExecutionStats {
            task_name: "Aniup".into(),
            mode: "RealtimeWebhook".into(),
            duration_ms: 8,
            strm_created: 1,
            ..Default::default()
        };
        let sync_p = build_wechat_sync_payload(&wc, "realtime_strm", &stats, &[], "plain");
        assert!(matches!(sync_p, WeChatPayload::Markdown(_)));
    }

    #[test]
    fn test_wechat_emby_payload_uses_moviepilot_template_for_release_group() {
        let wc = WeChatChannelConfig::default();
        let mp = crate::models::MoviePilotConfig {
            tv_rename_format: "{{title}} ({{year}})/Season {{season}}/{{title}} - {{season_episode}}{% if videoFormat %} - {{videoFormat}}{% endif %}{% if resourceTeam %} [{{resourceTeam}}]{% endif %}{{fileExt}}".into(),
            ..Default::default()
        };
        let card = EmbyMediaNotifyCard {
            media_kind: "episode".into(),
            title: "葬送的芙莉莲".into(),
            episode_label: "S01 E09".into(),
            public_link: "https://emby.example.com".into(),
            item_path:
                "/strm/葬送的芙莉莲 (2023)/Season 1/葬送的芙莉莲 - S01E09 - 1080p [CustomTeam].strm"
                    .into(),
            ..Default::default()
        };
        let payload = build_wechat_emby_payload_with_mp(&wc, &card, "plain", Some(&mp));
        match payload {
            WeChatPayload::News { description, .. } => {
                assert!(description.contains("1080p"));
                assert!(description.contains("CustomTeam"));
            }
            _ => panic!("expected News payload"),
        }
    }

    #[test]
    fn test_wechat_emby_payload_honors_suppress_path_spec_fallback() {
        let card = EmbyMediaNotifyCard {
            media_kind: "episode".into(),
            title: "葬送的芙莉莲".into(),
            episode_label: "S01 E01-E02".into(),
            public_link: "https://emby.example.com".into(),
            resolution: "1080p".into(),
            media_source: "WEB-DL".into(),
            release_group: String::new(),
            suppress_path_spec_fallback: true,
            item_path:
                "/strm/葬送的芙莉莲 (2023)/Season 1/葬送的芙莉莲 S01E01 2160p.BDRip.LoliHouse.strm"
                    .into(),
            ..Default::default()
        };

        let wc_news = WeChatChannelConfig {
            msg_type: "news".into(),
            ..Default::default()
        };
        match build_wechat_emby_payload(&wc_news, &card, "plain") {
            WeChatPayload::News { description, .. } => {
                assert!(description.contains("1080p"));
                assert!(!description.contains("LoliHouse"));
                assert!(!description.contains("2160p"));
            }
            _ => panic!("expected News payload"),
        }

        let wc_md = WeChatChannelConfig {
            msg_type: "markdown".into(),
            ..Default::default()
        };
        match build_wechat_emby_payload(&wc_md, &card, "plain") {
            WeChatPayload::Markdown(md) => {
                assert!(md.contains("1080p"));
                assert!(!md.contains("LoliHouse"));
                assert!(!md.contains("2160p"));
            }
            _ => panic!("expected Markdown payload"),
        }
    }
}
