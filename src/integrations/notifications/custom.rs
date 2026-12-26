use crate::models::CustomMessageNotifyConfig;
use crate::outbound::truncate_body_for_log;
use anyhow::{bail, Result};
use std::time::Duration;

use super::super::http::{
    attach_custom_headers, drain_and_discard, read_bounded_text, send_measured,
    validate_target_url, CancelSignal, IntegrationTarget, MAX_CONTROL_RESPONSE_BYTES,
    MAX_DRAIN_BYTES,
};
use super::super::IntegrationDispatcher;

pub(crate) fn escape_json_template_value(raw: &str) -> String {
    match serde_json::to_string(raw) {
        Ok(encoded) => encoded
            .strip_prefix('"')
            .and_then(|s| s.strip_suffix('"'))
            .unwrap_or(&encoded)
            .to_string(),
        Err(_) => raw
            .replace('\\', "\\\\")
            .replace('"', "\\\"")
            .replace('\n', "\\n")
            .replace('\r', "\\r")
            .replace('\t', "\\t"),
    }
}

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

    let mut cancel = CancelSignal::from_dispatcher(dispatcher, None);
    if cancel.is_cancelled() {
        bail!("自定义通知「{}」推送已取消", cm.name);
    }

    let req = if cm.method.eq_ignore_ascii_case("GET") {
        dispatcher.lan_client.get(&escaped_url)
    } else {
        let body = cm
            .body_template
            .replace("{{title}}", &escape_json_template_value(title))
            .replace("{{content}}", &escape_json_template_value(content));
        dispatcher
            .lan_client
            .post(&escaped_url)
            .header("Content-Type", "application/json")
            .body(body)
    };
    let req = attach_custom_headers(req, &cm.headers).timeout(Duration::from_secs(15));
    let send_res = tokio::select! {
        biased;
        _ = cancel.cancelled() => bail!("自定义通知「{}」推送已取消", cm.name),
        res = send_measured(IntegrationTarget::CustomNotify, req) => res,
    };
    let r = send_res.map_err(|e| {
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
        let body = tokio::select! {
            biased;
            _ = cancel.cancelled() => bail!("自定义通知「{}」推送已取消", cm.name),
            res = read_bounded_text(r, MAX_CONTROL_RESPONSE_BYTES) => res.unwrap_or_default(),
        };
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
    tokio::select! {
        biased;
        _ = cancel.cancelled() => {}
        _ = drain_and_discard(r, MAX_DRAIN_BYTES) => {}
    }
    Ok(format!("{} 推送成功", cm.name))
}
