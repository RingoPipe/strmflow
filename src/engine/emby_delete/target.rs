use super::types::{EmbyTargetResolution, MatchedEmbyTarget};
use crate::engine::SyncCoordinator;
use crate::models::{AppConfig, SyncTask};
use std::path::{Path, PathBuf};

pub(super) fn resolve_emby_delete_target(
    candidate: &Path,
    cfg: &AppConfig,
    tasks: &[SyncTask],
) -> EmbyTargetResolution {
    let candidate_io = crate::path_utils::to_windows_io_path(candidate);
    let meta = match std::fs::symlink_metadata(candidate_io.as_ref()) {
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

    let mut root_candidates: Vec<(PathBuf, PathBuf, Option<&SyncTask>)> = Vec::new();
    for task in tasks {
        for raw_root in SyncCoordinator::collect_task_strm_roots(task) {
            if raw_root.as_os_str().is_empty() {
                continue;
            }
            if let Ok(canon) = crate::path_utils::canonicalize_clean(&raw_root) {
                if canon.is_dir() {
                    root_candidates.push((raw_root, canon, Some(task)));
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
                task: task.cloned(),
            }))
        }
        None => EmbyTargetResolution::Rejected,
    }
}

#[cfg(test)]
mod tests {
    use super::resolve_emby_delete_target;
    use crate::engine::emby_delete::types::EmbyTargetResolution;
    use crate::models::{AppConfig, SyncTask};

    #[test]
    fn resolve_target_accepts_case_insensitive_strm_and_rejects_other_extensions() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("strm");
        std::fs::create_dir_all(&root).unwrap();
        let upper_strm = root.join("Movie.STRM");
        let nfo_file = root.join("Movie.nfo");
        std::fs::write(&upper_strm, "/mnt/Movie.mkv").unwrap();
        std::fs::write(&nfo_file, "<movie/>").unwrap();

        let mut cfg = AppConfig::default();
        cfg.strm_defaults.default_strm_output_root = root.to_string_lossy().to_string();

        match resolve_emby_delete_target(&upper_strm, &cfg, &[]) {
            EmbyTargetResolution::Matched(matched) => {
                assert!(matched.task.is_none());
            }
            _ => panic!("uppercase .STRM file under default root must match"),
        }

        assert!(matches!(
            resolve_emby_delete_target(&nfo_file, &cfg, &[]),
            EmbyTargetResolution::Rejected
        ));
    }

    #[test]
    fn resolve_target_prefers_deeper_root_and_task_over_default_on_tie() {
        let dir = tempfile::tempdir().unwrap();
        let parent_root = dir.path().join("strm");
        let nested_root = parent_root.join("anime");
        std::fs::create_dir_all(&nested_root).unwrap();

        let parent_strm = parent_root.join("Film.strm");
        let nested_strm = nested_root.join("Ep01.strm");
        std::fs::write(&parent_strm, "/mnt/Film.mkv").unwrap();
        std::fs::write(&nested_strm, "/mnt/anime/Ep01.mkv").unwrap();

        let mut cfg = AppConfig::default();
        cfg.strm_defaults.default_strm_output_root = parent_root.to_string_lossy().to_string();

        let parent_task = SyncTask {
            id: "task-parent".to_string(),
            name: "ParentTask".to_string(),
            strm_output_dir: parent_root.to_string_lossy().to_string(),
            ..Default::default()
        };
        let nested_task = SyncTask {
            id: "task-nested".to_string(),
            name: "NestedTask".to_string(),
            strm_output_dir: nested_root.to_string_lossy().to_string(),
            ..Default::default()
        };

        // Exact root tie must prefer the SyncTask over default_strm_output_root.
        match resolve_emby_delete_target(&parent_strm, &cfg, std::slice::from_ref(&parent_task)) {
            EmbyTargetResolution::Matched(matched) => {
                assert_eq!(
                    matched.task.as_ref().map(|t| t.id.as_str()),
                    Some("task-parent")
                );
            }
            _ => panic!("expected parent task match on root tie"),
        }

        // Deeper canonical root must win over shallower parent root.
        match resolve_emby_delete_target(&nested_strm, &cfg, &[parent_task, nested_task]) {
            EmbyTargetResolution::Matched(matched) => {
                assert_eq!(
                    matched.task.as_ref().map(|t| t.id.as_str()),
                    Some("task-nested")
                );
            }
            _ => panic!("expected deeper nested task root to win"),
        }
    }
}
