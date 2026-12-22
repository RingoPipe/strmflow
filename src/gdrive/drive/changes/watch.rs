use crate::gdrive::drive::GdriveDriveClient;
use crate::gdrive::http::{
    extract_google_api_error_summary, RetryJsonBody, RetryResponseMode, UnrestrictedPostOptions,
};
use crate::models::GoogleAccount;
use anyhow::{anyhow, Result};
use serde_json::json;
use std::fmt;
use std::time::Duration;

#[derive(Debug)]
struct WatchRegisterHttpError {
    status: u16,
    is_rate_limit: bool,
    retry_after: Option<Duration>,
    summary: Option<String>,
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
struct WatchChannelRequest<'a> {
    drive_id: &'a str,
    is_team_drive: bool,
    page_token: &'a str,
    callback_url: &'a str,
    channel_token: &'a str,
}

#[derive(Clone, Copy)]
struct WatchRetryPolicy {
    max_attempts: u32,
    retry_transient: bool,
    max_retry_delay: Option<Duration>,
}

pub fn watch_register_http_error(err: &anyhow::Error) -> Option<(u16, bool, Option<Duration>)> {
    err.downcast_ref::<WatchRegisterHttpError>()
        .map(|e| (e.status, e.is_rate_limit, e.retry_after))
}

fn parse_watch_registration(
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

impl GdriveDriveClient<'_> {
    async fn register_watch_channel_inner(
        &self,
        acc: &GoogleAccount,
        req: WatchChannelRequest<'_>,
        retry: WatchRetryPolicy,
    ) -> Result<WatchRegistration> {
        let mut q = vec![
            ("pageToken", req.page_token.to_string()),
            ("supportsAllDrives", "true".to_string()),
            ("includeItemsFromAllDrives", "true".to_string()),
        ];
        if req.is_team_drive && req.drive_id != "root" {
            q.push(("driveId", req.drive_id.to_string()));
        }

        let watch_url = self.inner.api_url("/drive/v3/changes/watch");
        let mut channel_id = String::new();
        let mut exp_ms = 0i64;
        let mut build_body = || {
            channel_id = uuid::Uuid::new_v4().to_string();
            exp_ms = (chrono::Utc::now().timestamp() + 6 * 86400 + 12 * 3600) * 1000;
            json!({
                "id": channel_id,
                "type": "web_hook",
                "address": req.callback_url,
                "token": req.channel_token,
                "expiration": exp_ms,
            })
        };
        let val = self
            .inner
            .post_json_unrestricted_with_retry(
                acc,
                &watch_url,
                &q,
                RetryJsonBody::PerAttempt(&mut build_body),
                UnrestrictedPostOptions {
                    max_attempts: retry.max_attempts,
                    retry_transient: retry.retry_transient,
                    max_retry_delay: retry.max_retry_delay,
                    response_mode: RetryResponseMode::StrictJsonOkNoBodyRetry,
                    exhaust_label: "Google Drive Watch",
                    abort_ctx: None,
                },
            )
            .await?;
        parse_watch_registration(&val, channel_id, exp_ms)
    }

    pub async fn register_watch_channel(
        &self,
        acc: &GoogleAccount,
        drive_id: &str,
        is_team_drive: bool,
        page_token: &str,
        callback_url: &str,
        channel_token: &str,
    ) -> Result<WatchRegistration> {
        self.register_watch_channel_inner(
            acc,
            WatchChannelRequest {
                drive_id,
                is_team_drive,
                page_token,
                callback_url,
                channel_token,
            },
            WatchRetryPolicy {
                max_attempts: 4,
                retry_transient: true,
                max_retry_delay: Some(Duration::from_secs(5)),
            },
        )
        .await
    }

    /// Interactive-safe watch registration: at most one forced 401 token refresh,
    /// without retrying transient 429/5xx/network errors on user-facing HTTP routes.
    pub async fn register_watch_channel_interactive(
        &self,
        acc: &GoogleAccount,
        drive_id: &str,
        is_team_drive: bool,
        page_token: &str,
        callback_url: &str,
        channel_token: &str,
    ) -> Result<WatchRegistration> {
        self.register_watch_channel_inner(
            acc,
            WatchChannelRequest {
                drive_id,
                is_team_drive,
                page_token,
                callback_url,
                channel_token,
            },
            WatchRetryPolicy {
                max_attempts: 2,
                retry_transient: false,
                max_retry_delay: None,
            },
        )
        .await
    }

    /// Single-attempt watch registration with 401 refresh and typed `WatchRegisterHttpError`
    /// classification for scheduled background renewal backoff and terminal suppression.
    pub(crate) async fn register_watch_channel_for_scheduler(
        &self,
        acc: &GoogleAccount,
        drive_id: &str,
        is_team_drive: bool,
        page_token: &str,
        callback_url: &str,
        channel_token: &str,
    ) -> Result<WatchRegistration> {
        let mut q = vec![
            ("pageToken", page_token.to_string()),
            ("supportsAllDrives", "true".to_string()),
            ("includeItemsFromAllDrives", "true".to_string()),
        ];
        if is_team_drive && drive_id != "root" {
            q.push(("driveId", drive_id.to_string()));
        }

        let watch_url = self.inner.api_url("/drive/v3/changes/watch");
        let mut attempt = 0u8;
        loop {
            self.inner.acquire_rate_slot_for(acc).await;
            let token = self.inner.auth().get_access_token(acc, attempt > 0).await?;
            let channel_id = uuid::Uuid::new_v4().to_string();
            let exp_ms = (chrono::Utc::now().timestamp() + 6 * 86400 + 12 * 3600) * 1000;

            let resp = self
                .inner
                .get_client()
                .post(&watch_url)
                .bearer_auth(&token)
                .query(&q)
                .json(&json!({
                    "id": channel_id,
                    "type": "web_hook",
                    "address": callback_url,
                    "token": channel_token,
                    "expiration": exp_ms,
                }))
                .send()
                .await?;

            let status = resp.status();
            if status == reqwest::StatusCode::UNAUTHORIZED && attempt == 0 {
                crate::metrics::record_gdrive_retry("POST", "401");
                let _ = resp.text().await;
                attempt += 1;
                continue;
            }

            let parsed_retry_after = if status == reqwest::StatusCode::TOO_MANY_REQUESTS
                || status == reqwest::StatusCode::SERVICE_UNAVAILABLE
                || status == reqwest::StatusCode::FORBIDDEN
            {
                self.inner.parse_retry_after_headers(resp.headers())
            } else {
                None
            };
            let body = resp.text().await?;
            if !status.is_success() {
                let is_rate_limit = status == reqwest::StatusCode::TOO_MANY_REQUESTS
                    || (status == reqwest::StatusCode::FORBIDDEN
                        && (body.contains("rateLimitExceeded")
                            || body.contains("userRateLimitExceeded")));
                let retry_after =
                    if status == reqwest::StatusCode::SERVICE_UNAVAILABLE || is_rate_limit {
                        parsed_retry_after
                    } else {
                        None
                    };
                if is_rate_limit {
                    if let Some(ra) = retry_after {
                        self.inner.apply_retry_after_cooldown(&acc.id, ra);
                    }
                }
                tracing::warn!(
                    drive_id = %drive_id,
                    status = status.as_u16(),
                    is_rate_limit,
                    retry_after_secs = retry_after.map(|d| d.as_secs()),
                    body_snippet = %crate::outbound::truncate_body_for_log(&body, 512),
                    "Changes.Watch registration returned non-success status"
                );
                let summary = extract_google_api_error_summary(&body);
                return Err(anyhow::Error::new(WatchRegisterHttpError {
                    status: status.as_u16(),
                    is_rate_limit,
                    retry_after,
                    summary,
                }));
            }
            let val: serde_json::Value = serde_json::from_str(&body)?;
            return parse_watch_registration(&val, channel_id, exp_ms);
        }
    }

    async fn stop_watch_channel_inner(
        &self,
        acc: &GoogleAccount,
        channel_id: &str,
        resource_id: &str,
        max_attempts: u32,
        retry_transient: bool,
        max_retry_delay: Option<Duration>,
    ) -> Result<()> {
        if channel_id.is_empty() || resource_id.is_empty() {
            return Ok(());
        }
        let stop_url = self.inner.api_url("/drive/v3/channels/stop");
        let body = json!({
            "id": channel_id,
            "resourceId": resource_id,
        });
        self.inner
            .post_json_unrestricted_with_retry(
                acc,
                &stop_url,
                &[],
                RetryJsonBody::Static(&body),
                UnrestrictedPostOptions {
                    max_attempts,
                    retry_transient,
                    max_retry_delay,
                    response_mode: RetryResponseMode::EmptyOrNotFoundSuccess,
                    exhaust_label: "Google Drive Watch Stop",
                    abort_ctx: None,
                },
            )
            .await?;
        Ok(())
    }

    pub async fn stop_watch_channel(
        &self,
        acc: &GoogleAccount,
        channel_id: &str,
        resource_id: &str,
    ) -> Result<()> {
        self.stop_watch_channel_inner(
            acc,
            channel_id,
            resource_id,
            3,
            true,
            Some(Duration::from_secs(5)),
        )
        .await
    }

    /// Interactive-safe watch channel stop: at most one forced 401 token refresh,
    /// without retrying transient 429/5xx/network errors on user-facing HTTP routes.
    pub async fn stop_watch_channel_interactive(
        &self,
        acc: &GoogleAccount,
        channel_id: &str,
        resource_id: &str,
    ) -> Result<()> {
        self.stop_watch_channel_inner(acc, channel_id, resource_id, 2, false, None)
            .await
    }
}
