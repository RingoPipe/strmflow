#![warn(clippy::too_many_lines)]

mod app;
mod transport;
mod webhook;

use crate::integrations::http::{CancelSignal, RetryPolicy};
use crate::integrations::IntegrationDispatcher;
use crate::models::WeChatChannelConfig;
use anyhow::Result;

use super::body::WeChatPayload;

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
    let proxy = transport::resolve_proxy_base(wc)?;
    if wc.mode == "webhook_bot" {
        return webhook::send_webhook_bot_payload(
            dispatcher,
            wc,
            proxy,
            payload,
            policy,
            &mut cancel,
        )
        .await;
    }
    app::send_app_payload(dispatcher, wc, proxy, payload, policy, &mut cancel).await
}

pub(in crate::integrations) async fn send_wechat(
    dispatcher: &IntegrationDispatcher,
    wc: &WeChatChannelConfig,
    text: &str,
) -> Result<String> {
    send_wechat_payload(dispatcher, wc, &WeChatPayload::Text(text.to_string())).await
}
