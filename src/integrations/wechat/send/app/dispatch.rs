use crate::integrations::http::{
    is_retryable_reqwest_error, is_retryable_status, resolve_retry_delay, CancelSignal,
    IntegrationOutcome, RetryPolicy,
};
use crate::integrations::IntegrationDispatcher;
use crate::outbound::truncate_body_for_log;
use anyhow::{anyhow, bail, Result};
use chrono::Utc;
use serde_json::Value;

use super::super::super::token::{
    get_wechat_access_token, invalidate_wechat_token, is_wechat_rate_limit_errcode,
    is_wechat_token_expired_errcode, redact_wechat_secret,
};
use super::super::transport::{
    drain_and_sleep_or_cancel, send_wechat_request, sleep_backoff_or_cancel, WECHAT_SEND_TIMEOUT,
};
use super::response::read_app_response_errcode;

pub(super) struct WeChatAppTarget<'a> {
    pub(super) proxy: &'a str,
    pub(super) send_url: String,
    pub(super) corpid: &'a str,
    pub(super) appsecret: &'a str,
}

pub(super) async fn deliver_app_chunk(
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
                let safe_err = redact_wechat_secret(
                    &redact_wechat_secret(&e.without_url().to_string(), &access_token),
                    target.appsecret,
                );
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
        let (send_body, errcode) = read_app_response_errcode(
            send_resp,
            &mut pending_metric,
            transient_attempt,
            &access_token,
            cancel,
        )
        .await?;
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
        let safe_body = redact_wechat_secret(&send_body, &access_token);
        tracing::warn!(
            mode = "app",
            attempt = transient_attempt,
            status = send_status.as_u16(),
            errcode,
            body_snippet = %truncate_body_for_log(&safe_body, 256),
            "WeChat app message returned API error"
        );
        bail!(
            "企微发送失败 (HTTP {}, 错误码 {})",
            send_status.as_u16(),
            errcode
        );
    }
}
