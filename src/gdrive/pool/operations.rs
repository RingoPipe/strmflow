use super::{GdrivePoolClient, PooledCallOptions};
use crate::gdrive::drive::{
    MetadataUploadSpec, ResumableUploadSpec, StreamDownloadOptions, StreamDownloadRetryPolicy,
};
use crate::job_control::JobControl;
use crate::models::{CloudNode, GoogleAccount, PoolScheduleStrategy};
use anyhow::Result;
use std::path::Path;

/// Borrowed scheduling context shared across pooled Google Drive operations.
#[derive(Clone, Copy)]
pub struct PoolCallCtx<'a> {
    pub candidates: &'a [GoogleAccount],
    pub pool_key: &'a str,
    pub strategy: PoolScheduleStrategy,
    pub cooldown_base_secs: u64,
}

/// Target metadata for pooled file and metadata upload operations.
#[derive(Clone, Copy)]
pub struct UploadFileRequest<'a> {
    pub drive_id: &'a str,
    pub parent_id: &'a str,
    pub existing_file_id: Option<&'a str>,
    pub file_name: &'a str,
}

/// Parameters for pooled Drive `files.copy` operations.
#[derive(Clone, Copy)]
pub struct CopyFileRequest<'a> {
    pub drive_id: &'a str,
    pub file_id: &'a str,
    pub dst_parent_id: &'a str,
    pub new_name: Option<&'a str>,
}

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

    pub async fn list_live_folder_children_pooled(
        &self,
        ctx: PoolCallCtx<'_>,
        drive_id: &str,
        is_team_drive: bool,
        folder_id: &str,
    ) -> Result<Vec<CloudNode>> {
        self.execute_pooled(
            ctx.candidates,
            PooledCallOptions {
                pool_key: ctx.pool_key,
                strategy: ctx.strategy,
                cooldown_base_secs: ctx.cooldown_base_secs,
                drive_id,
                max_attempt_cap: 4,
                require_writable: false,
                record_drive_denied: true,
                empty_pool_msg: "号池内无可用账号",
                download_quota_file_id: None,
                control: None,
            },
            |acc| async move {
                self.inner
                    .drive()
                    .list_live_folder_children(&acc, drive_id, is_team_drive, folder_id)
                    .await
            },
        )
        .await
    }

    pub async fn has_any_live_child_pooled(
        &self,
        ctx: PoolCallCtx<'_>,
        drive_id: &str,
        is_team_drive: bool,
        folder_id: &str,
    ) -> Result<bool> {
        self.execute_pooled(
            ctx.candidates,
            PooledCallOptions {
                pool_key: ctx.pool_key,
                strategy: ctx.strategy,
                cooldown_base_secs: ctx.cooldown_base_secs,
                drive_id,
                max_attempt_cap: 4,
                require_writable: false,
                record_drive_denied: true,
                empty_pool_msg: "号池内无可用账号",
                download_quota_file_id: None,
                control: None,
            },
            |acc| async move {
                self.inner
                    .drive()
                    .has_any_live_child(&acc, drive_id, is_team_drive, folder_id)
                    .await
            },
        )
        .await
    }

    pub async fn trash_file_pooled(
        &self,
        candidates: &[GoogleAccount],
        pool_key: &str,
        strategy: PoolScheduleStrategy,
        cooldown_base_secs: u64,
        drive_id: &str,
        file_id: &str,
    ) -> Result<()> {
        self.execute_pooled(
            candidates,
            PooledCallOptions {
                pool_key,
                strategy,
                cooldown_base_secs,
                drive_id,
                max_attempt_cap: 5,
                require_writable: true,
                record_drive_denied: true,
                empty_pool_msg: "无可用可写账号执行回收操作",
                download_quota_file_id: None,
                control: None,
            },
            |acc| async move { self.inner.drive().trash_file(&acc, file_id).await },
        )
        .await
    }

    pub async fn rename_file_pooled(
        &self,
        ctx: PoolCallCtx<'_>,
        drive_id: &str,
        file_id: &str,
        new_name: &str,
    ) -> Result<()> {
        self.execute_pooled(
            ctx.candidates,
            PooledCallOptions {
                pool_key: ctx.pool_key,
                strategy: ctx.strategy,
                cooldown_base_secs: ctx.cooldown_base_secs,
                drive_id,
                max_attempt_cap: 5,
                require_writable: true,
                record_drive_denied: true,
                empty_pool_msg: "无可用可写账号执行改名操作",
                download_quota_file_id: None,
                control: None,
            },
            |acc| async move {
                self.inner
                    .drive()
                    .rename_file(&acc, file_id, new_name)
                    .await
            },
        )
        .await
    }

    pub async fn move_file_parent_pooled(
        &self,
        ctx: PoolCallCtx<'_>,
        drive_id: &str,
        file_id: &str,
        old_parent_id: &str,
        new_parent_id: &str,
    ) -> Result<()> {
        self.execute_pooled(
            ctx.candidates,
            PooledCallOptions {
                pool_key: ctx.pool_key,
                strategy: ctx.strategy,
                cooldown_base_secs: ctx.cooldown_base_secs,
                drive_id,
                max_attempt_cap: 5,
                require_writable: true,
                record_drive_denied: true,
                empty_pool_msg: "无可用可写账号执行移动操作",
                download_quota_file_id: None,
                control: None,
            },
            |acc| async move {
                self.inner
                    .drive()
                    .move_file_parent(&acc, file_id, old_parent_id, new_parent_id)
                    .await
            },
        )
        .await
    }

    pub async fn upload_metadata_file_pooled(
        &self,
        ctx: PoolCallCtx<'_>,
        req: UploadFileRequest<'_>,
        bytes: &[u8],
    ) -> Result<CloudNode> {
        self.upload_metadata_file_pooled_controlled(
            ctx,
            MetadataUploadSpec {
                drive_id: req.drive_id,
                parent_id: req.parent_id,
                existing_file_id: req.existing_file_id,
                file_name: req.file_name,
                content: bytes,
                control: None,
            },
        )
        .await
    }

    pub async fn upload_metadata_file_pooled_controlled(
        &self,
        ctx: PoolCallCtx<'_>,
        spec: MetadataUploadSpec<'_>,
    ) -> Result<CloudNode> {
        self.execute_pooled(
            ctx.candidates,
            PooledCallOptions {
                pool_key: ctx.pool_key,
                strategy: ctx.strategy,
                cooldown_base_secs: ctx.cooldown_base_secs,
                drive_id: spec.drive_id,
                max_attempt_cap: 5,
                require_writable: true,
                record_drive_denied: true,
                empty_pool_msg: "无可用可写账号执行元数据上传",
                download_quota_file_id: None,
                control: spec.control,
            },
            |acc| async move {
                self.inner
                    .drive()
                    .upload_metadata_file_controlled(&acc, spec)
                    .await
            },
        )
        .await
    }

    pub async fn upload_file_resumable_pooled(
        &self,
        ctx: PoolCallCtx<'_>,
        req: UploadFileRequest<'_>,
        source_path: &Path,
    ) -> Result<CloudNode> {
        self.upload_file_resumable_pooled_controlled(
            ctx,
            ResumableUploadSpec {
                drive_id: req.drive_id,
                parent_id: req.parent_id,
                existing_file_id: req.existing_file_id,
                file_name: req.file_name,
                source_path,
                control: None,
            },
        )
        .await
    }

    pub async fn upload_file_resumable_pooled_controlled(
        &self,
        ctx: PoolCallCtx<'_>,
        spec: ResumableUploadSpec<'_>,
    ) -> Result<CloudNode> {
        self.execute_pooled(
            ctx.candidates,
            PooledCallOptions {
                pool_key: ctx.pool_key,
                strategy: ctx.strategy,
                cooldown_base_secs: ctx.cooldown_base_secs,
                drive_id: spec.drive_id,
                max_attempt_cap: 5,
                require_writable: true,
                record_drive_denied: true,
                empty_pool_msg: "无可用可写账号执行文件上传",
                download_quota_file_id: None,
                control: spec.control,
            },
            |acc| async move {
                self.inner
                    .drive()
                    .upload_file_resumable_controlled(&acc, spec)
                    .await
            },
        )
        .await
    }

    pub async fn create_folder_pooled(
        &self,
        ctx: PoolCallCtx<'_>,
        drive_id: &str,
        parent_id: &str,
        name: &str,
    ) -> Result<CloudNode> {
        self.execute_pooled(
            ctx.candidates,
            PooledCallOptions {
                pool_key: ctx.pool_key,
                strategy: ctx.strategy,
                cooldown_base_secs: ctx.cooldown_base_secs,
                drive_id,
                max_attempt_cap: 5,
                require_writable: true,
                record_drive_denied: true,
                empty_pool_msg: "无可用可写账号执行目录创建操作",
                download_quota_file_id: None,
                control: None,
            },
            |acc| async move {
                self.inner
                    .drive()
                    .create_folder(&acc, drive_id, parent_id, name)
                    .await
            },
        )
        .await
    }

    pub async fn copy_file_pooled(
        &self,
        ctx: PoolCallCtx<'_>,
        req: CopyFileRequest<'_>,
    ) -> Result<CloudNode> {
        self.execute_pooled(
            ctx.candidates,
            PooledCallOptions {
                pool_key: ctx.pool_key,
                strategy: ctx.strategy,
                cooldown_base_secs: ctx.cooldown_base_secs,
                drive_id: req.drive_id,
                max_attempt_cap: 5,
                require_writable: true,
                // Do not permanently poison dst_drive denied_drives on 403/404 from files.copy,
                // since those errors may reflect missing/unreadable source files or source drives.
                record_drive_denied: false,
                empty_pool_msg: "无可用可写账号执行文件复制操作",
                download_quota_file_id: None,
                control: None,
            },
            |acc| async move {
                self.inner
                    .drive()
                    .copy_file(
                        &acc,
                        req.drive_id,
                        req.file_id,
                        req.dst_parent_id,
                        req.new_name,
                    )
                    .await
            },
        )
        .await
    }
}
