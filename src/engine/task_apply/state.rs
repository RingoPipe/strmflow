use super::super::full_sync::{PendingMetaDl, StagedMetaDownloadBatch};
use super::super::incremental::PendingBroadcast;
use super::super::overlay::IncrementalApplySnapshot;
#[cfg(test)]
use super::super::overlay::ResolvedCloudChange;
use super::super::CircuitBreakerReason;
use crate::job_control::JobControl;
use crate::metadata_transfer::MetaUploadItem;
use crate::models::*;
use crate::strm::{parse_ext_set, parse_keywords};
use anyhow::Result;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

pub(super) struct PendingStrmDelete {
    pub(super) local_path: PathBuf,
    pub(super) rel_label: String,
    pub(super) mapping_strm_root: PathBuf,
    pub(super) cloud_full_path: String,
}

pub(super) struct PendingFolderDelete {
    pub(super) local_path: PathBuf,
    pub(super) rel_label: String,
    pub(super) est_strm_count: usize,
    pub(super) mapping_strm_root: PathBuf,
    pub(super) cloud_full_path: String,
}

pub(super) struct PendingMetaDelete {
    pub(super) local_path: PathBuf,
    pub(super) rel_label: String,
    pub(super) error_prefix: &'static str,
    pub(super) sample_action: Option<String>,
    pub(super) downstream_event: Option<DownstreamChangeEvent>,
}

pub(super) struct CreateCandidate {
    pub(super) node: CloudNode,
    pub(super) full_cloud_path: String,
    pub(super) rel_path: String,
    pub(super) mapping_strm_root: PathBuf,
    pub(super) scoped_task: SyncTask,
}

pub(super) enum CandidateEventSlot {
    Ready(DownstreamChangeEvent),
    PendingStrm(usize),
    PendingMeta(usize),
}

pub(super) struct TaskApplyRules {
    pub(super) strm_exts: HashSet<String>,
    pub(super) meta_exts: HashSet<String>,
    pub(super) upload_exts: HashSet<String>,
    pub(super) exclude_kws: Vec<String>,
    pub(super) min_bytes: i64,
}

impl TaskApplyRules {
    pub(super) fn from_task(task: &SyncTask) -> Self {
        Self {
            strm_exts: parse_ext_set(&task.strm_exts),
            meta_exts: parse_ext_set(&task.meta_exts),
            upload_exts: parse_ext_set(&task.upload_meta_whitelist),
            exclude_kws: parse_keywords(&task.exclude_keywords),
            min_bytes: i64::try_from(task.min_video_size_mb)
                .unwrap_or(i64::MAX)
                .saturating_mul(1024 * 1024),
        }
    }
}

#[derive(Default)]
pub(super) struct TaskApplyPlan {
    pub(super) pending_strm_deletes: Vec<PendingStrmDelete>,
    pub(super) pending_folder_deletes: Vec<PendingFolderDelete>,
    pub(super) pending_meta_deletes: Vec<PendingMetaDelete>,
    pub(super) create_candidates: Vec<CreateCandidate>,
    pub(super) created_or_moved_dirs: Vec<(PathBuf, String)>,
    pub(super) protected_roots: Vec<String>,
    pub(super) downstream_events: Vec<DownstreamChangeEvent>,
    pub(super) strm_roots: Vec<PathBuf>,
    pub(super) extra_broadcasts: Vec<PendingBroadcast>,
}

impl TaskApplyPlan {
    pub(super) fn has_local_deletes(&self) -> bool {
        !self.pending_folder_deletes.is_empty()
            || !self.pending_strm_deletes.is_empty()
            || !self.pending_meta_deletes.is_empty()
    }
}

pub(super) struct LocalDeleteOutcome {
    pub(super) folders_fast_deleted: usize,
    pub(super) strm_deleted: usize,
    pub(super) meta_deleted_or_gc: usize,
    pub(super) sample_actions: Vec<String>,
    pub(super) events: Vec<DownstreamChangeEvent>,
    pub(super) errors: Vec<String>,
}

#[derive(Default)]
pub(super) struct PrevalidatedStrmCreates {
    pub(super) verified_planned_creates: usize,
    pub(super) strm_slot_by_cand: Vec<Option<usize>>,
    pub(super) validated_strm_paths: Vec<Option<Result<PathBuf>>>,
}

pub(super) struct TaskApplyEnv<'a> {
    pub(super) task: &'a SyncTask,
    pub(super) drive: &'a DriveRecord,
    pub(super) rules: &'a TaskApplyRules,
    pub(super) dry_run: bool,
}

pub(in crate::engine) struct DeferredApprovalTelemetry {
    pub(in crate::engine) task_id: String,
    pub(in crate::engine) task_name: String,
    pub(in crate::engine) max_meta_size_mb: u64,
    pub(in crate::engine) triggered_cb_log: Option<(CircuitBreakerReason, String)>,
    pub(in crate::engine) oversized_meta_log: Option<(String, usize, String)>,
    pub(in crate::engine) silent_ignored_oversized: usize,
}

pub(in crate::engine) struct TaskLocalApplyOutput {
    pub(in crate::engine) stats: SyncExecutionStats,
    pub(super) plan: TaskApplyPlan,
    pub(super) rules: TaskApplyRules,
    pub(super) prevalidated_strms: PrevalidatedStrmCreates,
    pub(super) candidate_events: Vec<CandidateEventSlot>,
    pub(super) pending_meta_dls: Vec<PendingMetaDl>,
    pub(super) pending_meta_ups: Vec<MetaUploadItem>,
    pub(super) pending_oversized_meta: Vec<PendingOversizedMetaItem>,
    pub(super) staged_meta_downloads: Option<StagedMetaDownloadBatch>,
    pub(super) deferred_pending_approval: Option<PendingApprovalBatch>,
    pub(super) triggered_cb_log: Option<(CircuitBreakerReason, String)>,
    pub(super) oversized_meta_log: Option<(String, usize, String)>,
    pub(super) strms_applied_pre_commit: bool,
    pub(super) t0: Instant,
}

impl TaskLocalApplyOutput {
    pub(in crate::engine) async fn cleanup_staged_downloads_async(&mut self) {
        if let Some(mut batch) = self.staged_meta_downloads.take() {
            batch.cleanup_async().await;
        }
    }
}

pub(in crate::engine) struct TaskDeferredTransferCtx<'a> {
    pub(in crate::engine) task: &'a SyncTask,
    pub(in crate::engine) acc: &'a GoogleAccount,
    pub(in crate::engine) drive: &'a DriveRecord,
    pub(in crate::engine) dry_run: bool,
    pub(in crate::engine) lock_roots: Option<&'a [PathBuf]>,
    pub(in crate::engine) job_id: Option<&'a str>,
    pub(in crate::engine) task_ctrl: Option<&'a Arc<JobControl>>,
}

pub(super) struct TaskClassifyCtx<'a> {
    pub(super) monitor_prefix: &'a str,
    pub(super) m_strm_root: &'a Path,
    pub(super) scoped_task: &'a SyncTask,
    pub(super) apply_snapshot: &'a IncrementalApplySnapshot,
    pub(super) rules: &'a TaskApplyRules,
    pub(super) dry_run: bool,
}

pub(super) struct LocalDeleteConfig {
    pub(super) meta_exts: HashSet<String>,
    pub(super) protect_subs: bool,
    pub(super) direct_fastpath: bool,
    pub(super) enable_gc: bool,
    pub(super) clean_empty: bool,
    pub(super) dry_run: bool,
}

#[cfg(test)]
pub(in crate::engine) struct TaskApplyTestReq<'a> {
    pub(in crate::engine) task: &'a SyncTask,
    pub(in crate::engine) acc: &'a GoogleAccount,
    pub(in crate::engine) drive: &'a DriveRecord,
    pub(in crate::engine) changes: &'a [ResolvedCloudChange],
    pub(in crate::engine) cfg: &'a AppConfig,
    pub(in crate::engine) mode_label: &'a str,
    pub(in crate::engine) dry_run: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn task_apply_rules_parses_extensions_keywords_and_min_bytes() {
        let task = SyncTask {
            strm_exts: ".MKV, mp4".into(),
            meta_exts: ".NFO, .srt".into(),
            upload_meta_whitelist: ".nfo".into(),
            exclude_keywords: "Sample; Trailer；Extra".into(),
            min_video_size_mb: 12,
            ..Default::default()
        };
        let rules = TaskApplyRules::from_task(&task);
        assert!(rules.strm_exts.contains(".mkv"));
        assert!(rules.strm_exts.contains(".mp4"));
        assert!(rules.meta_exts.contains(".nfo"));
        assert!(rules.meta_exts.contains(".srt"));
        assert!(rules.upload_exts.contains(".nfo"));
        assert_eq!(rules.exclude_kws, vec!["sample", "trailer", "extra"]);
        assert_eq!(rules.min_bytes, 12 * 1024 * 1024);

        let huge_task = SyncTask {
            min_video_size_mb: u64::MAX,
            ..Default::default()
        };
        let huge_rules = TaskApplyRules::from_task(&huge_task);
        assert_eq!(huge_rules.min_bytes, i64::MAX);
    }

    #[test]
    fn task_apply_plan_has_local_deletes_tracks_all_three_queues() {
        let mut plan = TaskApplyPlan::default();
        assert!(!plan.has_local_deletes());

        plan.pending_meta_deletes.push(PendingMetaDelete {
            local_path: PathBuf::from("/tmp/a.nfo"),
            rel_label: "a.nfo".into(),
            error_prefix: "err",
            sample_action: None,
            downstream_event: None,
        });
        assert!(plan.has_local_deletes());
        plan.pending_meta_deletes.clear();

        plan.pending_strm_deletes.push(PendingStrmDelete {
            local_path: PathBuf::from("/tmp/a.strm"),
            rel_label: "a.strm".into(),
            mapping_strm_root: PathBuf::from("/tmp"),
            cloud_full_path: "/Movies/a.mkv".into(),
        });
        assert!(plan.has_local_deletes());
        plan.pending_strm_deletes.clear();

        plan.pending_folder_deletes.push(PendingFolderDelete {
            local_path: PathBuf::from("/tmp/dir"),
            rel_label: "dir".into(),
            est_strm_count: 1,
            mapping_strm_root: PathBuf::from("/tmp"),
            cloud_full_path: "/Movies/dir".into(),
        });
        assert!(plan.has_local_deletes());
    }
}
