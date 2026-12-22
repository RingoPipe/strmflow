use crate::integrations::http::{
    classify_reqwest_error, compute_backoff_delay, drain_and_discard, is_retryable_reqwest_error,
    is_retryable_status, join_url, normalize_base_url, read_bounded_text, resolve_retry_delay,
    send_measured_deferred, validate_target_url, CancelSignal, IntegrationOutcome,
    IntegrationTarget, RetryPolicy, MAX_CONTROL_RESPONSE_BYTES, MAX_DRAIN_BYTES,
};
use crate::integrations::IntegrationDispatcher;
use crate::models::WeChatChannelConfig;
use crate::outbound::truncate_body_for_log;
use anyhow::{anyhow, bail, Result};
use chrono::Utc;
use serde_json::Value;
use std::time::Duration;

use super::body::{build_wechat_body_chunks, WeChatPayload};
use super::token::{
    get_wechat_access_token, invalidate_wechat_token, is_wechat_rate_limit_errcode,
    is_wechat_token_expired_errcode,
};

const WECHAT_SEND_TIMEOUT: Duration = Duration::from_secs(20);

pub(in crate::integrations) async fn send_wechat_payload(
    dispatcher: &IntegrationDispatcher,
    wc: &WeChatChannelConfig,
    payload: &WeChatPayload,
) -> Result<String> {
    send_wechat_payload_with_policy(dispatcher, wc, payload, RetryPolicy::outbound_default()).await
}

pub(in crate::integrations) async fn send_wechat_payload_with_policy(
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

pub(in crate::integrations) async fn send_wechat(
    dispatcher: &IntegrationDispatcher,
    wc: &WeChatChannelConfig,
    text: &str,
) -> Result<String> {
    send_wechat_payload(dispatcher, wc, &WeChatPayload::Text(text.to_string())).await
}
