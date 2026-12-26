use super::super::types::MediaCatalogMigrateReq;
use crate::db::Database;
use crate::engine::media_migrate::{FmMoveMigrationOpts, LocalMoveConflictPolicy, NonTaskStrmMode};
use crate::engine::SyncCoordinator;
use crate::filemanager::{mkdir, validate_single_name, FmMkdirReq};
use crate::models::{DriveRecord, SyncTask};
use crate::path_utils::norm_slash_path;
use anyhow::{anyhow, Result};
use std::path::{Path, PathBuf};

pub(in crate::media_catalog) fn join_confined_child(
    base: &Path,
    child_name: &str,
) -> Option<PathBuf> {
    let trimmed = child_name.trim();
    if trimmed.is_empty() || trimmed == "." || trimmed == ".." {
        return None;
    }
    if let Ok(joined) = SyncCoordinator::join_rel(base, trimmed) {
        return Some(joined);
    }
    if trimmed.contains("..") {
        return None;
    }
    let sanitized = Database::sanitize_drive_segment(trimmed);
    SyncCoordinator::join_rel(base, &sanitized).ok()
}

pub(super) struct MigrationContext<'a> {
    pub(super) coord: &'a SyncCoordinator,
    pub(super) req: &'a MediaCatalogMigrateReq,
    pub(super) src_drive: DriveRecord,
    pub(super) dst_drive: DriveRecord,
    pub(super) src_local_root: PathBuf,
    pub(super) base_dst_folder_id: String,
    pub(super) base_dst_cloud_path: String,
    pub(super) base_dst_local_dir: PathBuf,
    pub(super) policy: LocalMoveConflictPolicy,
    pub(super) migration_opts: FmMoveMigrationOpts,
}

fn resolve_task_cloud_and_local_root(task: &SyncTask) -> Result<(String, PathBuf)> {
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

pub(super) async fn ensure_cloud_child_folder(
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

pub(super) async fn prepare_migration_context<'a>(
    coord: &'a SyncCoordinator,
    req: &'a MediaCatalogMigrateReq,
) -> Result<MigrationContext<'a>> {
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

    let (_, src_local_root) = resolve_task_cloud_and_local_root(&src_task)?;
    let (dst_root_cloud, dst_local_root) = resolve_task_cloud_and_local_root(&dst_task)?;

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

    let mut base_dst_cloud_path = dst_root_cloud;
    let mut base_dst_local_dir = dst_local_root;
    for raw_seg in req.dst_subpath.replace('\\', "/").split('/') {
        let seg = raw_seg.trim();
        if seg.is_empty() {
            continue;
        }
        if seg == "." || seg == ".." || validate_single_name(seg).is_err() {
            anyhow::bail!("目标子路径包含非法片段: {}", seg);
        }
        let next_local = SyncCoordinator::join_rel(&base_dst_local_dir, seg)
            .map_err(|_| anyhow!("目标子路径越界: {}", seg))?;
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
        base_dst_local_dir = next_local;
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

    Ok(MigrationContext {
        coord,
        req,
        src_drive,
        dst_drive,
        src_local_root,
        base_dst_folder_id,
        base_dst_cloud_path,
        base_dst_local_dir,
        policy,
        migration_opts,
    })
}
