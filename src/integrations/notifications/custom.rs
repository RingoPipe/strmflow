use crate::models::CustomMessageNotifyConfig;
use crate::outbound::truncate_body_for_log;
use anyhow::{bail, Result};
use std::time::Duration;

use super::super::http::{
    attach_custom_headers, drain_and_discard, read_bounded_text, send_measured,
    validate_target_url, IntegrationTarget, MAX_CONTROL_RESPONSE_BYTES, MAX_DRAIN_BYTES,
};
use super::super::IntegrationDispatcher;

pub(crate) async fn send_custom_notify(
    dispatcher: &IntegrationDispatcher,
    cm: &CustomMessageNotifyConfig,
    title: &str,
    content: &str,
) -> Result<String> {
    if cm.url.trim().is_empty() {
        bail!("未填写自定义通知 URL");
    }
    let escaped_url = cm
        .url
        .trim()
        .replace(
            "{{title}}",
            &url::form_urlencoded::byte_serialize(title.as_bytes()).collect::<String>(),
        )
        .replace(
            "{{content}}",
            &url::form_urlencoded::byte_serialize(content.as_bytes()).collect::<String>(),
        );
    if let Err(e) = validate_target_url(dispatcher, IntegrationTarget::CustomNotify, &escaped_url) {
        tracing::warn!(
            channel_name = %cm.name,
            error = %e,
            "Custom notify target URL validation failed"
        );
        return Err(e);
    }

    let req = if cm.method.eq_ignore_ascii_case("GET") {
        dispatcher.lan_client.get(&escaped_url)
    } else {
        let body = cm
            .body_template
            .replace("{{title}}", &title.replace('"', "\\\""))
            .replace(
                "{{content}}",
                &content.replace('\n', "\\n").replace('"', "\\\""),
            );
        dispatcher
            .lan_client
            .post(&escaped_url)
            .header("Content-Type", "application/json")
            .body(body)
    };
    let req = attach_custom_headers(req, &cm.headers).timeout(Duration::from_secs(15));
    let r = send_measured(IntegrationTarget::CustomNotify, req)
        .await
        .map_err(|e| {
            let safe_err = e.without_url();
            tracing::warn!(
                channel_name = %cm.name,
                error = %safe_err,
                "Custom notify request failed"
            );
            safe_err
        })?;
    let status = r.status();
    if !status.is_success() {
        let body = read_bounded_text(r, MAX_CONTROL_RESPONSE_BYTES)
            .await
            .unwrap_or_default();
        tracing::warn!(
            channel_name = %cm.name,
            status = status.as_u16(),
            body_snippet = %truncate_body_for_log(&body, 256),
            "Custom notify returned non-success status"
        );
        bail!(
            "自定义通知「{}」推送失败 (HTTP {})",
            cm.name,
            status.as_u16()
        );
    }
    drain_and_discard(r, MAX_DRAIN_BYTES).await;
    Ok(format!("{} 推送成功", cm.name))
}
