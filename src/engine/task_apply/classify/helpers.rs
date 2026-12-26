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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::task_apply::test_harness::{make_test_node, make_test_task};
    use tempfile::TempDir;

    #[test]
    fn has_surviving_sibling_checks_empty_fields_and_snapshot_flag() {
        let mut snap = IncrementalApplySnapshot::default();
        snap.surviving_siblings
            .insert(("p1".into(), "dup.mkv".into(), "f1".into()), true);
        snap.surviving_siblings
            .insert(("p1".into(), "gone.mkv".into(), "f2".into()), false);

        let mut ch = ResolvedCloudChange {
            file_id: "f1".into(),
            is_dir: false,
            old_path: Some("/Movies/dup.mkv".into()),
            new_path: None,
            old_parent_id: "p1".into(),
            old_name: "dup.mkv".into(),
            old_md5: String::new(),
            old_size: 0,
            new_node: None,
            deleted_subtree_files: 0,
        };
        assert!(has_surviving_sibling(&ch, &snap));

        ch.old_parent_id.clear();
        assert!(!has_surviving_sibling(&ch, &snap));

        ch.old_parent_id = "p1".into();
        ch.old_name.clear();
        assert!(!has_surviving_sibling(&ch, &snap));

        ch.file_id = "f2".into();
        ch.old_name = "gone.mkv".into();
        assert!(!has_surviving_sibling(&ch, &snap));
    }

    #[tokio::test]
    async fn record_created_or_moved_dir_handles_valid_and_unsafe_paths() {
        let tmp = TempDir::new().unwrap();
        let mut stats = SyncExecutionStats::default();
        let mut plan = TaskApplyPlan::default();

        record_created_or_moved_dir(
            tmp.path(),
            "Show/Season 1",
            "/Movies/",
            "unsafe",
            &mut stats,
            &mut plan,
        )
        .await;
        assert_eq!(plan.created_or_moved_dirs.len(), 1);
        assert_eq!(plan.created_or_moved_dirs[0].1, "/Movies/Show/Season 1");
        assert!(stats.errors.is_empty());

        record_created_or_moved_dir(
            tmp.path(),
            "../Escape",
            "/Movies",
            "unsafe",
            &mut stats,
            &mut plan,
        )
        .await;
        assert_eq!(plan.created_or_moved_dirs.len(), 1);
        assert_eq!(stats.errors.len(), 1);
    }

    #[test]
    fn enqueue_dir_subtree_candidates_skips_dirs_and_formats_empty_and_nested_rel() {
        let tmp = TempDir::new().unwrap();
        let task = make_test_task("t1", "T1", "drv1", tmp.path());
        let mut snap = IncrementalApplySnapshot::default();
        snap.dir_subtrees.insert(
            "dir_1".into(),
            vec![
                (
                    make_test_node("sub_d", "drv1", "dir_1", "Sub", true, 0, ""),
                    "Sub".into(),
                ),
                (
                    make_test_node("f1", "drv1", "dir_1", "ep1.mkv", false, 500, ""),
                    "Sub/ep1.mkv".into(),
                ),
            ],
        );

        let mut plan = TaskApplyPlan::default();
        enqueue_dir_subtree_candidates(
            "missing_dir",
            "Show",
            "/Movies",
            tmp.path(),
            &task,
            &snap,
            &mut plan,
        );
        assert!(plan.create_candidates.is_empty());

        enqueue_dir_subtree_candidates(
            "dir_1",
            "",
            "/Movies/",
            tmp.path(),
            &task,
            &snap,
            &mut plan,
        );
        enqueue_dir_subtree_candidates(
            "dir_1",
            "Show/",
            "/Movies/",
            tmp.path(),
            &task,
            &snap,
            &mut plan,
        );
        assert_eq!(plan.create_candidates.len(), 2);
        assert_eq!(plan.create_candidates[0].rel_path, "Sub/ep1.mkv");
        assert_eq!(
            plan.create_candidates[0].full_cloud_path,
            "/Movies/Sub/ep1.mkv"
        );
        assert_eq!(plan.create_candidates[1].rel_path, "Show/Sub/ep1.mkv");
        assert_eq!(
            plan.create_candidates[1].full_cloud_path,
            "/Movies/Show/Sub/ep1.mkv"
        );
    }
}
