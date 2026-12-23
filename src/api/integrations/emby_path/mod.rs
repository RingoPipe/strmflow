mod matching;
mod normalize;

use crate::engine::SyncCoordinator;
use crate::models::{DriveRecord, SyncTask};
use matching::{
    build_binding, match_manual_emby_cloud_path, match_manual_emby_mount_path,
    resolve_cloud_url_to_strm,
};
use normalize::{
    normalize_match_path, strip_normalized_prefix, strip_trailing_slashes, unwrap_quoted_path,
};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

pub(super) use normalize::is_http_url;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct ManualEmbyTaskBinding {
    pub(super) task_id: String,
    pub(super) drive_id: String,
    pub(super) strm_root: PathBuf,
    pub(super) mount_root: String,
    pub(super) monitor_prefix: String,
    pub(super) rel_path: String,
}

impl ManualEmbyTaskBinding {
    pub(super) fn cloud_path_for_rel(&self, rel: &str) -> String {
        let base = self.monitor_prefix.trim_end_matches('/');
        let rel_clean = rel.trim_matches(['/', '\\']).replace('\\', "/");
        if rel_clean.is_empty() {
            if base.is_empty() {
                "/".to_string()
            } else {
                base.to_string()
            }
        } else if base.is_empty() || base == "/" {
            format!("/{}", rel_clean)
        } else {
            format!("{}/{}", base, rel_clean)
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct ResolvedManualEmbyPath {
    pub(super) effective_path: String,
    pub(super) rewritten_from: Option<&'static str>,
    pub(super) binding: Option<ManualEmbyTaskBinding>,
}

fn match_local_strm_binding(
    norm_input: &str,
    tasks: &[SyncTask],
    drive_names: &HashMap<&str, &str>,
) -> Option<ManualEmbyTaskBinding> {
    let mut best: Option<(usize, bool, ManualEmbyTaskBinding)> = None;
    for task in tasks {
        if task.strm_output_dir.trim().is_empty() {
            continue;
        }
        let drive_name = drive_names
            .get(task.drive_id.as_str())
            .copied()
            .unwrap_or("");
        for mapping in task.effective_mappings() {
            let strm_root = SyncCoordinator::resolve_mapping_strm_root(
                Path::new(task.strm_output_dir.trim()),
                &mapping.strm_sub_dir,
            );
            let norm_strm = normalize_match_path(&strm_root.to_string_lossy());
            if norm_strm.is_empty() || norm_strm == "/" {
                continue;
            }
            if let Some(rel) = strip_normalized_prefix(norm_input, &norm_strm) {
                let score = norm_strm.len();
                let replace = match &best {
                    None => true,
                    Some((best_score, best_enabled, _)) => {
                        score > *best_score
                            || (score == *best_score && task.enabled && !*best_enabled)
                    }
                };
                if replace {
                    best = Some((
                        score,
                        task.enabled,
                        build_binding(task, drive_name, &mapping, strm_root, rel),
                    ));
                }
            }
        }
    }
    best.map(|(_, _, binding)| binding)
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
            binding: None,
        };
    }

    let drive_names: HashMap<&str, &str> = drives
        .iter()
        .map(|d| (d.drive_id.as_str(), d.drive_name.as_str()))
        .collect();

    if is_http_url(unwrapped) {
        if let Some((target, binding)) = resolve_cloud_url_to_strm(unwrapped, tasks, &drive_names) {
            return ResolvedManualEmbyPath {
                effective_path: target,
                rewritten_from: Some("云端直链"),
                binding: Some(binding),
            };
        }
        return ResolvedManualEmbyPath {
            effective_path: unwrapped.to_string(),
            rewritten_from: None,
            binding: None,
        };
    }

    let clean_passthrough = strip_trailing_slashes(unwrapped);
    let norm_input = normalize_match_path(&clean_passthrough);

    // Preserve inputs already pointing inside any configured STRM output root.
    if let Some(binding) = match_local_strm_binding(&norm_input, tasks, &drive_names) {
        return ResolvedManualEmbyPath {
            effective_path: clean_passthrough,
            rewritten_from: None,
            binding: Some(binding),
        };
    }

    if let Some((target, binding)) = match_manual_emby_mount_path(&norm_input, tasks, &drive_names)
    {
        return ResolvedManualEmbyPath {
            effective_path: target,
            rewritten_from: Some("挂载路径"),
            binding: Some(binding),
        };
    }

    if norm_input.starts_with('/') {
        if let Some((target, binding)) =
            match_manual_emby_cloud_path(&norm_input, tasks, &drive_names)
        {
            return ResolvedManualEmbyPath {
                effective_path: target,
                rewritten_from: Some("云端路径"),
                binding: Some(binding),
            };
        }
    }

    ResolvedManualEmbyPath {
        effective_path: clean_passthrough,
        rewritten_from: None,
        binding: None,
    }
}
