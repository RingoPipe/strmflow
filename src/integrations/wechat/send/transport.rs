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

pub(super) fn resolve_proxy_base(wc: &WeChatChannelConfig) -> Result<&str> {
    let custom = wc.proxy_url.trim();
    if custom.is_empty() {
        return Ok("https://qyapi.weixin.qq.com");
    }
    let parsed =
        reqwest::Url::parse(custom).map_err(|_| anyhow::anyhow!("企业微信代理地址格式无效"))?;
    if parsed.query().is_some() || parsed.fragment().is_some() {
        bail!("企业微信代理基础地址不允许包含查询参数或锚点");
    }
    Ok(normalize_base_url(custom))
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
    fn resolve_proxy_base_defaults_normalizes_and_rejects_query_or_fragment() {
        let default_wc = WeChatChannelConfig::default();
        assert_eq!(
            resolve_proxy_base(&default_wc).unwrap(),
            "https://qyapi.weixin.qq.com"
        );

        let custom_wc = WeChatChannelConfig {
            proxy_url: "  https://proxy.example.com/wechat///  ".into(),
            ..Default::default()
        };
        assert_eq!(
            resolve_proxy_base(&custom_wc).unwrap(),
            "https://proxy.example.com/wechat"
        );

        let query_wc = WeChatChannelConfig {
            proxy_url: "https://proxy.example.com/wechat?key=leak".into(),
            ..Default::default()
        };
        assert!(resolve_proxy_base(&query_wc).is_err());

        let frag_wc = WeChatChannelConfig {
            proxy_url: "https://proxy.example.com/wechat#frag".into(),
            ..Default::default()
        };
        assert!(resolve_proxy_base(&frag_wc).is_err());

        let invalid_wc = WeChatChannelConfig {
            proxy_url: "not a url".into(),
            ..Default::default()
        };
        assert!(resolve_proxy_base(&invalid_wc).is_err());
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
