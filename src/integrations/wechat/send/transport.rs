use crate::integrations::http::{
    compute_backoff_delay, drain_and_discard, normalize_base_url, read_bounded_text,
    send_measured_deferred, CancelSignal, IntegrationTarget, PendingMeasurement, RetryPolicy,
    MAX_CONTROL_RESPONSE_BYTES, MAX_DRAIN_BYTES,
};
use crate::models::WeChatChannelConfig;
use anyhow::{bail, Result};
use reqwest::{RequestBuilder, Response};
use serde_json::Value;
use std::time::Duration;

pub(super) const WECHAT_SEND_TIMEOUT: Duration = Duration::from_secs(20);
pub(super) const WECHAT_CANCELLED_MSG: &str = "企微推送已取消";

pub(super) fn resolve_proxy_base(wc: &WeChatChannelConfig) -> &str {
    if wc.proxy_url.trim().is_empty() {
        "https://qyapi.weixin.qq.com"
    } else {
        normalize_base_url(&wc.proxy_url)
    }
}

pub(super) async fn send_wechat_request(
    req: RequestBuilder,
    cancel: &mut CancelSignal<'_>,
) -> Result<std::result::Result<(Response, Option<PendingMeasurement>), reqwest::Error>> {
    if cancel.is_cancelled() {
        bail!("{WECHAT_CANCELLED_MSG}");
    }
    tokio::select! {
        biased;
        _ = cancel.cancelled() => bail!("{WECHAT_CANCELLED_MSG}"),
        res = send_measured_deferred(IntegrationTarget::Wechat, req) => Ok(res),
    }
}

pub(super) async fn read_wechat_response_text(
    resp: Response,
    cancel: &mut CancelSignal<'_>,
) -> Result<std::result::Result<String, reqwest::Error>> {
    if cancel.is_cancelled() {
        bail!("{WECHAT_CANCELLED_MSG}");
    }
    tokio::select! {
        biased;
        _ = cancel.cancelled() => bail!("{WECHAT_CANCELLED_MSG}"),
        res = read_bounded_text(resp, MAX_CONTROL_RESPONSE_BYTES) => Ok(res),
    }
}

pub(super) async fn sleep_backoff_or_cancel(
    policy: RetryPolicy,
    attempt: usize,
    cancel: &mut CancelSignal<'_>,
) -> Result<()> {
    let delay = compute_backoff_delay(policy, attempt);
    if !cancel.sleep_cancellable(delay).await {
        bail!("{WECHAT_CANCELLED_MSG}");
    }
    Ok(())
}

pub(super) async fn drain_and_sleep_or_cancel(
    resp: Response,
    delay: Duration,
    cancel: &mut CancelSignal<'_>,
) -> Result<()> {
    tokio::select! {
        biased;
        _ = cancel.cancelled() => bail!("{WECHAT_CANCELLED_MSG}"),
        _ = drain_and_discard(resp, MAX_DRAIN_BYTES) => {}
    }
    if !cancel.sleep_cancellable(delay).await {
        bail!("{WECHAT_CANCELLED_MSG}");
    }
    Ok(())
}

pub(super) fn parse_wechat_errcode(body: &str) -> std::result::Result<i64, serde_json::Error> {
    let val: Value = serde_json::from_str(body)?;
    Ok(val.get("errcode").and_then(|v| v.as_i64()).unwrap_or(-1))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolve_proxy_base_defaults_and_normalizes() {
        let default_wc = WeChatChannelConfig::default();
        assert_eq!(
            resolve_proxy_base(&default_wc),
            "https://qyapi.weixin.qq.com"
        );

        let custom_wc = WeChatChannelConfig {
            proxy_url: "  https://proxy.example.com/wechat///  ".into(),
            ..Default::default()
        };
        assert_eq!(
            resolve_proxy_base(&custom_wc),
            "https://proxy.example.com/wechat"
        );
    }

    #[test]
    fn parse_wechat_errcode_handles_zero_nonzero_missing_and_invalid() {
        assert_eq!(
            parse_wechat_errcode(r#"{"errcode":0,"errmsg":"ok"}"#).unwrap(),
            0
        );
        assert_eq!(parse_wechat_errcode(r#"{"errcode":45009}"#).unwrap(), 45009);
        assert_eq!(parse_wechat_errcode(r#"{"errmsg":"missing"}"#).unwrap(), -1);
        assert!(parse_wechat_errcode("not-json").is_err());
    }
}
