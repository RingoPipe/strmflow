use super::types::{parse_watch_registration, WatchRegisterHttpError, WatchRegistration};
use crate::gdrive::drive::GdriveDriveClient;
use crate::gdrive::http::extract_google_api_error_summary;
use crate::models::GoogleAccount;
use anyhow::Result;
use serde_json::json;

impl GdriveDriveClient<'_> {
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
}
