use super::super::super::{SyncCoordinator, MAX_SAMPLE_ACTIONS};
use super::super::snapshot::populate_folder_id_cache;
use super::super::state::{
    FullSyncRunCtx, FullSyncRunState, FullTreeReconcileOutcome, PreloadedSubtree,
    SubtreeDuplicateIndex, TreeMappingTarget, TreeReconcileCtx,
};
use super::duplicates::{build_subtree_duplicate_index, should_skip_duplicate_conflict};
use super::meta::reconcile_full_tree_meta_item;
use crate::metadata_transfer::UploadPreloadBudget;
use crate::models::{CloudNode, DownstreamChangeEvent, SyncTask};
use crate::path_utils::PathLookupSet;
use crate::strm::{
    build_strm_content, file_ext_lower, is_bdmv_or_dvd_fragment, is_excluded_by_keywords,
    write_strm_if_changed, ScopedRootValidator, StrmWriteOutcome,
};
use anyhow::{anyhow, Result};
use std::collections::HashMap;

pub(in super::super) async fn run_full_tree_mapping_reconcile(
    coord: &SyncCoordinator,
    scoped_task: &SyncTask,
    target: &TreeMappingTarget<'_>,
    preloaded: PreloadedSubtree,
    ctx: &FullSyncRunCtx<'_>,
    state: &mut FullSyncRunState,
) -> Result<()> {
    let monitor_prefix = SyncCoordinator::normalize_monitor_prefix(
        &target.drive.drive_name,
        &target.mapping.cloud_path,
    );
    let subtree_total = preloaded.items.len();
    coord.update_job_progress(
        ctx.task_job_id,
        format!("正在对账 {} 个目录树节点...", subtree_total),
        0,
        Some(subtree_total),
    );

    let mapping_cloud_path = target.mapping.cloud_path.clone();
    let tree_ctx = TreeReconcileCtx {
        coord: coord.clone(),
        ctrl: ctx.task_ctrl.clone(),
        job_id: ctx.task_job_id.to_string(),
        scoped_task: scoped_task.clone(),
        m_strm_root: target.m_strm_root.to_path_buf(),
        monitor_prefix,
        root_folder_id: preloaded.root_folder_id.clone(),
        rules: ctx.rules.clone(),
        dry_run: ctx.dry_run,
        duplicate_policy: ctx.duplicate_policy,
        base_strm_created: state.stats.strm_created,
        sample_room: MAX_SAMPLE_ACTIONS.saturating_sub(state.stats.sample_actions.len()),
        conflict_room: 200usize.saturating_sub(state.stats.duplicate_conflicts.len()),
    };
    let exp_strms_bg = std::mem::take(&mut state.expected_strm_paths);
    let exp_metas_bg = std::mem::take(&mut state.expected_meta_paths);
    let upload_preload_budget = state.upload_preload_budget;

    let (reconcile, folder_id_entries) = tokio::task::spawn_blocking(move || {
        let dup_index = build_subtree_duplicate_index(&preloaded.items);
        let mut folder_id_entries: HashMap<String, Option<String>> = HashMap::new();
        populate_folder_id_cache(&mut folder_id_entries, &mapping_cloud_path, &preloaded);
        let outcome = reconcile_full_tree_blocking(
            tree_ctx,
            preloaded.items,
            dup_index,
            exp_strms_bg,
            exp_metas_bg,
            upload_preload_budget,
        )?;
        Ok::<_, anyhow::Error>((outcome, folder_id_entries))
    })
    .await
    .map_err(|e| anyhow!("目录树对账任务异常: {}", e))??;

    for (cloud_dir, folder_id) in folder_id_entries {
        state.folder_id_cache.entry(cloud_dir).or_insert(folder_id);
    }

    state.was_cancelled = reconcile.was_cancelled;
    state.stats.strm_created += reconcile.strm_created;
    state.stats.strm_updated += reconcile.strm_updated;
    state.stats.meta_downloaded += reconcile.meta_downloaded;
    state.stats.meta_uploaded += reconcile.meta_uploaded;
    state.stats.meta_oversize_skipped += reconcile.meta_oversize_skipped;
    state.stats.duplicate_conflicts_skipped += reconcile.duplicate_conflicts_skipped;
    state
        .stats
        .duplicate_conflicts
        .extend(reconcile.duplicate_conflicts);
    let oversize_room = 200usize.saturating_sub(state.stats.oversized_meta_items.len());
    state.stats.oversized_meta_items.extend(
        reconcile
            .oversized_meta_items
            .into_iter()
            .take(oversize_room),
    );
    state.stats.sample_actions.extend(reconcile.sample_actions);
    state.stats.errors.extend(reconcile.errors);
    state.downstream_events.extend(reconcile.downstream_events);
    state.expected_strm_paths = reconcile.expected_strm_paths;
    state.expected_meta_paths = reconcile.expected_meta_paths;
    state.pending_meta_dls.extend(reconcile.pending_meta_dls);
    let pending_room = 200usize.saturating_sub(state.pending_oversized_meta.len());
    state.pending_oversized_meta.extend(
        reconcile
            .pending_oversized_meta
            .into_iter()
            .take(pending_room),
    );
    state
        .pending_overwrite_meta_ups
        .extend(reconcile.pending_meta_ups);
    state.upload_preload_budget = reconcile.upload_preload_budget;
    Ok(())
}

fn reconcile_full_tree_blocking(
    ctx: TreeReconcileCtx,
    subtree_items: Vec<(CloudNode, String)>,
    dup_index: SubtreeDuplicateIndex,
    exp_strms: PathLookupSet,
    exp_metas: PathLookupSet,
    upload_preload_budget: UploadPreloadBudget,
) -> Result<FullTreeReconcileOutcome> {
    let subtree_total = subtree_items.len();
    let mut strm_validator = ScopedRootValidator::new(&ctx.m_strm_root)?;
    let mut out = FullTreeReconcileOutcome {
        was_cancelled: false,
        strm_created: 0,
        strm_updated: 0,
        meta_downloaded: 0,
        meta_uploaded: 0,
        meta_oversize_skipped: 0,
        duplicate_conflicts_skipped: 0,
        duplicate_conflicts: Vec::new(),
        oversized_meta_items: Vec::new(),
        sample_actions: Vec::new(),
        errors: Vec::new(),
        downstream_events: Vec::new(),
        expected_strm_paths: exp_strms,
        expected_meta_paths: exp_metas,
        pending_meta_dls: Vec::new(),
        pending_oversized_meta: Vec::new(),
        pending_meta_ups: Vec::new(),
        upload_preload_budget,
    };

    for (idx, (node, rel_path)) in subtree_items.into_iter().enumerate() {
        if ctx.ctrl.is_cancelled() {
            out.was_cancelled = true;
            break;
        }
        if (idx + 1).is_multiple_of(300) {
            ctx.coord.update_job_progress(
                &ctx.job_id,
                format!(
                    "已对账 {}/{} 个节点（新建 {} STRM）",
                    idx + 1,
                    subtree_total,
                    ctx.base_strm_created + out.strm_created
                ),
                idx + 1,
                Some(subtree_total),
            );
        }
        if node.is_dir
            || is_excluded_by_keywords(&rel_path, &ctx.rules.exclude_kws)
            || (ctx.scoped_task.skip_bdmv_fragments && is_bdmv_or_dvd_fragment(&rel_path))
        {
            continue;
        }
        let full_cp = format!("{}/{}", ctx.monitor_prefix.trim_end_matches('/'), rel_path);
        let ext = file_ext_lower(&node.name);
        if ctx.rules.strm_exts.contains(&ext) {
            if node.size > 0 && node.size < ctx.rules.min_bytes {
                continue;
            }
            let sp = match strm_validator.target_strm_path(&rel_path) {
                Ok(p) => p,
                Err(e) => {
                    tracing::warn!(rel = %rel_path, error = %e, "Skipping unsafe STRM path in cloud full sync");
                    out.errors.push(format!("{}: {}", rel_path, e));
                    continue;
                }
            };
            if !out.expected_strm_paths.insert(&sp) {
                continue;
            }
            if should_skip_duplicate_conflict(&ctx, &node, &rel_path, &sp, &dup_index, &mut out) {
                out.duplicate_conflicts_skipped += 1;
                continue;
            }
            let link = build_strm_content(&ctx.scoped_task, &full_cp, &rel_path);
            match write_strm_if_changed(
                &sp,
                &link,
                ctx.scoped_task.force_overwrite_strm,
                ctx.dry_run,
            )? {
                StrmWriteOutcome::Created => {
                    out.strm_created += 1;
                    if out.sample_actions.len() < ctx.sample_room {
                        out.sample_actions.push(format!("[+STRM] {}", rel_path));
                    }
                    out.downstream_events.push(DownstreamChangeEvent {
                        action: "create".into(),
                        media_kind: "strm".into(),
                        is_dir: false,
                        cloud_rel_path: full_cp,
                        local_path: sp.to_string_lossy().to_string(),
                        file_size: node.size,
                    });
                }
                StrmWriteOutcome::Updated => {
                    out.strm_updated += 1;
                    if out.sample_actions.len() < ctx.sample_room {
                        out.sample_actions.push(format!("[~STRM] {}", rel_path));
                    }
                }
                StrmWriteOutcome::Unchanged => {}
            }
        } else if ctx.rules.meta_exts.contains(&ext) {
            reconcile_full_tree_meta_item(&ctx, node, full_cp, rel_path, &ext, &mut out);
        }
    }

    Ok(out)
}
