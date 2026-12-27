use crate::integrations::http::{
    classify_reqwest_error, is_retryable_reqwest_error, is_retryable_status, join_url,
    resolve_retry_delay, validate_target_url, CancelSignal, IntegrationOutcome, IntegrationTarget,
    RetryPolicy,
};
use crate::integrations::IntegrationDispatcher;
use crate::models::WeChatChannelConfig;
use crate::outbound::truncate_body_for_log;
use anyhow::{anyhow, bail, Result};
use chrono::Utc;
use serde_json::Value;

use super::super::body::{build_wechat_body_chunks, WeChatPayload};
use super::super::token::{is_wechat_rate_limit_errcode, redact_wechat_secret};
use super::transport::{
    drain_and_sleep_or_cancel, parse_wechat_errcode, read_wechat_response_text,
    send_wechat_request, sleep_backoff_or_cancel, WECHAT_SEND_TIMEOUT,
};

pub(super) async fn send_webhook_bot_payload(
    dispatcher: &IntegrationDispatcher,
    wc: &WeChatChannelConfig,
    proxy: &str,
    payload: &WeChatPayload,
    policy: RetryPolicy,
    cancel: &mut CancelSignal<'_>,
) -> Result<String> {
    let webhook_key = wc.bot_webhook_key.trim();
    if webhook_key.is_empty() {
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
    for body_json in bodies {
        deliver_webhook_chunk(dispatcher, &url, webhook_key, &body_json, policy, cancel).await?;
    }
    Ok("企业微信群机器人推送成功".to_string())
}

async fn deliver_webhook_chunk(
    dispatcher: &IntegrationDispatcher,
    url: &str,
    webhook_key: &str,
    body_json: &Value,
    policy: RetryPolicy,
    cancel: &mut CancelSignal<'_>,
) -> Result<()> {
    let max_attempts = policy.max_attempts.max(1);
    let mut delivered = false;
    for attempt in 1..=max_attempts {
        let req = dispatcher
            .lan_client
            .post(url)
            .timeout(WECHAT_SEND_TIMEOUT)
            .query(&[("key", webhook_key)])
            .json(body_json);
        let (r, mut pending_metric) = match send_wechat_request(req, cancel).await? {
            Ok(res) => res,
            Err(e) => {
                if attempt < max_attempts && is_retryable_reqwest_error(&e) {
                    sleep_backoff_or_cancel(policy, attempt, cancel).await?;
                    continue;
                }
                let safe_err = redact_wechat_secret(&e.without_url().to_string(), webhook_key);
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
            if let Some(delay) = resolve_retry_delay(policy, attempt, Some(r.headers()), Utc::now())
            {
                drain_and_sleep_or_cancel(r, delay, cancel).await?;
                continue;
            }
        }
        let body = match read_wechat_response_text(r, cancel).await? {
            Ok(text) => text,
            Err(e) => {
                if let Some(m) = pending_metric.take() {
                    m.record(classify_reqwest_error(&e));
                }
                let safe_err = redact_wechat_secret(&e.without_url().to_string(), webhook_key);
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
            let safe_body = redact_wechat_secret(&body, webhook_key);
            tracing::warn!(
                mode = "webhook_bot",
                status = status.as_u16(),
                body_snippet = %truncate_body_for_log(&safe_body, 256),
                "WeChat webhook_bot returned non-success status"
            );
            bail!("企微机器人返回错误 (HTTP {})", status.as_u16());
        }
        let errcode = match parse_wechat_errcode(&body) {
            Ok(code) => code,
            Err(e) => {
                if let Some(m) = pending_metric.take() {
                    m.record(IntegrationOutcome::AppError);
                }
                let safe_body = redact_wechat_secret(&body, webhook_key);
                tracing::warn!(
                    mode = "webhook_bot",
                    status = status.as_u16(),
                    error = %e,
                    body_snippet = %truncate_body_for_log(&safe_body, 256),
                    "WeChat webhook_bot returned invalid JSON response"
                );
                bail!("企微机器人返回无效响应 (HTTP {})", status.as_u16());
            }
        };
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
            sleep_backoff_or_cancel(policy, attempt, cancel).await?;
            continue;
        }
        let safe_body = redact_wechat_secret(&body, webhook_key);
        tracing::warn!(
            mode = "webhook_bot",
            status = status.as_u16(),
            errcode,
            body_snippet = %truncate_body_for_log(&safe_body, 256),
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
    Ok(())
}
