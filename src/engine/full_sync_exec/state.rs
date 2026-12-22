use super::super::full_sync::PendingMetaDl;
use super::super::incremental::PendingBroadcast;
use super::super::overlay::StagedTreeOverlay;
use super::super::pool::ResolvedReadPool;
use super::super::SyncCoordinator;
use crate::job_control::JobControl;
use crate::metadata_transfer::{MetaUploadItem, UploadPreloadBudget};
use crate::models::*;
use crate::path_utils::PathLookupSet;
use crate::strm::{parse_ext_set, parse_keywords};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

pub(in crate::engine) struct FullSyncBodyArgs<'a> {
    pub(in crate::engine) task: SyncTask,
    pub(in crate::engine) cfg: AppConfig,
    pub(in crate::engine) mode: SyncTriggerMode,
    pub(in crate::engine) dry_run: bool,
    pub(in crate::engine) duplicate_policy: DuplicateStrmPolicy,
    pub(in crate::engine) mode_override: Option<&'a str>,
    pub(in crate::engine) skip_empty_history: bool,
    pub(in crate::engine) existing_job: Option<(String, Arc<JobControl>)>,
    pub(in crate::engine) pre_sync_tree_notice: Option<String>,
    pub(in crate::engine) drive_lock_held: bool,
    pub(in crate::engine) window_overlay: Option<(&'a str, &'a StagedTreeOverlay)>,
}

#[derive(Clone)]
pub(super) struct FullSyncRules {
    pub(super) strm_exts: HashSet<String>,
    pub(super) meta_exts: HashSet<String>,
    pub(super) upload_exts: HashSet<String>,
    pub(super) exclude_kws: Vec<String>,
    pub(super) min_bytes: i64,
    pub(super) max_meta_bytes: Option<i64>,
}

impl FullSyncRules {
    pub(super) fn from_task(task: &SyncTask) -> Self {
        Self {
            strm_exts: parse_ext_set(&task.strm_exts),
            meta_exts: parse_ext_set(&task.meta_exts),
            upload_exts: parse_ext_set(&task.upload_meta_whitelist),
            exclude_kws: parse_keywords(&task.exclude_keywords),
            min_bytes: (task.min_video_size_mb as i64) * 1024 * 1024,
            max_meta_bytes: (task.max_meta_size_mb > 0)
                .then(|| (task.max_meta_size_mb as i64).saturating_mul(1024 * 1024)),
        }
    }
}

pub(in crate::engine) struct PreloadedSubtree {
    pub(in crate::engine) root_folder_id: String,
    pub(in crate::engine) items: Vec<(CloudNode, String)>,
}

pub(super) struct FullSyncSnapshot {
    pub(super) maybe_drive: Option<DriveRecord>,
    pub(super) maybe_acc: Option<GoogleAccount>,
    pub(super) snapshot_start_page_token: Option<String>,
    pub(super) preloaded_subtrees: Vec<Option<PreloadedSubtree>>,
}

pub(super) struct RebuiltExpectedSets {
    pub(super) expected_strm_paths: PathLookupSet,
    pub(super) expected_meta_paths: PathLookupSet,
    pub(super) folder_id_entries: HashMap<String, Option<String>>,
    pub(super) cancelled: bool,
}

pub(super) struct FullSyncRunState {
    pub(super) stats: SyncExecutionStats,
    pub(super) was_cancelled: bool,
    pub(super) scanned_entries_total: usize,
    pub(super) last_progress_report: Instant,
    pub(super) expected_strm_paths: PathLookupSet,
    pub(super) expected_meta_paths: PathLookupSet,
    pub(super) downstream_events: Vec<DownstreamChangeEvent>,
    pub(super) extra_broadcasts: Vec<PendingBroadcast>,
    pub(super) scanned_roots: Vec<(PathBuf, String)>,
    pub(super) folder_id_cache: HashMap<String, Option<String>>,
    pub(super) cached_read_pool: Option<ResolvedReadPool>,
    pub(super) pending_meta_dls: Vec<PendingMetaDl>,
    pub(super) pending_oversized_meta: Vec<PendingOversizedMetaItem>,
    pub(super) pending_overwrite_meta_ups: Vec<MetaUploadItem>,
    pub(super) pending_local_meta_ups: Vec<MetaUploadItem>,
    pub(super) upload_preload_budget: UploadPreloadBudget,
}

impl FullSyncRunState {
    pub(super) fn new(
        task: &SyncTask,
        mode_label: &str,
        dry_run: bool,
        pre_sync_tree_notice: Option<String>,
    ) -> Self {
        let mut stats = SyncExecutionStats {
            task_id: task.id.clone(),
            task_name: task.name.clone(),
            mode: mode_label.to_string(),
            dry_run,
            ..Default::default()
        };
        if let Some(notice) = pre_sync_tree_notice {
            stats.sample_actions.push(notice);
        }
        Self {
            stats,
            was_cancelled: false,
            scanned_entries_total: 0,
            last_progress_report: Instant::now(),
            expected_strm_paths: PathLookupSet::new(),
            expected_meta_paths: PathLookupSet::new(),
            downstream_events: Vec::new(),
            extra_broadcasts: Vec::new(),
            scanned_roots: Vec::new(),
            folder_id_cache: HashMap::new(),
            cached_read_pool: None,
            pending_meta_dls: Vec::new(),
            pending_oversized_meta: Vec::new(),
            pending_overwrite_meta_ups: Vec::new(),
            pending_local_meta_ups: Vec::new(),
            upload_preload_budget: UploadPreloadBudget::default_caps(),
        }
    }
}

pub(super) struct FullLocalScanOutcome {
    pub(super) was_cancelled: bool,
    pub(super) scanned_entries_total: usize,
    pub(super) last_progress_report: Instant,
    pub(super) strm_created: usize,
    pub(super) strm_updated: usize,
    pub(super) meta_downloaded: usize,
    pub(super) meta_oversize_skipped: usize,
    pub(super) oversized_meta_items: Vec<OversizedMetaSummary>,
    pub(super) pending_oversized_meta: Vec<PendingOversizedMetaItem>,
    pub(super) sample_actions: Vec<String>,
    pub(super) errors: Vec<String>,
    pub(super) downstream_events: Vec<DownstreamChangeEvent>,
    pub(super) expected_strm_paths: PathLookupSet,
    pub(super) expected_meta_paths: PathLookupSet,
}

pub(super) struct SubtreeDuplicateIndex {
    pub(super) parent_of: HashMap<String, String>,
    pub(super) dup_dir_by_id: HashMap<String, (String, usize)>,
    pub(super) dup_file_by_id: HashMap<String, (String, usize)>,
}

pub(super) struct FullTreeReconcileOutcome {
    pub(super) was_cancelled: bool,
    pub(super) strm_created: usize,
    pub(super) strm_updated: usize,
    pub(super) meta_downloaded: usize,
    pub(super) meta_uploaded: usize,
    pub(super) meta_oversize_skipped: usize,
    pub(super) duplicate_conflicts_skipped: usize,
    pub(super) duplicate_conflicts: Vec<DuplicateStrmConflict>,
    pub(super) oversized_meta_items: Vec<OversizedMetaSummary>,
    pub(super) sample_actions: Vec<String>,
    pub(super) errors: Vec<String>,
    pub(super) downstream_events: Vec<DownstreamChangeEvent>,
    pub(super) expected_strm_paths: PathLookupSet,
    pub(super) expected_meta_paths: PathLookupSet,
    pub(super) pending_meta_dls: Vec<PendingMetaDl>,
    pub(super) pending_oversized_meta: Vec<PendingOversizedMetaItem>,
    pub(super) pending_meta_ups: Vec<MetaUploadItem>,
    pub(super) upload_preload_budget: UploadPreloadBudget,
}

pub(in crate::engine) struct LocalOnlyMetaItem {
    pub(in crate::engine) local_path: PathBuf,
    pub(in crate::engine) rel_path: String,
    pub(in crate::engine) ext: String,
    pub(in crate::engine) cloud_path: String,
}

pub(in crate::engine) struct OrphanScanResult {
    pub(in crate::engine) expected_strm_count: usize,
    pub(in crate::engine) stale_strms: Vec<(PathBuf, PathBuf)>,
    pub(in crate::engine) local_only_metas: Vec<LocalOnlyMetaItem>,
}

pub(super) struct FullSyncRunCtx<'a> {
    pub(super) mode: SyncTriggerMode,
    pub(super) mode_label: &'a str,
    pub(super) friendly_action: &'a str,
    pub(super) dry_run: bool,
    pub(super) duplicate_policy: DuplicateStrmPolicy,
    pub(super) skip_empty_history: bool,
    pub(super) drive_lock_held: bool,
    pub(super) rules: &'a FullSyncRules,
    pub(super) task_job_id: &'a str,
    pub(super) task_ctrl: &'a Arc<JobControl>,
}

pub(super) struct TreeMappingTarget<'a> {
    pub(super) drive: &'a DriveRecord,
    pub(super) mapping: &'a TaskFolderMapping,
    pub(super) m_strm_root: &'a Path,
}

pub(super) struct LocalScanCtx {
    pub(super) coord: SyncCoordinator,
    pub(super) ctrl: Arc<JobControl>,
    pub(super) job_id: String,
    pub(super) task_name: String,
    pub(super) scoped_task: SyncTask,
    pub(super) mount_root: PathBuf,
    pub(super) m_strm_root: PathBuf,
    pub(super) rules: FullSyncRules,
    pub(super) dry_run: bool,
    pub(super) skip_empty_history: bool,
    pub(super) cur_scanned: usize,
    pub(super) cur_last_report: Instant,
    pub(super) base_strm_created: usize,
    pub(super) sample_room: usize,
}

pub(super) struct TreeReconcileCtx {
    pub(super) coord: SyncCoordinator,
    pub(super) ctrl: Arc<JobControl>,
    pub(super) job_id: String,
    pub(super) scoped_task: SyncTask,
    pub(super) m_strm_root: PathBuf,
    pub(super) monitor_prefix: String,
    pub(super) root_folder_id: String,
    pub(super) rules: FullSyncRules,
    pub(super) dry_run: bool,
    pub(super) duplicate_policy: DuplicateStrmPolicy,
    pub(super) base_strm_created: usize,
    pub(super) sample_room: usize,
    pub(super) conflict_room: usize,
}

pub(super) struct MetaUploadBatchCfg<'a> {
    pub(super) drive: &'a DriveRecord,
    pub(super) acc: &'a GoogleAccount,
    pub(super) meta_upload_streams: usize,
    pub(super) meta_upload_cap: usize,
    pub(super) drive_lock_held: bool,
    pub(super) task_ctrl: &'a Arc<JobControl>,
    pub(super) empty_pool_error: &'a str,
    pub(super) record_sample_actions: bool,
}
