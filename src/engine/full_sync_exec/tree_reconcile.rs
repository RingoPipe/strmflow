use super::super::full_sync::PendingMetaDl;
use super::super::{SyncCoordinator, MAX_SAMPLE_ACTIONS};
use super::snapshot::populate_folder_id_cache;
use super::state::{
    FullSyncRunCtx, FullSyncRunState, FullTreeReconcileOutcome, PreloadedSubtree,
    SubtreeDuplicateIndex, TreeMappingTarget, TreeReconcileCtx,
};
use crate::db::Database;
use crate::metadata::{
    evaluate_cloud_alive_metadata, is_stream_tech_cache, AliveMetaDecision, CloudAliveMetaInput,
};
use crate::metadata_transfer::{MetaUploadItem, UploadPreloadBudget};
use crate::models::*;
use crate::path_utils::PathLookupSet;
use crate::strm::{
    build_strm_content, file_ext_lower, is_bdmv_or_dvd_fragment, is_excluded_by_keywords,
    write_strm_if_changed, ScopedRootValidator, StrmWriteOutcome,
};
use anyhow::{anyhow, Result};
use std::collections::HashMap;
use std::path::Path;

fn build_subtree_duplicate_index(subtree_items: &[(CloudNode, String)]) -> SubtreeDuplicateIndex {
    enum GroupSlot {
        Single(String, String),
        Multi(Vec<(String, String)>),
    }
    fn insert_slot(
        map: &mut HashMap<(String, String), GroupSlot>,
        key: (String, String),
        id: String,
        rp: String,
    ) {
        match map.entry(key) {
            std::collections::hash_map::Entry::Vacant(v) => {
                v.insert(GroupSlot::Single(id, rp));
            }
            std::collections::hash_map::Entry::Occupied(mut o) => match o.get_mut() {
                GroupSlot::Multi(vec) => vec.push((id, rp)),
                GroupSlot::Single(prev_id, prev_rp) => {
                    let first = (std::mem::take(prev_id), std::mem::take(prev_rp));
                    *o.get_mut() = GroupSlot::Multi(vec![first, (id, rp)]);
                }
            },
        }
    }
    let mut parent_of: HashMap<String, String> = HashMap::with_capacity(subtree_items.len());
    let mut dir_groups: HashMap<(String, String), GroupSlot> = HashMap::new();
    let mut file_groups: HashMap<(String, String), GroupSlot> = HashMap::new();
    for (n, rp) in subtree_items {
        parent_of.insert(n.id.clone(), n.parent_id.clone());
        let key = (
            n.parent_id.clone(),
            Database::sanitize_drive_segment(&n.name),
        );
        if n.is_dir {
            insert_slot(&mut dir_groups, key, n.id.clone(), rp.clone());
        } else {
            insert_slot(&mut file_groups, key, n.id.clone(), rp.clone());
        }
    }
    let mut dup_dir_by_id: HashMap<String, (String, usize)> = HashMap::new();
    for slot in dir_groups.into_values() {
        if let GroupSlot::Multi(entries) = slot {
            let cnt = entries.len();
            for (id, rp) in entries {
                dup_dir_by_id.insert(id, (rp, cnt));
            }
        }
    }
    let mut dup_file_by_id: HashMap<String, (String, usize)> = HashMap::new();
    for slot in file_groups.into_values() {
        if let GroupSlot::Multi(entries) = slot {
            let cnt = entries.len();
            for (id, rp) in entries {
                dup_file_by_id.insert(id, (rp, cnt));
            }
        }
    }
    SubtreeDuplicateIndex {
        parent_of,
        dup_dir_by_id,
        dup_file_by_id,
    }
}

pub(super) async fn run_full_tree_mapping_reconcile(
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

fn should_skip_duplicate_conflict(
    ctx: &TreeReconcileCtx,
    node: &CloudNode,
    rel_path: &str,
    sp: &Path,
    dup_index: &SubtreeDuplicateIndex,
    out: &mut FullTreeReconcileOutcome,
) -> bool {
    let mut dup_reason: Option<(&'static str, String, usize)> = None;
    let mut cur_parent = node.parent_id.as_str();
    let mut hop_guard = 0usize;
    while !cur_parent.is_empty() && cur_parent != ctx.root_folder_id && hop_guard < 64 {
        hop_guard += 1;
        if let Some((dir_rel, cnt)) = dup_index.dup_dir_by_id.get(cur_parent) {
            dup_reason = Some(("duplicate_dir", dir_rel.clone(), *cnt));
        }
        match dup_index.parent_of.get(cur_parent) {
            Some(next_p) => cur_parent = next_p.as_str(),
            None => break,
        }
    }
    if dup_reason.is_none() {
        if let Some((file_rel, cnt)) = dup_index.dup_file_by_id.get(&node.id) {
            dup_reason = Some(("duplicate_file", file_rel.clone(), *cnt));
        }
    }
    let Some((kind, target, count)) = dup_reason else {
        return false;
    };
    if sp.exists() {
        return false;
    }
    let skipped = ctx.duplicate_policy == DuplicateStrmPolicy::Skip;
    if out.duplicate_conflicts.len() < ctx.conflict_room {
        out.duplicate_conflicts.push(DuplicateStrmConflict {
            rel_path: rel_path.to_string(),
            conflict_kind: kind.to_string(),
            conflict_target: target,
            duplicate_count: count,
            skipped,
        });
    }
    if skipped && out.sample_actions.len() < ctx.sample_room {
        out.sample_actions
            .push(format!("[跳过重名冲突] {}", rel_path));
    }
    skipped
}

fn reconcile_full_tree_meta_item(
    ctx: &TreeReconcileCtx,
    node: CloudNode,
    full_cp: String,
    rel_path: String,
    ext: &str,
    out: &mut FullTreeReconcileOutcome,
) {
    let dst_meta = match SyncCoordinator::join_rel(&ctx.m_strm_root, &rel_path) {
        Ok(p) => p,
        Err(e) => {
            tracing::warn!(rel = %rel_path, error = %e, "Skipping unsafe metadata path in cloud full sync");
            out.errors.push(format!("{}: {}", rel_path, e));
            return;
        }
    };
    if !out.expected_meta_paths.insert(&dst_meta) {
        return;
    }
    let can_upload = ctx.rules.upload_exts.contains(ext) && !is_stream_tech_cache(&node.name);
    let dec = evaluate_cloud_alive_metadata(
        &ctx.scoped_task,
        CloudAliveMetaInput {
            local_path: &dst_meta,
            cloud_size: node.size,
            cloud_md5: &node.md5_checksum,
            cloud_mtime: node.modified_time,
            allowed_for_upload: can_upload,
        },
    );
    match dec {
        AliveMetaDecision::DownloadFromCloud | AliveMetaDecision::OverwriteLocalFromCloud => {
            if let Some(max_bytes) = ctx.rules.max_meta_bytes {
                if node.size > max_bytes {
                    record_oversized_tree_meta(ctx, &node, full_cp, rel_path, &dst_meta, out);
                    return;
                }
            }
            if ctx.dry_run {
                out.meta_downloaded += 1;
                if out.sample_actions.len() < ctx.sample_room {
                    out.sample_actions.push(format!("[+元数据] {}", rel_path));
                }
            } else {
                let use_local_mount = ctx.scoped_task.meta_download_source
                    == MetaDownloadSource::LocalMount
                    && !ctx.scoped_task.local_mount_root.trim().is_empty();
                out.pending_meta_dls.push(PendingMetaDl {
                    node,
                    full_cp,
                    rel_path,
                    dst: dst_meta,
                    local_mount_root: ctx.scoped_task.local_mount_root.clone(),
                    use_local_mount,
                    is_overwrite: dec == AliveMetaDecision::OverwriteLocalFromCloud,
                    require_existing_parent: false,
                });
            }
        }
        AliveMetaDecision::UploadOverwriteToCloud => {
            if ctx.dry_run {
                out.meta_uploaded += 1;
            } else {
                let preloaded_bytes = out.upload_preload_budget.try_preload_file(&dst_meta);
                out.pending_meta_ups.push(MetaUploadItem {
                    drive_id: node.drive_id.clone(),
                    parent_id: node.parent_id.clone(),
                    existing_file_id: Some(node.id.clone()),
                    file_name: node.name.clone(),
                    rel_path,
                    src: dst_meta,
                    preloaded_bytes,
                });
            }
        }
        _ => {}
    }
}

fn record_oversized_tree_meta(
    ctx: &TreeReconcileCtx,
    node: &CloudNode,
    full_cp: String,
    rel_path: String,
    dst_meta: &Path,
    out: &mut FullTreeReconcileOutcome,
) {
    let use_local_mount = ctx.scoped_task.meta_download_source == MetaDownloadSource::LocalMount
        && !ctx.scoped_task.local_mount_root.trim().is_empty();
    if !ctx.dry_run {
        let source = if use_local_mount {
            "local_mount"
        } else {
            "cloud"
        };
        crate::metrics::record_oversized_meta_skipped("full", source);
        tracing::warn!(
            task_id = %ctx.scoped_task.id,
            rel_path = %rel_path,
            file_id = %node.id,
            file_size = node.size,
            limit_mb = ctx.scoped_task.max_meta_size_mb,
            mode = "full",
            source = source,
            "Skipped oversized metadata file"
        );
    }
    out.meta_oversize_skipped += 1;
    if out.oversized_meta_items.len() < 200 {
        out.oversized_meta_items.push(OversizedMetaSummary {
            rel_path: rel_path.clone(),
            file_size: node.size,
            limit_mb: ctx.scoped_task.max_meta_size_mb,
        });
    }
    if out.sample_actions.len() < ctx.sample_room {
        let size_mb = node.size as f64 / (1024.0 * 1024.0);
        out.sample_actions.push(format!(
            "[跳过超大元数据] {} ({:.1} MB > {} MB)",
            rel_path, size_mb, ctx.scoped_task.max_meta_size_mb
        ));
    }
    if !ctx.dry_run
        && ctx.scoped_task.oversized_meta_approval_enabled
        && out.pending_oversized_meta.len() < 200
    {
        out.pending_oversized_meta.push(PendingOversizedMetaItem {
            item_key: if !node.id.is_empty() {
                node.id.clone()
            } else {
                rel_path.clone()
            },
            drive_id: node.drive_id.clone(),
            file_id: node.id.clone(),
            rel_path,
            full_cloud_path: full_cp,
            dst_path: dst_meta.to_string_lossy().to_string(),
            local_mount_root: ctx.scoped_task.local_mount_root.clone(),
            use_local_mount,
            file_size: node.size,
            limit_mb: ctx.scoped_task.max_meta_size_mb,
        });
    }
}
