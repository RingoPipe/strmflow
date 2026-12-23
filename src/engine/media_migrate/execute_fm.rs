use super::emby_notify::notify_migration_downstream;
use super::fs_move::{move_local_folder_tree, move_single_video_paired_local_files};
use super::plan::{
    collect_allowed_roots_for_migration, match_cloud_path_to_task, resolve_confined_local_dir,
};
use super::stash::record_claimed_move_receipt;
use super::strm_rewrite::{
    regenerate_strm_for_task_file, scoped_task_for_mapping, should_generate_strm_for_file,
    task_exclude_keywords, task_video_ext_set,
};
use super::types::{
    CloudMovedItem, FmMoveMigrationOpts, FmMoveMigrationSummary, NonTaskStrmMode,
    ResolvedTaskBinding,
};
use crate::engine::SyncCoordinator;
use crate::integrations::RcloneRefreshHint;
use crate::models::{AppConfig, CloudNode, DownstreamChangeEvent, DriveRecord, SyncTask};
use crate::path_utils::norm_slash_path;
use anyhow::Result;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

pub(super) fn join_rel(base_rel: &str, child_rel: &str) -> String {
    let a = base_rel.trim_matches('/');
    let b = child_rel.trim_matches('/');
    match (a.is_empty(), b.is_empty()) {
        (true, true) => String::new(),
        (true, false) => b.to_string(),
        (false, true) => a.to_string(),
        (false, false) => format!("{}/{}", a, b),
    }
}

pub(super) fn push_dual_emby_events(
    events: &mut Vec<DownstreamChangeEvent>,
    src_local: &Path,
    dst_local: &Path,
    src_cloud: &str,
    dst_cloud: &str,
    is_dir: bool,
) {
    events.push(DownstreamChangeEvent {
        action: "delete".to_string(),
        media_kind: "strm".to_string(),
        is_dir,
        cloud_rel_path: src_cloud.to_string(),
        local_path: norm_slash_path(&src_local.to_string_lossy()),
        file_size: 0,
    });
    events.push(DownstreamChangeEvent {
        action: "create".to_string(),
        media_kind: "strm".to_string(),
        is_dir,
        cloud_rel_path: dst_cloud.to_string(),
        local_path: norm_slash_path(&dst_local.to_string_lossy()),
        file_size: 0,
    });
}

pub(super) fn regenerate_folder_strms_sync(
    dst_binding: &ResolvedTaskBinding,
    files: &[(CloudNode, String)],
) -> usize {
    let video_exts = task_video_ext_set(&dst_binding.task);
    let exclude_kws = task_exclude_keywords(&dst_binding.task);
    let scoped = scoped_task_for_mapping(
        &dst_binding.task,
        &dst_binding.drive.drive_name,
        &dst_binding.mapping,
    );
    let mut created = 0usize;
    for (node, sub_rel) in files {
        let target_rel = join_rel(&dst_binding.rel_path, sub_rel);
        if node.is_dir
            || !should_generate_strm_for_file(
                &dst_binding.task,
                &video_exts,
                &exclude_kws,
                &node.name,
                &target_rel,
                node.size,
            )
        {
            continue;
        }
        let full_cloud = format!(
            "{}/{}",
            dst_binding.monitor_prefix.trim_end_matches('/'),
            target_rel.trim_start_matches('/')
        );
        if regenerate_strm_for_task_file(
            &scoped,
            &dst_binding.mapping_strm_root,
            &full_cloud,
            &target_rel,
        )
        .is_ok()
        {
            created += 1;
        }
    }
    created
}

pub(super) fn regenerate_single_file_strm_sync(
    dst_binding: &ResolvedTaskBinding,
    item_name: &str,
    dst_cloud_path: &str,
    size_bytes: i64,
) -> usize {
    let video_exts = task_video_ext_set(&dst_binding.task);
    let exclude_kws = task_exclude_keywords(&dst_binding.task);
    if !should_generate_strm_for_file(
        &dst_binding.task,
        &video_exts,
        &exclude_kws,
        item_name,
        &dst_binding.rel_path,
        size_bytes,
    ) {
        return 0;
    }
    let scoped = scoped_task_for_mapping(
        &dst_binding.task,
        &dst_binding.drive.drive_name,
        &dst_binding.mapping,
    );
    usize::from(
        regenerate_strm_for_task_file(
            &scoped,
            &dst_binding.mapping_strm_root,
            dst_cloud_path,
            &dst_binding.rel_path,
        )
        .is_ok(),
    )
}

pub(super) async fn load_move_context(
    coord: &SyncCoordinator,
) -> Result<(AppConfig, Vec<SyncTask>, HashMap<String, DriveRecord>)> {
    coord
        .db
        .run_blocking(|db| {
            let cfg = db.load_config()?;
            let tasks = db.list_tasks()?;
            let mut map = HashMap::new();
            for d in db.list_drives()? {
                map.insert(d.drive_id.clone(), d);
            }
            Ok((cfg, tasks, map))
        })
        .await
}

struct PreparedFmMoveItem {
    item: CloudMovedItem,
    src_b: Option<ResolvedTaskBinding>,
    dst_b: Option<ResolvedTaskBinding>,
    src_local: PathBuf,
    dst_local: PathBuf,
    src_root: PathBuf,
    dst_root: PathBuf,
    subtree_files: Vec<(CloudNode, String)>,
}

#[allow(clippy::too_many_arguments)]
async fn prepare_fm_move_items(
    coord: &SyncCoordinator,
    src_drive_id: &str,
    dst_drive_id: &str,
    opts: &FmMoveMigrationOpts,
    moved_items: &[CloudMovedItem],
    cfg: &AppConfig,
    tasks: &[SyncTask],
    drives_map: &HashMap<String, DriveRecord>,
    summary: &mut FmMoveMigrationSummary,
) -> Result<(Vec<PreparedFmMoveItem>, Vec<PathBuf>)> {
    let allowed_roots = collect_allowed_roots_for_migration(cfg, tasks);
    let custom_src = (!opts.custom_src_local_dir.trim().is_empty())
        .then(|| {
            resolve_confined_local_dir(
                coord,
                opts.custom_src_local_dir.trim(),
                &allowed_roots,
                true,
            )
        })
        .transpose()?;
    let custom_dst = (!opts.custom_dst_local_dir.trim().is_empty())
        .then(|| {
            resolve_confined_local_dir(
                coord,
                opts.custom_dst_local_dir.trim(),
                &allowed_roots,
                false,
            )
        })
        .transpose()?;

    let src_drive = drives_map.get(src_drive_id);
    let dst_drive = drives_map.get(dst_drive_id);
    let mut lock_roots = Vec::new();
    let mut prepared = Vec::new();

    for item in moved_items {
        let src_b =
            src_drive.and_then(|d| match_cloud_path_to_task(d, tasks, &item.src_cloud_path, false));
        let dst_b =
            dst_drive.and_then(|d| match_cloud_path_to_task(d, tasks, &item.dst_cloud_path, false));
        let src_local = custom_src
            .as_ref()
            .and_then(|p| SyncCoordinator::join_rel(p, &item.item_name).ok())
            .or_else(|| src_b.as_ref().map(|b| b.local_path.clone()));
        let dst_local = custom_dst
            .as_ref()
            .and_then(|p| SyncCoordinator::join_rel(p, &item.item_name).ok())
            .or_else(|| dst_b.as_ref().map(|b| b.local_path.clone()));
        let (Some(src_local), Some(dst_local)) = (src_local, dst_local) else {
            summary.warnings.push(format!(
                "跳过 '{}'：未解析出完整的本地源或目标路径",
                item.item_name
            ));
            continue;
        };
        let src_root = custom_src
            .clone()
            .or_else(|| src_b.as_ref().map(|b| b.mapping_strm_root.clone()))
            .unwrap_or_else(|| {
                src_local
                    .parent()
                    .map(Path::to_path_buf)
                    .unwrap_or_else(|| src_local.clone())
            });
        let dst_root = custom_dst
            .clone()
            .or_else(|| dst_b.as_ref().map(|b| b.mapping_strm_root.clone()))
            .unwrap_or_else(|| {
                dst_local
                    .parent()
                    .map(Path::to_path_buf)
                    .unwrap_or_else(|| dst_local.clone())
            });
        lock_roots.push(src_root.clone());
        lock_roots.push(dst_root.clone());
        let subtree_files = if item.is_dir && dst_b.is_some() {
            let did = src_drive_id.to_string();
            let fid = item.file_id.clone();
            coord
                .db
                .run_blocking(move |db| db.list_subtree_files_with_rel_path(&did, &fid))
                .await
                .unwrap_or_default()
        } else {
            Vec::new()
        };
        prepared.push(PreparedFmMoveItem {
            item: item.clone(),
            src_b,
            dst_b,
            src_local,
            dst_local,
            src_root,
            dst_root,
            subtree_files,
        });
    }
    Ok((prepared, lock_roots))
}

async fn apply_single_prepared_fm_item(
    entry: &PreparedFmMoveItem,
    opts: &FmMoveMigrationOpts,
) -> Result<(super::fs_move::LocalMoveCounts, usize)> {
    let effective_strm_mode = if entry.dst_b.is_some() {
        NonTaskStrmMode::RegenerateByTask
    } else {
        opts.strm_mode
    };
    let policy = opts.conflict_policy;
    let rewrite_from = opts.strm_rewrite_from_prefix.clone();
    let rewrite_to = opts.strm_rewrite_to_prefix.clone();
    let src_l = entry.src_local.clone();
    let dst_l = entry.dst_local.clone();
    let src_root = entry.src_root.clone();
    let item_name = entry.item.item_name.clone();
    let is_dir = entry.item.is_dir;
    let dst_b = entry.dst_b.clone();
    let dst_cloud = entry.item.dst_cloud_path.clone();
    let subtree = entry.subtree_files.clone();

    tokio::task::spawn_blocking(move || -> Result<_> {
        let counts = if is_dir {
            move_local_folder_tree(
                &src_l,
                &dst_l,
                &src_root,
                policy,
                effective_strm_mode,
                &rewrite_from,
                &rewrite_to,
            )?
        } else {
            let sp = src_l.parent().unwrap_or(&src_root);
            let dp = dst_l.parent().unwrap_or(&dst_l);
            move_single_video_paired_local_files(
                sp,
                dp,
                &item_name,
                &src_root,
                policy,
                effective_strm_mode,
                &rewrite_from,
                &rewrite_to,
            )?
        };
        let regen = match dst_b.as_ref() {
            Some(db) if is_dir => regenerate_folder_strms_sync(db, &subtree),
            Some(db) => regenerate_single_file_strm_sync(db, &item_name, &dst_cloud, 0),
            None => 0,
        };
        Ok((counts, regen))
    })
    .await?
}

pub async fn execute_fm_move_migration(
    coord: &SyncCoordinator,
    src_drive_id: &str,
    dst_drive_id: &str,
    opts: &FmMoveMigrationOpts,
    moved_items: &[CloudMovedItem],
) -> Result<FmMoveMigrationSummary> {
    let mut summary = FmMoveMigrationSummary {
        enabled: opts.enabled,
        ..Default::default()
    };
    if !opts.enabled || moved_items.is_empty() {
        return Ok(summary);
    }

    let (cfg, tasks, drives_map) = load_move_context(coord).await?;
    let (prepared, lock_roots) = prepare_fm_move_items(
        coord,
        src_drive_id,
        dst_drive_id,
        opts,
        moved_items,
        &cfg,
        &tasks,
        &drives_map,
        &mut summary,
    )
    .await?;
    if prepared.is_empty() {
        return Ok(summary);
    }

    let mut emby_events = Vec::new();
    let mut protected_roots = Vec::new();
    let mut rclone_hints = Vec::new();
    let fs_guard = coord
        .lock_for_strm_dirs_cancellable(&lock_roots, None)
        .await?;

    for entry in prepared {
        protected_roots.push(norm_slash_path(&entry.src_root.to_string_lossy()));
        protected_roots.push(norm_slash_path(&entry.dst_root.to_string_lossy()));
        let (counts, regen) = apply_single_prepared_fm_item(&entry, opts).await?;
        summary.moved_meta_files += counts.moved_meta_files;
        summary.rewritten_strms += counts.rewritten_strms;
        summary.skipped_conflicts += counts.skipped_conflicts;
        summary.regenerated_strms += regen;

        if let Some(sb) = &entry.src_b {
            record_claimed_move_receipt(
                coord,
                src_drive_id,
                &sb.task.id,
                &entry.item.file_id,
                entry.item.is_dir,
                &entry.item.item_name,
                &sb.rel_path,
                dst_drive_id,
            )
            .await;
        }
        push_dual_emby_events(
            &mut emby_events,
            &entry.src_local,
            &entry.dst_local,
            &entry.item.src_cloud_path,
            &entry.item.dst_cloud_path,
            entry.item.is_dir,
        );
        rclone_hints.push(RcloneRefreshHint {
            path: entry.item.src_cloud_path,
            is_dir: entry.item.is_dir,
            is_deleted: true,
        });
        rclone_hints.push(RcloneRefreshHint {
            path: entry.item.dst_cloud_path,
            is_dir: entry.item.is_dir,
            is_deleted: false,
        });
    }

    drop(fs_guard);

    let (emby_notified, notify_logs) = notify_migration_downstream(
        coord,
        &cfg,
        &emby_events,
        &protected_roots,
        &rclone_hints,
        opts.refresh_emby,
        opts.refresh_rclone,
    )
    .await;
    summary.emby_notified = emby_notified;
    summary.messages.push(format!(
        "本地联动迁移完成：元数据 {} 个，重建 STRM {} 个，改写 STRM {} 个，冲突跳过 {} 个",
        summary.moved_meta_files,
        summary.regenerated_strms,
        summary.rewritten_strms,
        summary.skipped_conflicts
    ));
    summary.messages.extend(notify_logs);
    Ok(summary)
}
