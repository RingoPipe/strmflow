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

pub(super) fn parse_token_response(
    tok_status: StatusCode,
    tok_body: &str,
    can_retry: bool,
) -> TokenParseResult {
    if !tok_status.is_success() {
        tracing::warn!(
            status = tok_status.as_u16(),
            body_snippet = %truncate_body_for_log(tok_body, 256),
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
            tracing::warn!(
                status = tok_status.as_u16(),
                body_snippet = %truncate_body_for_log(tok_body, 256),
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
            tracing::warn!(
                status = tok_status.as_u16(),
                errcode = ?tok_errcode,
                body_snippet = %truncate_body_for_log(tok_body, 256),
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
