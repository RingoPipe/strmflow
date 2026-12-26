use super::super::state::{
    PendingFolderDelete, PendingMetaDelete, PendingStrmDelete, TaskApplyPlan, TaskClassifyCtx,
};
use super::probe::path_exists_or_inaccessible;
use crate::engine::overlay::ResolvedCloudChange;
use crate::engine::SyncCoordinator;
use crate::metadata::count_surviving_main_strms;
use crate::models::SyncExecutionStats;
use crate::strm::{file_ext_lower, target_strm_file_path_async};
use anyhow::{anyhow, Result};
use std::path::Path;

pub(in super::super) async fn handle_moved_file_old_location(
    ch: &ResolvedCloudChange,
    o_rel: String,
    cloud_fp: String,
    ctx: &TaskClassifyCtx<'_>,
    stats: &mut SyncExecutionStats,
    plan: &mut TaskApplyPlan,
) -> Result<()> {
    let old_ext = file_ext_lower(&ch.old_name);
    if ctx.rules.strm_exts.contains(&old_ext) {
        match target_strm_file_path_async(ctx.m_strm_root.to_path_buf(), o_rel.clone()).await {
            Ok(sp) => {
                if path_exists_or_inaccessible(&sp).await {
                    plan.pending_strm_deletes.push(PendingStrmDelete {
                        local_path: sp,
                        rel_label: o_rel,
                        mapping_strm_root: ctx.m_strm_root.to_path_buf(),
                        cloud_full_path: cloud_fp,
                    });
                }
            }
            Err(e) => {
                tracing::warn!(
                    rel = %o_rel,
                    error = %e,
                    "Skipping unsafe old STRM delete path on move/rename"
                );
                stats.errors.push(format!("{}: {}", o_rel, e));
            }
        }
    } else if ctx.rules.meta_exts.contains(&old_ext) {
        let old_meta =
            match SyncCoordinator::join_rel_async(ctx.m_strm_root.to_path_buf(), o_rel.clone())
                .await
            {
                Ok(p) => p,
                Err(e) => {
                    tracing::warn!(
                        rel = %o_rel,
                        error = %e,
                        "Skipping unsafe old metadata delete path on move/rename"
                    );
                    stats.errors.push(format!("{}: {}", o_rel, e));
                    return Ok(());
                }
            };
        if tokio::fs::try_exists(&old_meta).await.unwrap_or(false) {
            plan.pending_meta_deletes.push(PendingMetaDelete {
                local_path: old_meta,
                rel_label: o_rel,
                error_prefix: "清理迁移旧元数据失败",
                sample_action: None,
                downstream_event: None,
            });
        }
    }
    Ok(())
}

pub(in super::super) async fn enqueue_folder_delete_if_exists(
    m_strm_root: &Path,
    o_rel: String,
    cloud_fp: String,
    warn_msg: &str,
    err_prefix: &str,
    stats: &mut SyncExecutionStats,
    plan: &mut TaskApplyPlan,
) -> Result<()> {
    let root_bg = m_strm_root.to_path_buf();
    let rel_bg = o_rel.clone();
    let folder_probe = tokio::task::spawn_blocking(move || {
        let local_folder = SyncCoordinator::join_rel(&root_bg, &rel_bg)?;
        let est_opt = if local_folder.exists() {
            Some(count_surviving_main_strms(&local_folder))
        } else {
            None
        };
        Ok::<_, anyhow::Error>((local_folder, est_opt))
    })
    .await
    .map_err(|e| anyhow!("{}: {}", err_prefix, e))?;

    match folder_probe {
        Ok((local_folder, Some(est_strms))) => {
            plan.pending_folder_deletes.push(PendingFolderDelete {
                local_path: local_folder,
                rel_label: o_rel,
                est_strm_count: est_strms,
                mapping_strm_root: m_strm_root.to_path_buf(),
                cloud_full_path: cloud_fp,
            });
        }
        Ok((_, None)) => {}
        Err(e) => {
            tracing::warn!(rel = %o_rel, error = %e, "{}", warn_msg);
            stats.errors.push(format!("{}: {}", o_rel, e));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::overlay::IncrementalApplySnapshot;
    use crate::engine::task_apply::state::TaskApplyRules;
    use crate::engine::task_apply::test_harness::make_test_task;
    use tempfile::TempDir;

    fn mk_moved_change(old_name: &str) -> ResolvedCloudChange {
        ResolvedCloudChange {
            file_id: "f1".into(),
            is_dir: false,
            old_path: Some(format!("/Movies/{old_name}")),
            new_path: Some(format!("/Movies/New_{old_name}")),
            old_parent_id: "drv1".into(),
            old_name: old_name.into(),
            old_md5: String::new(),
            old_size: 100,
            new_node: None,
            deleted_subtree_files: 0,
        }
    }

    #[tokio::test]
    async fn handle_moved_file_old_location_enqueues_present_and_errors_on_unsafe() {
        let tmp = TempDir::new().unwrap();
        let strm_root = tmp.path().join("strm");
        std::fs::create_dir_all(&strm_root).unwrap();
        std::fs::write(strm_root.join("Old.strm"), "x").unwrap();
        std::fs::write(strm_root.join("Old.nfo"), "<nfo/>").unwrap();

        let task = make_test_task("t1", "T1", "drv1", &strm_root);
        let rules = TaskApplyRules::from_task(&task);
        let snap = IncrementalApplySnapshot::default();
        let ctx = TaskClassifyCtx {
            monitor_prefix: "/Movies",
            m_strm_root: &strm_root,
            scoped_task: &task,
            apply_snapshot: &snap,
            rules: &rules,
            dry_run: false,
        };

        let mut stats = SyncExecutionStats::default();
        let mut plan = TaskApplyPlan::default();

        handle_moved_file_old_location(
            &mk_moved_change("Old.mkv"),
            "Old.mkv".into(),
            "/Movies/Old.mkv".into(),
            &ctx,
            &mut stats,
            &mut plan,
        )
        .await
        .unwrap();
        handle_moved_file_old_location(
            &mk_moved_change("Missing.mkv"),
            "Missing.mkv".into(),
            "/Movies/Missing.mkv".into(),
            &ctx,
            &mut stats,
            &mut plan,
        )
        .await
        .unwrap();
        handle_moved_file_old_location(
            &mk_moved_change("Old.nfo"),
            "Old.nfo".into(),
            "/Movies/Old.nfo".into(),
            &ctx,
            &mut stats,
            &mut plan,
        )
        .await
        .unwrap();
        handle_moved_file_old_location(
            &mk_moved_change("Other.txt"),
            "Other.txt".into(),
            "/Movies/Other.txt".into(),
            &ctx,
            &mut stats,
            &mut plan,
        )
        .await
        .unwrap();
        handle_moved_file_old_location(
            &mk_moved_change("Escape.mkv"),
            "../Escape.mkv".into(),
            "/Movies/../Escape.mkv".into(),
            &ctx,
            &mut stats,
            &mut plan,
        )
        .await
        .unwrap();
        handle_moved_file_old_location(
            &mk_moved_change("Escape.nfo"),
            "../Escape.nfo".into(),
            "/Movies/../Escape.nfo".into(),
            &ctx,
            &mut stats,
            &mut plan,
        )
        .await
        .unwrap();

        assert_eq!(plan.pending_strm_deletes.len(), 1);
        assert_eq!(plan.pending_meta_deletes.len(), 1);
        assert_eq!(
            plan.pending_meta_deletes[0].error_prefix,
            "清理迁移旧元数据失败"
        );
        assert_eq!(stats.errors.len(), 2);
    }

    #[tokio::test]
    async fn enqueue_folder_delete_if_exists_counts_strms_skips_missing_and_guards_unsafe() {
        let tmp = TempDir::new().unwrap();
        let strm_root = tmp.path().join("strm");
        let show_dir = strm_root.join("Show");
        std::fs::create_dir_all(&show_dir).unwrap();
        std::fs::write(show_dir.join("ep1.strm"), "x").unwrap();
        std::fs::write(show_dir.join("ep2.strm"), "x").unwrap();

        let mut stats = SyncExecutionStats::default();
        let mut plan = TaskApplyPlan::default();

        enqueue_folder_delete_if_exists(
            &strm_root,
            "Show".into(),
            "/Movies/Show".into(),
            "unsafe",
            "err",
            &mut stats,
            &mut plan,
        )
        .await
        .unwrap();
        enqueue_folder_delete_if_exists(
            &strm_root,
            "Missing".into(),
            "/Movies/Missing".into(),
            "unsafe",
            "err",
            &mut stats,
            &mut plan,
        )
        .await
        .unwrap();
        enqueue_folder_delete_if_exists(
            &strm_root,
            "../Escape".into(),
            "/Movies/../Escape".into(),
            "unsafe",
            "err",
            &mut stats,
            &mut plan,
        )
        .await
        .unwrap();

        assert_eq!(plan.pending_folder_deletes.len(), 1);
        assert_eq!(plan.pending_folder_deletes[0].est_strm_count, 2);
        assert_eq!(stats.errors.len(), 1);
    }
}
