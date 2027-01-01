use regex::Regex;
use std::borrow::Cow;
use std::sync::LazyLock;

pub(super) const MAX_LOG_MESSAGE_BYTES: usize = 8192;
const TRUNCATION_SUFFIX: &str = "... [truncated]";

pub(in crate::engine) fn redact_sensitive_text(raw: &str) -> String {
    static URL_CRED_RE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)\b(https?|socks5h?|socks4a?|ftp)://[^/\s@]+@")
            .expect("valid url credential regex")
    });
    static AUTH_HEADER_RE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r"(?i)\b((?:Bearer|Basic)|(?:Authorization\s*:\s*Token))\s+[A-Za-z0-9._~+/=-]{4,}",
        )
        .expect("valid auth header regex")
    });
    static SECRET_PARAM_RE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r#"(?i)(^|[?&;,\s])(token|access_token|refresh_token|api_key|apikey|password|passwd|secret|auth|client_secret|authorization)=([^&\s;"'\)]+)"#,
        )
        .expect("valid secret param regex")
    });

    let step1 = URL_CRED_RE.replace_all(raw, "$1://***@");
    let step2 = AUTH_HEADER_RE.replace_all(&step1, "$1 [REDACTED]");
    SECRET_PARAM_RE
        .replace_all(&step2, "${1}${2}=[REDACTED]")
        .into_owned()
}

pub(super) fn bound_log_message(msg: String) -> String {
    if msg.len() <= MAX_LOG_MESSAGE_BYTES {
        return msg;
    }
    let keep = MAX_LOG_MESSAGE_BYTES.saturating_sub(TRUNCATION_SUFFIX.len());
    let mut end = keep.min(msg.len());
    while end > 0 && !msg.is_char_boundary(end) {
        end -= 1;
    }
    let mut bounded = String::with_capacity(end + TRUNCATION_SUFFIX.len());
    bounded.push_str(&msg[..end]);
    bounded.push_str(TRUNCATION_SUFFIX);
    bounded
}

pub(super) fn sanitize_disk_log_fragment(raw: &str) -> Cow<'_, str> {
    if !raw.contains(['\r', '\n']) {
        return Cow::Borrowed(raw);
    }
    Cow::Owned(raw.replace(['\r', '\n'], " "))
}
