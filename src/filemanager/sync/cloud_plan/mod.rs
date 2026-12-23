mod filters;
mod metadata;
mod plan;
mod strm;

use super::super::types::FmSyncSelectedResp;
use crate::engine::SyncCoordinator;
use crate::metadata_transfer::{MetaDownloadItem, MetaUploadItem};
use crate::models::{CloudNode, DownstreamChangeEvent, SyncTask};
use std::path::PathBuf;
use std::sync::Arc;

pub(super) struct SyncPlanInput {
    pub(super) coord: SyncCoordinator,
    pub(super) allowed_roots: Arc<Vec<PathBuf>>,
    pub(super) out_root: PathBuf,
    pub(super) base_task: SyncTask,
    pub(super) drive_name: String,
    pub(super) monitor_prefix: String,
    pub(super) has_writable_account: bool,
    pub(super) dry_run: bool,
    pub(super) candidates: Vec<(CloudNode, String)>,
}

pub(super) struct SyncPlanOutput {
    pub(super) out: FmSyncSelectedResp,
    pub(super) events: Vec<DownstreamChangeEvent>,
    pub(super) pending_dls: Vec<MetaDownloadItem>,
    pub(super) pending_ups: Vec<MetaUploadItem>,
}

struct SyncCandidate {
    node: CloudNode,
    full_cp: String,
    rel: String,
}

#[cfg(test)]
pub(super) use filters::resolve_candidate_rel_path;
#[cfg(test)]
pub(super) use metadata::check_local_meta_same_content;
pub(super) use plan::plan_strm_and_metadata_ops;
