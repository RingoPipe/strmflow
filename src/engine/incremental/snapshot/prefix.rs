use crate::db::BlockingReadDb;
use crate::engine::overlay::StagedTreeOverlay;
use crate::engine::SyncCoordinator;
use crate::models::SyncTask;
use std::collections::{HashMap, HashSet};

pub(super) fn has_monitor_prefix_strictly_inside(
    ancestor_path: &str,
    monitor_prefixes: &[String],
) -> bool {
    let anc = ancestor_path.trim_end_matches('/');
    monitor_prefixes.iter().any(|prefix| {
        let p = prefix.trim_end_matches('/');
        if anc.is_empty() {
            !p.is_empty()
        } else {
            p.len() > anc.len() && p.starts_with(anc) && p.as_bytes()[anc.len()] == b'/'
        }
    })
}

pub(super) fn has_prunable_ancestor_id(
    db: &BlockingReadDb,
    drive_id: &str,
    overlay: &StagedTreeOverlay,
    file_id: &str,
    prunable_ancestor_ids: &HashSet<&str>,
    parent_cache: &mut HashMap<String, Option<String>>,
) -> bool {
    if prunable_ancestor_ids.is_empty() {
        return false;
    }
    let mut cur = file_id.to_string();
    let mut visited: HashSet<String> = HashSet::new();
    visited.insert(cur.clone());
    loop {
        let parent = if let Some(cached) = parent_cache.get(&cur) {
            cached.clone()
        } else {
            let resolved = match overlay.get_effective_node(db, &cur) {
                Ok(Some(node)) if !node.parent_id.is_empty() && node.id != drive_id => {
                    Some(node.parent_id)
                }
                _ => None,
            };
            parent_cache.insert(cur.clone(), resolved.clone());
            resolved
        };
        let Some(pid) = parent else {
            return false;
        };
        if prunable_ancestor_ids.contains(pid.as_str()) {
            return true;
        }
        if pid == drive_id || !visited.insert(pid.clone()) {
            return false;
        }
        cur = pid;
    }
}

pub(in crate::engine::incremental) fn collect_enabled_task_monitor_prefixes(
    drive_name: &str,
    tasks: &[SyncTask],
) -> Vec<String> {
    let mut prefixes = Vec::new();
    let mut seen = HashSet::new();
    for task in tasks {
        if !task.enabled {
            continue;
        }
        for mapping in task.effective_mappings() {
            let prefix = SyncCoordinator::normalize_monitor_prefix(drive_name, &mapping.cloud_path);
            if seen.insert(prefix.clone()) {
                prefixes.push(prefix);
            }
        }
    }
    prefixes
}
