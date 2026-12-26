use super::super::outcome::{
    record_op_error, record_op_success, record_self_subdir_move_error,
    record_target_exists_conflict,
};
use super::super::resolve::LocalTransferItem;
use super::copy::copy_local_recursive;
use crate::engine::SyncCoordinator;
use crate::filemanager::blocking::check_blocking_fs_cancelled;
use crate::filemanager::types::FmOpResult;
use crate::path_utils::{path_eq_or_starts_with, to_windows_io_path};
use anyhow::Result;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

pub(in crate::filemanager::transfer) fn remove_moved_local_source_cancellable(
    src: &Path,
    src_is_dir: bool,
    cancel: &AtomicBool,
) -> Result<()> {
    check_blocking_fs_cancelled(cancel, "本地移动")?;
    if src_is_dir {
        std::fs::remove_dir_all(to_windows_io_path(src))?;
    } else {
        std::fs::remove_file(to_windows_io_path(src))?;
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
    if src_is_dir && path_eq_or_starts_with(&item.dst, &item.src) {
        record_self_subdir_move_error(out, &item.raw);
        return;
    }
    let res = match rename_fn(&item.src, &item.dst) {
        Ok(_) => Ok(()),
        Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => {
            record_target_exists_conflict(out, &item.fname);
            return;
        }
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

pub(super) fn execute_local_move_item(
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
        |src, dst| std::fs::rename(to_windows_io_path(src), to_windows_io_path(dst)),
    );
}

pub(super) fn execute_local_copy_item(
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
