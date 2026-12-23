use crate::engine::locks::StrmDirLockManager;
use crate::engine::SyncCoordinator;
use crate::models::SyncTask;
use std::path::{Path, PathBuf};

/// Deduplicates and prunes nested STRM root paths so ancestor roots subsume descendants.
fn resolve_best_effort_strm_root(path: &Path) -> PathBuf {
    if let Ok(canon) = crate::path_utils::canonicalize_clean(path) {
        return canon;
    }
    let mut cur = path;
    let mut tail = Vec::new();
    while let Some(name) = cur.file_name() {
        tail.push(name.to_os_string());
        match cur.parent() {
            Some(parent) if !parent.as_os_str().is_empty() => {
                if let Ok(canon) = crate::path_utils::canonicalize_clean(parent) {
                    let mut out = canon;
                    for seg in tail.into_iter().rev() {
                        out.push(seg);
                    }
                    return out;
                }
                cur = parent;
            }
            _ => break,
        }
    }
    path.to_path_buf()
}

pub(super) fn dedupe_and_prune_strm_roots(candidates: Vec<PathBuf>) -> Vec<PathBuf> {
    let mut keyed: Vec<(String, PathBuf)> = candidates
        .into_iter()
        .filter_map(|path| {
            let resolved = resolve_best_effort_strm_root(&path);
            let key = SyncCoordinator::normalize_strm_dir_key(&resolved);
            if key.is_empty() {
                None
            } else {
                Some((key, path))
            }
        })
        .collect();
    keyed.sort_by(|(ka, _), (kb, _)| ka.len().cmp(&kb.len()).then_with(|| ka.cmp(kb)));

    let mut kept_keys: Vec<String> = Vec::with_capacity(keyed.len());
    let mut kept_paths: Vec<PathBuf> = Vec::with_capacity(keyed.len());
    for (key, path) in keyed {
        if !kept_keys
            .iter()
            .any(|ancestor| StrmDirLockManager::paths_overlap(ancestor, &key))
        {
            kept_keys.push(key);
            kept_paths.push(path);
        }
    }
    kept_paths
}

/// Collects deduplicated, non-nested STRM root directories configured across sync tasks,
/// including `folder_mappings[*].strm_sub_dir` overrides.
pub fn collect_task_strm_roots(tasks: &[SyncTask]) -> Vec<PathBuf> {
    let mut raw_roots = Vec::new();
    for task in tasks {
        raw_roots.extend(SyncCoordinator::collect_task_strm_roots(task));
    }
    dedupe_and_prune_strm_roots(raw_roots)
}
