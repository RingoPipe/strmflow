use crate::engine::SyncCoordinator;
use crate::filemanager::blocking::check_blocking_fs_cancelled;
use crate::filemanager::security::{
    ensure_tree_has_no_escaping_symlinks_cancellable, is_protected_system_path,
    resolve_allowed_existing_mutation_path_with_roots, resolve_allowed_existing_path_with_roots,
    resolve_allowed_target_path_with_roots, strip_trailing_separators, ACCESS_DENIED_PREFIX,
};
use crate::path_utils::{path_eq, to_windows_io_path};
use anyhow::{anyhow, bail, Result};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

pub(in crate::filemanager::transfer) struct LocalTransferItem {
    pub(in crate::filemanager::transfer) raw: String,
    pub(in crate::filemanager::transfer) src: PathBuf,
    pub(in crate::filemanager::transfer) dst: PathBuf,
    pub(in crate::filemanager::transfer) fname: OsString,
}

pub(super) enum LocalTargetConflict {
    SamePath,
    AlreadyExists,
    Ready,
}

pub(super) fn check_local_transfer_conflict(item: &LocalTransferItem) -> LocalTargetConflict {
    if path_eq(&item.dst, &item.src) {
        return LocalTargetConflict::SamePath;
    }
    if std::fs::symlink_metadata(to_windows_io_path(&item.dst)).is_ok() {
        return LocalTargetConflict::AlreadyExists;
    }
    LocalTargetConflict::Ready
}

pub(super) fn validate_local_delete_target(
    coord: &SyncCoordinator,
    raw: &str,
    allowed_roots: &[PathBuf],
    cancel: &AtomicBool,
) -> Result<Option<(String, PathBuf, bool)>> {
    check_blocking_fs_cancelled(cancel, "本地删除")?;
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        bail!("{}删除路径不能为空", ACCESS_DENIED_PREFIX);
    }
    let stripped = strip_trailing_separators(Path::new(trimmed));
    let Ok(meta) = std::fs::symlink_metadata(to_windows_io_path(&stripped)) else {
        // Reject non-existent paths outside allowed roots
        let _ = resolve_allowed_target_path_with_roots(coord, trimmed, allowed_roots)?;
        return Ok(None);
    };

    let resolved =
        resolve_allowed_existing_mutation_path_with_roots(coord, trimmed, allowed_roots)?;
    if resolved.is_symlink {
        return Ok(Some((raw.to_string(), resolved.entry_path, false)));
    }

    if is_protected_system_path(&resolved.entry_path) {
        bail!("{}拒绝删除受保护的系统目录 '{}'", ACCESS_DENIED_PREFIX, raw);
    }
    let is_dir = meta.is_dir();
    if is_dir {
        ensure_tree_has_no_escaping_symlinks_cancellable(
            coord,
            &resolved.entry_path,
            allowed_roots,
            cancel,
        )?;
    }
    Ok(Some((raw.to_string(), resolved.entry_path, is_dir)))
}

pub(super) fn plan_local_transfers(
    coord: &SyncCoordinator,
    dst_dir: &Path,
    item_ids: &[String],
    is_move: bool,
    allowed_roots: &[PathBuf],
    cancel: &AtomicBool,
) -> Result<Vec<LocalTransferItem>> {
    let mut plan = Vec::with_capacity(item_ids.len());
    for raw in item_ids {
        check_blocking_fs_cancelled(cancel, "本地传输")?;
        let (src, is_symlink, should_walk_dir) = if is_move {
            let resolved = resolve_allowed_existing_mutation_path_with_roots(
                coord,
                raw.trim(),
                allowed_roots,
            )?;
            let walk_dir = !resolved.is_symlink && resolved.target_path.is_dir();
            (resolved.entry_path, resolved.is_symlink, walk_dir)
        } else {
            let resolved =
                resolve_allowed_existing_path_with_roots(coord, raw.trim(), allowed_roots)?;
            let walk_dir = resolved.is_dir();
            (resolved, false, walk_dir)
        };
        if is_move && is_protected_system_path(&src) {
            bail!("{}禁止移动受保护目录 '{}'", ACCESS_DENIED_PREFIX, raw);
        }
        if should_walk_dir {
            ensure_tree_has_no_escaping_symlinks_cancellable(coord, &src, allowed_roots, cancel)?;
        }
        let fname = src
            .file_name()
            .ok_or_else(|| anyhow!("{}非法源路径 '{}'", ACCESS_DENIED_PREFIX, raw))?
            .to_os_string();
        let dst = resolve_allowed_target_path_with_roots(
            coord,
            &dst_dir.join(&fname).to_string_lossy(),
            allowed_roots,
        )?;
        if is_move && is_symlink && src.parent() != dst.parent() {
            let link_target = std::fs::read_link(to_windows_io_path(&src)).map_err(|_| {
                anyhow!("{}无法读取符号链接 '{}' 的目标", ACCESS_DENIED_PREFIX, raw)
            })?;
            if link_target.is_relative() {
                let rebased = dst.parent().unwrap_or(dst_dir).join(&link_target);
                resolve_allowed_existing_path_with_roots(
                    coord,
                    &rebased.to_string_lossy(),
                    allowed_roots,
                )
                .map_err(|_| {
                    anyhow!(
                        "{}跨目录移动相对符号链接 '{}' 将导致目标失效或越界",
                        ACCESS_DENIED_PREFIX,
                        raw
                    )
                })?;
            }
        }
        plan.push(LocalTransferItem {
            raw: raw.clone(),
            src,
            dst,
            fname,
        });
    }
    Ok(plan)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_check_local_transfer_conflict_same_path_exists_and_ready() {
        let tmp = tempfile::tempdir().unwrap();
        let src = tmp.path().join("src.mkv");
        let existing_dst = tmp.path().join("existing.mkv");
        let fresh_dst = tmp.path().join("fresh.mkv");
        std::fs::write(&src, b"a").unwrap();
        std::fs::write(&existing_dst, b"b").unwrap();

        let same = LocalTransferItem {
            raw: "src.mkv".into(),
            src: src.clone(),
            dst: src.clone(),
            fname: OsString::from("src.mkv"),
        };
        assert!(matches!(
            check_local_transfer_conflict(&same),
            LocalTargetConflict::SamePath
        ));

        let exists = LocalTransferItem {
            raw: "src.mkv".into(),
            src: src.clone(),
            dst: existing_dst,
            fname: OsString::from("existing.mkv"),
        };
        assert!(matches!(
            check_local_transfer_conflict(&exists),
            LocalTargetConflict::AlreadyExists
        ));

        let ready = LocalTransferItem {
            raw: "src.mkv".into(),
            src,
            dst: fresh_dst,
            fname: OsString::from("fresh.mkv"),
        };
        assert!(matches!(
            check_local_transfer_conflict(&ready),
            LocalTargetConflict::Ready
        ));
    }
}
