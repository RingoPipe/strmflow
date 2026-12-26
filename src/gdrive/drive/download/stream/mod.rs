mod request;
mod retry;

use self::retry::StreamRetryState;
use super::{StreamDownloadOptions, StreamDownloadRetryPolicy};
use crate::gdrive::drive::GdriveDriveClient;
use crate::gdrive::RequestAbortCtx;
use crate::models::GoogleAccount;
use anyhow::Result;

impl GdriveDriveClient<'_> {
    pub async fn download_file_stream(
        &self,
        acc: &GoogleAccount,
        file_id: &str,
    ) -> Result<reqwest::Response> {
        self.download_file_stream_with_range_header(acc, file_id, None)
            .await
    }

    pub async fn download_file_stream_with_range_header(
        &self,
        acc: &GoogleAccount,
        file_id: &str,
        range_header: Option<&str>,
    ) -> Result<reqwest::Response> {
        self.download_file_stream_with_policy(
            acc,
            file_id,
            range_header,
            StreamDownloadRetryPolicy::full(),
        )
        .await
    }

    pub(in crate::gdrive) async fn download_file_stream_with_policy(
        &self,
        acc: &GoogleAccount,
        file_id: &str,
        range_header: Option<&str>,
        policy: StreamDownloadRetryPolicy,
    ) -> Result<reqwest::Response> {
        let safe_file_id = crate::gdrive::drive::validate_and_encode_drive_id(file_id, "file_id")?;
        let url = self.inner.drive_v3_url(&format!("/files/{}", safe_file_id));
        self.download_file_stream_from_url_with_options(
            acc,
            &url,
            file_id,
            StreamDownloadOptions {
                range_header,
                policy,
                control: None,
            },
        )
        .await
    }

    #[cfg(test)]
    pub(in crate::gdrive) async fn download_file_stream_from_url(
        &self,
        acc: &GoogleAccount,
        url: &str,
        file_id: &str,
    ) -> Result<reqwest::Response> {
        self.download_file_stream_from_url_with_options(
            acc,
            url,
            file_id,
            StreamDownloadOptions {
                range_header: None,
                policy: StreamDownloadRetryPolicy::full(),
                control: None,
            },
        )
        .await
    }

    pub(super) async fn download_file_stream_from_url_with_range(
        &self,
        acc: &GoogleAccount,
        url: &str,
        file_id: &str,
        range_start: Option<u64>,
        opts: StreamDownloadOptions<'_>,
    ) -> Result<reqwest::Response> {
        let raw = range_start
            .filter(|&s| s > 0)
            .map(|s| format!("bytes={}-", s));
        self.download_file_stream_from_url_with_options(
            acc,
            url,
            file_id,
            StreamDownloadOptions {
                range_header: raw.as_deref(),
                policy: opts.policy,
                control: opts.control,
            },
        )
        .await
    }

    pub(in crate::gdrive) async fn download_file_stream_from_url_with_options(
        &self,
        acc: &GoogleAccount,
        url: &str,
        file_id: &str,
        opts: StreamDownloadOptions<'_>,
    ) -> Result<reqwest::Response> {
        let abort_ctx = opts.control.map(|c| RequestAbortCtx::from_control(Some(c)));
        let client = self.inner.get_transfer_client();
        let mut retry_state = StreamRetryState::new(opts.policy);
        loop {
            match self
                .send_stream_download_request(&client, acc, url, opts.range_header, abort_ctx)
                .await?
            {
                Ok(resp) if resp.status().is_success() => return Ok(resp),
                Ok(resp) => {
                    self.handle_stream_error_response(
                        acc,
                        file_id,
                        resp,
                        abort_ctx,
                        &mut retry_state,
                    )
                    .await?;
                }
                Err(e) => {
                    self.handle_stream_network_error(file_id, e, abort_ctx, &mut retry_state)
                        .await?;
                }
            }
        }
    }
}
