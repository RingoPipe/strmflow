mod matching;
mod normalize;

use crate::engine::SyncCoordinator;
use crate::models::{DriveRecord, SyncTask};
use matching::{
    match_manual_emby_cloud_path, match_manual_emby_mount_path, resolve_cloud_url_to_strm,
};
use normalize::{
    normalize_match_path, strip_normalized_prefix, strip_trailing_slashes, unwrap_quoted_path,
};
use std::collections::HashMap;
use std::path::Path;

pub(super) use normalize::is_http_url;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct ResolvedManualEmbyPath {
    pub(super) effective_path: String,
    pub(super) rewritten_from: Option<&'static str>,
}

pub(super) fn resolve_manual_emby_refresh_path(
    raw_path: &str,
    tasks: &[SyncTask],
    drives: &[DriveRecord],
) -> ResolvedManualEmbyPath {
    let unwrapped = unwrap_quoted_path(raw_path);
    if unwrapped.is_empty() {
        return ResolvedManualEmbyPath {
            effective_path: String::new(),
            rewritten_from: None,
        };
    }

    let drive_names: HashMap<&str, &str> = drives
        .iter()
        .map(|d| (d.drive_id.as_str(), d.drive_name.as_str()))
        .collect();

    if is_http_url(unwrapped) {
        if let Some(target) = resolve_cloud_url_to_strm(unwrapped, tasks, &drive_names) {
            return ResolvedManualEmbyPath {
                effective_path: target,
                rewritten_from: Some("云端直链"),
            };
        }
        return ResolvedManualEmbyPath {
            effective_path: unwrapped.to_string(),
            rewritten_from: None,
        };
    }

    let clean_passthrough = strip_trailing_slashes(unwrapped);
    let norm_input = normalize_match_path(&clean_passthrough);

    // Preserve inputs already pointing inside any configured STRM output root.
    for task in tasks {
        if task.strm_output_dir.trim().is_empty() {
            continue;
        }
        for mapping in task.effective_mappings() {
            let strm_root = SyncCoordinator::resolve_mapping_strm_root(
                Path::new(task.strm_output_dir.trim()),
                &mapping.strm_sub_dir,
            );
            let norm_strm = normalize_match_path(&strm_root.to_string_lossy());
            if !norm_strm.is_empty()
                && norm_strm != "/"
                && strip_normalized_prefix(&norm_input, &norm_strm).is_some()
            {
                return ResolvedManualEmbyPath {
                    effective_path: clean_passthrough,
                    rewritten_from: None,
                };
            }
        }
    }

    if let Some(target) = match_manual_emby_mount_path(&norm_input, tasks, &drive_names) {
        return ResolvedManualEmbyPath {
            effective_path: target,
            rewritten_from: Some("挂载路径"),
        };
    }

    if norm_input.starts_with('/') {
        if let Some(target) = match_manual_emby_cloud_path(&norm_input, tasks, &drive_names) {
            return ResolvedManualEmbyPath {
                effective_path: target,
                rewritten_from: Some("云端路径"),
            };
        }
    }

    ResolvedManualEmbyPath {
        effective_path: clean_passthrough,
        rewritten_from: None,
    }
}
