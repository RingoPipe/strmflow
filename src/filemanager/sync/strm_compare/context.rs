use crate::engine::SyncCoordinator;
use crate::filemanager::resolve_cloud_folder_in_drive;
use crate::filemanager::types::FmCompareStrmReq;
use crate::models::{CloudNode, DriveRecord, SyncTask};
use crate::strm::parse_ext_set;
use anyhow::{anyhow, bail, Result};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

pub(super) async fn load_compare_context(
    coord: &SyncCoordinator,
    req: &FmCompareStrmReq,
) -> Result<(
    DriveRecord,
    String,
    Option<SyncTask>,
    Vec<(CloudNode, String)>,
)> {
    let drive_id_q = req.drive_id.trim().to_string();
    let folder_id_q = req.folder_id.trim().to_string();
    let task_id_q = req.task_id.trim().to_string();
    coord
        .db
        .run_blocking(move |db| {
            let drive = db
                .get_drive(&drive_id_q)?
                .ok_or_else(|| anyhow!("网盘不存在"))?;
            let fid = resolve_cloud_folder_in_drive(&db, &folder_id_q, &drive.drive_id)?;
            let cloud_path = if fid == drive.drive_id {
                format!("/{}", drive.drive_name)
            } else {
                db.resolve_node_path(&fid)?
                    .unwrap_or_else(|| format!("/{}", drive.drive_name))
            };
            let maybe_task = if !task_id_q.is_empty() {
                Some(
                    db.get_task(&task_id_q)?
                        .ok_or_else(|| anyhow!("同步任务不存在"))?,
                )
            } else {
                None
            };
            let sub = db.list_subtree_files_with_rel_path(&drive.drive_id, &fid)?;
            Ok((drive, cloud_path, maybe_task, sub))
        })
        .await
}

pub(super) fn resolve_compare_target(
    coord: &SyncCoordinator,
    drive: &DriveRecord,
    cloud_path: &str,
    maybe_task: Option<SyncTask>,
    req: &FmCompareStrmReq,
) -> Result<(PathBuf, HashSet<String>, i64)> {
    if let Some(t) = maybe_task {
        let m = t
            .effective_mappings()
            .into_iter()
            .next()
            .ok_or_else(|| anyhow!("同步任务缺少有效的目录映射"))?;
        let base_strm = SyncCoordinator::resolve_mapping_strm_root(
            Path::new(&t.strm_output_dir),
            &m.strm_sub_dir,
        );
        let monitor_prefix =
            SyncCoordinator::normalize_monitor_prefix(&drive.drive_name, &m.cloud_path);
        let sub_dir =
            if let Some(rel) = SyncCoordinator::strip_monitor_scope(cloud_path, &monitor_prefix) {
                base_strm.join(rel.replace('/', std::path::MAIN_SEPARATOR_STR))
            } else {
                base_strm
            };
        return Ok((
            sub_dir,
            parse_ext_set(&t.strm_exts),
            (t.min_video_size_mb as i64).saturating_mul(1024 * 1024),
        ));
    }
    if req.local_strm_dir.trim().is_empty() {
        bail!("请选择关联同步任务或填写本地 STRM 目录");
    }
    let d = &coord.db.load_config()?.strm_defaults;
    Ok((
        PathBuf::from(req.local_strm_dir.trim()),
        parse_ext_set(&d.default_strm_exts),
        (d.default_min_video_size_mb as i64).saturating_mul(1024 * 1024),
    ))
}
