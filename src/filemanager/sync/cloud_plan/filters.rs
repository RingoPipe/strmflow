use crate::engine::SyncCoordinator;
use crate::models::SyncTask;
use crate::strm::{
    is_bdmv_or_dvd_fragment, is_excluded_by_keywords, parse_ext_set, parse_keywords,
};
use std::collections::HashSet;

pub(super) struct SyncFilterSets {
    pub(super) strm_exts: HashSet<String>,
    pub(super) meta_exts: HashSet<String>,
    pub(super) upload_exts: HashSet<String>,
    pub(super) exclude_kw: Vec<String>,
    pub(super) min_bytes: i64,
}

impl SyncFilterSets {
    pub(super) fn from_task(task: &SyncTask) -> Self {
        Self {
            strm_exts: parse_ext_set(&task.strm_exts),
            meta_exts: parse_ext_set(&task.meta_exts),
            upload_exts: parse_ext_set(&task.upload_meta_whitelist),
            exclude_kw: parse_keywords(&task.exclude_keywords),
            min_bytes: (task.min_video_size_mb as i64).saturating_mul(1024 * 1024),
        }
    }

    pub(super) fn is_excluded(&self, rel: &str, skip_bdmv_fragments: bool) -> bool {
        is_excluded_by_keywords(rel, &self.exclude_kw)
            || (skip_bdmv_fragments && is_bdmv_or_dvd_fragment(rel))
    }
}

pub(in super::super) fn resolve_candidate_rel_path(
    full_cp: &str,
    monitor_prefix: &str,
    drive_name: &str,
) -> String {
    SyncCoordinator::strip_monitor_scope(full_cp, monitor_prefix).unwrap_or_else(|| {
        full_cp
            .trim_start_matches(&format!("/{}/", drive_name))
            .trim_start_matches('/')
            .to_string()
    })
}
