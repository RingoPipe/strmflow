use super::types::{EmbyTargetResolution, MatchedEmbyTarget};
use crate::engine::SyncCoordinator;
use crate::models::{AppConfig, SyncTask};
use std::path::{Path, PathBuf};

pub(super) fn resolve_emby_delete_target(
    candidate: &Path,
    cfg: &AppConfig,
    tasks: &[SyncTask],
) -> EmbyTargetResolution {
    let meta = match std::fs::symlink_metadata(candidate) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return EmbyTargetResolution::NotFound;
        }
        Err(e) => {
            return EmbyTargetResolution::IoError {
                operation: "symlink_metadata",
                message: e.to_string(),
            };
        }
    };
    if meta.file_type().is_symlink() || !meta.is_file() {
        return EmbyTargetResolution::Rejected;
    }
    let canonical_target = match crate::path_utils::canonicalize_clean(candidate) {
        Ok(path) => path,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return EmbyTargetResolution::NotFound;
        }
        Err(e) => {
            return EmbyTargetResolution::IoError {
                operation: "canonicalize",
                message: e.to_string(),
            };
        }
    };
    if !canonical_target.is_file() {
        return EmbyTargetResolution::Rejected;
    }
    let is_strm = canonical_target
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.eq_ignore_ascii_case("strm"))
        .unwrap_or(false);
    if !is_strm {
        return EmbyTargetResolution::Rejected;
    }

    let mut root_candidates: Vec<(PathBuf, PathBuf, Option<SyncTask>)> = Vec::new();
    for task in tasks {
        for raw_root in SyncCoordinator::collect_task_strm_roots(task) {
            if raw_root.as_os_str().is_empty() {
                continue;
            }
            if let Ok(canon) = crate::path_utils::canonicalize_clean(&raw_root) {
                if canon.is_dir() {
                    root_candidates.push((raw_root, canon, Some(task.clone())));
                }
            }
        }
    }
    let default_root_str = cfg.strm_defaults.default_strm_output_root.trim();
    if !default_root_str.is_empty() {
        let raw_default = PathBuf::from(default_root_str);
        if let Ok(canon) = crate::path_utils::canonicalize_clean(&raw_default) {
            if canon.is_dir() {
                root_candidates.push((raw_default, canon, None));
            }
        }
    }

    let matched = root_candidates
        .into_iter()
        .filter(|(_, canon_root, _)| {
            crate::path_utils::path_strictly_within(&canonical_target, canon_root)
        })
        .max_by_key(|(_, canon_root, task_opt)| {
            (canon_root.components().count(), task_opt.is_some())
        });

    match matched {
        Some((raw_root, canonical_root, task)) => {
            EmbyTargetResolution::Matched(Box::new(MatchedEmbyTarget {
                raw_root,
                canonical_root,
                canonical_strm: canonical_target,
                task,
            }))
        }
        None => EmbyTargetResolution::Rejected,
    }
}
