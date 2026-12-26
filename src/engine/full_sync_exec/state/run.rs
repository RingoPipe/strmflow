use crate::engine::full_sync::PendingMetaDl;
use crate::engine::incremental::PendingBroadcast;
use crate::engine::overlay::StagedTreeOverlay;
use crate::engine::pool::ResolvedReadPool;
use crate::job_control::JobControl;
use crate::metadata_transfer::{MetaUploadItem, UploadPreloadBudget};
use crate::models::*;
use crate::path_utils::PathLookupSet;
use crate::strm::{parse_ext_set, parse_keywords};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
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
pub(in super::super) struct FullSyncRules {
    pub(in super::super) strm_exts: HashSet<String>,
    pub(in super::super) meta_exts: HashSet<String>,
    pub(in super::super) upload_exts: HashSet<String>,
    pub(in super::super) exclude_kws: Vec<String>,
    pub(in super::super) min_bytes: i64,
    pub(in super::super) max_meta_bytes: Option<i64>,
}

impl FullSyncRules {
    pub(in super::super) fn from_task(task: &SyncTask) -> Self {
        Self {
            strm_exts: parse_ext_set(&task.strm_exts),
            meta_exts: parse_ext_set(&task.meta_exts),
            upload_exts: parse_ext_set(&task.upload_meta_whitelist),
            exclude_kws: parse_keywords(&task.exclude_keywords),
            min_bytes: i64::try_from(task.min_video_size_mb)
                .unwrap_or(i64::MAX)
                .saturating_mul(1024 * 1024),
            max_meta_bytes: (task.max_meta_size_mb > 0).then(|| {
                i64::try_from(task.max_meta_size_mb)
                    .unwrap_or(i64::MAX)
                    .saturating_mul(1024 * 1024)
            }),
        }
    }
}

pub(in super::super) struct FullSyncRunState {
    pub(in super::super) stats: SyncExecutionStats,
    pub(in super::super) was_cancelled: bool,
    pub(in super::super) scanned_entries_total: usize,
    pub(in super::super) last_progress_report: Instant,
    pub(in super::super) expected_strm_paths: PathLookupSet,
    pub(in super::super) expected_meta_paths: PathLookupSet,
    pub(in super::super) downstream_events: Vec<DownstreamChangeEvent>,
    pub(in super::super) extra_broadcasts: Vec<PendingBroadcast>,
    pub(in super::super) scanned_roots: Vec<(PathBuf, String)>,
    pub(in super::super) folder_id_cache: HashMap<String, Option<String>>,
    pub(in super::super) cached_read_pool: Option<ResolvedReadPool>,
    pub(in super::super) pending_meta_dls: Vec<PendingMetaDl>,
    pub(in super::super) pending_oversized_meta: Vec<PendingOversizedMetaItem>,
    pub(in super::super) pending_overwrite_meta_ups: Vec<MetaUploadItem>,
    pub(in super::super) pending_local_meta_ups: Vec<MetaUploadItem>,
    pub(in super::super) upload_preload_budget: UploadPreloadBudget,
}

impl FullSyncRunState {
    pub(in super::super) fn new(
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn full_sync_rules_from_task_saturates_extreme_size_limits() {
        let task = SyncTask {
            min_video_size_mb: u64::MAX,
            max_meta_size_mb: u64::MAX,
            ..Default::default()
        };
        let rules = FullSyncRules::from_task(&task);
        assert_eq!(rules.min_bytes, i64::MAX);
        assert_eq!(rules.max_meta_bytes, Some(i64::MAX));

        let zero_task = SyncTask {
            min_video_size_mb: 0,
            max_meta_size_mb: 0,
            ..Default::default()
        };
        let zero_rules = FullSyncRules::from_task(&zero_task);
        assert_eq!(zero_rules.min_bytes, 0);
        assert_eq!(zero_rules.max_meta_bytes, None);
    }
}
