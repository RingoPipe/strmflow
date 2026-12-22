use super::super::overlay::{IncrementalApplySnapshot, ResolvedCloudChange};
use super::super::{SyncCoordinator, MAX_SAMPLE_ACTIONS};
use super::deletes::{
    enqueue_folder_delete_if_exists, handle_moved_file_old_location, path_exists_or_inaccessible,
};
use super::state::{
    CreateCandidate, PendingMetaDelete, PendingStrmDelete, TaskApplyEnv, TaskApplyPlan,
    TaskClassifyCtx,
};
use super::strm_stage::refresh_wash_upgrade_strm;
use crate::metadata::{evaluate_alive_metadata, AliveMetaDecision, AliveMetaInput};
use crate::models::*;
use crate::path_utils::norm_slash_path;
use crate::strm::{file_ext_lower, target_strm_file_path_async};
use anyhow::Result;
use std::path::Path;

pub(super) async fn classify_mapping_changes(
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

async fn classify_removed_change(
    ch: &ResolvedCloudChange,
    o_rel: String,
    ctx: &TaskClassifyCtx<'_>,
    stats: &mut SyncExecutionStats,
    plan: &mut TaskApplyPlan,
) -> Result<()> {
    if has_surviving_sibling(ch, ctx.apply_snapshot) {
        stats.duplicate_siblings_spared += 1;
        if stats.sample_actions.len() < MAX_SAMPLE_ACTIONS {
            stats
                .sample_actions
                .push(format!("[同名保护] 忽略删除 '{}'", o_rel));
        }
        return Ok(());
    }

    let cloud_fp = format!("{}/{}", ctx.monitor_prefix.trim_end_matches('/'), o_rel);
    if ch.is_dir {
        enqueue_folder_delete_if_exists(
            ctx.m_strm_root,
            o_rel,
            cloud_fp,
            "Skipping unsafe folder delete path in incremental sync",
            "统计待删目录 STRM 数量任务异常",
            stats,
            plan,
        )
        .await?;
        return Ok(());
    }

    let ext = file_ext_lower(&ch.old_name);
    if ctx.rules.strm_exts.contains(&ext) {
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
                    "Skipping unsafe STRM delete path in incremental sync"
                );
                stats.errors.push(format!("{}: {}", o_rel, e));
            }
        }
    } else if ctx.rules.meta_exts.contains(&ext) {
        let local_meta =
            match SyncCoordinator::join_rel_async(ctx.m_strm_root.to_path_buf(), o_rel.clone())
                .await
            {
                Ok(p) => p,
                Err(e) => {
                    tracing::warn!(
                        rel = %o_rel,
                        error = %e,
                        "Skipping unsafe metadata delete path in incremental sync"
                    );
                    stats.errors.push(format!("{}: {}", o_rel, e));
                    return Ok(());
                }
            };
        let local_meta_exists = tokio::fs::try_exists(&local_meta).await.unwrap_or(false);
        let dec = evaluate_alive_metadata(
            ctx.scoped_task,
            AliveMetaInput {
                cloud_exists: false,
                local_exists: local_meta_exists,
                same_content: false,
                cloud_mtime: 0,
                local_mtime: 0,
                cloud_explicitly_deleted_event: true,
                allowed_for_upload: false,
            },
        );
        if dec == AliveMetaDecision::DeleteLocal && local_meta_exists {
            let local_path_str = local_meta.to_string_lossy().to_string();
            plan.pending_meta_deletes.push(PendingMetaDelete {
                local_path: local_meta,
                rel_label: o_rel.clone(),
                error_prefix: "删除本地元数据失败",
                sample_action: Some(format!("[-元数据] {}", o_rel)),
                downstream_event: Some(DownstreamChangeEvent {
                    action: "delete".into(),
                    media_kind: "metadata".into(),
                    is_dir: false,
                    cloud_rel_path: ch.old_path.clone().unwrap_or_default(),
                    local_path: local_path_str,
                    file_size: 0,
                }),
            });
        }
    }
    Ok(())
}

async fn classify_modified_change(
    ch: &ResolvedCloudChange,
    o_rel: String,
    n_rel: String,
    ctx: &TaskClassifyCtx<'_>,
    stats: &mut SyncExecutionStats,
    plan: &mut TaskApplyPlan,
) -> Result<()> {
    if o_rel != n_rel {
        return classify_moved_or_renamed_change(ch, o_rel, n_rel, ctx, stats, plan).await;
    }
    if ch.is_dir {
        return Ok(());
    }
    let Some(ref node) = ch.new_node else {
        return Ok(());
    };

    let ext = file_ext_lower(&node.name);
    if ctx.rules.strm_exts.contains(&ext)
        && ((node.md5_checksum != ch.old_md5 && !node.md5_checksum.is_empty())
            || node.size != ch.old_size)
    {
        refresh_wash_upgrade_strm(ch, node, &n_rel, ctx.m_strm_root, ctx.dry_run, stats, plan)
            .await?;
    } else if ctx.rules.meta_exts.contains(&ext) {
        // Fast-skip pure permission/attribute touches on metadata files when
        // local file already exists and cloud md5/size did not change, avoiding
        // needless local disk MD5 hashing during permission storms.
        let local_meta =
            match SyncCoordinator::join_rel_async(ctx.m_strm_root.to_path_buf(), n_rel.clone())
                .await
            {
                Ok(p) => p,
                Err(e) => {
                    tracing::warn!(
                        rel = %n_rel,
                        error = %e,
                        "Skipping unsafe metadata path in incremental sync"
                    );
                    stats.errors.push(format!("{}: {}", n_rel, e));
                    return Ok(());
                }
            };
        let cloud_unchanged = !node.md5_checksum.is_empty()
            && node.md5_checksum == ch.old_md5
            && node.size == ch.old_size;
        let local_exists = if cloud_unchanged {
            tokio::fs::try_exists(&local_meta).await.unwrap_or(false)
        } else {
            false
        };
        if !(local_exists && cloud_unchanged) {
            plan.create_candidates.push(CreateCandidate {
                node: node.clone(),
                full_cloud_path: ch.new_path.clone().unwrap_or_default(),
                rel_path: n_rel,
                mapping_strm_root: ctx.m_strm_root.to_path_buf(),
                scoped_task: ctx.scoped_task.clone(),
            });
        }
    }
    Ok(())
}

async fn classify_moved_or_renamed_change(
    ch: &ResolvedCloudChange,
    o_rel: String,
    n_rel: String,
    ctx: &TaskClassifyCtx<'_>,
    stats: &mut SyncExecutionStats,
    plan: &mut TaskApplyPlan,
) -> Result<()> {
    let cloud_fp = format!("{}/{}", ctx.monitor_prefix.trim_end_matches('/'), o_rel);
    if ch.is_dir {
        // Surviving-sibling protection on directory rename/move: preserve the old local
        // folder if another live cloud sibling still occupies `(old_parent_id, old_name)`.
        if has_surviving_sibling(ch, ctx.apply_snapshot) {
            stats.duplicate_siblings_spared += 1;
            if stats.sample_actions.len() < MAX_SAMPLE_ACTIONS {
                stats
                    .sample_actions
                    .push(format!("[同名保护] 改名/移走保留旧目录 '{}'", o_rel));
            }
        } else {
            enqueue_folder_delete_if_exists(
                ctx.m_strm_root,
                o_rel,
                cloud_fp,
                "Skipping unsafe old folder delete path on move/rename",
                "统计迁移旧目录 STRM 数量任务异常",
                stats,
                plan,
            )
            .await?;
        }
        if !n_rel.is_empty() {
            record_created_or_moved_dir(
                ctx.m_strm_root,
                &n_rel,
                ctx.monitor_prefix,
                "Skipping unsafe new folder path on move/rename",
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
        return Ok(());
    }

    // Surviving-sibling protection on rename/move: do NOT delete the old local
    // STRM/meta if another live cloud duplicate still occupies `(old_parent_id, old_name)`.
    if has_surviving_sibling(ch, ctx.apply_snapshot) {
        stats.duplicate_siblings_spared += 1;
        if stats.sample_actions.len() < MAX_SAMPLE_ACTIONS {
            stats
                .sample_actions
                .push(format!("[同名保护] 改名/移走保留旧位 '{}'", o_rel));
        }
    } else {
        handle_moved_file_old_location(ch, o_rel, cloud_fp, ctx, stats, plan).await?;
    }
    if let Some(ref node) = ch.new_node {
        plan.create_candidates.push(CreateCandidate {
            node: node.clone(),
            full_cloud_path: ch.new_path.clone().unwrap_or_default(),
            rel_path: n_rel,
            mapping_strm_root: ctx.m_strm_root.to_path_buf(),
            scoped_task: ctx.scoped_task.clone(),
        });
    }
    Ok(())
}

fn has_surviving_sibling(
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

async fn record_created_or_moved_dir(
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

fn enqueue_dir_subtree_candidates(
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
