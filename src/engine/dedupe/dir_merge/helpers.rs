use super::super::state::{DedupeGraphState, DirMergeTarget, DirMergeWork};
use crate::integrations::RcloneRefreshHint;
use crate::models::CloudNode;

pub(super) const MAX_DIR_MERGE_PASSES: usize = 20_000;

pub(super) fn active_group_ids(
    work: &DirMergeWork,
    state: &DedupeGraphState,
    pid: &str,
    name: &str,
) -> Vec<String> {
    match work.dir_groups.get(&(pid.to_string(), name.to_string())) {
        Some(set) if set.len() > 1 => set
            .iter()
            .filter(|id| !state.failed_dirs.contains(*id) && state.nodes_map.contains_key(*id))
            .cloned()
            .collect(),
        _ => Vec::new(),
    }
}

pub(super) fn collect_secondary_children(state: &DedupeGraphState, sec_id: &str) -> Vec<CloudNode> {
    state
        .children_by_parent
        .get(sec_id)
        .map(|cids| {
            cids.iter()
                .filter_map(|cid| state.nodes_map.get(cid).cloned())
                .collect()
        })
        .unwrap_or_default()
}

pub(super) fn record_dir_merge_success(
    state: &mut DedupeGraphState,
    group_path: String,
    primary_id: String,
) {
    state.report.dirs_merged += 1;
    state.rclone_hints.push(RcloneRefreshHint {
        path: group_path.clone(),
        is_dir: true,
        is_deleted: false,
    });
    state.push_action(
        "merge_dir",
        group_path,
        primary_id,
        "同名目录已整合为主目录".to_string(),
    );
}

pub(super) fn mark_secondary_dir_failed(
    state: &mut DedupeGraphState,
    work: &mut DirMergeWork,
    target: &DirMergeTarget<'_>,
    sec_id: &str,
) {
    state.failed_dirs.insert(sec_id.to_string());
    if let Some(g) = work
        .dir_groups
        .get_mut(&(target.pid.to_string(), target.name.to_string()))
    {
        g.remove(sec_id);
    }
}
