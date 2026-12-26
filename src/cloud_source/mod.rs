pub mod gdrive;
pub mod openlist;
pub mod throttle;

pub use gdrive::{GoogleDriveProvider, GoogleDrivePullParams};
pub use openlist::{openlist_node_id, OpenListCachedTree, OpenListProvider};
pub use throttle::{DriveRateLimiter, RateLimiterRegistry};

use crate::job_control::JobControl;
use crate::models::{CloudNode, CloudProviderType, DriveRecord};
use anyhow::Result;
use std::future::Future;
use std::path::Path;
use std::pin::Pin;
use std::sync::Arc;

pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProviderCapabilities {
    pub supports_incremental_cursor: bool,
    pub supports_push_watch: bool,
    pub supports_cloud_dedupe: bool,
    pub supports_direct_meta_download: bool,
}

impl CloudProviderType {
    pub const fn capabilities(self) -> ProviderCapabilities {
        match self {
            Self::GoogleDrive => ProviderCapabilities {
                supports_incremental_cursor: true,
                supports_push_watch: true,
                supports_cloud_dedupe: true,
                supports_direct_meta_download: true,
            },
            Self::OpenList => ProviderCapabilities {
                supports_incremental_cursor: false,
                supports_push_watch: false,
                supports_cloud_dedupe: false,
                supports_direct_meta_download: true,
            },
        }
    }
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct SourceTestResult {
    pub ok: bool,
    pub provider_type: CloudProviderType,
    pub version: String,
    pub root_path: String,
    pub sample_entries: usize,
    pub message: String,
}

pub struct TreePullResult {
    pub start_token: String,
    pub nodes: Vec<CloudNode>,
    pub calibrated_workers: Option<usize>,
    pub calibration_finalized: bool,
}

pub type TreePullProgressCb = Arc<dyn Fn(usize, usize, usize, bool) + Send + Sync>;
pub type TreePullLogCb = Arc<dyn Fn(String) + Send + Sync>;

pub struct TreePullRequest<'a> {
    pub drive: &'a DriveRecord,
    pub control: Option<Arc<JobControl>>,
    pub on_progress: Option<TreePullProgressCb>,
    pub on_log: Option<TreePullLogCb>,
    pub gdrive_params: Option<GoogleDrivePullParams>,
    pub openlist_cached_tree: Option<OpenListCachedTree>,
}

pub trait CloudSourceProvider: Send + Sync {
    fn provider_type(&self) -> CloudProviderType;

    fn capabilities(&self) -> ProviderCapabilities {
        self.provider_type().capabilities()
    }

    fn test_connection<'a>(
        &'a self,
        drive: &'a DriveRecord,
    ) -> BoxFuture<'a, Result<SourceTestResult>>;

    fn pull_tree<'a>(
        &'a self,
        req: TreePullRequest<'a>,
    ) -> BoxFuture<'a, Result<Option<TreePullResult>>>;

    fn download_file_to_path<'a>(
        &'a self,
        drive: &'a DriveRecord,
        remote_path: &'a str,
        dst: &'a Path,
        control: Option<Arc<JobControl>>,
    ) -> BoxFuture<'a, Result<u64>>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_provider_capabilities_matrix() {
        let gd = CloudProviderType::GoogleDrive.capabilities();
        assert_eq!(
            gd,
            ProviderCapabilities {
                supports_incremental_cursor: true,
                supports_push_watch: true,
                supports_cloud_dedupe: true,
                supports_direct_meta_download: true,
            }
        );

        let ol = CloudProviderType::OpenList.capabilities();
        assert_eq!(
            ol,
            ProviderCapabilities {
                supports_incremental_cursor: false,
                supports_push_watch: false,
                supports_cloud_dedupe: false,
                supports_direct_meta_download: true,
            }
        );
    }

    #[test]
    fn test_source_test_result_serializes_expected_fields() {
        let res = SourceTestResult {
            ok: true,
            provider_type: CloudProviderType::OpenList,
            version: "v3.40.0".to_string(),
            root_path: "/Media".to_string(),
            sample_entries: 4,
            message: "ok".to_string(),
        };
        let val = serde_json::to_value(&res).expect("serialize SourceTestResult");
        assert_eq!(val["ok"], true);
        assert_eq!(val["provider_type"], "open_list");
        assert_eq!(val["version"], "v3.40.0");
        assert_eq!(val["root_path"], "/Media");
        assert_eq!(val["sample_entries"], 4);
        assert_eq!(val["message"], "ok");
    }
}
