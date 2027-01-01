use crate::integrations::http::{
    classify_reqwest_error, read_bounded_text, CancelSignal, IntegrationOutcome,
    PendingMeasurement, MAX_CONTROL_RESPONSE_BYTES,
};
use crate::outbound::truncate_body_for_log;
use anyhow::anyhow;
use reqwest::StatusCode;
use serde_json::Value;

pub(super) const MAX_RETRY_ATTEMPTS: usize = 2;

#[derive(Debug)]
pub(crate) enum TelegramSendError {
    RateLimited {
        retry_after_secs: u64,
        detail: String,
    },
    EntityParseFailed(String),
    ClientError(u16, String),
    Transient(String),
    PartialDelivery(String),
    Cancelled,
}

impl TelegramSendError {
    pub(crate) fn allows_format_fallback(&self) -> bool {
        match self {
            Self::EntityParseFailed(_) => true,
            Self::ClientError(code, _) => {
                (400..500).contains(code) && !matches!(code, 401 | 403 | 429)
            }
            Self::RateLimited { .. }
            | Self::Transient(_)
            | Self::PartialDelivery(_)
            | Self::Cancelled => false,
        }
    }

    pub(crate) fn into_anyhow(self) -> anyhow::Error {
        match self {
            Self::RateLimited {
                retry_after_secs,
                detail,
            } => anyhow!(
                "Telegram 触发限流 (429，建议等待 {}s): {}",
                retry_after_secs,
                detail
            ),
            Self::EntityParseFailed(d) => anyhow!("Telegram 富文本格式校验失败: {}", d),
            Self::ClientError(code, d) => anyhow!("Telegram 推送失败 (HTTP {}): {}", code, d),
            Self::Transient(d) => anyhow!("Telegram 请求异常: {}", d),
            Self::PartialDelivery(d) => anyhow!("{}", d),
            Self::Cancelled => anyhow!("Telegram 推送已取消"),
        }
    }
}

pub(super) fn parse_retry_after_secs(headers: &reqwest::header::HeaderMap, body: &str) -> u64 {
    if let Some(secs) = headers
        .get(reqwest::header::RETRY_AFTER)
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.trim().parse::<u64>().ok())
    {
        return secs.clamp(1, 60);
    }
    if let Ok(v) = serde_json::from_str::<Value>(body) {
        if let Some(secs) = v
            .get("parameters")
            .and_then(|p| p.get("retry_after"))
            .and_then(|n| n.as_u64())
        {
            return secs.clamp(1, 60);
        }
    }
    3
}

fn redact_url_userinfo(raw: &str) -> String {
    static RE: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    let re = RE.get_or_init(|| {
        regex::Regex::new(r"(?i)\b(https?|socks5h?)://[^/\s@]+@").expect("valid url userinfo regex")
    });
    re.replace_all(raw, "$1://***@").into_owned()
}

fn redact_bot_url_segments(raw: &str) -> String {
    static RE: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    let re = RE.get_or_init(|| {
        regex::Regex::new(r"/bot[A-Za-z0-9_%:-]{6,}").expect("valid telegram bot url segment regex")
    });
    re.replace_all(raw, "/bot***").into_owned()
}

pub(super) fn redact_bot_token(raw: &str, token: &str) -> String {
    let trimmed = token.trim();
    let mut redacted = raw.to_string();
    if !trimmed.is_empty() {
        redacted = redacted.replace(trimmed, "***");
        if trimmed.contains(':') {
            let encoded_upper = trimmed.replace(':', "%3A");
            let encoded_lower = trimmed.replace(':', "%3a");
            redacted = redacted
                .replace(&encoded_upper, "***")
                .replace(&encoded_lower, "***");
        }
        let form_encoded: String =
            url::form_urlencoded::byte_serialize(trimmed.as_bytes()).collect();
        if !form_encoded.is_empty() && form_encoded != trimmed {
            redacted = redacted.replace(&form_encoded, "***");
        }
    }
    let redacted = redact_bot_url_segments(&redacted);
    redact_url_userinfo(&redacted)
}

pub(super) fn classify_telegram_http_failure(
    status: StatusCode,
    headers: &reqwest::header::HeaderMap,
    body: &str,
    token: &str,
) -> TelegramSendError {
    // Redact before truncating so a token straddling the 256-char boundary cannot leak its prefix.
    let redacted_body = redact_bot_token(body, token);
    let safe_body = truncate_body_for_log(&redacted_body, 256);
    if status == StatusCode::TOO_MANY_REQUESTS {
        let retry_after_secs = parse_retry_after_secs(headers, body);
        return TelegramSendError::RateLimited {
            retry_after_secs,
            detail: safe_body,
        };
    }
    if status.is_server_error() {
        return TelegramSendError::Transient(format!("HTTP {}: {}", status.as_u16(), safe_body));
    }
    let low = safe_body.to_ascii_lowercase();
    if status == StatusCode::BAD_REQUEST
        && (low.contains("can't parse entities") || low.contains("unsupported start tag"))
    {
        return TelegramSendError::EntityParseFailed(safe_body);
    }
    TelegramSendError::ClientError(status.as_u16(), safe_body)
}

pub(super) async fn handle_telegram_response(
    endpoint: &str,
    resp: reqwest::Response,
    mut pending_metric: Option<PendingMeasurement>,
    token: &str,
    cancel: &mut CancelSignal<'_>,
) -> std::result::Result<(), TelegramSendError> {
    let status = resp.status();
    let headers = resp.headers().clone();
    let read_res = tokio::select! {
        biased;
        _ = cancel.cancelled() => return Err(TelegramSendError::Cancelled),
        res = read_bounded_text(resp, MAX_CONTROL_RESPONSE_BYTES) => res,
    };
    let body = match read_res {
        Ok(text) => text,
        Err(e) => {
            if let Some(m) = pending_metric.take() {
                m.record(classify_reqwest_error(&e));
            }
            let safe_err = redact_bot_token(&e.without_url().to_string(), token);
            tracing::warn!(
                endpoint,
                status = status.as_u16(),
                error = %safe_err,
                "Failed to read Telegram API response body"
            );
            return Err(TelegramSendError::Transient(safe_err));
        }
    };
    if status.is_success() {
        if let Ok(val) = serde_json::from_str::<Value>(&body) {
            if val.get("ok").and_then(|v| v.as_bool()) == Some(false) {
                if let Some(m) = pending_metric.take() {
                    m.record(IntegrationOutcome::AppError);
                }
                let effective_status = val
                    .get("error_code")
                    .and_then(|v| v.as_u64())
                    .and_then(|c| u16::try_from(c).ok())
                    .and_then(|c| StatusCode::from_u16(c).ok())
                    .unwrap_or(StatusCode::BAD_REQUEST);
                let err = classify_telegram_http_failure(effective_status, &headers, &body, token);
                let safe_snippet = truncate_body_for_log(&redact_bot_token(&body, token), 256);
                tracing::warn!(
                    endpoint,
                    http_status = status.as_u16(),
                    error_code = effective_status.as_u16(),
                    body_snippet = %safe_snippet,
                    "Telegram API returned ok=false on HTTP 2xx"
                );
                return Err(err);
            }
        }
        if let Some(m) = pending_metric.take() {
            m.record(IntegrationOutcome::Success);
        }
        return Ok(());
    }
    let err = classify_telegram_http_failure(status, &headers, &body, token);
    let safe_snippet = truncate_body_for_log(&redact_bot_token(&body, token), 256);
    tracing::warn!(
        endpoint,
        status = status.as_u16(),
        body_snippet = %safe_snippet,
        "Telegram API returned non-success status"
    );
    Err(err)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redact_bot_token_masks_tokens_bot_urls_and_proxy_credentials() {
        let token = "123456:ABC-DEF_secret+val";
        let raw = "POST https://proxy_user:proxy_pass@proxy.local:8080 -> https://api.telegram.org/bot123456:ABC-DEF_secret+val/sendMessage failed via socks5h://alice:s3cr3t@10.0.0.1:1080";
        let masked = redact_bot_token(raw, token);
        assert!(!masked.contains(token));
        assert!(!masked.contains("proxy_user"));
        assert!(!masked.contains("proxy_pass"));
        assert!(!masked.contains("alice:s3cr3t"));
        assert!(masked.contains("https://***@proxy.local:8080"));
        assert!(masked.contains("socks5h://***@10.0.0.1:1080"));
        assert!(masked.contains("/bot***/sendMessage"));

        // Generic /bot<token>/ redaction even when token argument is empty or different.
        let other = "error calling https://api.telegram.org/bot987654:XYZ_OTHER_TOKEN/sendPhoto";
        let masked_other = redact_bot_token(other, "");
        assert!(!masked_other.contains("987654:XYZ_OTHER_TOKEN"));
        assert!(masked_other.contains("/bot***/sendPhoto"));
    }
}
