mod helpers;
mod transfer;

use self::helpers::{initial_expected_length, DownloadRequest, PartFileTarget};
use super::{StreamDownloadOptions, StreamDownloadRetryPolicy};
use crate::gdrive::drive::GdriveDriveClient;
use crate::job_control::JobControl;
use crate::models::GoogleAccount;
use anyhow::Result;
use std::path::Path;

impl GdriveDriveClient<'_> {
    pub async fn download_file_to_path(
        &self,
        acc: &GoogleAccount,
        file_id: &str,
        target: &Path,
    ) -> Result<u64> {
        self.download_file_to_path_controlled(acc, file_id, target, None)
            .await
    }

    pub async fn download_file_to_path_controlled(
        &self,
        acc: &GoogleAccount,
        file_id: &str,
        target: &Path,
        control: Option<&JobControl>,
    ) -> Result<u64> {
        self.download_file_to_path_with_options(
            acc,
            file_id,
            target,
            StreamDownloadOptions {
                range_header: None,
                policy: StreamDownloadRetryPolicy::full(),
                control,
            },
        )
        .await
    }

    pub(in crate::gdrive) async fn download_file_to_path_with_options(
        &self,
        acc: &GoogleAccount,
        file_id: &str,
        target: &Path,
        opts: StreamDownloadOptions<'_>,
    ) -> Result<u64> {
        let safe_file_id = crate::gdrive::drive::validate_and_encode_drive_id(file_id, "file_id")?;
        let url = self.inner.drive_v3_url(&format!("/files/{}", safe_file_id));
        self.download_file_to_path_from_url_with_options(acc, &url, file_id, target, opts)
            .await
    }

    #[cfg(test)]
    pub(in crate::gdrive) async fn download_file_to_path_from_url(
        &self,
        acc: &GoogleAccount,
        url: &str,
        file_id: &str,
        target: &Path,
    ) -> Result<u64> {
        self.download_file_to_path_from_url_with_options(
            acc,
            url,
            file_id,
            target,
            StreamDownloadOptions {
                range_header: None,
                policy: StreamDownloadRetryPolicy::full(),
                control: None,
            },
        )
        .await
    }

    pub(in crate::gdrive) async fn download_file_to_path_from_url_with_options(
        &self,
        acc: &GoogleAccount,
        url: &str,
        file_id: &str,
        target: &Path,
        opts: StreamDownloadOptions<'_>,
    ) -> Result<u64> {
        let req = DownloadRequest::new(acc, url, file_id, opts);
        let initial_resp = self
            .download_file_stream_from_url_with_range(acc, url, file_id, None, opts)
            .await?;
        let expected_len = initial_expected_length(&initial_resp);
        let part_target = PartFileTarget::prepare(target).await?;

        let write_result = self
            .execute_resumable_download(&req, &part_target, initial_resp, expected_len)
            .await;

        part_target.finish(write_result).await
    }
}
