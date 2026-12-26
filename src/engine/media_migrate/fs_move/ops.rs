use super::super::strm_rewrite::rewrite_strm_file_with_prefix;
use super::super::types::{LocalMoveConflictPolicy, NonTaskStrmMode, MOVE_STASH_DIR_NAME};
use super::LocalMoveCounts;
use crate::path_utils::{
    atomic_copy_file, create_dir_all_inheriting_perms, path_eq, path_strictly_within,
    sync_file_path_perms_from_parent, to_windows_io_path,
};
use anyhow::{Context, Result};
use std::path::Path;
use std::time::SystemTime;

pub(in crate::engine::media_migrate) fn is_inside_move_stash(path: &Path) -> bool {
    path.components()
        .any(|c| c.as_os_str().to_string_lossy() == MOVE_STASH_DIR_NAME)
}

pub(super) fn should_overwrite_target(
    src: &Path,
    dst: &Path,
    policy: LocalMoveConflictPolicy,
) -> Result<bool> {
    let dst_io = to_windows_io_path(dst);
    let dst_meta = match std::fs::symlink_metadata(dst_io.as_ref()) {
        Ok(m) => m,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(true),
        Err(err) => return Err(err.into()),
    };
    match policy {
        LocalMoveConflictPolicy::Overwrite => Ok(true),
        LocalMoveConflictPolicy::SkipExisting => Ok(false),
        LocalMoveConflictPolicy::KeepNewer => {
            let src_mtime = std::fs::symlink_metadata(to_windows_io_path(src))
                .ok()
                .and_then(|m| m.modified().ok())
                .unwrap_or(SystemTime::UNIX_EPOCH);
            let dst_mtime = dst_meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
            Ok(src_mtime > dst_mtime)
        }
    }
}

pub(in crate::engine::media_migrate) fn move_file_with_policy(
    src: &Path,
    dst: &Path,
    policy: LocalMoveConflictPolicy,
) -> Result<bool> {
    if path_eq(src, dst) {
        return Ok(false);
    }
    if !should_overwrite_target(src, dst, policy)? {
        let _ = std::fs::remove_file(to_windows_io_path(src));
        return Ok(false);
    }
    if let Some(parent) = dst.parent() {
        create_dir_all_inheriting_perms(parent)?;
    }
    let src_io = to_windows_io_path(src);
    let dst_io = to_windows_io_path(dst);
    match std::fs::rename(src_io.as_ref(), dst_io.as_ref()) {
        Ok(()) => {
            if let Some(parent) = dst.parent() {
                sync_file_path_perms_from_parent(dst, parent);
            }
            Ok(true)
        }
        Err(_) => {
            atomic_copy_file(src, dst, None).with_context(|| {
                format!("跨分区复制文件失败: {} -> {}", src.display(), dst.display())
            })?;
            let _ = std::fs::remove_file(src_io.as_ref());
            Ok(true)
        }
    }
}

pub(in crate::engine::media_migrate) fn prune_empty_dirs_up_to(start_dir: &Path, stop_root: &Path) {
    let mut cur = start_dir.to_path_buf();
    while path_strictly_within(&cur, stop_root) {
        let io_cur = to_windows_io_path(&cur);
        match std::fs::remove_dir(io_cur.as_ref()) {
            Ok(()) => {
                let Some(parent) = cur.parent() else {
                    break;
                };
                cur = parent.to_path_buf();
            }
            Err(_) => break,
        }
    }
}

pub(super) fn handle_strm_file(
    src: &Path,
    dst: &Path,
    policy: LocalMoveConflictPolicy,
    strm_mode: NonTaskStrmMode,
    rewrite_from: &str,
    rewrite_to: &str,
    counts: &mut LocalMoveCounts,
) -> Result<()> {
    match strm_mode {
        NonTaskStrmMode::RegenerateByTask => {
            if !path_eq(src, dst) {
                let _ = std::fs::remove_file(to_windows_io_path(src));
            }
            counts.removed_old_strms += 1;
        }
        NonTaskStrmMode::MetaOnly => {}
        NonTaskStrmMode::RewritePrefix => {
            if path_eq(src, dst) {
                rewrite_strm_file_with_prefix(src, dst, rewrite_from, rewrite_to)?;
                counts.rewritten_strms += 1;
            } else if should_overwrite_target(src, dst, policy)? {
                rewrite_strm_file_with_prefix(src, dst, rewrite_from, rewrite_to)?;
                let _ = std::fs::remove_file(to_windows_io_path(src));
                counts.rewritten_strms += 1;
            } else {
                let _ = std::fs::remove_file(to_windows_io_path(src));
                counts.skipped_conflicts += 1;
            }
        }
    }
    Ok(())
}
