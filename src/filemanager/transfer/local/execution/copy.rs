use super::super::outcome::map_copy_io_error;
use crate::engine::SyncCoordinator;
use crate::filemanager::blocking::check_blocking_fs_cancelled;
use crate::filemanager::security::{
    canonicalize_clean, check_symlink_confined, is_path_within_allowed_roots,
    path_to_display_slash, resolve_allowed_target_path_with_roots, ACCESS_DENIED_PREFIX,
};
use crate::path_utils::{path_eq_or_starts_with, sync_dir_perms_from_parent, to_windows_io_path};
use anyhow::{bail, Result};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

const MAX_LOCAL_COPY_DEPTH: usize = 64;

pub(super) fn copy_local_recursive(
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
        if path_eq_or_starts_with(&resolved_dst, &canon_src) {
            active_ancestors.remove(&canon_src);
            bail!("不能将文件夹复制到自身子目录内");
        }
        if std::fs::symlink_metadata(to_windows_io_path(&resolved_dst)).is_ok() {
            active_ancestors.remove(&canon_src);
            bail!(
                "目标路径 '{}' 已存在，拒绝覆盖",
                path_to_display_slash(&resolved_dst)
            );
        }
        if let Err(err) = std::fs::create_dir(to_windows_io_path(&resolved_dst)) {
            active_ancestors.remove(&canon_src);
            return map_copy_io_error(err, &resolved_dst, cancel);
        }
        if let Some(parent) = resolved_dst.parent() {
            sync_dir_perms_from_parent(&resolved_dst, parent);
        }
        let res = (|| -> Result<()> {
            for entry in std::fs::read_dir(to_windows_io_path(&canon_src))? {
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
        if res.is_err() && depth == 0 {
            let _ = std::fs::remove_dir_all(to_windows_io_path(&resolved_dst));
        }
        return res;
    }
    if std::fs::symlink_metadata(to_windows_io_path(&resolved_dst)).is_ok() {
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
