use regex::Regex;
use std::borrow::Cow;
use std::sync::LazyLock;

pub(crate) const MAX_DISK_LOG_LINE_BYTES: usize = 16_384;
const TRUNCATION_SUFFIX: &str = "... [truncated]";

static URL_CRED_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\b(https?|socks5h?|socks4a?|ftp)://[^/\s@]+@")
        .expect("valid url credential regex")
});

static SENSITIVE_HEADER_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r#"(?i)\b(authorization|proxy-authorization|x-api-key|x-goog-channel-token|cookie|set-cookie)\s*:\s*(?:(?:Bearer|Basic|Token)\s+)?[^\s\r\n,;\"']+(?:\s*;\s*[A-Za-z0-9_.-]+=[^\s\r\n,;\"']*)*"#,
    )
    .expect("valid sensitive header regex")
});

static AUTH_SCHEME_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\b(Bearer|Basic|Token)\s+[A-Za-z0-9._~+/=-]{4,}")
        .expect("valid auth scheme regex")
});

static SECRET_PARAM_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r#"(?i)(^|[?&;,\s/])(token|access_token|refresh_token|id_token|api_key|apikey|password|passwd|secret|auth|client_secret|authorization|cookie|session|jsessionid|sid|code|sig|signature|private_key)=([^&\s;"'\)/]+)"#,
    )
    .expect("valid secret param regex")
});

static JSON_SECRET_FIELD_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r#"(?i)("(?:token|access_token|refresh_token|id_token|api_key|apikey|password|passwd|secret|client_secret|authorization|cookie|set-cookie|private_key|x-api-key|x-goog-channel-token)"\s*:\s*")([^"\\]*(?:\\.[^"\\]*)*)(")"#,
    )
    .expect("valid json secret field regex")
});

fn apply_regex_replace<'a>(input: Cow<'a, str>, re: &Regex, replacement: &str) -> Cow<'a, str> {
    match input {
        Cow::Borrowed(s) => re.replace_all(s, replacement),
        Cow::Owned(s) => match re.replace_all(&s, replacement) {
            Cow::Borrowed(_) => Cow::Owned(s),
            Cow::Owned(replaced) => Cow::Owned(replaced),
        },
    }
}

/// Redacts credentials, tokens, cookies, and authorization secrets from arbitrary log text.
pub(crate) fn redact_log_text(raw: &str) -> Cow<'_, str> {
    let out = Cow::Borrowed(raw);
    let out = apply_regex_replace(out, &URL_CRED_RE, "$1://***@");
    let out = apply_regex_replace(out, &SENSITIVE_HEADER_RE, "$1: [REDACTED]");
    let out = apply_regex_replace(out, &AUTH_SCHEME_RE, "$1 [REDACTED]");
    let out = apply_regex_replace(out, &SECRET_PARAM_RE, "${1}${2}=[REDACTED]");
    apply_regex_replace(out, &JSON_SECRET_FIELD_RE, "${1}[REDACTED]${3}")
}

/// Truncates `text` to at most `max_bytes` on a UTF-8 character boundary, appending `suffix`.
pub(crate) fn truncate_utf8_with_suffix<'a>(
    text: Cow<'a, str>,
    max_bytes: usize,
    suffix: &str,
) -> Cow<'a, str> {
    if text.len() <= max_bytes {
        return text;
    }
    let keep = max_bytes.saturating_sub(suffix.len());
    let mut end = keep.min(text.len());
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    let mut bounded = String::with_capacity(end + suffix.len());
    bounded.push_str(&text[..end]);
    if bounded.len() + suffix.len() <= max_bytes {
        bounded.push_str(suffix);
    }
    Cow::Owned(bounded)
}

/// Replaces ASCII control characters (`\r`, `\n`, `\0`, etc.) with spaces to prevent log forging.
pub(crate) fn strip_control_chars(raw: &str) -> Cow<'_, str> {
    if !raw.bytes().any(|b| b < 0x20 || b == 0x7f) {
        return Cow::Borrowed(raw);
    }
    let sanitized: String = raw
        .chars()
        .map(|c| if c.is_ascii_control() { ' ' } else { c })
        .collect();
    Cow::Owned(sanitized)
}

/// Applies defense-in-depth redaction, control-character sanitization, and length bounding
/// before a log line is queued or written to disk.
pub(crate) fn sanitize_disk_log_line(raw: &str) -> Cow<'_, str> {
    let redacted = redact_log_text(raw);
    let single_line = match redacted {
        Cow::Borrowed(s) => strip_control_chars(s),
        Cow::Owned(s) => match strip_control_chars(&s) {
            Cow::Borrowed(_) => Cow::Owned(s),
            Cow::Owned(cleaned) => Cow::Owned(cleaned),
        },
    };
    truncate_utf8_with_suffix(single_line, MAX_DISK_LOG_LINE_BYTES, TRUNCATION_SUFFIX)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_redact_log_text_scrubs_headers_cookies_credentials_query_and_json() {
        let raw = concat!(
            "Authorization: Bearer eyJhbGciOiJIUzI1NiJ9.secret ",
            "Proxy-Authorization: Basic dXNlcjpwYXNz ",
            "X-Api-Key: key_123456 ",
            "X-Goog-Channel-Token: webhook_tok_999 ",
            "Cookie: session=sess_secret_val ",
            "Set-Cookie: sid=set_cookie_secret ",
            "url=https://admin:hunter2@example.com/path?token=q_tok&code=oauth_code&api_key=q_key ",
            "json={\"password\":\"p@ss\",\"refresh_token\":\"rt_secret\",\"private_key\":\"pk_val\"}"
        );
        let redacted = redact_log_text(raw);
        for secret in [
            "eyJhbGciOiJIUzI1NiJ9.secret",
            "dXNlcjpwYXNz",
            "key_123456",
            "webhook_tok_999",
            "sess_secret_val",
            "set_cookie_secret",
            "admin:hunter2",
            "q_tok",
            "oauth_code",
            "q_key",
            "p@ss",
            "rt_secret",
            "pk_val",
        ] {
            assert!(
                !redacted.contains(secret),
                "expected secret {secret:?} to be redacted in: {redacted}"
            );
        }
        assert!(redacted.contains("https://***@example.com/path"));
    }

    #[test]
    fn test_sanitize_disk_log_line_preserves_normal_text_and_strips_controls_and_caps_length() {
        let normal = "2026-05-01T00:00:00Z [INFO][sync] Synced 42 files cleanly";
        assert!(matches!(sanitize_disk_log_line(normal), Cow::Borrowed(_)));
        assert_eq!(sanitize_disk_log_line(normal), normal);

        let injected = "ok\n2026-05-01 [ERROR][fake] forged\r\0\x1b[31mred";
        let sanitized = sanitize_disk_log_line(injected);
        assert!(!sanitized.contains('\n'));
        assert!(!sanitized.contains('\r'));
        assert!(!sanitized.contains('\0'));
        assert!(!sanitized.contains('\x1b'));

        let oversized = "中".repeat(MAX_DISK_LOG_LINE_BYTES);
        let bounded = sanitize_disk_log_line(&oversized);
        assert!(bounded.len() <= MAX_DISK_LOG_LINE_BYTES);
        assert!(bounded.ends_with(TRUNCATION_SUFFIX));
    }
}
