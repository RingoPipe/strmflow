use crate::integrations::http::{
    classify_reqwest_error, CancelSignal, IntegrationOutcome, PendingMeasurement,
};
use crate::outbound::truncate_body_for_log;
use anyhow::{anyhow, bail, Result};

use super::super::super::token::redact_wechat_secret;
use super::super::transport::{parse_wechat_errcode, read_wechat_response_text};

pub(super) async fn read_app_response_errcode(
    send_resp: reqwest::Response,
    pending_metric: &mut Option<PendingMeasurement>,
    transient_attempt: usize,
    access_token: &str,
    cancel: &mut CancelSignal<'_>,
) -> Result<(String, i64)> {
    let send_status = send_resp.status();
    let send_body = match read_wechat_response_text(send_resp, cancel).await? {
        Ok(text) => text,
        Err(e) => {
            if let Some(m) = pending_metric.take() {
                m.record(classify_reqwest_error(&e));
            }
            let safe_err = redact_wechat_secret(&e.without_url().to_string(), access_token);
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
        let safe_body = redact_wechat_secret(&send_body, access_token);
        tracing::warn!(
            mode = "app",
            attempt = transient_attempt,
            status = send_status.as_u16(),
            body_snippet = %truncate_body_for_log(&safe_body, 256),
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
            let safe_body = redact_wechat_secret(&send_body, access_token);
            tracing::warn!(
                mode = "app",
                attempt = transient_attempt,
                status = send_status.as_u16(),
                error = %e,
                body_snippet = %truncate_body_for_log(&safe_body, 256),
                "WeChat app message returned invalid JSON response"
            );
            bail!("企微发送失败 (HTTP {})", send_status.as_u16());
        }
    };
    Ok((send_body, errcode))
}
