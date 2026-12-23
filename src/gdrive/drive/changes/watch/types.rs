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
                .and_then(|s| s.parse::<i64>().ok())
                .or_else(|| v.as_i64())
        })
        .unwrap_or(default_exp_ms);
    Ok(WatchRegistration {
        channel_id,
        resource_id: res_id,
        expiration_ms: final_exp,
    })
}
