use super::PoolCallCtx;
use crate::gdrive::drive::{StreamDownloadOptions, StreamDownloadRetryPolicy};
use crate::gdrive::pool::{GdrivePoolClient, PooledCallOptions};
use crate::job_control::JobControl;
use crate::models::{GoogleAccount, PoolScheduleStrategy};
use anyhow::Result;
use std::path::Path;

impl GdrivePoolClient<'_> {
    pub async fn download_file_bytes_pooled(
        &self,
        candidates: &[GoogleAccount],
        pool_key: &str,
        strategy: PoolScheduleStrategy,
        cooldown_base_secs: u64,
        drive_id: &str,
        file_id: &str,
    ) -> Result<Vec<u8>> {
        self.download_file_bytes_pooled_controlled(
            PoolCallCtx {
                candidates,
                pool_key,
                strategy,
                cooldown_base_secs,
            },
            drive_id,
            file_id,
            None,
        )
        .await
    }

    pub async fn download_file_bytes_pooled_controlled(
        &self,
        ctx: PoolCallCtx<'_>,
        drive_id: &str,
        file_id: &str,
        control: Option<&JobControl>,
    ) -> Result<Vec<u8>> {
        self.execute_pooled(
            ctx.candidates,
            PooledCallOptions {
                pool_key: ctx.pool_key,
                strategy: ctx.strategy,
                cooldown_base_secs: ctx.cooldown_base_secs,
                drive_id,
                max_attempt_cap: 5,
                require_writable: false,
                record_drive_denied: true,
                empty_pool_msg: "号池内无可用账号",
                download_quota_file_id: Some(file_id),
                control,
            },
            |acc| async move {
                self.inner
                    .drive()
                    .download_file_bytes_controlled(&acc, file_id, control)
                    .await
            },
        )
        .await
    }

    pub async fn download_file_to_path_pooled(
        &self,
        ctx: PoolCallCtx<'_>,
        drive_id: &str,
        file_id: &str,
        target: &Path,
    ) -> Result<u64> {
        self.download_file_to_path_pooled_controlled(ctx, drive_id, file_id, target, None)
            .await
    }

    pub async fn download_file_to_path_pooled_controlled(
        &self,
        ctx: PoolCallCtx<'_>,
        drive_id: &str,
        file_id: &str,
        target: &Path,
        control: Option<&JobControl>,
    ) -> Result<u64> {
        let policy = StreamDownloadRetryPolicy::for_pool_size(ctx.candidates.len());
        self.execute_pooled(
            ctx.candidates,
            PooledCallOptions {
                pool_key: ctx.pool_key,
                strategy: ctx.strategy,
                cooldown_base_secs: ctx.cooldown_base_secs,
                drive_id,
                max_attempt_cap: 5,
                require_writable: false,
                record_drive_denied: true,
                empty_pool_msg: "号池内无可用账号",
                download_quota_file_id: Some(file_id),
                control,
            },
            |acc| async move {
                self.inner
                    .drive()
                    .download_file_to_path_with_options(
                        &acc,
                        file_id,
                        target,
                        StreamDownloadOptions {
                            range_header: None,
                            policy,
                            control,
                        },
                    )
                    .await
            },
        )
        .await
    }

    pub async fn download_file_stream_pooled(
        &self,
        candidates: &[GoogleAccount],
        pool_key: &str,
        strategy: PoolScheduleStrategy,
        cooldown_base_secs: u64,
        drive_id: &str,
        file_id: &str,
    ) -> Result<reqwest::Response> {
        self.download_file_stream_pooled_range(
            PoolCallCtx {
                candidates,
                pool_key,
                strategy,
                cooldown_base_secs,
            },
            drive_id,
            file_id,
            None,
        )
        .await
    }

    pub async fn download_file_stream_pooled_range(
        &self,
        ctx: PoolCallCtx<'_>,
        drive_id: &str,
        file_id: &str,
        range_header: Option<&str>,
    ) -> Result<reqwest::Response> {
        let policy = StreamDownloadRetryPolicy::for_pool_size(ctx.candidates.len());
        self.execute_pooled(
            ctx.candidates,
            PooledCallOptions {
                pool_key: ctx.pool_key,
                strategy: ctx.strategy,
                cooldown_base_secs: ctx.cooldown_base_secs,
                drive_id,
                max_attempt_cap: 5,
                require_writable: false,
                record_drive_denied: true,
                empty_pool_msg: "号池内无可用账号",
                download_quota_file_id: Some(file_id),
                control: None,
            },
            |acc| async move {
                self.inner
                    .drive()
                    .download_file_stream_with_policy(&acc, file_id, range_header, policy)
                    .await
            },
        )
        .await
    }
}
