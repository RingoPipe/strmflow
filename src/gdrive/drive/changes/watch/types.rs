use anyhow::{anyhow, Result};
use std::fmt;
use std::time::Duration;

#[derive(Debug)]
pub(super) struct WatchRegisterHttpError {
    pub(super) status: u16,
    pub(super) is_rate_limit: bool,
    pub(super) retry_after: Option<Duration>,
    pub(super) summary: Option<String>,
}

impl fmt::Display for WatchRegisterHttpError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.summary {
            Some(summary) => write!(
                f,
                "注册 Google Push 通知通道失败 (HTTP {})：{}",
                self.status, summary
            ),
            None => write!(f, "注册 Google Push 通知通道失败 (HTTP {})", self.status),
        }
    }
}

impl std::error::Error for WatchRegisterHttpError {}

#[derive(Debug, Clone)]
pub struct WatchRegistration {
    pub channel_id: String,
    pub resource_id: String,
    pub expiration_ms: i64,
}

#[derive(Clone, Copy)]
pub(super) struct WatchChannelRequest<'a> {
    pub(super) drive_id: &'a str,
    pub(super) is_team_drive: bool,
    pub(super) page_token: &'a str,
    pub(super) callback_url: &'a str,
    pub(super) channel_token: &'a str,
}

#[derive(Clone, Copy)]
pub(super) struct WatchRetryPolicy {
    pub(super) max_attempts: u32,
    pub(super) retry_transient: bool,
    pub(super) max_retry_delay: Option<Duration>,
}

pub fn watch_register_http_error(err: &anyhow::Error) -> Option<(u16, bool, Option<Duration>)> {
    err.downcast_ref::<WatchRegisterHttpError>()
        .map(|e| (e.status, e.is_rate_limit, e.retry_after))
}

pub(super) fn parse_watch_registration(
    val: &serde_json::Value,
    channel_id: String,
    default_exp_ms: i64,
) -> Result<WatchRegistration> {
    let res_id = val
        .get("resourceId")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| anyhow!("Google Drive Push 通知通道注册响应缺少有效 resourceId"))?
        .to_string();
    let final_exp = val
        .get("expiration")
        .and_then(|v| {
            v.as_str()
                .and_then(|s| s.trim().parse::<i64>().ok())
                .or_else(|| v.as_i64())
        })
        .unwrap_or(default_exp_ms);
    Ok(WatchRegistration {
        channel_id,
        resource_id: res_id,
        expiration_ms: final_exp,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn test_parse_watch_registration_variants_and_missing_resource_id() {
        let reg_str = parse_watch_registration(
            &json!({ "resourceId": " res-1 ", "expiration": "1700001234000" }),
            "ch-1".to_string(),
            999,
        )
        .unwrap();
        assert_eq!(reg_str.channel_id, "ch-1");
        assert_eq!(reg_str.resource_id, "res-1");
        assert_eq!(reg_str.expiration_ms, 1_700_001_234_000);

        let reg_num = parse_watch_registration(
            &json!({ "resourceId": "res-2", "expiration": 1_700_009_999_000i64 }),
            "ch-2".to_string(),
            999,
        )
        .unwrap();
        assert_eq!(reg_num.expiration_ms, 1_700_009_999_000);

        // Missing or unparseable expiration falls back to default_exp_ms.
        let reg_default = parse_watch_registration(
            &json!({ "resourceId": "res-3", "expiration": "invalid" }),
            "ch-3".to_string(),
            123_456,
        )
        .unwrap();
        assert_eq!(reg_default.expiration_ms, 123_456);

        assert!(parse_watch_registration(&json!({}), "ch-4".to_string(), 1).is_err());
        assert!(
            parse_watch_registration(&json!({ "resourceId": "   " }), "ch-5".to_string(), 1)
                .is_err()
        );
    }

    #[test]
    fn test_watch_register_http_error_display_and_downcast() {
        let with_summary = anyhow::Error::new(WatchRegisterHttpError {
            status: 429,
            is_rate_limit: true,
            retry_after: Some(Duration::from_secs(45)),
            summary: Some("Rate Limit Exceeded".to_string()),
        });
        assert!(with_summary.to_string().contains("HTTP 429"));
        assert!(with_summary.to_string().contains("Rate Limit Exceeded"));
        assert_eq!(
            watch_register_http_error(&with_summary),
            Some((429, true, Some(Duration::from_secs(45))))
        );

        let without_summary = anyhow::Error::new(WatchRegisterHttpError {
            status: 400,
            is_rate_limit: false,
            retry_after: None,
            summary: None,
        });
        assert!(without_summary.to_string().contains("HTTP 400"));
        assert!(!without_summary.to_string().contains('：'));
        assert_eq!(
            watch_register_http_error(&without_summary),
            Some((400, false, None))
        );

        let unrelated = anyhow!("plain error");
        assert_eq!(watch_register_http_error(&unrelated), None);
    }
}
