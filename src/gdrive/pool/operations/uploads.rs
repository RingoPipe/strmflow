use super::PoolCallCtx;
use crate::gdrive::drive::{MetadataUploadSpec, ResumableUploadSpec};
use crate::gdrive::pool::{GdrivePoolClient, PooledCallOptions};
use crate::models::CloudNode;
use anyhow::Result;
use std::path::Path;

/// Target metadata for pooled file and metadata upload operations.
#[derive(Clone, Copy)]
pub struct UploadFileRequest<'a> {
    pub drive_id: &'a str,
    pub parent_id: &'a str,
    pub existing_file_id: Option<&'a str>,
    pub file_name: &'a str,
}

impl GdrivePoolClient<'_> {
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
}
