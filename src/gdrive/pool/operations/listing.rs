use super::PoolCallCtx;
use crate::gdrive::pool::{GdrivePoolClient, PooledCallOptions};
use crate::models::CloudNode;
use anyhow::Result;

impl GdrivePoolClient<'_> {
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
}
