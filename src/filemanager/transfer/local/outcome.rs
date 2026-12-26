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

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsStr;

    fn empty_result() -> FmOpResult {
        FmOpResult {
            succeeded: 0,
            failed: 0,
            messages: Vec::new(),
            errors: Vec::new(),
        }
    }

    #[test]
    fn test_record_op_helpers_update_counters_and_messages() {
        let mut out = empty_result();
        record_op_success(&mut out, "done".into());
        record_op_error(&mut out, "err".into());
        record_target_exists_conflict(&mut out, OsStr::new("movie.mkv"));
        record_self_subdir_move_error(&mut out, "/media/dir");

        assert_eq!(out.succeeded, 1);
        assert_eq!(out.failed, 3);
        assert_eq!(out.messages, vec!["done"]);
        assert_eq!(out.errors[0], "err");
        assert!(out.errors[1].contains("movie.mkv"));
        assert!(out.errors[2].contains("/media/dir"));
    }

    #[test]
    fn test_map_copy_io_error_handles_exists_cancelled_interrupted_and_generic() {
        let dst = Path::new("/media/dst/file.mkv");
        let not_cancelled = AtomicBool::new(false);
        let cancelled = AtomicBool::new(true);

        let err_exists = map_copy_io_error(
            std::io::Error::from(std::io::ErrorKind::AlreadyExists),
            dst,
            &not_cancelled,
        )
        .unwrap_err();
        assert!(err_exists.to_string().contains("拒绝覆盖"));

        let err_cancelled = map_copy_io_error(
            std::io::Error::from(std::io::ErrorKind::Interrupted),
            dst,
            &cancelled,
        )
        .unwrap_err();
        assert!(err_cancelled.to_string().contains("已超时中止"));

        let err_interrupted = map_copy_io_error(
            std::io::Error::from(std::io::ErrorKind::Interrupted),
            dst,
            &not_cancelled,
        )
        .unwrap_err();
        assert!(err_interrupted
            .downcast_ref::<std::io::Error>()
            .is_some_and(|e| e.kind() == std::io::ErrorKind::Interrupted));

        let err_other = map_copy_io_error(
            std::io::Error::from(std::io::ErrorKind::PermissionDenied),
            dst,
            &not_cancelled,
        )
        .unwrap_err();
        assert!(err_other
            .downcast_ref::<std::io::Error>()
            .is_some_and(|e| e.kind() == std::io::ErrorKind::PermissionDenied));
    }
}
