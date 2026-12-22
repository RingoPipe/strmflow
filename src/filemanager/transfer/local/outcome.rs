use crate::filemanager::blocking::check_blocking_fs_cancelled;
use crate::filemanager::security::path_to_display_slash;
use crate::filemanager::types::FmOpResult;
use anyhow::{bail, Result};
use std::ffi::OsStr;
use std::path::Path;
use std::sync::atomic::AtomicBool;

pub(super) fn record_op_success(out: &mut FmOpResult, message: String) {
    out.succeeded += 1;
    out.messages.push(message);
}

pub(super) fn record_op_error(out: &mut FmOpResult, error: String) {
    out.failed += 1;
    out.errors.push(error);
}

pub(super) fn record_target_exists_conflict(out: &mut FmOpResult, fname: &OsStr) {
    record_op_error(
        out,
        format!("目标 '{}' 已存在，拒绝覆盖", fname.to_string_lossy()),
    );
}

pub(super) fn record_self_subdir_move_error(out: &mut FmOpResult, raw: &str) {
    record_op_error(out, format!("不能将 '{}' 移动到自身子目录", raw));
}

pub(super) fn map_copy_io_error(
    err: std::io::Error,
    resolved_dst: &Path,
    cancel: &AtomicBool,
) -> Result<()> {
    if err.kind() == std::io::ErrorKind::AlreadyExists {
        bail!(
            "目标路径 '{}' 已存在，拒绝覆盖",
            path_to_display_slash(resolved_dst)
        );
    }
    if err.kind() == std::io::ErrorKind::Interrupted {
        check_blocking_fs_cancelled(cancel, "本地复制")?;
    }
    Err(err.into())
}
