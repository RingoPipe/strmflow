use super::PoolCallCtx;
use crate::gdrive::pool::{GdrivePoolClient, PooledCallOptions};
use crate::models::{CloudNode, GoogleAccount, PoolScheduleStrategy};
use anyhow::Result;

/// Parameters for pooled Drive `files.copy` operations.
#[derive(Clone, Copy)]
pub struct CopyFileRequest<'a> {
    pub drive_id: &'a str,
    pub file_id: &'a str,
    pub dst_parent_id: &'a str,
    pub new_name: Option<&'a str>,
}

impl GdrivePoolClient<'_> {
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
