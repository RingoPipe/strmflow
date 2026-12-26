use super::{BoxFuture, CloudSourceProvider, SourceTestResult, TreePullRequest, TreePullResult};
use crate::gdrive::{GoogleDriveHub, PooledPullPlan, ShardedPullCallbacks, ShardedPullConfig};
use crate::job_control::JobControl;
use crate::models::{CloudProviderType, DriveRecord, GoogleAccount, PoolScheduleStrategy};
use anyhow::{anyhow, bail, Result};
use std::path::Path;
use std::sync::Arc;

pub struct GoogleDrivePullParams {
    pub primary_account: GoogleAccount,
    pub pool_accounts: Vec<GoogleAccount>,
    pub pool_key: String,
    pub strategy: PoolScheduleStrategy,
    pub plan: PooledPullPlan,
    pub cooldown_base_secs: u64,
}

#[derive(Clone)]
pub struct GoogleDriveProvider {
    hub: GoogleDriveHub,
}

impl GoogleDriveProvider {
    pub fn new(hub: GoogleDriveHub) -> Self {
        Self { hub }
    }
}

impl CloudSourceProvider for GoogleDriveProvider {
    fn provider_type(&self) -> CloudProviderType {
        CloudProviderType::GoogleDrive
    }

    fn test_connection<'a>(
        &'a self,
        drive: &'a DriveRecord,
    ) -> BoxFuture<'a, Result<SourceTestResult>> {
        Box::pin(async move {
            Ok(SourceTestResult {
                ok: true,
                provider_type: CloudProviderType::GoogleDrive,
                version: "v3".to_string(),
                root_path: drive.drive_id.clone(),
                sample_entries: 0,
                message: format!("Google Drive [{}] 配置有效", drive.drive_name),
            })
        })
    }

    fn pull_tree<'a>(
        &'a self,
        req: TreePullRequest<'a>,
    ) -> BoxFuture<'a, Result<Option<TreePullResult>>> {
        Box::pin(async move {
            let params = req.gdrive_params.ok_or_else(|| {
                anyhow!("GoogleDriveProvider::pull_tree 缺少 GoogleDrivePullParams")
            })?;
            let on_progress_cb = req.on_progress;
            let on_log_cb = req.on_log;
            let pulled = self
                .hub
                .tree()
                .pull_full_drive_tree_pooled(
                    &params.primary_account,
                    &params.pool_accounts,
                    ShardedPullConfig {
                        pool_key: params.pool_key,
                        drive_id: req.drive.drive_id.clone(),
                        is_team_drive: req.drive.is_team_drive,
                        strategy: params.strategy,
                        plan: params.plan,
                        cooldown_base_secs: params.cooldown_base_secs,
                        control: req.control,
                    },
                    ShardedPullCallbacks {
                        on_progress: move |page, cnt, cur_workers, is_calibrating| {
                            if let Some(ref cb) = on_progress_cb {
                                cb(page, cnt, cur_workers, is_calibrating);
                            }
                        },
                        on_calibration_log: move |msg| {
                            if let Some(ref cb) = on_log_cb {
                                cb(msg);
                            }
                        },
                    },
                )
                .await?;
            Ok(pulled.map(|res| TreePullResult {
                start_token: res.start_token,
                nodes: res.nodes,
                calibrated_workers: res.calibrated_workers,
                calibration_finalized: res.calibration_finalized,
            }))
        })
    }

    fn download_file_to_path<'a>(
        &'a self,
        _drive: &'a DriveRecord,
        _remote_path: &'a str,
        _dst: &'a Path,
        _control: Option<Arc<JobControl>>,
    ) -> BoxFuture<'a, Result<u64>> {
        Box::pin(async move {
            bail!("GoogleDriveProvider 元数据下载由 MetadataTransferPipeline SA 池调度执行")
        })
    }
}
