use crate::integrations::http::{
    classify_reqwest_error, is_retryable_reqwest_error, is_retryable_status, join_url,
    read_bounded_text, resolve_retry_delay, validate_target_url, CancelSignal, IntegrationOutcome,
    IntegrationTarget, RetryPolicy, MAX_CONTROL_RESPONSE_BYTES,
};
use crate::integrations::IntegrationDispatcher;
use crate::models::WeChatChannelConfig;
use crate::outbound::truncate_body_for_log;
use anyhow::{anyhow, bail, Result};
use chrono::Utc;
use serde_json::Value;

use super::super::body::{build_wechat_body_chunks, WeChatPayload};
use super::super::token::{
    get_wechat_access_token, invalidate_wechat_token, is_wechat_rate_limit_errcode,
    is_wechat_token_expired_errcode,
};
use super::transport::{
    drain_and_sleep_or_cancel, parse_wechat_errcode, send_wechat_request, sleep_backoff_or_cancel,
    WECHAT_SEND_TIMEOUT,
};

struct WeChatAppTarget<'a> {
    proxy: &'a str,
    send_url: String,
    corpid: &'a str,
    appsecret: &'a str,
}

pub(super) async fn send_app_payload(
    dispatcher: &IntegrationDispatcher,
    wc: &WeChatChannelConfig,
    proxy: &str,
    payload: &WeChatPayload,
    policy: RetryPolicy,
    cancel: &mut CancelSignal<'_>,
) -> Result<String> {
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

    let target = WeChatAppTarget {
        proxy,
        send_url,
        corpid,
        appsecret,
    };
    let bodies = build_wechat_body_chunks(payload, false, touser, agent_id);
    for body_json in bodies {
        deliver_app_chunk(dispatcher, &target, &body_json, policy, cancel).await?;
    }

    Ok("企业微信应用消息推送成功".to_string())
}

async fn deliver_app_chunk(
    dispatcher: &IntegrationDispatcher,
    target: &WeChatAppTarget<'_>,
    body_json: &Value,
    policy: RetryPolicy,
    cancel: &mut CancelSignal<'_>,
) -> Result<()> {
    let max_attempts = policy.max_attempts.max(1);
    let mut access_token = get_wechat_access_token(
        dispatcher,
        target.proxy,
        target.corpid,
        target.appsecret,
        None,
        policy,
        cancel,
    )
    .await?;
    let mut token_refreshed = false;
    let mut transient_attempt = 0usize;

    loop {
        let send_req = dispatcher
            .lan_client
            .post(&target.send_url)
            .timeout(WECHAT_SEND_TIMEOUT)
            .query(&[("access_token", access_token.as_str())])
            .json(body_json);
        let (send_resp, mut pending_metric) = match send_wechat_request(send_req, cancel).await? {
            Ok(res) => res,
            Err(e) => {
                transient_attempt += 1;
                if transient_attempt < max_attempts && is_retryable_reqwest_error(&e) {
                    sleep_backoff_or_cancel(policy, transient_attempt, cancel).await?;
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
                    drain_and_sleep_or_cancel(send_resp, delay, cancel).await?;
                    continue;
                }
            }
        }
        let (send_body, errcode) =
            read_app_response_errcode(send_resp, &mut pending_metric, transient_attempt).await?;
        if errcode == 0 {
            if let Some(m) = pending_metric.take() {
                m.record(IntegrationOutcome::Success);
            }
            return Ok(());
        }
        if let Some(m) = pending_metric.take() {
            m.record(IntegrationOutcome::AppError);
        }
        if is_wechat_token_expired_errcode(errcode) {
            invalidate_wechat_token(
                dispatcher,
                target.proxy,
                target.corpid,
                target.appsecret,
                &access_token,
            );
            if !token_refreshed {
                token_refreshed = true;
                access_token = get_wechat_access_token(
                    dispatcher,
                    target.proxy,
                    target.corpid,
                    target.appsecret,
                    Some(&access_token),
                    policy,
                    cancel,
                )
                .await?;
                continue;
            }
        } else if is_wechat_rate_limit_errcode(errcode) {
            transient_attempt += 1;
            if transient_attempt < max_attempts {
                sleep_backoff_or_cancel(policy, transient_attempt, cancel).await?;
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

async fn read_app_response_errcode(
    send_resp: reqwest::Response,
    pending_metric: &mut Option<crate::integrations::http::PendingMeasurement>,
    transient_attempt: usize,
) -> Result<(String, i64)> {
    let send_status = send_resp.status();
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
    let errcode = match parse_wechat_errcode(&send_body) {
        Ok(code) => code,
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
    Ok((send_body, errcode))
}
