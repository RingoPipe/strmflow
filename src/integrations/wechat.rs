use crate::models::WeChatChannelConfig;
use crate::outbound::truncate_body_for_log;
use anyhow::{anyhow, bail, Result};
use serde_json::json;
use std::sync::Arc;
use std::time::{Duration, Instant};

use super::http::{
    join_url, normalize_base_url, send_measured_deferred, validate_target_url, IntegrationOutcome,
    IntegrationTarget,
};
use super::IntegrationDispatcher;

const WECHAT_TOKEN_REFRESH_MARGIN_SECS: u64 = 300;
const WECHAT_TOKEN_DEFAULT_EXPIRES_IN_SECS: u64 = 7200;
pub(super) const WECHAT_TOKEN_CACHE_MAX_ENTRIES: usize = 64;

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

async fn get_wechat_access_token(
    dispatcher: &IntegrationDispatcher,
    proxy: &str,
    corpid: &str,
    appsecret: &str,
    failed_token: Option<&str>,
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
    let key_lock = get_wechat_token_lock(dispatcher, &key);
    let _flight_guard = key_lock.lock().await;
    if let Some(token) = read_cached_wechat_token(dispatcher, &key, failed_token) {
        return Ok(token);
    }

    let tok_req = dispatcher
        .lan_client
        .get(&tok_url)
        .query(&[("corpid", corpid), ("corpsecret", appsecret)]);
    let (tok_resp, mut pending_metric) = send_measured_deferred(IntegrationTarget::Wechat, tok_req)
        .await
        .map_err(|e| anyhow!("获取企微 access_token 请求失败: {}", e.without_url()))?;
    let tok_status = tok_resp.status();
    let tok_body = tok_resp.text().await.unwrap_or_default();
    if !tok_status.is_success() {
        tracing::warn!(
            status = tok_status.as_u16(),
            body_snippet = %truncate_body_for_log(&tok_body, 256),
            "WeChat gettoken returned non-success status"
        );
        bail!("获取企微 access_token 失败 (HTTP {})", tok_status.as_u16());
    }
    let tok_val: serde_json::Value = match serde_json::from_str(&tok_body) {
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
    let tok_errcode = tok_val.get("errcode").and_then(|v| v.as_i64());
    let access_token = match tok_val
        .get("access_token")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
    {
        Some(token) => {
            if let Some(m) = pending_metric.take() {
                m.record(IntegrationOutcome::Success);
            }
            token.to_string()
        }
        None => {
            if let Some(m) = pending_metric.take() {
                m.record(IntegrationOutcome::AppError);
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
    };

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

pub(super) async fn send_wechat(
    dispatcher: &IntegrationDispatcher,
    wc: &WeChatChannelConfig,
    text: &str,
) -> Result<String> {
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
        validate_target_url(dispatcher, IntegrationTarget::Wechat, &url)?;
        let req = dispatcher
            .lan_client
            .post(&url)
            .query(&[("key", wc.bot_webhook_key.trim())])
            .json(&json!({ "msgtype": "text", "text": { "content": text } }));
        let (r, mut pending_metric) = send_measured_deferred(IntegrationTarget::Wechat, req)
            .await
            .map_err(|e| anyhow!("企微机器人请求失败: {}", e.without_url()))?;
        let status = r.status();
        let body = r.text().await.unwrap_or_default();
        if !status.is_success() {
            tracing::warn!(
                status = status.as_u16(),
                body_snippet = %truncate_body_for_log(&body, 256),
                "WeChat webhook_bot returned non-success status"
            );
            bail!("企微机器人返回错误 (HTTP {})", status.as_u16());
        }
        let val: serde_json::Value = match serde_json::from_str(&body) {
            Ok(val) => val,
            Err(_) => {
                if let Some(m) = pending_metric.take() {
                    m.record(IntegrationOutcome::AppError);
                }
                tracing::warn!(
                    status = status.as_u16(),
                    body_snippet = %truncate_body_for_log(&body, 256),
                    "WeChat webhook_bot returned non-JSON response"
                );
                bail!("企微机器人返回无效响应 (HTTP {})", status.as_u16());
            }
        };
        let errcode = val.get("errcode").and_then(|v| v.as_i64()).unwrap_or(-1);
        if errcode != 0 {
            if let Some(m) = pending_metric.take() {
                m.record(IntegrationOutcome::AppError);
            }
            tracing::warn!(
                status = status.as_u16(),
                errcode = errcode,
                body_snippet = %truncate_body_for_log(&body, 256),
                "WeChat webhook_bot returned error payload"
            );
            bail!(
                "企微机器人返回错误 (HTTP {}, 错误码 {})",
                status.as_u16(),
                errcode
            );
        }
        if let Some(m) = pending_metric.take() {
            m.record(IntegrationOutcome::Success);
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
    validate_target_url(dispatcher, IntegrationTarget::Wechat, &send_url)?;

    let mut access_token =
        get_wechat_access_token(dispatcher, proxy, corpid, appsecret, None).await?;

    for attempt in 0..2 {
        let send_req = dispatcher
            .lan_client
            .post(&send_url)
            .query(&[("access_token", access_token.as_str())])
            .json(&json!({
                "touser": touser,
                "msgtype": "text",
                "agentid": agent_id,
                "text": { "content": text }
            }));
        let (send_resp, mut pending_metric) =
            send_measured_deferred(IntegrationTarget::Wechat, send_req)
                .await
                .map_err(|e| anyhow!("企微消息请求失败: {}", e.without_url()))?;
        let send_status = send_resp.status();
        let send_body = send_resp.text().await.unwrap_or_default();
        if !send_status.is_success() {
            tracing::warn!(
                status = send_status.as_u16(),
                body_snippet = %truncate_body_for_log(&send_body, 256),
                "WeChat message/send returned non-success status"
            );
            bail!("企微发送失败 (HTTP {})", send_status.as_u16());
        }
        let send_val: serde_json::Value = match serde_json::from_str(&send_body) {
            Ok(val) => val,
            Err(_) => {
                if let Some(m) = pending_metric.take() {
                    m.record(IntegrationOutcome::AppError);
                }
                tracing::warn!(
                    status = send_status.as_u16(),
                    body_snippet = %truncate_body_for_log(&send_body, 256),
                    "WeChat message/send returned non-JSON response"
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
            return Ok("企业微信应用消息推送成功".to_string());
        }
        if let Some(m) = pending_metric.take() {
            m.record(IntegrationOutcome::AppError);
        }
        if matches!(errcode, 40001 | 40014 | 42001) {
            invalidate_wechat_token(dispatcher, proxy, corpid, appsecret, &access_token);
            if attempt == 0 {
                access_token = get_wechat_access_token(
                    dispatcher,
                    proxy,
                    corpid,
                    appsecret,
                    Some(&access_token),
                )
                .await?;
                continue;
            }
        }
        tracing::warn!(
            status = send_status.as_u16(),
            errcode = errcode,
            body_snippet = %truncate_body_for_log(&send_body, 256),
            "WeChat message/send returned error payload"
        );
        bail!(
            "企微发送失败 (HTTP {}, 错误码 {})",
            send_status.as_u16(),
            errcode
        );
    }

    unreachable!("WeChat send retry loop always returns on attempt 0 or 1")
}
