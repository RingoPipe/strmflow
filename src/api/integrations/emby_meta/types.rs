use crate::models::{CloudNode, DriveRecord, SyncTask};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(in crate::api::integrations) enum CloudMetaSyncPolicy {
    #[default]
    None,
    MissingOnly,
    Overwrite,
}

#[derive(Debug, Clone, Serialize)]
pub(in crate::api::integrations) struct MatchedTaskSummary {
    pub task_id: String,
    pub task_name: String,
    pub drive_id: String,
    pub drive_name: String,
    pub cloud_dir_path: String,
    pub local_dir_path: String,
    pub conflict_policy: String,
    pub download_missing_meta: bool,
}

#[derive(Debug, Clone, Serialize)]
pub(in crate::api::integrations) struct EmbyForceRefreshInspectResp {
    pub resolved_path: String,
    pub rewritten_from: Option<&'static str>,
    pub matched_task: Option<MatchedTaskSummary>,
    pub cloud_meta_count: usize,
    pub missing_local_count: usize,
    pub diff_local_count: usize,
    pub synced_identical_count: usize,
    pub oversized_count: usize,
    pub sample_missing_names: Vec<String>,
    pub sample_diff_names: Vec<String>,
    pub can_pull_cloud_meta: bool,
    pub reason: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum CloudMetaCandidateKind {
    MissingLocal,
    DiffLocal,
    SyncedIdentical,
}

#[derive(Debug, Clone)]
pub(super) struct CloudMetaCandidate {
    pub node: CloudNode,
    pub full_cp: String,
    pub rel_path: String,
    pub dst: PathBuf,
    pub dst_display: String,
    pub kind: CloudMetaCandidateKind,
}

pub(super) struct CloudMetaPlan {
    pub inspect: EmbyForceRefreshInspectResp,
    pub task: Option<SyncTask>,
    pub drive: Option<DriveRecord>,
    pub local_dir: Option<PathBuf>,
    pub mount_root: String,
    pub allowed_roots: Vec<PathBuf>,
    pub candidates: Vec<CloudMetaCandidate>,
}

#[derive(Debug, Clone, Default)]
pub(in crate::api::integrations) struct CloudMetaPullSummary {
    pub downloaded: usize,
    pub added: usize,
    pub overwritten: usize,
    pub skipped_identical: usize,
    pub skipped_oversized: usize,
    pub failed: usize,
    pub messages: Vec<String>,
    pub errors: Vec<String>,
}
