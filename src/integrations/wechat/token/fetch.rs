use super::parse::{parse_token_response, redact_wechat_secret, TokenParseResult};
use crate::integrations::http::{
    classify_reqwest_error, compute_backoff_delay, drain_and_discard, is_retryable_reqwest_error,
    is_retryable_status, read_bounded_text, resolve_retry_delay, send_measured_deferred,
    CancelSignal, IntegrationOutcome, IntegrationTarget, RetryPolicy, MAX_CONTROL_RESPONSE_BYTES,
    MAX_DRAIN_BYTES,
};
use crate::integrations::IntegrationDispatcher;
use anyhow::{anyhow, bail, Result};
use chrono::Utc;
use std::time::Duration;

const WECHAT_TOKEN_TIMEOUT: Duration = Duration::from_secs(15);

pub(super) struct FetchedWeChatToken {
    pub(super) access_token: String,
    pub(super) expires_in_secs: u64,
}

pub(super) async fn fetch_wechat_access_token(
    dispatcher: &IntegrationDispatcher,
    tok_url: &str,
    corpid: &str,
    appsecret: &str,
    policy: RetryPolicy,
    cancel: &mut CancelSignal<'_>,
) -> Result<FetchedWeChatToken> {
    let max_attempts = policy.max_attempts.max(1);

    for attempt in 1..=max_attempts {
        if cancel.is_cancelled() {
            bail!("企微推送已取消");
        }
        let tok_req = dispatcher
            .lan_client
            .get(tok_url)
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
                let safe_err = redact_wechat_secret(&e.without_url().to_string(), appsecret);
                return Err(anyhow!("获取企微 access_token 请求失败: {}", safe_err));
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
        let tok_body_res = tokio::select! {
            biased;
            _ = cancel.cancelled() => bail!("企微推送已取消"),
            res = read_bounded_text(tok_resp, MAX_CONTROL_RESPONSE_BYTES) => res,
        };
        let tok_body = match tok_body_res {
            Ok(text) => text,
            Err(e) => {
                if let Some(m) = pending_metric.take() {
                    m.record(classify_reqwest_error(&e));
                }
                let safe_err = redact_wechat_secret(&e.without_url().to_string(), appsecret);
                return Err(anyhow!("读取企微 access_token 响应失败: {}", safe_err));
            }
        };
        match parse_token_response(tok_status, &tok_body, appsecret, attempt < max_attempts) {
            TokenParseResult::Success {
                access_token,
                expires_in_secs,
            } => {
                if let Some(m) = pending_metric.take() {
                    m.record(IntegrationOutcome::Success);
                }
                return Ok(FetchedWeChatToken {
                    access_token,
                    expires_in_secs,
                });
            }
            TokenParseResult::RetryRateLimit => {
                if let Some(m) = pending_metric.take() {
                    m.record(IntegrationOutcome::AppError);
                }
                let delay = compute_backoff_delay(policy, attempt);
                if !cancel.sleep_cancellable(delay).await {
                    bail!("企微推送已取消");
                }
            }
            TokenParseResult::AppError(err) => {
                if let Some(m) = pending_metric.take() {
                    m.record(IntegrationOutcome::AppError);
                }
                return Err(err);
            }
            TokenParseResult::HttpStatusError(err) => {
                return Err(err);
            }
        }
    }

    Err(anyhow!("获取企微 access_token 失败"))
}
