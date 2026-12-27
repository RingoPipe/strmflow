use crate::outbound::truncate_body_for_log;
use anyhow::anyhow;
use reqwest::StatusCode;
use serde_json::Value;

const WECHAT_TOKEN_DEFAULT_EXPIRES_IN_SECS: u64 = 7200;

pub(super) enum TokenParseResult {
    Success {
        access_token: String,
        expires_in_secs: u64,
    },
    RetryRateLimit,
    AppError(anyhow::Error),
    HttpStatusError(anyhow::Error),
}

pub(in crate::integrations::wechat) fn is_wechat_rate_limit_errcode(errcode: i64) -> bool {
    matches!(errcode, 45009 | 45033)
}

pub(in crate::integrations::wechat) fn is_wechat_token_expired_errcode(errcode: i64) -> bool {
    matches!(errcode, 40001 | 40014 | 42001)
}

fn redact_wechat_query_and_userinfo(raw: &str) -> String {
    static RE_USERINFO: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    static RE_QUERY_SECRET: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();

    let re_userinfo = RE_USERINFO.get_or_init(|| {
        regex::Regex::new(r"(?i)\b(https?|socks5h?)://[^/\s@]+@").expect("valid url userinfo regex")
    });
    let re_query = RE_QUERY_SECRET.get_or_init(|| {
        regex::Regex::new(r"(?i)([?&](?:corpsecret|access_token|key)=)[^&\s#]+")
            .expect("valid wechat query secret regex")
    });

    let masked_userinfo = re_userinfo.replace_all(raw, "$1://***@");
    re_query
        .replace_all(&masked_userinfo, "${1}[REDACTED]")
        .into_owned()
}

pub(in crate::integrations::wechat) fn redact_wechat_secret(raw: &str, secret: &str) -> String {
    let mut redacted = raw.to_string();
    if !secret.is_empty() {
        redacted = redacted.replace(secret, "[REDACTED]");
        let encoded: String = url::form_urlencoded::byte_serialize(secret.as_bytes()).collect();
        if !encoded.is_empty() && encoded != secret {
            redacted = redacted.replace(&encoded, "[REDACTED]");
            let lower_encoded = encoded.to_ascii_lowercase();
            if lower_encoded != encoded && lower_encoded != secret {
                redacted = redacted.replace(&lower_encoded, "[REDACTED]");
            }
        }
    }
    redact_wechat_query_and_userinfo(&redacted)
}

pub(super) fn parse_token_response(
    tok_status: StatusCode,
    tok_body: &str,
    appsecret: &str,
    can_retry: bool,
) -> TokenParseResult {
    if !tok_status.is_success() {
        let safe_body = redact_wechat_secret(tok_body, appsecret);
        tracing::warn!(
            status = tok_status.as_u16(),
            body_snippet = %truncate_body_for_log(&safe_body, 256),
            "WeChat gettoken returned non-success status"
        );
        return TokenParseResult::HttpStatusError(anyhow!(
            "获取企微 access_token 失败 (HTTP {})",
            tok_status.as_u16()
        ));
    }

    let parsed_val: Value = match serde_json::from_str(tok_body) {
        Ok(val) => val,
        Err(_) => {
            let safe_body = redact_wechat_secret(tok_body, appsecret);
            tracing::warn!(
                status = tok_status.as_u16(),
                body_snippet = %truncate_body_for_log(&safe_body, 256),
                "WeChat gettoken returned non-JSON response"
            );
            return TokenParseResult::AppError(anyhow!(
                "获取企微 access_token 失败 (HTTP {})",
                tok_status.as_u16()
            ));
        }
    };

    let tok_errcode = parsed_val.get("errcode").and_then(|v| v.as_i64());
    match parsed_val
        .get("access_token")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
    {
        Some(token) => {
            let expires_in_secs = parsed_val
                .get("expires_in")
                .and_then(|v| v.as_u64())
                .unwrap_or(WECHAT_TOKEN_DEFAULT_EXPIRES_IN_SECS);
            TokenParseResult::Success {
                access_token: token.to_string(),
                expires_in_secs,
            }
        }
        None => {
            if tok_errcode.is_some_and(is_wechat_rate_limit_errcode) && can_retry {
                return TokenParseResult::RetryRateLimit;
            }
            let safe_body = redact_wechat_secret(tok_body, appsecret);
            tracing::warn!(
                status = tok_status.as_u16(),
                errcode = ?tok_errcode,
                body_snippet = %truncate_body_for_log(&safe_body, 256),
                "WeChat gettoken response missing access_token"
            );
            let err = match tok_errcode {
                Some(code) => anyhow!(
                    "获取企微 access_token 失败 (HTTP {}, 错误码 {})",
                    tok_status.as_u16(),
                    code
                ),
                None => anyhow!("获取企微 access_token 失败 (HTTP {})", tok_status.as_u16()),
            };
            TokenParseResult::AppError(err)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn errcode_predicates_match_documented_codes() {
        assert!(is_wechat_rate_limit_errcode(45009));
        assert!(is_wechat_rate_limit_errcode(45033));
        assert!(!is_wechat_rate_limit_errcode(0));
        assert!(!is_wechat_rate_limit_errcode(40001));

        assert!(is_wechat_token_expired_errcode(40001));
        assert!(is_wechat_token_expired_errcode(40014));
        assert!(is_wechat_token_expired_errcode(42001));
        assert!(!is_wechat_token_expired_errcode(0));
        assert!(!is_wechat_token_expired_errcode(45009));
    }

    #[test]
    fn parse_token_response_handles_http_errors_json_errors_and_defaults() {
        match parse_token_response(StatusCode::BAD_GATEWAY, "down", "sec-1", true) {
            TokenParseResult::HttpStatusError(e) => assert!(e.to_string().contains("HTTP 502")),
            _ => panic!("expected HttpStatusError"),
        }

        match parse_token_response(StatusCode::OK, "not-json", "sec-1", true) {
            TokenParseResult::AppError(e) => assert!(e.to_string().contains("HTTP 200")),
            _ => panic!("expected AppError on invalid JSON"),
        }

        match parse_token_response(
            StatusCode::OK,
            r#"{"errcode":0,"access_token":"tok-1","expires_in":3600}"#,
            "sec-1",
            true,
        ) {
            TokenParseResult::Success {
                access_token,
                expires_in_secs,
            } => {
                assert_eq!(access_token, "tok-1");
                assert_eq!(expires_in_secs, 3600);
            }
            _ => panic!("expected Success"),
        }

        match parse_token_response(
            StatusCode::OK,
            r#"{"access_token":"tok-default"}"#,
            "sec-1",
            false,
        ) {
            TokenParseResult::Success {
                access_token,
                expires_in_secs,
            } => {
                assert_eq!(access_token, "tok-default");
                assert_eq!(expires_in_secs, WECHAT_TOKEN_DEFAULT_EXPIRES_IN_SECS);
            }
            _ => panic!("expected Success with default expiry"),
        }

        assert!(matches!(
            parse_token_response(
                StatusCode::OK,
                r#"{"errcode":45009,"access_token":""}"#,
                "sec-1",
                true
            ),
            TokenParseResult::RetryRateLimit
        ));

        match parse_token_response(StatusCode::OK, r#"{"errcode":45009}"#, "sec-1", false) {
            TokenParseResult::AppError(e) => assert!(e.to_string().contains("45009")),
            _ => panic!("expected AppError when retries exhausted"),
        }

        match parse_token_response(StatusCode::OK, r#"{"errmsg":"no code"}"#, "sec-1", true) {
            TokenParseResult::AppError(e) => {
                let s = e.to_string();
                assert!(s.contains("HTTP 200"));
                assert!(!s.contains("错误码"));
            }
            _ => panic!("expected AppError without errcode"),
        }
    }

    #[test]
    fn redact_wechat_secret_masks_raw_and_percent_encoded_values() {
        let secret = "sec/ret+key=123";
        let raw = "upstream echoed sec/ret+key=123 and sec%2Fret%2Bkey%3D123 in error";
        let redacted = redact_wechat_secret(raw, secret);
        assert!(!redacted.contains(secret));
        assert!(!redacted.contains("sec%2Fret%2Bkey%3D123"));
        assert_eq!(
            redacted,
            "upstream echoed [REDACTED] and [REDACTED] in error"
        );
        assert_eq!(redact_wechat_secret("unchanged", ""), "unchanged");

        let with_query_and_proxy = "proxy http://u:p@10.0.0.2:8080 failed for /cgi-bin/gettoken?corpid=ww1&corpsecret=sec%2fret%2bkey%3d123&access_token=live_tok_999&key=hook_key_888";
        let masked = redact_wechat_secret(with_query_and_proxy, secret);
        assert!(!masked.contains("u:p@"));
        assert!(!masked.contains("sec%2fret%2bkey%3d123"));
        assert!(!masked.contains("live_tok_999"));
        assert!(!masked.contains("hook_key_888"));
        assert!(masked.contains("http://***@10.0.0.2:8080"));
        assert!(masked.contains("access_token=[REDACTED]"));
        assert!(masked.contains("key=[REDACTED]"));
    }
}
