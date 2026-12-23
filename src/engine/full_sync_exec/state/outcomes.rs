use crate::engine::full_sync::PendingMetaDl;
use crate::metadata_transfer::{MetaUploadItem, UploadPreloadBudget};
use crate::models::*;
use crate::path_utils::PathLookupSet;
use std::collections::HashMap;
use std::path::PathBuf;
use std::time::Instant;

pub(in crate::engine) struct PreloadedSubtree {
    pub(in crate::engine) root_folder_id: String,
    pub(in crate::engine) items: Vec<(CloudNode, String)>,
}

pub(in super::super) struct FullSyncSnapshot {
    pub(in super::super) maybe_drive: Option<DriveRecord>,
    pub(in super::super) maybe_acc: Option<GoogleAccount>,
    pub(in super::super) snapshot_start_page_token: Option<String>,
    pub(in super::super) preloaded_subtrees: Vec<Option<PreloadedSubtree>>,
}

pub(in super::super) struct RebuiltExpectedSets {
    pub(in super::super) expected_strm_paths: PathLookupSet,
    pub(in super::super) expected_meta_paths: PathLookupSet,
    pub(in super::super) folder_id_entries: HashMap<String, Option<String>>,
    pub(in super::super) cancelled: bool,
}

pub(in super::super) struct FullLocalScanOutcome {
    pub(in super::super) was_cancelled: bool,
    pub(in super::super) scanned_entries_total: usize,
    pub(in super::super) last_progress_report: Instant,
    pub(in super::super) strm_created: usize,
    pub(in super::super) strm_updated: usize,
    pub(in super::super) meta_downloaded: usize,
    pub(in super::super) meta_oversize_skipped: usize,
    pub(in super::super) oversized_meta_items: Vec<OversizedMetaSummary>,
    pub(in super::super) pending_oversized_meta: Vec<PendingOversizedMetaItem>,
    pub(in super::super) sample_actions: Vec<String>,
    pub(in super::super) errors: Vec<String>,
    pub(in super::super) downstream_events: Vec<DownstreamChangeEvent>,
    pub(in super::super) expected_strm_paths: PathLookupSet,
    pub(in super::super) expected_meta_paths: PathLookupSet,
}

pub(in super::super) struct SubtreeDuplicateIndex {
    pub(in super::super) parent_of: HashMap<String, String>,
    pub(in super::super) dup_dir_by_id: HashMap<String, (String, usize)>,
    pub(in super::super) dup_file_by_id: HashMap<String, (String, usize)>,
}

pub(in super::super) struct FullTreeReconcileOutcome {
    pub(in super::super) was_cancelled: bool,
    pub(in super::super) strm_created: usize,
    pub(in super::super) strm_updated: usize,
    pub(in super::super) meta_downloaded: usize,
    pub(in super::super) meta_uploaded: usize,
    pub(in super::super) meta_oversize_skipped: usize,
    pub(in super::super) duplicate_conflicts_skipped: usize,
    pub(in super::super) duplicate_conflicts: Vec<DuplicateStrmConflict>,
    pub(in super::super) oversized_meta_items: Vec<OversizedMetaSummary>,
    pub(in super::super) sample_actions: Vec<String>,
    pub(in super::super) errors: Vec<String>,
    pub(in super::super) downstream_events: Vec<DownstreamChangeEvent>,
    pub(in super::super) expected_strm_paths: PathLookupSet,
    pub(in super::super) expected_meta_paths: PathLookupSet,
    pub(in super::super) pending_meta_dls: Vec<PendingMetaDl>,
    pub(in super::super) pending_oversized_meta: Vec<PendingOversizedMetaItem>,
    pub(in super::super) pending_meta_ups: Vec<MetaUploadItem>,
    pub(in super::super) upload_preload_budget: UploadPreloadBudget,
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
