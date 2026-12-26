use crate::gdrive::drive::GdriveDriveClient;
use crate::gdrive::http::{RetryJsonBody, RetryResponseMode, UnrestrictedPostOptions};
use crate::models::GoogleAccount;
use anyhow::Result;
use serde_json::json;
use std::time::Duration;

impl GdriveDriveClient<'_> {
    async fn stop_watch_channel_inner(
        &self,
        acc: &GoogleAccount,
        channel_id: &str,
        resource_id: &str,
        max_attempts: u32,
        retry_transient: bool,
        max_retry_delay: Option<Duration>,
    ) -> Result<()> {
        let channel_id = channel_id.trim();
        let resource_id = resource_id.trim();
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
