use super::super::super::overlay::{IncrementalApplySnapshot, ResolvedCloudChange};
use super::super::super::SyncCoordinator;
use super::super::state::{CreateCandidate, TaskApplyEnv, TaskApplyPlan, TaskClassifyCtx};
use super::helpers::{enqueue_dir_subtree_candidates, record_created_or_moved_dir};
use super::modified::classify_modified_change;
use super::removed::classify_removed_change;
use crate::models::{SyncExecutionStats, TaskFolderMapping};
use crate::path_utils::norm_slash_path;
use anyhow::Result;
use std::path::Path;

pub(in super::super) async fn classify_mapping_changes(
    env: &TaskApplyEnv<'_>,
    mapping: &TaskFolderMapping,
    base_strm_root: &Path,
    changes: &[ResolvedCloudChange],
    apply_snapshot: &IncrementalApplySnapshot,
    stats: &mut SyncExecutionStats,
    plan: &mut TaskApplyPlan,
) -> Result<()> {
    let monitor_prefix =
        SyncCoordinator::normalize_monitor_prefix(&env.drive.drive_name, &mapping.cloud_path);
    let m_strm_root =
        SyncCoordinator::resolve_mapping_strm_root_async(base_strm_root, &mapping.strm_sub_dir)
            .await;
    plan.protected_roots
        .push(norm_slash_path(&m_strm_root.to_string_lossy()));
    plan.protected_roots.push(norm_slash_path(&monitor_prefix));
    plan.strm_roots.push(m_strm_root.clone());

    let mut scoped_task = env.task.clone();
    scoped_task.local_mount_root =
        SyncCoordinator::resolve_mapping_mount_root(env.task, &env.drive.drive_name, mapping);

    let ctx = TaskClassifyCtx {
        monitor_prefix: &monitor_prefix,
        m_strm_root: &m_strm_root,
        scoped_task: &scoped_task,
        apply_snapshot,
        rules: env.rules,
        dry_run: env.dry_run,
    };

    for ch in changes {
        let old_rel = ch
            .old_path
            .as_deref()
            .and_then(|p| SyncCoordinator::strip_monitor_scope(p, &monitor_prefix));
        let new_rel = ch
            .new_path
            .as_deref()
            .and_then(|p| SyncCoordinator::strip_monitor_scope(p, &monitor_prefix));

        match (old_rel, new_rel) {
            (None, None) => continue,
            (None, Some(n_rel)) => {
                classify_added_change(ch, n_rel, &ctx, stats, plan).await;
            }
            (Some(o_rel), None) => {
                classify_removed_change(ch, o_rel, &ctx, stats, plan).await?;
            }
            (Some(o_rel), Some(n_rel)) => {
                classify_modified_change(ch, o_rel, n_rel, &ctx, stats, plan).await?;
            }
        }
    }
    Ok(())
}

async fn classify_added_change(
    ch: &ResolvedCloudChange,
    n_rel: String,
    ctx: &TaskClassifyCtx<'_>,
    stats: &mut SyncExecutionStats,
    plan: &mut TaskApplyPlan,
) {
    if !ch.is_dir {
        if let Some(ref node) = ch.new_node {
            plan.create_candidates.push(CreateCandidate {
                node: node.clone(),
                full_cloud_path: ch.new_path.clone().unwrap_or_default(),
                rel_path: n_rel,
                mapping_strm_root: ctx.m_strm_root.to_path_buf(),
                scoped_task: ctx.scoped_task.clone(),
            });
        }
        return;
    }

    if !n_rel.is_empty() {
        record_created_or_moved_dir(
            ctx.m_strm_root,
            &n_rel,
            ctx.monitor_prefix,
            "Skipping unsafe new directory path in incremental sync",
            stats,
            plan,
        )
        .await;
    }
    enqueue_dir_subtree_candidates(
        &ch.file_id,
        &n_rel,
        ctx.monitor_prefix,
        ctx.m_strm_root,
        ctx.scoped_task,
        ctx.apply_snapshot,
        plan,
    );
}
