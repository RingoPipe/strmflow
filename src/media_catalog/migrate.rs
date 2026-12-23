use super::types::{MediaCatalogMigrateReq, MediaCatalogMigrateResp, MergeVersionsReq};
use super::version_merge::merge_version_filenames;
use crate::engine::media_migrate::{FmMoveMigrationOpts, LocalMoveConflictPolicy, NonTaskStrmMode};
use crate::engine::SyncCoordinator;
use crate::filemanager::{mkdir, transfer_items_with_migration, FmMkdirReq, FmTransferReq};
use crate::models::{DriveRecord, MediaMigrationGranularity, SharedMetaSyncMode, SyncTask};
use crate::path_utils::{
    atomic_copy_file, create_dir_all_inheriting_perms, norm_slash_path, to_windows_io_path,
};
use anyhow::{anyhow, Result};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

const SHOW_ROOT_META_FILES: &[&str] = &[
    "tvshow.nfo",
    "poster.jpg",
    "poster.jpeg",
    "poster.png",
    "poster.webp",
    "folder.jpg",
    "folder.png",
    "fanart.jpg",
    "fanart.jpeg",
    "fanart.png",
    "banner.jpg",
    "banner.png",
    "clearlogo.png",
    "clearart.png",
    "landscape.jpg",
    "thumb.jpg",
];

const SEASON_SHARED_META_FILES: &[&str] = &[
    "season.nfo",
    "poster.jpg",
    "poster.jpeg",
    "poster.png",
    "poster.webp",
    "folder.jpg",
    "folder.png",
    "fanart.jpg",
    "fanart.jpeg",
    "fanart.png",
    "banner.jpg",
    "banner.png",
    "landscape.jpg",
    "thumb.jpg",
];

fn resolve_task_cloud_and_local_root(
    _drive: &DriveRecord,
    task: &SyncTask,
) -> Result<(String, PathBuf)> {
    let monitor = norm_slash_path(&task.cloud_monitor_path);
    let local_root = task.strm_output_dir.trim();
    if !monitor.is_empty() && !local_root.is_empty() {
        return Ok((monitor, PathBuf::from(local_root)));
    }
    for m in &task.folder_mappings {
        let cp = norm_slash_path(&m.cloud_path);
        let sub = m.strm_sub_dir.trim();
        if !cp.is_empty() {
            if !local_root.is_empty() {
                return Ok((
                    cp,
                    SyncCoordinator::resolve_mapping_strm_root(Path::new(local_root), sub),
                ));
            }
            if !sub.is_empty()
                && (Path::new(sub).is_absolute() || crate::path_utils::is_absolute_path_str(sub))
            {
                return Ok((cp, PathBuf::from(sub)));
            }
        }
    }
    Err(anyhow!(
        "同步任务 '{}' 未配置有效的网盘监控路径或本地输出目录",
        task.name
    ))
}

async fn ensure_cloud_child_folder(
    coord: &SyncCoordinator,
    drive: &DriveRecord,
    parent_id: &str,
    parent_cloud_path: &str,
    child_name: &str,
) -> Result<(String, String)> {
    let clean_name = child_name.trim().trim_matches('/');
    if clean_name.is_empty() {
        return Ok((parent_id.to_string(), parent_cloud_path.to_string()));
    }
    let drive_id = drive.drive_id.clone();
    let pid = parent_id.to_string();
    let target_name = clean_name.to_string();
    if let Some(existing_id) = coord
        .db
        .run_blocking(move |db| {
            let children = db.list_children(&drive_id, &pid)?;
            Ok(children
                .into_iter()
                .find(|c| c.is_dir && !c.trashed && c.name.eq_ignore_ascii_case(&target_name))
                .map(|c| c.id))
        })
        .await?
    {
        return Ok((
            existing_id,
            format!("{}/{}", parent_cloud_path.trim_end_matches('/'), clean_name),
        ));
    }

    let created_entry = mkdir(
        coord,
        &FmMkdirReq {
            medium: "gdrive".to_string(),
            drive_id: drive.drive_id.clone(),
            parent_path: parent_cloud_path.to_string(),
            parent_id: parent_id.to_string(),
            name: clean_name.to_string(),
        },
    )
    .await?;
    Ok((
        created_entry.id,
        format!("{}/{}", parent_cloud_path.trim_end_matches('/'), clean_name),
    ))
}

fn should_copy_file_with_policy(
    src_file: &Path,
    dst_file: &Path,
    policy: LocalMoveConflictPolicy,
) -> bool {
    let dst_file_io = to_windows_io_path(dst_file);
    if !dst_file_io.exists() {
        return true;
    }
    match policy {
        LocalMoveConflictPolicy::SkipExisting => false,
        LocalMoveConflictPolicy::KeepNewer => {
            let src_file_io = to_windows_io_path(src_file);
            let src_m = std::fs::symlink_metadata(src_file_io.as_ref())
                .ok()
                .and_then(|m| m.modified().ok());
            let dst_m = std::fs::symlink_metadata(dst_file_io.as_ref())
                .ok()
                .and_then(|m| m.modified().ok());
            !matches!((src_m, dst_m), (Some(sm), Some(dm)) if sm <= dm)
        }
        LocalMoveConflictPolicy::Overwrite => true,
    }
}

fn is_season_artwork_at_show_root(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.starts_with("season")
        && (lower.ends_with(".jpg")
            || lower.ends_with(".jpeg")
            || lower.ends_with(".png")
            || lower.ends_with(".webp"))
}

fn copy_named_meta_files(
    src_dir: &Path,
    dst_dir: &Path,
    names: &[&str],
    policy: LocalMoveConflictPolicy,
) -> usize {
    let src_io = to_windows_io_path(src_dir);
    if !src_io.is_dir() {
        return 0;
    }
    let _ = create_dir_all_inheriting_perms(dst_dir);
    let mut copied = 0usize;
    for name in names {
        let src_file = src_dir.join(name);
        if !to_windows_io_path(&src_file).is_file() {
            continue;
        }
        let dst_file = dst_dir.join(name);
        if !should_copy_file_with_policy(&src_file, &dst_file, policy) {
            continue;
        }
        if atomic_copy_file(&src_file, &dst_file, None).is_ok() {
            copied += 1;
        }
    }
    copied
}

pub(super) fn copy_show_root_metadata_non_destructive(
    src_show_dir: &Path,
    dst_show_dir: &Path,
    policy: LocalMoveConflictPolicy,
) -> usize {
    let src_io = to_windows_io_path(src_show_dir);
    if !src_io.is_dir() {
        return 0;
    }
    let mut copied =
        copy_named_meta_files(src_show_dir, dst_show_dir, SHOW_ROOT_META_FILES, policy);

    if let Ok(rd) = std::fs::read_dir(src_io.as_ref()) {
        for ent in rd.flatten() {
            let fname = ent.file_name().to_string_lossy().to_string();
            let ft = match ent.file_type() {
                Ok(t) => t,
                Err(_) => continue,
            };
            if ft.is_file() && is_season_artwork_at_show_root(&fname) {
                let src_file = src_show_dir.join(&fname);
                let dst_file = dst_show_dir.join(&fname);
                if should_copy_file_with_policy(&src_file, &dst_file, policy)
                    && atomic_copy_file(&src_file, &dst_file, None).is_ok()
                {
                    copied += 1;
                }
            } else if ft.is_dir() && fname.eq_ignore_ascii_case(".actors") {
                let src_actors = src_show_dir.join(&fname);
                let dst_actors = dst_show_dir.join(&fname);
                let _ = create_dir_all_inheriting_perms(&dst_actors);
                if let Ok(ard) = std::fs::read_dir(to_windows_io_path(&src_actors).as_ref()) {
                    for aent in ard.flatten() {
                        if !aent.file_type().map(|t| t.is_file()).unwrap_or(false) {
                            continue;
                        }
                        let aname = aent.file_name().to_string_lossy().to_string();
                        let sf = src_actors.join(&aname);
                        let df = dst_actors.join(&aname);
                        if should_copy_file_with_policy(&sf, &df, policy)
                            && atomic_copy_file(&sf, &df, None).is_ok()
                        {
                            copied += 1;
                        }
                    }
                }
            }
        }
    }
    copied
}

pub(super) fn copy_season_shared_metadata_non_destructive(
    src_season_dir: &Path,
    dst_season_dir: &Path,
    policy: LocalMoveConflictPolicy,
) -> usize {
    copy_named_meta_files(
        src_season_dir,
        dst_season_dir,
        SEASON_SHARED_META_FILES,
        policy,
    )
}

#[allow(clippy::too_many_lines)]
pub async fn execute_catalog_migration(
    coord: &SyncCoordinator,
    req: &MediaCatalogMigrateReq,
) -> Result<MediaCatalogMigrateResp> {
    if req.items.is_empty() {
        return Ok(MediaCatalogMigrateResp::default());
    }
    let src_task = coord
        .db
        .get_task(&req.src_task_id)
        .await?
        .ok_or_else(|| anyhow!("源同步任务不存在: {}", req.src_task_id))?;
    let dst_task = coord
        .db
        .get_task(&req.dst_task_id)
        .await?
        .ok_or_else(|| anyhow!("目标同步任务不存在: {}", req.dst_task_id))?;
    let src_drive = coord
        .db
        .get_drive(&src_task.drive_id)
        .await?
        .ok_or_else(|| anyhow!("源网盘不存在: {}", src_task.drive_id))?;
    let dst_drive = coord
        .db
        .get_drive(&dst_task.drive_id)
        .await?
        .ok_or_else(|| anyhow!("目标网盘不存在: {}", dst_task.drive_id))?;

    let (_, src_local_root) = resolve_task_cloud_and_local_root(&src_drive, &src_task)?;
    let (dst_root_cloud, dst_local_root) =
        resolve_task_cloud_and_local_root(&dst_drive, &dst_task)?;

    let dst_drive_id = dst_drive.drive_id.clone();
    let dst_drive_name = dst_drive.drive_name.clone();
    let dst_root_cloud_clone = dst_root_cloud.clone();
    let mut base_dst_folder_id = coord
        .db
        .run_blocking(move |db| {
            if dst_root_cloud_clone == "/"
                || dst_root_cloud_clone.eq_ignore_ascii_case(&format!("/{}", dst_drive_name))
            {
                Ok(Some(dst_drive_id))
            } else {
                db.find_folder_id_by_path(&dst_drive_id, &dst_root_cloud_clone)
            }
        })
        .await?
        .ok_or_else(|| anyhow!("目标任务网盘根目录未找到: {}", dst_root_cloud))?;

    let mut base_dst_cloud_path = dst_root_cloud.clone();
    let mut base_dst_local_dir = dst_local_root.clone();
    for seg in req
        .dst_subpath
        .replace('\\', "/")
        .split('/')
        .map(str::trim)
        .filter(|s| !s.is_empty() && *s != "." && *s != "..")
    {
        let (next_id, next_path) = ensure_cloud_child_folder(
            coord,
            &dst_drive,
            &base_dst_folder_id,
            &base_dst_cloud_path,
            seg,
        )
        .await?;
        base_dst_folder_id = next_id;
        base_dst_cloud_path = next_path;
        base_dst_local_dir = base_dst_local_dir.join(seg);
    }

    let policy = LocalMoveConflictPolicy::from_str_lossy(&req.conflict_policy);
    let migration_opts = FmMoveMigrationOpts {
        enabled: true,
        conflict_policy: policy,
        strm_mode: NonTaskStrmMode::RegenerateByTask,
        refresh_emby: req.refresh_emby,
        refresh_rclone: req.refresh_rclone,
        ..Default::default()
    };

    let mut out = MediaCatalogMigrateResp::default();
    for item in &req.items {
        let fid = item.folder_id.trim();
        if fid.is_empty() {
            continue;
        }
        let show_node_opt = {
            let id_owned = fid.to_string();
            coord
                .db
                .run_blocking(move |db| db.get_node(&id_owned))
                .await?
        };
        let Some(show_node) = show_node_opt else {
            out.errors.push(format!("源目录节点不存在: {}", fid));
            continue;
        };

        match item.granularity {
            MediaMigrationGranularity::Series => {
                let res = transfer_items_with_migration(
                    coord,
                    &FmTransferReq {
                        src_medium: "gdrive".to_string(),
                        src_drive_id: src_drive.drive_id.clone(),
                        item_ids: vec![show_node.id.clone()],
                        dst_medium: "gdrive".to_string(),
                        dst_drive_id: dst_drive.drive_id.clone(),
                        dst_path: base_dst_cloud_path.clone(),
                        dst_folder_id: base_dst_folder_id.clone(),
                        delete_source: true,
                    },
                    true,
                    Some(&migration_opts),
                )
                .await;
                match res {
                    Ok((op_res, migration_summary)) => {
                        out.migrated_items += op_res.succeeded;
                        out.errors.extend(op_res.errors);
                        if let Some(ms) = migration_summary {
                            out.moved_meta_files += ms.moved_meta_files;
                            out.regenerated_strms += ms.regenerated_strms;
                            out.skipped_conflicts += ms.skipped_conflicts;
                            out.errors.extend(ms.warnings);
                        }
                    }
                    Err(err) => out
                        .errors
                        .push(format!("迁移 '{}' 失败: {}", show_node.name, err)),
                }
            }
            MediaMigrationGranularity::Season => {
                let sfid = item.season_folder_id.trim();
                if sfid.is_empty() {
                    out.errors.push(format!(
                        "'{}' 未检测到独立季子目录，请改用「迁移整部剧集」",
                        show_node.name
                    ));
                    continue;
                }
                let (dst_show_id, dst_show_cloud_path) = match ensure_cloud_child_folder(
                    coord,
                    &dst_drive,
                    &base_dst_folder_id,
                    &base_dst_cloud_path,
                    &show_node.name,
                )
                .await
                {
                    Ok(v) => v,
                    Err(err) => {
                        out.errors.push(format!(
                            "在目标任务创建剧集父目录 '{}' 失败: {}",
                            show_node.name, err
                        ));
                        continue;
                    }
                };
                let res = transfer_items_with_migration(
                    coord,
                    &FmTransferReq {
                        src_medium: "gdrive".to_string(),
                        src_drive_id: src_drive.drive_id.clone(),
                        item_ids: vec![sfid.to_string()],
                        dst_medium: "gdrive".to_string(),
                        dst_drive_id: dst_drive.drive_id.clone(),
                        dst_path: dst_show_cloud_path,
                        dst_folder_id: dst_show_id,
                        delete_source: true,
                    },
                    true,
                    Some(&migration_opts),
                )
                .await;
                match res {
                    Ok((op_res, migration_summary)) => {
                        out.migrated_items += op_res.succeeded;
                        out.errors.extend(op_res.errors);
                        if let Some(ms) = migration_summary {
                            out.moved_meta_files += ms.moved_meta_files;
                            out.regenerated_strms += ms.regenerated_strms;
                            out.skipped_conflicts += ms.skipped_conflicts;
                            out.errors.extend(ms.warnings);
                        }
                        if op_res.succeeded > 0 && req.shared_meta_mode == SharedMetaSyncMode::Copy
                        {
                            let src_show_local = src_local_root.join(&show_node.name);
                            let dst_show_local = base_dst_local_dir.join(&show_node.name);
                            let copied = tokio::task::spawn_blocking(move || {
                                copy_show_root_metadata_non_destructive(
                                    &src_show_local,
                                    &dst_show_local,
                                    policy,
                                )
                            })
                            .await
                            .unwrap_or(0);
                            out.moved_meta_files += copied;
                        }
                    }
                    Err(err) => out
                        .errors
                        .push(format!("迁移 '{}' 单季失败: {}", show_node.name, err)),
                }
            }
            MediaMigrationGranularity::Version => {
                let mut dedup_seen = HashSet::new();
                let file_ids: Vec<String> = item
                    .file_ids
                    .iter()
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty() && dedup_seen.insert(s.clone()))
                    .collect();
                if file_ids.is_empty() {
                    out.errors
                        .push(format!("'{}' 未提供待迁移的版本文件列表", show_node.name));
                    continue;
                }
                let (dst_show_id, dst_show_cloud_path) = match ensure_cloud_child_folder(
                    coord,
                    &dst_drive,
                    &base_dst_folder_id,
                    &base_dst_cloud_path,
                    &show_node.name,
                )
                .await
                {
                    Ok(v) => v,
                    Err(err) => {
                        out.errors.push(format!(
                            "在目标任务创建剧集父目录 '{}' 失败: {}",
                            show_node.name, err
                        ));
                        continue;
                    }
                };

                let mut season_dir_name = item.season_folder_name.trim().to_string();
                if season_dir_name.is_empty() && !item.season_folder_id.trim().is_empty() {
                    let sfid_owned = item.season_folder_id.trim().to_string();
                    if let Ok(Some(snode)) = coord
                        .db
                        .run_blocking(move |db| db.get_node(&sfid_owned))
                        .await
                    {
                        season_dir_name = snode.name;
                    }
                }

                let (dst_target_id, dst_target_cloud_path, season_sub_opt) =
                    if !season_dir_name.is_empty() {
                        match ensure_cloud_child_folder(
                            coord,
                            &dst_drive,
                            &dst_show_id,
                            &dst_show_cloud_path,
                            &season_dir_name,
                        )
                        .await
                        {
                            Ok((sid, spath)) => (sid, spath, Some(season_dir_name.clone())),
                            Err(err) => {
                                out.errors.push(format!(
                                    "在目标任务创建季目录 '{}/{}' 失败: {}",
                                    show_node.name, season_dir_name, err
                                ));
                                continue;
                            }
                        }
                    } else {
                        (dst_show_id.clone(), dst_show_cloud_path.clone(), None)
                    };

                let res = transfer_items_with_migration(
                    coord,
                    &FmTransferReq {
                        src_medium: "gdrive".to_string(),
                        src_drive_id: src_drive.drive_id.clone(),
                        item_ids: file_ids.clone(),
                        dst_medium: "gdrive".to_string(),
                        dst_drive_id: dst_drive.drive_id.clone(),
                        dst_path: dst_target_cloud_path,
                        dst_folder_id: dst_target_id.clone(),
                        delete_source: true,
                    },
                    true,
                    Some(&migration_opts),
                )
                .await;
                match res {
                    Ok((op_res, migration_summary)) => {
                        out.migrated_items += op_res.succeeded;
                        out.errors.extend(op_res.errors);
                        if let Some(ms) = migration_summary {
                            out.moved_meta_files += ms.moved_meta_files;
                            out.regenerated_strms += ms.regenerated_strms;
                            out.skipped_conflicts += ms.skipped_conflicts;
                            out.errors.extend(ms.warnings);
                        }
                        if op_res.succeeded > 0 && req.shared_meta_mode == SharedMetaSyncMode::Copy
                        {
                            let src_show_local = src_local_root.join(&show_node.name);
                            let dst_show_local = base_dst_local_dir.join(&show_node.name);
                            let season_sub_clone = season_sub_opt.clone();
                            let copied = tokio::task::spawn_blocking(move || {
                                let mut n = copy_show_root_metadata_non_destructive(
                                    &src_show_local,
                                    &dst_show_local,
                                    policy,
                                );
                                if let Some(sdir) = season_sub_clone {
                                    n += copy_season_shared_metadata_non_destructive(
                                        &src_show_local.join(&sdir),
                                        &dst_show_local.join(&sdir),
                                        policy,
                                    );
                                }
                                n
                            })
                            .await
                            .unwrap_or(0);
                            out.moved_meta_files += copied;
                        }
                        if op_res.succeeded > 0
                            && !item.merge_target_group.trim().is_empty()
                            && !item.merge_source_groups.is_empty()
                        {
                            let merge_file_ids = if src_drive.drive_id == dst_drive.drive_id {
                                file_ids
                            } else {
                                let d_id = dst_drive.drive_id.clone();
                                let folder_id_for_list = dst_target_id.clone();
                                coord
                                    .db
                                    .run_blocking(move |db| {
                                        let children =
                                            db.list_children(&d_id, &folder_id_for_list)?;
                                        Ok(children
                                            .into_iter()
                                            .filter(|c| !c.is_dir && !c.trashed)
                                            .map(|c| c.id)
                                            .collect::<Vec<_>>())
                                    })
                                    .await
                                    .unwrap_or_default()
                            };
                            if !merge_file_ids.is_empty() {
                                match merge_version_filenames(
                                    coord,
                                    &MergeVersionsReq {
                                        task_id: req.dst_task_id.clone(),
                                        folder_id: show_node.id.clone(),
                                        season_number: item.season_number,
                                        file_ids: merge_file_ids,
                                        source_release_groups: item.merge_source_groups.clone(),
                                        target_release_group: item
                                            .merge_target_group
                                            .trim()
                                            .to_string(),
                                        refresh_emby: req.refresh_emby,
                                    },
                                )
                                .await
                                {
                                    Ok(mres) => out.errors.extend(mres.errors),
                                    Err(err) => out.errors.push(format!(
                                        "迁移后合并 '{}' 版本命名失败: {}",
                                        show_node.name, err
                                    )),
                                }
                            }
                        }
                    }
                    Err(err) => out.errors.push(format!(
                        "迁移 '{}' 单版本 '{}' 失败: {}",
                        show_node.name, item.version_key, err
                    )),
                }
            }
        }
    }

    Ok(out)
}
