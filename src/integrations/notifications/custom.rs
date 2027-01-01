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

fn is_sensitive_header_name(name: &str) -> bool {
    let lower = name.trim().to_ascii_lowercase();
    lower.contains("auth")
        || lower.contains("token")
        || lower.contains("secret")
        || lower.contains("key")
        || lower.contains("cookie")
        || lower.contains("pass")
}

pub(crate) fn redact_custom_notify_secrets(
    raw: &str,
    headers: &std::collections::HashMap<String, String>,
) -> String {
    static RE_USERINFO: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    let re_userinfo = RE_USERINFO.get_or_init(|| {
        regex::Regex::new(r"(?i)\b(https?|socks5h?)://[^/\s@]+@").expect("valid url userinfo regex")
    });
    let mut redacted = re_userinfo.replace_all(raw, "$1://***@").into_owned();
    for (name, val) in headers {
        if !is_sensitive_header_name(name) {
            continue;
        }
        let secret = val.trim();
        if secret.len() >= 4 {
            redacted = redacted.replace(secret, "[REDACTED]");
            if let Some(bearer) = secret
                .strip_prefix("Bearer ")
                .or_else(|| secret.strip_prefix("bearer "))
                .map(str::trim)
                .filter(|s| s.len() >= 4)
            {
                redacted = redacted.replace(bearer, "[REDACTED]");
            }
        }
    }
    redacted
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
        let safe_err = redact_custom_notify_secrets(&e.without_url().to_string(), &cm.headers);
        tracing::warn!(
            channel_name = %cm.name,
            error = %safe_err,
            "Custom notify request failed"
        );
        anyhow::anyhow!("{}", safe_err)
    })?;
    let status = r.status();
    if !status.is_success() {
        let body = tokio::select! {
            biased;
            _ = cancel.cancelled() => bail!("自定义通知「{}」推送已取消", cm.name),
            res = read_bounded_text(r, MAX_CONTROL_RESPONSE_BYTES) => res.unwrap_or_default(),
        };
        let safe_body = redact_custom_notify_secrets(&body, &cm.headers);
        tracing::warn!(
            channel_name = %cm.name,
            status = status.as_u16(),
            body_snippet = %truncate_body_for_log(&safe_body, 256),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redact_custom_notify_secrets_masks_headers_and_proxy_userinfo() {
        let headers = std::collections::HashMap::from([
            (
                "Authorization".to_string(),
                "Bearer super_secret_jwt_123".to_string(),
            ),
            ("X-Api-Key".to_string(), "api_key_xyz".to_string()),
            ("X-Trace".to_string(), "public-trace".to_string()),
        ]);
        let raw = "proxy https://admin:pw123@proxy.local failed: rejected super_secret_jwt_123 and api_key_xyz (public-trace)";
        let masked = redact_custom_notify_secrets(raw, &headers);
        assert!(!masked.contains("admin:pw123"));
        assert!(!masked.contains("super_secret_jwt_123"));
        assert!(!masked.contains("api_key_xyz"));
        assert!(masked.contains("https://***@proxy.local"));
        assert!(masked.contains("public-trace"));
    }
}
