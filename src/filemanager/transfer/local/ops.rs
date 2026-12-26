use super::outcome::{record_op_error, record_op_success};
use super::resolve::validate_local_delete_target;
use crate::engine::SyncCoordinator;
use crate::filemanager::blocking::{
    check_blocking_fs_cancelled, run_blocking_fs, run_blocking_fs_cancellable, BlockingFsTier,
};
use crate::filemanager::security::{
    collect_allowed_local_roots, path_to_display_slash, resolve_allowed_existing_path_with_roots,
    resolve_allowed_target_path_with_roots,
};
use crate::filemanager::types::{FmEntry, FmOpResult};
use crate::path_utils::to_windows_io_path;
use anyhow::{bail, Result};
use std::collections::HashSet;
use std::path::PathBuf;

pub(in crate::filemanager::transfer) async fn mkdir_local(
    coord: &SyncCoordinator,
    parent_path: &str,
    name: String,
) -> Result<FmEntry> {
    let allowed_roots = collect_allowed_local_roots(coord).await?;
    let coord_c = coord.clone();
    let parent_path = parent_path.to_string();
    run_blocking_fs(
        coord,
        BlockingFsTier::Interactive,
        "本地创建目录",
        move || -> Result<FmEntry> {
            let parent = resolve_allowed_existing_path_with_roots(
                &coord_c,
                parent_path.trim(),
                &allowed_roots,
            )?;
            if !parent.is_dir() {
                bail!("父目录 '{}' 不是目录", parent_path);
            }
            let raw_target = parent.join(&name);
            let target = resolve_allowed_target_path_with_roots(
                &coord_c,
                &raw_target.to_string_lossy(),
                &allowed_roots,
            )?;
            if std::fs::symlink_metadata(to_windows_io_path(&target)).is_ok() {
                bail!("目标文件夹 '{}' 已存在", name);
            }
            std::fs::create_dir(to_windows_io_path(&target))?;
            crate::path_utils::sync_dir_perms_from_parent(&target, &parent);
            let full_s = path_to_display_slash(&target);
            let parent_s = path_to_display_slash(&parent);
            Ok(FmEntry {
                id: full_s.clone(),
                name,
                path: full_s,
                parent_id: parent_s,
                is_dir: true,
                size: 0,
                modified_time: chrono::Utc::now().timestamp(),
                ext: String::new(),
                media_kind: "dir".into(),
                strm_target: None,
            })
        },
    )
    .await
}

pub(in crate::filemanager::transfer) async fn delete_local_items(
    coord: &SyncCoordinator,
    item_ids: &[String],
    mut out: FmOpResult,
) -> Result<FmOpResult> {
    let allowed_roots = collect_allowed_local_roots(coord).await?;
    let coord_c = coord.clone();
    let item_ids = item_ids.to_vec();
    run_blocking_fs_cancellable(
        coord,
        BlockingFsTier::Bulk,
        "本地删除",
        move |cancel| -> Result<FmOpResult> {
            // Validate every target upfront before deleting anything
            let mut to_delete: Vec<(String, PathBuf, bool)> = Vec::new();
            let mut seen_paths: HashSet<PathBuf> = HashSet::new();
            for raw in &item_ids {
                check_blocking_fs_cancelled(&cancel, "本地删除")?;
                if let Some((raw_id, path, is_dir)) =
                    validate_local_delete_target(&coord_c, raw, &allowed_roots, &cancel)?
                {
                    if seen_paths.insert(path.clone()) {
                        to_delete.push((raw_id, path, is_dir));
                    }
                }
            }
            for (raw, p, is_dir) in to_delete {
                check_blocking_fs_cancelled(&cancel, "本地删除")?;
                let res = if is_dir {
                    std::fs::remove_dir_all(to_windows_io_path(&p))
                } else {
                    std::fs::remove_file(to_windows_io_path(&p))
                };
                match res {
                    Ok(_) => record_op_success(&mut out, format!("已删除 {}", raw)),
                    Err(e) => record_op_error(&mut out, format!("删除 '{}' 失败: {}", raw, e)),
                }
            }
            Ok(out)
        },
    )
    .await
}
