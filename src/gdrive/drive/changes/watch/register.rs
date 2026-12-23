use super::types::{
    parse_watch_registration, WatchChannelRequest, WatchRegistration, WatchRetryPolicy,
};
use crate::gdrive::drive::GdriveDriveClient;
use crate::gdrive::http::{RetryJsonBody, RetryResponseMode, UnrestrictedPostOptions};
use crate::models::GoogleAccount;
use anyhow::Result;
use serde_json::json;
use std::time::Duration;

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
}
