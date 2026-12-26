use super::{BoxFuture, CloudSourceProvider, SourceTestResult, TreePullRequest, TreePullResult};
use crate::gdrive::{GoogleDriveHub, PooledPullPlan, ShardedPullCallbacks, ShardedPullConfig};
use crate::job_control::JobControl;
use crate::models::{CloudProviderType, DriveRecord, GoogleAccount, PoolScheduleStrategy};
use anyhow::{anyhow, bail, Result};
use std::fmt;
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

impl fmt::Debug for GoogleDrivePullParams {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("GoogleDrivePullParams")
            .field("primary_account_id", &self.primary_account.id)
            .field("pool_accounts_len", &self.pool_accounts.len())
            .field("pool_key", &self.pool_key)
            .field("strategy", &self.strategy)
            .field("cooldown_base_secs", &self.cooldown_base_secs)
            .finish_non_exhaustive()
    }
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
            let drive_id = drive.drive_id.trim();
            if drive_id.is_empty() {
                bail!("Google Drive 缺少有效的 drive_id");
            }
            Ok(SourceTestResult {
                ok: true,
                provider_type: CloudProviderType::GoogleDrive,
                version: "v3".to_string(),
                root_path: drive_id.to_string(),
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cloud_source::ProviderCapabilities;

    fn sample_gdrive_record() -> DriveRecord {
        DriveRecord {
            drive_id: "0A-test-team-drive".to_string(),
            account_id: "acc-1".to_string(),
            watch_account_id: String::new(),
            pool_id: String::new(),
            pull_concurrency_mode: "auto".to_string(),
            pull_concurrency: 0,
            pull_stream_cap: 0,
            pull_calibrated_at: None,
            drive_name: "Movies Team Drive".to_string(),
            remark: String::new(),
            is_team_drive: true,
            start_page_token: String::new(),
            watch_channel_id: String::new(),
            watch_resource_id: String::new(),
            watch_expiration: None,
            total_nodes: 0,
            last_full_sync_at: None,
            last_inc_sync_at: None,
            provider_type: CloudProviderType::GoogleDrive,
            provider_config_json: "{}".to_string(),
        }
    }

    fn build_test_provider() -> GoogleDriveProvider {
        let hub = GoogleDriveHub::new("", 10.0).expect("build GoogleDriveHub");
        GoogleDriveProvider::new(hub)
    }

    #[test]
    fn test_gdrive_provider_type_and_capabilities() {
        let provider = build_test_provider();
        assert_eq!(provider.provider_type(), CloudProviderType::GoogleDrive);
        assert_eq!(
            provider.capabilities(),
            ProviderCapabilities {
                supports_incremental_cursor: true,
                supports_push_watch: true,
                supports_cloud_dedupe: true,
                supports_direct_meta_download: true,
            }
        );
    }

    #[tokio::test]
    async fn test_gdrive_provider_test_connection_returns_drive_metadata() {
        let provider = build_test_provider();
        let drive = sample_gdrive_record();
        let res = provider
            .test_connection(&drive)
            .await
            .expect("test_connection succeeds");
        assert!(res.ok);
        assert_eq!(res.provider_type, CloudProviderType::GoogleDrive);
        assert_eq!(res.version, "v3");
        assert_eq!(res.root_path, drive.drive_id);
        assert_eq!(res.sample_entries, 0);
        assert!(res.message.contains(&drive.drive_name));
    }

    #[tokio::test]
    async fn test_gdrive_provider_pull_tree_requires_gdrive_params() {
        let provider = build_test_provider();
        let drive = sample_gdrive_record();
        let err = provider
            .pull_tree(TreePullRequest {
                drive: &drive,
                control: None,
                on_progress: None,
                on_log: None,
                gdrive_params: None,
                openlist_cached_tree: None,
            })
            .await
            .err()
            .expect("pull_tree without gdrive_params must fail");
        assert!(
            err.to_string().contains("GoogleDrivePullParams"),
            "unexpected error: {}",
            err
        );
    }

    #[tokio::test]
    async fn test_gdrive_provider_download_file_to_path_returns_pipeline_error() {
        let provider = build_test_provider();
        let drive = sample_gdrive_record();
        let err = provider
            .download_file_to_path(&drive, "/movie.nfo", Path::new("/tmp/movie.nfo"), None)
            .await
            .expect_err("direct download_file_to_path must be rejected for GoogleDriveProvider");
        assert!(
            err.to_string().contains("MetadataTransferPipeline"),
            "unexpected error: {}",
            err
        );
    }

    #[tokio::test]
    async fn test_gdrive_provider_test_connection_rejects_empty_drive_id() {
        let provider = build_test_provider();
        let mut drive = sample_gdrive_record();
        drive.drive_id = "   ".to_string();
        let err = provider
            .test_connection(&drive)
            .await
            .expect_err("empty drive_id must fail");
        assert!(err.to_string().contains("drive_id"));
    }

    #[test]
    fn test_gdrive_pull_params_debug_redacts_account_secrets() {
        let mut acct: GoogleAccount = serde_json::from_value(serde_json::json!({
            "id": "acc-42",
            "name": "Primary",
            "email": "sa@example.iam.gserviceaccount.com",
            "client_secret": "super-secret-client-secret",
            "refresh_token": "super-secret-refresh-token",
            "sa_private_key": "-----BEGIN PRIVATE KEY-----SECRET-----END PRIVATE KEY-----"
        }))
        .expect("deserialize GoogleAccount");
        acct.sa_project_id = "proj-1".to_string();

        let params = GoogleDrivePullParams {
            primary_account: acct.clone(),
            pool_accounts: vec![acct],
            pool_key: "pool-1".to_string(),
            strategy: PoolScheduleStrategy::RoundRobin,
            plan: PooledPullPlan {
                fixed_workers: 4,
                max_streams: 8,
                calibrate: false,
            },
            cooldown_base_secs: 30,
        };

        let dbg = format!("{:?}", params);
        assert!(dbg.contains("acc-42"));
        assert!(dbg.contains("pool_accounts_len: 1"));
        assert!(!dbg.contains("super-secret-client-secret"));
        assert!(!dbg.contains("super-secret-refresh-token"));
        assert!(!dbg.contains("BEGIN PRIVATE KEY"));
    }
}
