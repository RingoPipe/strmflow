use crate::integrations::http::{
    join_url, validate_target_url, CancelSignal, IntegrationTarget, RetryPolicy,
};
use crate::integrations::IntegrationDispatcher;
use crate::models::WeChatChannelConfig;
use anyhow::{bail, Result};

use super::super::super::body::{build_wechat_body_chunks, WeChatPayload};
use super::dispatch::deliver_app_chunk;

pub(super) struct WeChatAppTarget<'a> {
    pub(super) proxy: &'a str,
    pub(super) send_url: String,
    pub(super) corpid: &'a str,
    pub(super) appsecret: &'a str,
}

pub(in super::super) async fn send_app_payload(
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
