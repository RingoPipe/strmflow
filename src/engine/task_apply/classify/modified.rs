use super::super::super::overlay::ResolvedCloudChange;
use super::super::super::{SyncCoordinator, MAX_SAMPLE_ACTIONS};
use super::super::deletes::{enqueue_folder_delete_if_exists, handle_moved_file_old_location};
use super::super::state::{CreateCandidate, TaskApplyPlan, TaskClassifyCtx};
use super::super::strm_stage::refresh_wash_upgrade_strm;
use super::helpers::{
    enqueue_dir_subtree_candidates, has_surviving_sibling, record_created_or_moved_dir,
};
use crate::models::SyncExecutionStats;
use crate::strm::file_ext_lower;
use anyhow::Result;

pub(super) async fn classify_modified_change(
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
