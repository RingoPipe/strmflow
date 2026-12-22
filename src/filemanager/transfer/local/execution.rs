use super::outcome::{
    map_copy_io_error, record_op_error, record_op_success, record_self_subdir_move_error,
    record_target_exists_conflict,
};
use super::resolve::{
    check_local_transfer_conflict, plan_local_transfers, LocalTargetConflict, LocalTransferItem,
};
use crate::engine::SyncCoordinator;
use crate::filemanager::blocking::{
    check_blocking_fs_cancelled, run_blocking_fs_cancellable, BlockingFsTier,
};
use crate::filemanager::security::{
    canonicalize_clean, check_symlink_confined, collect_allowed_local_roots,
    is_path_within_allowed_roots, path_to_display_slash, resolve_allowed_existing_path_with_roots,
    resolve_allowed_target_path_with_roots, ACCESS_DENIED_PREFIX,
};
use crate::filemanager::types::{FmOpResult, FmTransferReq};
use anyhow::{bail, Result};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

const MAX_LOCAL_COPY_DEPTH: usize = 64;

fn copy_local_recursive(
    coord: &SyncCoordinator,
    src: &Path,
    dst: &Path,
    allowed_roots: &[PathBuf],
    cancel: &AtomicBool,
) -> Result<()> {
    let mut active_ancestors = HashSet::new();
    copy_local_recursive_inner(
        coord,
        src,
        dst,
        allowed_roots,
        &mut active_ancestors,
        0,
        cancel,
    )
}

fn copy_local_recursive_inner(
    coord: &SyncCoordinator,
    src: &Path,
    dst: &Path,
    allowed_roots: &[PathBuf],
    active_ancestors: &mut HashSet<PathBuf>,
    depth: usize,
    cancel: &AtomicBool,
) -> Result<()> {
    check_blocking_fs_cancelled(cancel, "本地复制")?;
    if depth > MAX_LOCAL_COPY_DEPTH {
        bail!(
            "本地复制递归深度超过上限 ({})，已中止: '{}'",
            MAX_LOCAL_COPY_DEPTH,
            src.display()
        );
    }
    let _ = check_symlink_confined(coord, src, allowed_roots)?;
    let canon_src = canonicalize_clean(src)?;
    if !is_path_within_allowed_roots(coord, &canon_src, allowed_roots) {
        bail!(
            "{}源路径 '{}' 不在允许的本地根目录范围内",
            ACCESS_DENIED_PREFIX,
            src.display()
        );
    }
    let resolved_dst =
        resolve_allowed_target_path_with_roots(coord, &dst.to_string_lossy(), allowed_roots)?;
    if canon_src.is_dir() {
        if !active_ancestors.insert(canon_src.clone()) {
            bail!(
                "检测到循环目录符号链接 '{}'，拒绝递归复制",
                path_to_display_slash(&canon_src)
            );
        }
        // Guard against copying folder into itself
        if resolved_dst.starts_with(&canon_src) {
            active_ancestors.remove(&canon_src);
            bail!("不能将文件夹复制到自身子目录内");
        }
        let res = (|| -> Result<()> {
            crate::path_utils::create_dir_all_inheriting_perms(&resolved_dst)?;
            for entry in std::fs::read_dir(&canon_src)? {
                check_blocking_fs_cancelled(cancel, "本地复制")?;
                let entry = entry?;
                let child_src = entry.path();
                let _ = check_symlink_confined(coord, &child_src, allowed_roots)?;
                let child_dst = resolved_dst.join(entry.file_name());
                copy_local_recursive_inner(
                    coord,
                    &child_src,
                    &child_dst,
                    allowed_roots,
                    active_ancestors,
                    depth + 1,
                    cancel,
                )?;
            }
            Ok(())
        })();
        active_ancestors.remove(&canon_src);
        return res;
    }
    if std::fs::symlink_metadata(&resolved_dst).is_ok() {
        bail!(
            "目标路径 '{}' 已存在，拒绝覆盖",
            path_to_display_slash(&resolved_dst)
        );
    }
    if let Err(err) = crate::path_utils::atomic_copy_file_no_clobber_cancellable(
        &canon_src,
        &resolved_dst,
        || cancel.load(Ordering::Acquire),
    ) {
        return map_copy_io_error(err, &resolved_dst, cancel);
    }
    Ok(())
}

pub(in crate::filemanager::transfer) fn remove_moved_local_source_cancellable(
    src: &Path,
    src_is_dir: bool,
    cancel: &AtomicBool,
) -> Result<()> {
    check_blocking_fs_cancelled(cancel, "本地移动")?;
    if src_is_dir {
        std::fs::remove_dir_all(src)?;
    } else {
        std::fs::remove_file(src)?;
    }
    Ok(())
}

pub(in crate::filemanager::transfer) fn execute_local_move_item_with_rename_cancellable<F>(
    coord: &SyncCoordinator,
    item: &LocalTransferItem,
    src_is_dir: bool,
    allowed_roots: &[PathBuf],
    out: &mut FmOpResult,
    cancel: &AtomicBool,
    rename_fn: F,
) where
    F: FnOnce(&Path, &Path) -> std::io::Result<()>,
{
    if src_is_dir && item.dst.starts_with(&item.src) {
        record_self_subdir_move_error(out, &item.raw);
        return;
    }
    let res = match rename_fn(&item.src, &item.dst) {
        Ok(_) => Ok(()),
        Err(_) => {
            // Cross-filesystem move fallback: copy + remove
            copy_local_recursive(coord, &item.src, &item.dst, allowed_roots, cancel)
                .and_then(|_| remove_moved_local_source_cancellable(&item.src, src_is_dir, cancel))
        }
    };
    match res {
        Ok(_) => record_op_success(out, format!("已移动 {}", item.fname.to_string_lossy())),
        Err(e) => record_op_error(out, format!("移动 '{}' 失败: {}", item.raw, e)),
    }
}

#[cfg(test)]
pub(in crate::filemanager::transfer) fn execute_local_move_item_with_rename<F>(
    coord: &SyncCoordinator,
    item: &LocalTransferItem,
    src_is_dir: bool,
    allowed_roots: &[PathBuf],
    out: &mut FmOpResult,
    rename_fn: F,
) where
    F: FnOnce(&Path, &Path) -> std::io::Result<()>,
{
    let cancel = AtomicBool::new(false);
    execute_local_move_item_with_rename_cancellable(
        coord,
        item,
        src_is_dir,
        allowed_roots,
        out,
        &cancel,
        rename_fn,
    );
}

fn execute_local_move_item(
    coord: &SyncCoordinator,
    item: &LocalTransferItem,
    src_is_dir: bool,
    allowed_roots: &[PathBuf],
    out: &mut FmOpResult,
    cancel: &AtomicBool,
) {
    execute_local_move_item_with_rename_cancellable(
        coord,
        item,
        src_is_dir,
        allowed_roots,
        out,
        cancel,
        |src, dst| std::fs::rename(src, dst),
    );
}

fn execute_local_copy_item(
    coord: &SyncCoordinator,
    item: &LocalTransferItem,
    allowed_roots: &[PathBuf],
    out: &mut FmOpResult,
    cancel: &AtomicBool,
) {
    match copy_local_recursive(coord, &item.src, &item.dst, allowed_roots, cancel) {
        Ok(_) => record_op_success(out, format!("已复制 {}", item.fname.to_string_lossy())),
        Err(e) => record_op_error(out, format!("复制 '{}' 失败: {}", item.raw, e)),
    }
}

pub(in crate::filemanager::transfer) async fn transfer_local_to_local(
    coord: &SyncCoordinator,
    req: &FmTransferReq,
    is_move: bool,
    mut out: FmOpResult,
) -> Result<FmOpResult> {
    let allowed_roots = collect_allowed_local_roots(coord).await?;
    let coord_c = coord.clone();
    let dst_path = req.dst_path.clone();
    let item_ids = req.item_ids.clone();
    run_blocking_fs_cancellable(
        coord,
        BlockingFsTier::Bulk,
        "本地传输",
        move |cancel| -> Result<FmOpResult> {
            check_blocking_fs_cancelled(&cancel, "本地传输")?;
            let dst_dir = resolve_allowed_existing_path_with_roots(
                &coord_c,
                dst_path.trim(),
                &allowed_roots,
            )?;
            if !dst_dir.is_dir() {
                bail!("目标本地目录 '{}' 不是目录", dst_path);
            }
            // Upfront validate every source and target path before mutating anything
            let plan = plan_local_transfers(
                &coord_c,
                &dst_dir,
                &item_ids,
                is_move,
                &allowed_roots,
                &cancel,
            )?;

            for item in plan {
                check_blocking_fs_cancelled(&cancel, "本地传输")?;
                match check_local_transfer_conflict(&item) {
                    LocalTargetConflict::SamePath => continue,
                    LocalTargetConflict::AlreadyExists => {
                        record_target_exists_conflict(&mut out, &item.fname);
                        continue;
                    }
                    LocalTargetConflict::Ready => {}
                }
                let src_is_dir = std::fs::symlink_metadata(&item.src)
                    .map(|m| m.is_dir())
                    .unwrap_or(false);
                if is_move {
                    execute_local_move_item(
                        &coord_c,
                        &item,
                        src_is_dir,
                        &allowed_roots,
                        &mut out,
                        &cancel,
                    );
                } else {
                    execute_local_copy_item(&coord_c, &item, &allowed_roots, &mut out, &cancel);
                }
                check_blocking_fs_cancelled(&cancel, "本地传输")?;
            }
            Ok(out)
        },
    )
    .await
}
