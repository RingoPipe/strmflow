use super::super::super::overlay::{IncrementalApplySnapshot, ResolvedCloudChange};
use super::super::super::SyncCoordinator;
use super::super::state::{CreateCandidate, TaskApplyPlan};
use crate::models::{SyncExecutionStats, SyncTask};
use std::path::Path;

pub(super) fn has_surviving_sibling(
    ch: &ResolvedCloudChange,
    apply_snapshot: &IncrementalApplySnapshot,
) -> bool {
    !ch.old_parent_id.is_empty()
        && !ch.old_name.is_empty()
        && apply_snapshot
            .surviving_siblings
            .get(&(
                ch.old_parent_id.clone(),
                ch.old_name.clone(),
                ch.file_id.clone(),
            ))
            .copied()
            .unwrap_or(false)
}

pub(super) async fn record_created_or_moved_dir(
    m_strm_root: &Path,
    n_rel: &str,
    monitor_prefix: &str,
    warn_msg: &str,
    stats: &mut SyncExecutionStats,
    plan: &mut TaskApplyPlan,
) {
    match SyncCoordinator::join_rel_async(m_strm_root.to_path_buf(), n_rel.to_string()).await {
        Ok(new_local_dir) => {
            let new_cloud_dir = format!("{}/{}", monitor_prefix.trim_end_matches('/'), n_rel);
            plan.created_or_moved_dirs
                .push((new_local_dir, new_cloud_dir));
        }
        Err(e) => {
            tracing::warn!(rel = %n_rel, error = %e, "{}", warn_msg);
            stats.errors.push(format!("{}: {}", n_rel, e));
        }
    }
}

pub(super) fn enqueue_dir_subtree_candidates(
    file_id: &str,
    n_rel: &str,
    monitor_prefix: &str,
    m_strm_root: &Path,
    scoped_task: &SyncTask,
    apply_snapshot: &IncrementalApplySnapshot,
    plan: &mut TaskApplyPlan,
) {
    let Some(descendants) = apply_snapshot.dir_subtrees.get(file_id) else {
        return;
    };
    for (d_node, sub_rel) in descendants {
        if d_node.is_dir {
            continue;
        }
        let combined_rel = if n_rel.is_empty() {
            sub_rel.clone()
        } else {
            format!("{}/{}", n_rel.trim_end_matches('/'), sub_rel)
        };
        let full_cp = format!("{}/{}", monitor_prefix.trim_end_matches('/'), combined_rel);
        plan.create_candidates.push(CreateCandidate {
            node: d_node.clone(),
            full_cloud_path: full_cp,
            rel_path: combined_rel,
            mapping_strm_root: m_strm_root.to_path_buf(),
            scoped_task: scoped_task.clone(),
        });
    }
}
