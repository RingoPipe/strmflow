use super::super::blocking::{
    check_blocking_fs_cancelled, run_blocking_fs, run_blocking_fs_cancellable, BlockingFsTier,
};
use super::super::security::{
    canonicalize_clean, check_symlink_confined, collect_allowed_local_roots,
    ensure_tree_has_no_escaping_symlinks_cancellable, is_path_within_allowed_roots,
    is_protected_system_path, path_to_display_slash,
    resolve_allowed_existing_mutation_path_with_roots, resolve_allowed_existing_path_with_roots,
    resolve_allowed_target_path_with_roots, strip_trailing_separators, ACCESS_DENIED_PREFIX,
};
use super::super::types::{FmEntry, FmOpResult, FmTransferReq};
use crate::engine::SyncCoordinator;
use anyhow::{anyhow, bail, Result};
use std::collections::HashSet;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

const MAX_LOCAL_COPY_DEPTH: usize = 64;

pub(super) async fn mkdir_local(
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
            if std::fs::symlink_metadata(&target).is_ok() {
                bail!("目标文件夹 '{}' 已存在", name);
            }
            std::fs::create_dir(&target)?;
            crate::path_utils::sync_dir_perms_from_parent(&target, &parent);
            let full_s = target.to_string_lossy().replace('\\', "/");
            let parent_s = parent.to_string_lossy().replace('\\', "/");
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

fn validate_local_delete_target(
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
    let Ok(meta) = std::fs::symlink_metadata(&stripped) else {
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

pub(super) async fn delete_local_items(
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
            for raw in &item_ids {
                check_blocking_fs_cancelled(&cancel, "本地删除")?;
                if let Some(entry) =
                    validate_local_delete_target(&coord_c, raw, &allowed_roots, &cancel)?
                {
                    to_delete.push(entry);
                }
            }
            for (raw, p, is_dir) in to_delete {
                check_blocking_fs_cancelled(&cancel, "本地删除")?;
                let res = if is_dir {
                    std::fs::remove_dir_all(&p)
                } else {
                    std::fs::remove_file(&p)
                };
                match res {
                    Ok(_) => {
                        out.succeeded += 1;
                        out.messages.push(format!("已删除 {}", raw));
                    }
                    Err(e) => {
                        out.failed += 1;
                        out.errors.push(format!("删除 '{}' 失败: {}", raw, e));
                    }
                }
            }
            Ok(out)
        },
    )
    .await
}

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
        if err.kind() == std::io::ErrorKind::AlreadyExists {
            bail!(
                "目标路径 '{}' 已存在，拒绝覆盖",
                path_to_display_slash(&resolved_dst)
            );
        }
        if err.kind() == std::io::ErrorKind::Interrupted {
            check_blocking_fs_cancelled(cancel, "本地复制")?;
        }
        return Err(err.into());
    }
    Ok(())
}

pub(super) struct LocalTransferItem {
    pub(super) raw: String,
    pub(super) src: PathBuf,
    pub(super) dst: PathBuf,
    pub(super) fname: OsString,
}

fn plan_local_transfers(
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
            let link_target = std::fs::read_link(&src).map_err(|_| {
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

pub(super) fn remove_moved_local_source_cancellable(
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

pub(super) fn execute_local_move_item_with_rename_cancellable<F>(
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
        out.failed += 1;
        out.errors
            .push(format!("不能将 '{}' 移动到自身子目录", item.raw));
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
        Ok(_) => {
            out.succeeded += 1;
            out.messages
                .push(format!("已移动 {}", item.fname.to_string_lossy()));
        }
        Err(e) => {
            out.failed += 1;
            out.errors.push(format!("移动 '{}' 失败: {}", item.raw, e));
        }
    }
}

#[cfg(test)]
pub(super) fn execute_local_move_item_with_rename<F>(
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
        Ok(_) => {
            out.succeeded += 1;
            out.messages
                .push(format!("已复制 {}", item.fname.to_string_lossy()));
        }
        Err(e) => {
            out.failed += 1;
            out.errors.push(format!("复制 '{}' 失败: {}", item.raw, e));
        }
    }
}

pub(super) async fn transfer_local_to_local(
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
                if item.dst == item.src {
                    continue;
                }
                if std::fs::symlink_metadata(&item.dst).is_ok() {
                    out.failed += 1;
                    out.errors.push(format!(
                        "目标 '{}' 已存在，拒绝覆盖",
                        item.fname.to_string_lossy()
                    ));
                    continue;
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
