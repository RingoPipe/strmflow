use super::security::{
    canonicalize_clean, check_symlink_confined, collect_allowed_local_roots,
    ensure_tree_has_no_escaping_symlinks, is_path_within_allowed_roots, is_protected_system_path,
    path_to_display_slash, resolve_allowed_existing_path_with_roots,
    resolve_allowed_target_path_with_roots, validate_single_name, ACCESS_DENIED_PREFIX,
};
use super::types::{FmDeleteReq, FmEntry, FmMkdirReq, FmOpResult, FmTransferReq};
use super::{notify_rclone_paths, resolve_drive_writable_pool_or_err};
use crate::db::Database;
use crate::engine::SyncCoordinator;
use crate::integrations::RcloneRefreshHint;
use crate::models::*;
use crate::strm::safe_join_under_root;
use anyhow::{anyhow, bail, Result};
use std::collections::HashMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tokio::sync::Semaphore;

pub async fn mkdir(coord: &SyncCoordinator, req: &FmMkdirReq) -> Result<FmEntry> {
    let name = validate_single_name(&req.name)?;
    if req.medium == "local" {
        let allowed_roots = collect_allowed_local_roots(coord).await?;
        let coord_c = coord.clone();
        let parent_path = req.parent_path.clone();
        return tokio::task::spawn_blocking(move || -> Result<FmEntry> {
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
        })
        .await
        .map_err(|e| anyhow!("本地创建目录任务异常: {}", e))?;
    }

    let drive_id_q = req.drive_id.trim().to_string();
    let (drive, acc) = coord
        .db
        .run_blocking(move |db| {
            let drive = db
                .get_drive(&drive_id_q)?
                .ok_or_else(|| anyhow!("网盘不存在"))?;
            let acc = db
                .get_account(&drive.account_id)?
                .ok_or_else(|| anyhow!("未找到网盘绑定账号"))?;
            Ok((drive, acc))
        })
        .await?;
    let (write_accts, _, _, _) =
        resolve_drive_writable_pool_or_err(coord, &drive, &acc, false, "创建云端文件夹").await?;
    let write_acc = &write_accts[0];
    let pid = if req.parent_id.trim().is_empty() {
        drive.drive_id.clone()
    } else {
        req.parent_id.trim().to_string()
    };
    let node = coord
        .gdrive
        .create_folder(write_acc, &drive.drive_id, &pid, &name)
        .await?;
    let node_for_db = node.clone();
    let drive_id_w = drive.drive_id.clone();
    let full_p_opt = coord
        .db
        .run_blocking_write(move |db| {
            db.upsert_node(&node_for_db)?;
            let _ = db.refresh_drive_node_count(&drive_id_w);
            Ok(db.resolve_node_path(&node_for_db.id).ok().flatten())
        })
        .await?;
    if let Some(full_p) = full_p_opt {
        notify_rclone_paths(
            coord,
            vec![RcloneRefreshHint {
                path: full_p.clone(),
                is_dir: true,
                is_deleted: false,
            }],
        )
        .await;
        return Ok(FmEntry {
            id: node.id,
            name: node.name,
            path: full_p,
            parent_id: pid,
            is_dir: true,
            size: 0,
            modified_time: node.modified_time,
            ext: String::new(),
            media_kind: "dir".into(),
            strm_target: None,
        });
    }
    Ok(FmEntry {
        id: node.id,
        name: node.name,
        path: format!("/{}/{}", drive.drive_name, name),
        parent_id: pid,
        is_dir: true,
        size: 0,
        modified_time: node.modified_time,
        ext: String::new(),
        media_kind: "dir".into(),
        strm_target: None,
    })
}

pub async fn delete_items(coord: &SyncCoordinator, req: &FmDeleteReq) -> Result<FmOpResult> {
    let mut out = FmOpResult {
        succeeded: 0,
        failed: 0,
        messages: Vec::new(),
        errors: Vec::new(),
    };
    if req.medium == "local" {
        let allowed_roots = collect_allowed_local_roots(coord).await?;
        let coord_c = coord.clone();
        let item_ids = req.item_ids.clone();
        return tokio::task::spawn_blocking(move || -> Result<FmOpResult> {
            // Validate every target upfront before deleting anything
            let mut to_delete: Vec<(String, PathBuf, bool)> = Vec::new();
            for raw in &item_ids {
                let trimmed = raw.trim();
                if trimmed.is_empty() {
                    bail!("{}删除路径不能为空", ACCESS_DENIED_PREFIX);
                }
                let raw_path = Path::new(trimmed);
                match std::fs::symlink_metadata(raw_path) {
                    Ok(meta) => {
                        if meta.file_type().is_symlink() {
                            // Reject symlinks that resolve outside allowed roots or are dangling
                            let _ = resolve_allowed_existing_path_with_roots(
                                &coord_c,
                                trimmed,
                                &allowed_roots,
                            )?;
                            let parent = raw_path.parent().ok_or_else(|| {
                                anyhow!("{}无法解析符号链接父目录", ACCESS_DENIED_PREFIX)
                            })?;
                            let canon_parent = resolve_allowed_existing_path_with_roots(
                                &coord_c,
                                &parent.to_string_lossy(),
                                &allowed_roots,
                            )?;
                            let fname = raw_path.file_name().ok_or_else(|| {
                                anyhow!("{}非法符号链接名称", ACCESS_DENIED_PREFIX)
                            })?;
                            let link_path = canon_parent.join(fname);
                            to_delete.push((raw.clone(), link_path, false));
                        } else {
                            let canon = resolve_allowed_existing_path_with_roots(
                                &coord_c,
                                trimmed,
                                &allowed_roots,
                            )?;
                            if is_protected_system_path(&canon) {
                                bail!("{}拒绝删除受保护的系统目录 '{}'", ACCESS_DENIED_PREFIX, raw);
                            }
                            let is_dir = meta.is_dir();
                            if is_dir {
                                ensure_tree_has_no_escaping_symlinks(
                                    &coord_c,
                                    &canon,
                                    &allowed_roots,
                                )?;
                            }
                            to_delete.push((raw.clone(), canon, is_dir));
                        }
                    }
                    Err(_) => {
                        // Reject non-existent paths outside allowed roots
                        let _ = resolve_allowed_target_path_with_roots(
                            &coord_c,
                            trimmed,
                            &allowed_roots,
                        )?;
                    }
                }
            }
            for (raw, p, is_dir) in to_delete {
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
        })
        .await
        .map_err(|e| anyhow!("本地删除任务异常: {}", e))?;
    }

    let drive_id_q = req.drive_id.trim().to_string();
    let item_ids_q = req.item_ids.clone();
    let (drive, acc, item_meta) = coord
        .db
        .run_blocking(move |db| {
            let drive = db
                .get_drive(&drive_id_q)?
                .ok_or_else(|| anyhow!("网盘不存在"))?;
            let acc = db
                .get_account(&drive.account_id)?
                .ok_or_else(|| anyhow!("未找到网盘绑定账号"))?;
            let mut item_meta = Vec::with_capacity(item_ids_q.len());
            for id in item_ids_q {
                let node = db.get_node(&id)?;
                let is_dir = node.as_ref().map(|n| n.is_dir).unwrap_or(false);
                let old_p = db.resolve_node_path(&id).ok().flatten();
                item_meta.push((id, is_dir, old_p));
            }
            Ok((drive, acc, item_meta))
        })
        .await?;
    let (write_pool, _, _, _) =
        resolve_drive_writable_pool_or_err(coord, &drive, &acc, true, "删除云端文件").await?;
    let streams =
        crate::gdrive::auto_cloud_write_streams(write_pool.len(), 0).min(item_meta.len().max(1));
    let sem = Arc::new(Semaphore::new(streams));
    let write_pool = Arc::new(write_pool);

    let mut handles = Vec::with_capacity(item_meta.len());
    for (idx, (id_owned, is_dir, old_p)) in item_meta.into_iter().enumerate() {
        let permit = sem.clone().acquire_owned().await?;
        let gdrive = coord.gdrive.clone();
        let db = coord.db.clone();
        let w_acc = write_pool[idx % write_pool.len()].clone();
        handles.push(tokio::spawn(async move {
            let _permit = permit;
            match gdrive.trash_file(&w_acc, &id_owned).await {
                Ok(_) => {
                    if is_dir {
                        let _ = db.delete_node_subtree(&id_owned).await;
                    } else {
                        let _ = db.delete_single_node(&id_owned).await;
                    }
                    Ok((id_owned, is_dir, old_p))
                }
                Err(e) => Err(format!("回收 '{}' 失败: {}", id_owned, e)),
            }
        }));
    }

    let mut hints = Vec::new();
    for h in handles {
        match h.await {
            Ok(Ok((id, is_dir, old_p))) => {
                if let Some(op) = old_p {
                    hints.push(RcloneRefreshHint {
                        path: op.clone(),
                        is_dir,
                        is_deleted: true,
                    });
                    out.messages.push(format!("已移入回收站 {}", op));
                } else {
                    out.messages.push(format!("已移入回收站 {}", id));
                }
                out.succeeded += 1;
            }
            Ok(Err(e)) => {
                out.failed += 1;
                out.errors.push(e);
            }
            Err(e) => {
                out.failed += 1;
                out.errors.push(format!("回收任务异常: {}", e));
            }
        }
    }
    let _ = coord.db.refresh_drive_node_count(&drive.drive_id).await;
    notify_rclone_paths(coord, hints).await;
    Ok(out)
}

fn copy_local_recursive(
    coord: &SyncCoordinator,
    src: &Path,
    dst: &Path,
    allowed_roots: &[PathBuf],
) -> Result<()> {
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
        // Guard against copying folder into itself
        if resolved_dst.starts_with(&canon_src) {
            bail!("不能将文件夹复制到自身子目录内");
        }
        std::fs::create_dir_all(&resolved_dst)?;
        for entry in std::fs::read_dir(&canon_src)? {
            let entry = entry?;
            let child_src = entry.path();
            let _ = check_symlink_confined(coord, &child_src, allowed_roots)?;
            let child_dst = resolved_dst.join(entry.file_name());
            copy_local_recursive(coord, &child_src, &child_dst, allowed_roots)?;
        }
    } else {
        if std::fs::symlink_metadata(&resolved_dst).is_ok() {
            bail!(
                "目标路径 '{}' 已存在，拒绝覆盖",
                path_to_display_slash(&resolved_dst)
            );
        }
        if let Some(p) = resolved_dst.parent() {
            std::fs::create_dir_all(p)?;
        }
        std::fs::copy(&canon_src, &resolved_dst)?;
    }
    Ok(())
}

pub async fn transfer_items(
    coord: &SyncCoordinator,
    req: &FmTransferReq,
    is_move: bool,
) -> Result<FmOpResult> {
    let mut out = FmOpResult {
        succeeded: 0,
        failed: 0,
        messages: Vec::new(),
        errors: Vec::new(),
    };

    // Case 1: Local -> Local
    if req.src_medium == "local" && req.dst_medium == "local" {
        let allowed_roots = collect_allowed_local_roots(coord).await?;
        let coord_c = coord.clone();
        let dst_path = req.dst_path.clone();
        let item_ids = req.item_ids.clone();
        return tokio::task::spawn_blocking(move || -> Result<FmOpResult> {
            let dst_dir = resolve_allowed_existing_path_with_roots(
                &coord_c,
                dst_path.trim(),
                &allowed_roots,
            )?;
            if !dst_dir.is_dir() {
                bail!("目标本地目录 '{}' 不是目录", dst_path);
            }
            // Upfront validate every source and target path before mutating anything
            let mut plan: Vec<(String, PathBuf, PathBuf, OsString)> = Vec::new();
            for raw in &item_ids {
                let src =
                    resolve_allowed_existing_path_with_roots(&coord_c, raw.trim(), &allowed_roots)?;
                if is_move && is_protected_system_path(&src) {
                    bail!("{}禁止移动受保护目录 '{}'", ACCESS_DENIED_PREFIX, raw);
                }
                if src.is_dir() {
                    ensure_tree_has_no_escaping_symlinks(&coord_c, &src, &allowed_roots)?;
                }
                let fname = src
                    .file_name()
                    .ok_or_else(|| anyhow!("{}非法源路径 '{}'", ACCESS_DENIED_PREFIX, raw))?
                    .to_os_string();
                let dst = resolve_allowed_target_path_with_roots(
                    &coord_c,
                    &dst_dir.join(&fname).to_string_lossy(),
                    &allowed_roots,
                )?;
                plan.push((raw.clone(), src, dst, fname));
            }

            for (raw, src, dst, fname) in plan {
                if dst == src {
                    continue;
                }
                if std::fs::symlink_metadata(&dst).is_ok() {
                    out.failed += 1;
                    out.errors.push(format!(
                        "目标 '{}' 已存在，拒绝覆盖",
                        fname.to_string_lossy()
                    ));
                    continue;
                }
                let src_is_dir = std::fs::symlink_metadata(&src)
                    .map(|m| m.is_dir())
                    .unwrap_or(false);
                if is_move {
                    if src_is_dir && dst.starts_with(&src) {
                        out.failed += 1;
                        out.errors
                            .push(format!("不能将 '{}' 移动到自身子目录", raw));
                        continue;
                    }
                    let res = match std::fs::rename(&src, &dst) {
                        Ok(_) => Ok(()),
                        Err(_) => {
                            // Cross-filesystem move fallback: copy + remove
                            copy_local_recursive(&coord_c, &src, &dst, &allowed_roots).and_then(
                                |_| {
                                    if src_is_dir {
                                        std::fs::remove_dir_all(&src)?;
                                    } else {
                                        std::fs::remove_file(&src)?;
                                    }
                                    Ok(())
                                },
                            )
                        }
                    };
                    match res {
                        Ok(_) => {
                            out.succeeded += 1;
                            out.messages
                                .push(format!("已移动 {}", fname.to_string_lossy()));
                        }
                        Err(e) => {
                            out.failed += 1;
                            out.errors.push(format!("移动 '{}' 失败: {}", raw, e));
                        }
                    }
                } else {
                    match copy_local_recursive(&coord_c, &src, &dst, &allowed_roots) {
                        Ok(_) => {
                            out.succeeded += 1;
                            out.messages
                                .push(format!("已复制 {}", fname.to_string_lossy()));
                        }
                        Err(e) => {
                            out.failed += 1;
                            out.errors.push(format!("复制 '{}' 失败: {}", raw, e));
                        }
                    }
                }
            }
            Ok(out)
        })
        .await
        .map_err(|e| anyhow!("本地传输任务异常: {}", e))?;
    }

    // Case 2: GDrive -> GDrive (Move or Copy)
    if req.src_medium == "gdrive" && req.dst_medium == "gdrive" {
        let src_drive_id = req.src_drive_id.trim();
        let dst_drive_id = req.dst_drive_id.trim();
        let mutates_source = is_move || req.delete_source;
        if mutates_source && src_drive_id.is_empty() {
            bail!(
                "{}移动或删除源云端文件时必须指定源网盘",
                ACCESS_DENIED_PREFIX
            );
        }
        let dst_drive_id_q = dst_drive_id.to_string();
        let src_drive_id_q = src_drive_id.to_string();
        let (dst_drive, dst_acc, src_pair) = coord
            .db
            .run_blocking(move |db| {
                let dst_drive = db
                    .get_drive(&dst_drive_id_q)?
                    .ok_or_else(|| anyhow!("目标网盘不存在"))?;
                let dst_acc = db
                    .get_account(&dst_drive.account_id)?
                    .ok_or_else(|| anyhow!("未找到目标网盘账号"))?;
                let same_drive = !src_drive_id_q.is_empty() && src_drive_id_q == dst_drive.drive_id;
                let src_pair = if mutates_source && !same_drive {
                    let src_drive = db
                        .get_drive(&src_drive_id_q)?
                        .ok_or_else(|| anyhow!("源网盘不存在"))?;
                    let src_acc = db
                        .get_account(&src_drive.account_id)?
                        .ok_or_else(|| anyhow!("未找到源网盘账号"))?;
                    Some((src_drive, src_acc))
                } else {
                    None
                };
                Ok((dst_drive, dst_acc, src_pair))
            })
            .await?;
        let same_drive = !src_drive_id.is_empty() && src_drive_id == dst_drive.drive_id;
        let dst_require_trash_move = mutates_source && same_drive;
        let (dst_write_accts, _, _, _) = resolve_drive_writable_pool_or_err(
            coord,
            &dst_drive,
            &dst_acc,
            dst_require_trash_move,
            if is_move {
                "移动云端文件"
            } else {
                "复制云端文件"
            },
        )
        .await?;
        let dst_write_acc = dst_write_accts[0].clone();
        let src_trash_acc = if mutates_source {
            if same_drive {
                Some(dst_write_acc.clone())
            } else {
                let (src_drive, src_acc) = src_pair.ok_or_else(|| anyhow!("源网盘不存在"))?;
                let (src_write_accts, _, _, _) = resolve_drive_writable_pool_or_err(
                    coord,
                    &src_drive,
                    &src_acc,
                    true,
                    "删除源云端文件",
                )
                .await?;
                Some(src_write_accts[0].clone())
            }
        } else {
            None
        };
        let dst_fid = if req.dst_folder_id.trim().is_empty() {
            dst_drive.drive_id.clone()
        } else {
            req.dst_folder_id.trim().to_string()
        };

        // Upfront verify every existing source node belongs to the authorized source drive
        // so an empty or spoofed src_drive_id cannot bypass another drive's read_only_lock.
        if !src_drive_id.is_empty() {
            let item_ids_check = req.item_ids.clone();
            let src_drive_id_check = src_drive_id.to_string();
            coord
                .db
                .run_blocking(move |db| {
                    for id in &item_ids_check {
                        if let Some(node) = db.get_node(id)? {
                            if node.drive_id != src_drive_id_check {
                                bail!(
                                    "{}源云端节点 '{}' 属于网盘 '{}'，与请求源网盘 '{}' 不匹配",
                                    ACCESS_DENIED_PREFIX,
                                    node.id,
                                    node.drive_id,
                                    src_drive_id_check
                                );
                            }
                        }
                    }
                    Ok(())
                })
                .await?;
        }
        let mut hints = Vec::new();

        for id in &req.item_ids {
            let Some(node) = coord.db.get_node(id).await? else {
                out.failed += 1;
                out.errors.push(format!("未找到云端节点 {}", id));
                continue;
            };
            if is_move && same_drive {
                if node.parent_id == dst_fid || node.id == dst_fid {
                    continue;
                }
                let old_p = coord.db.resolve_node_path(&node.id).await.ok().flatten();
                match coord
                    .gdrive
                    .move_file_parent(&dst_write_acc, &node.id, &node.parent_id, &dst_fid)
                    .await
                {
                    Ok(_) => {
                        let nid_w = node.id.clone();
                        let dfid_w = dst_fid.clone();
                        let new_p = coord
                            .db
                            .run_blocking_write(move |db| {
                                let _ = db.update_node_parent(&nid_w, &dfid_w);
                                Ok(db.resolve_node_path(&nid_w).ok().flatten())
                            })
                            .await
                            .ok()
                            .flatten();
                        if let Some(op) = old_p {
                            hints.push(RcloneRefreshHint {
                                path: op,
                                is_dir: node.is_dir,
                                is_deleted: true,
                            });
                        }
                        if let Some(np) = new_p {
                            hints.push(RcloneRefreshHint {
                                path: np,
                                is_dir: node.is_dir,
                                is_deleted: false,
                            });
                        }
                        out.succeeded += 1;
                        out.messages.push(format!("已移动 {}", node.name));
                    }
                    Err(e) => {
                        out.failed += 1;
                        out.errors.push(format!("移动 '{}' 失败: {}", node.name, e));
                    }
                }
            } else {
                // Copy (same drive or cross-drive)
                if node.is_dir {
                    // Recursive folder copy using SQLite subtree
                    match copy_cloud_folder_recursive(coord, &dst_drive, &dst_acc, &node, &dst_fid)
                        .await
                    {
                        Ok((copied_cnt, new_root)) => {
                            if let Ok(Some(np)) = coord.db.resolve_node_path(&new_root.id).await {
                                hints.push(RcloneRefreshHint {
                                    path: np,
                                    is_dir: true,
                                    is_deleted: false,
                                });
                            }
                            out.succeeded += 1;
                            out.messages
                                .push(format!("已复制目录 {} ({} 项)", node.name, copied_cnt));
                            if let Some(ref trash_acc) = src_trash_acc {
                                let _ = coord.gdrive.trash_file(trash_acc, &node.id).await;
                                let _ = coord.db.delete_node_subtree(&node.id).await;
                            }
                        }
                        Err(e) => {
                            out.failed += 1;
                            out.errors
                                .push(format!("复制目录 '{}' 失败: {}", node.name, e));
                        }
                    }
                } else {
                    match coord
                        .gdrive
                        .copy_file(
                            &dst_write_acc,
                            &dst_drive.drive_id,
                            &node.id,
                            &dst_fid,
                            Some(&node.name),
                        )
                        .await
                    {
                        Ok(copied) => {
                            let copied_for_db = copied.clone();
                            let np_opt = coord
                                .db
                                .run_blocking_write(move |db| {
                                    let _ = db.upsert_node(&copied_for_db);
                                    Ok(db.resolve_node_path(&copied_for_db.id).ok().flatten())
                                })
                                .await
                                .ok()
                                .flatten();
                            if let Some(np) = np_opt {
                                hints.push(RcloneRefreshHint {
                                    path: np,
                                    is_dir: false,
                                    is_deleted: false,
                                });
                            }
                            if let Some(ref trash_acc) = src_trash_acc {
                                let _ = coord.gdrive.trash_file(trash_acc, &node.id).await;
                                let _ = coord.db.delete_single_node(&node.id).await;
                            }
                            out.succeeded += 1;
                            out.messages.push(format!("已复制 {}", node.name));
                        }
                        Err(e) => {
                            out.failed += 1;
                            out.errors.push(format!("复制 '{}' 失败: {}", node.name, e));
                        }
                    }
                }
            }
        }
        let _ = coord.db.refresh_drive_node_count(&dst_drive.drive_id).await;
        notify_rclone_paths(coord, hints).await;
        return Ok(out);
    }

    // Case 3: GDrive -> Local (Stream-concurrent Download via Drive read carrier)
    if req.src_medium == "gdrive" && req.dst_medium == "local" {
        let src_drive_id_q = req.src_drive_id.trim().to_string();
        let item_ids_q = req.item_ids.clone();
        let (src_drive, src_acc, fetched_items, missing_count) = coord
            .db
            .run_blocking(move |db| {
                let src_drive = db
                    .get_drive(&src_drive_id_q)?
                    .ok_or_else(|| anyhow!("源网盘不存在"))?;
                let src_acc = db
                    .get_account(&src_drive.account_id)?
                    .ok_or_else(|| anyhow!("未找到源网盘账号"))?;
                let mut fetched = Vec::with_capacity(item_ids_q.len());
                let mut missing = 0usize;
                for id in &item_ids_q {
                    let Some(node) = db.get_node(id)? else {
                        missing += 1;
                        continue;
                    };
                    let sub = if node.is_dir {
                        db.list_subtree_files_with_rel_path(&src_drive.drive_id, &node.id)?
                    } else {
                        Vec::new()
                    };
                    fetched.push((node, sub));
                }
                Ok((src_drive, src_acc, fetched, missing))
            })
            .await?;

        let (read_accts, _, _, _, _) = coord.resolve_drive_read_pool(&src_drive, &src_acc).await;
        let read_n = read_accts.len().max(1);
        let read_p = crate::gdrive::count_distinct_projects(&read_accts);
        let base_dl_streams = crate::gdrive::auto_meta_download_streams(read_n, read_p, 0);

        struct PendingFmDownload {
            file_id: String,
            name: String,
            size: i64,
            target: PathBuf,
            dir_idx: Option<usize>,
        }

        let allowed_roots = collect_allowed_local_roots(coord).await?;
        let coord_plan = coord.clone();
        let dst_path_raw = req.dst_path.clone();
        let (mut dir_summaries, jobs, plan_failed, plan_errors) =
            tokio::task::spawn_blocking(move || -> Result<_> {
                let dst_dir = resolve_allowed_target_path_with_roots(
                    &coord_plan,
                    dst_path_raw.trim(),
                    &allowed_roots,
                )?;
                std::fs::create_dir_all(&dst_dir)?;

                let mut dir_summaries: Vec<(String, usize)> = Vec::new();
                let mut jobs: Vec<PendingFmDownload> = Vec::new();
                let mut plan_failed = missing_count;
                let mut plan_errors: Vec<String> = Vec::new();

                for (node, sub) in fetched_items {
                    if node.is_dir {
                        let folder_seg = Database::sanitize_drive_segment(&node.name);
                        let folder_dst =
                            match safe_join_under_root(&dst_dir, &folder_seg).and_then(|p| {
                                resolve_allowed_target_path_with_roots(
                                    &coord_plan,
                                    &p.to_string_lossy(),
                                    &allowed_roots,
                                )
                            }) {
                                Ok(p) => p,
                                Err(e) => {
                                    tracing::warn!(
                                        node_id = %node.id,
                                        name = %node.name,
                                        error = %e,
                                        "Skipping unsafe folder path during transfer_items"
                                    );
                                    plan_failed += 1;
                                    plan_errors
                                        .push(format!("跳过不安全目录路径 '{}': {}", node.name, e));
                                    continue;
                                }
                            };
                        std::fs::create_dir_all(&folder_dst)?;
                        let d_idx = dir_summaries.len();
                        dir_summaries.push((node.name.clone(), 0));
                        let mut added = 0usize;
                        for (child, rel) in sub {
                            if child.is_dir {
                                continue;
                            }
                            if added >= 200 {
                                plan_errors.push("单次目录下载上限 200 个文件，已截断".into());
                                break;
                            }
                            let target =
                                match safe_join_under_root(&folder_dst, &rel).and_then(|p| {
                                    resolve_allowed_target_path_with_roots(
                                        &coord_plan,
                                        &p.to_string_lossy(),
                                        &allowed_roots,
                                    )
                                }) {
                                    Ok(p) => p,
                                    Err(e) => {
                                        tracing::warn!(
                                            node_id = %child.id,
                                            rel = %rel,
                                            error = %e,
                                            "Skipping unsafe child path during transfer_items"
                                        );
                                        plan_failed += 1;
                                        plan_errors
                                            .push(format!("跳过不安全文件路径 '{}': {}", rel, e));
                                        continue;
                                    }
                                };
                            if let Some(p) = target.parent() {
                                let _ = std::fs::create_dir_all(p);
                            }
                            jobs.push(PendingFmDownload {
                                file_id: child.id,
                                name: child.name,
                                size: child.size,
                                target,
                                dir_idx: Some(d_idx),
                            });
                            added += 1;
                        }
                    } else {
                        let file_seg = Database::sanitize_drive_segment(&node.name);
                        let target = match safe_join_under_root(&dst_dir, &file_seg).and_then(|p| {
                            resolve_allowed_target_path_with_roots(
                                &coord_plan,
                                &p.to_string_lossy(),
                                &allowed_roots,
                            )
                        }) {
                            Ok(p) => p,
                            Err(e) => {
                                tracing::warn!(
                                    node_id = %node.id,
                                    name = %node.name,
                                    error = %e,
                                    "Skipping unsafe file path during transfer_items"
                                );
                                plan_failed += 1;
                                plan_errors
                                    .push(format!("跳过不安全文件路径 '{}': {}", node.name, e));
                                continue;
                            }
                        };
                        jobs.push(PendingFmDownload {
                            file_id: node.id,
                            name: node.name,
                            size: node.size,
                            target,
                            dir_idx: None,
                        });
                    }
                }
                Ok((dir_summaries, jobs, plan_failed, plan_errors))
            })
            .await
            .map_err(|e| anyhow!("下载目标准备任务异常: {}", e))??;

        out.failed += plan_failed;
        out.errors.extend(plan_errors);

        if !jobs.is_empty() {
            // Keep large-file batches (any file > 20 MB) gentle at <= 4 streams to avoid bandwidth saturation
            let has_large = jobs.iter().any(|j| j.size > 20 * 1024 * 1024);
            let eff_streams = if has_large {
                base_dl_streams.min(4)
            } else {
                base_dl_streams
            }
            .min(jobs.len())
            .max(1);
            let sem = Arc::new(Semaphore::new(eff_streams));
            let mut handles = Vec::with_capacity(jobs.len());
            for job in jobs {
                let permit = sem.clone().acquire_owned().await?;
                let coord_c = coord.clone();
                let drv_c = src_drive.clone();
                let acc_c = src_acc.clone();
                handles.push(tokio::spawn(async move {
                    let _permit = permit;
                    match coord_c
                        .download_cloud_file_to_path(&drv_c, &acc_c, &job.file_id, &job.target)
                        .await
                    {
                        Ok(_) => Ok((job.name, job.dir_idx)),
                        Err(e) => Err((job.name, job.dir_idx, e.to_string())),
                    }
                }));
            }
            for h in handles {
                match h.await {
                    Ok(Ok((name, Some(d_idx)))) => {
                        if let Some(entry) = dir_summaries.get_mut(d_idx) {
                            entry.1 += 1;
                        }
                        let _ = name;
                    }
                    Ok(Ok((name, None))) => {
                        out.succeeded += 1;
                        out.messages.push(format!("已下载 {}", name));
                    }
                    Ok(Err((name, Some(_), err))) => {
                        out.errors.push(format!("下载 '{}' 失败: {}", name, err));
                    }
                    Ok(Err((name, None, err))) => {
                        out.failed += 1;
                        out.errors.push(format!("下载 '{}' 失败: {}", name, err));
                    }
                    Err(e) => {
                        out.failed += 1;
                        out.errors.push(format!("下载任务异常: {}", e));
                    }
                }
            }
        }
        for (dname, cnt) in dir_summaries {
            out.succeeded += 1;
            out.messages
                .push(format!("已下载目录 {} ({} 文件)", dname, cnt));
        }
        return Ok(out);
    }

    // Case 4: Local -> GDrive (Stream-concurrent Resumable Upload via writable carrier)
    if req.src_medium == "local" && req.dst_medium == "gdrive" {
        let dst_drive_id_q = req.dst_drive_id.trim().to_string();
        let (dst_drive, dst_acc) = coord
            .db
            .run_blocking(move |db| {
                let dst_drive = db
                    .get_drive(&dst_drive_id_q)?
                    .ok_or_else(|| anyhow!("目标网盘不存在"))?;
                let dst_acc = db
                    .get_account(&dst_drive.account_id)?
                    .ok_or_else(|| anyhow!("未找到目标网盘账号"))?;
                Ok((dst_drive, dst_acc))
            })
            .await?;
        let (w_accts, w_pkey, w_strat, w_cd) =
            resolve_drive_writable_pool_or_err(coord, &dst_drive, &dst_acc, false, "上传文件")
                .await?;
        let dst_fid = if req.dst_folder_id.trim().is_empty() {
            dst_drive.drive_id.clone()
        } else {
            req.dst_folder_id.trim().to_string()
        };
        let allowed_roots = collect_allowed_local_roots(coord).await?;
        let coord_plan = coord.clone();
        let item_ids = req.item_ids.clone();
        let (upload_jobs, plan_failed, plan_errors) =
            tokio::task::spawn_blocking(move || -> Result<_> {
                let mut upload_jobs: Vec<(PathBuf, String)> = Vec::new();
                let mut plan_failed = 0usize;
                let mut plan_errors: Vec<String> = Vec::new();
                for raw in &item_ids {
                    let src = resolve_allowed_existing_path_with_roots(
                        &coord_plan,
                        raw.trim(),
                        &allowed_roots,
                    )?;
                    if src.is_dir() {
                        plan_failed += 1;
                        plan_errors.push(format!(
                            "暂仅支持上传单个或多个文件（跳过目录 '{}'）",
                            src.display()
                        ));
                        continue;
                    }
                    let fname = src
                        .file_name()
                        .map(|n| n.to_string_lossy().to_string())
                        .unwrap_or_else(|| "file".into());
                    upload_jobs.push((src, fname));
                }
                Ok((upload_jobs, plan_failed, plan_errors))
            })
            .await
            .map_err(|e| anyhow!("上传路径校验任务异常: {}", e))??;

        out.failed += plan_failed;
        out.errors.extend(plan_errors);

        let mut hints = Vec::new();
        if !upload_jobs.is_empty() {
            let eff_streams = crate::gdrive::auto_cloud_write_streams(w_accts.len(), 0)
                .min(upload_jobs.len())
                .max(1);
            let sem = Arc::new(Semaphore::new(eff_streams));
            let w_accts = Arc::new(w_accts);
            let mut handles = Vec::with_capacity(upload_jobs.len());
            for (src, fname) in upload_jobs {
                let permit = sem.clone().acquire_owned().await?;
                let hub = coord.gdrive.clone();
                let db = coord.db.clone();
                let accts = w_accts.clone();
                let pkey = w_pkey.clone();
                let did = dst_drive.drive_id.clone();
                let pfid = dst_fid.clone();
                handles.push(tokio::spawn(async move {
                    let _permit = permit;
                    match hub
                        .upload_file_resumable_pooled(
                            &accts, &pkey, w_strat, w_cd, &did, &pfid, None, &fname, &src,
                        )
                        .await
                    {
                        Ok(uploaded) => {
                            let np = db
                                .run_blocking_write(move |db| {
                                    let _ =
                                        db.record_self_upload(&uploaded.id, &uploaded.md5_checksum);
                                    let _ = db.upsert_node(&uploaded);
                                    Ok(db.resolve_node_path(&uploaded.id).ok().flatten())
                                })
                                .await
                                .ok()
                                .flatten();
                            if is_move {
                                let _ = tokio::fs::remove_file(&src).await;
                            }
                            Ok((fname, np))
                        }
                        Err(e) => Err(format!("上传 '{}' 失败: {}", fname, e)),
                    }
                }));
            }
            for h in handles {
                match h.await {
                    Ok(Ok((fname, np))) => {
                        if let Some(p) = np {
                            hints.push(RcloneRefreshHint {
                                path: p,
                                is_dir: false,
                                is_deleted: false,
                            });
                        }
                        out.succeeded += 1;
                        out.messages.push(format!("已上传 {}", fname));
                    }
                    Ok(Err(e)) => {
                        out.failed += 1;
                        out.errors.push(e);
                    }
                    Err(e) => {
                        out.failed += 1;
                        out.errors.push(format!("上传任务异常: {}", e));
                    }
                }
            }
        }
        let _ = coord.db.refresh_drive_node_count(&dst_drive.drive_id).await;
        notify_rclone_paths(coord, hints).await;
        return Ok(out);
    }

    bail!("不支持的跨介质传输组合")
}

async fn copy_cloud_folder_recursive(
    coord: &SyncCoordinator,
    dst_drive: &DriveRecord,
    dst_acc: &GoogleAccount,
    src_folder: &CloudNode,
    dst_parent_id: &str,
) -> Result<(usize, CloudNode)> {
    use futures::stream::{self, StreamExt};

    let (w_accts, w_pkey, w_strat, w_cd) = coord
        .resolve_drive_write_pool(dst_drive, dst_acc, None, false)
        .await;
    if w_accts.is_empty() {
        bail!("目标网盘无可用可写账号（主账号已开启只读保护且号池无可用可写账号），无法复制目录");
    }
    let dst_drive_id = dst_drive.drive_id.as_str();

    let sub = coord
        .db
        .list_subtree_files_with_rel_path(&src_folder.drive_id, &src_folder.id)
        .await?;
    let mut dirs: Vec<CloudNode> = Vec::new();
    let mut files: Vec<CloudNode> = Vec::new();
    for (n, _) in sub {
        if n.is_dir {
            dirs.push(n);
        } else {
            files.push(n);
        }
    }

    // For cross-drive copies, filter file-copy candidates by cached source-drive read roles
    // (allowing unprobed accounts or transient probe errors, blocking definitive !can_read roles).
    let file_copy_accts: Vec<GoogleAccount> = if src_folder.drive_id != dst_drive.drive_id {
        let src_role_map = coord
            .db
            .list_account_drive_roles_for_drive(&src_folder.drive_id)
            .await
            .unwrap_or_default();
        w_accts
            .iter()
            .filter(|acc| match src_role_map.get(&acc.id) {
                Some(r) if r.role != "error" => r.can_read,
                _ => true,
            })
            .cloned()
            .collect()
    } else {
        w_accts.clone()
    };

    if !files.is_empty() && file_copy_accts.is_empty() {
        bail!(
            "目标网盘写号池中无可用账号具备源网盘 ({}) 读取权限，无法跨盘复制文件",
            src_folder.drive_id
        );
    }

    let max_streams = crate::gdrive::auto_cloud_write_streams(w_accts.len(), 0).max(1);

    let new_root = coord
        .gdrive
        .create_folder_pooled(
            &w_accts,
            &w_pkey,
            w_strat,
            w_cd,
            dst_drive_id,
            dst_parent_id,
            &src_folder.name,
        )
        .await?;
    coord.db.upsert_node(&new_root).await?;

    let mut id_map: HashMap<String, String> = HashMap::new();
    id_map.insert(src_folder.id.clone(), new_root.id.clone());

    let mut copied = 1usize;
    // Create dirs top-down, parallelizing sibling folders within each level while preserving
    // parent-before-child ordering and safely updating SQLite + id_map on the driver task.
    let mut remaining_dirs = dirs;
    for _ in 0..32 {
        if remaining_dirs.is_empty() {
            break;
        }
        let mut ready: Vec<(CloudNode, String)> = Vec::new();
        let mut next_round: Vec<CloudNode> = Vec::new();
        for d in remaining_dirs {
            if let Some(mapped_parent) = id_map.get(&d.parent_id).cloned() {
                ready.push((d, mapped_parent));
            } else {
                next_round.push(d);
            }
        }
        remaining_dirs = next_round;
        if ready.is_empty() {
            break;
        }

        let level_concurrency = max_streams.min(ready.len()).max(1);
        let w_accts_ref = &w_accts;
        let w_pkey_ref = w_pkey.as_str();
        let mut level_stream = stream::iter(ready)
            .map(|(d, mapped_parent)| async move {
                let created = coord
                    .gdrive
                    .create_folder_pooled(
                        w_accts_ref,
                        w_pkey_ref,
                        w_strat,
                        w_cd,
                        dst_drive_id,
                        &mapped_parent,
                        &d.name,
                    )
                    .await?;
                Ok::<(String, CloudNode), anyhow::Error>((d.id, created))
            })
            .buffer_unordered(level_concurrency);

        let mut first_err: Option<anyhow::Error> = None;
        while let Some(res) = level_stream.next().await {
            match res {
                Ok((src_id, created)) => {
                    if let Err(e) = coord.db.upsert_node(&created).await {
                        if first_err.is_none() {
                            first_err = Some(e);
                        }
                    } else {
                        id_map.insert(src_id, created.id);
                        copied += 1;
                    }
                }
                Err(e) => {
                    if first_err.is_none() {
                        first_err = Some(e);
                    }
                }
            }
        }
        if let Some(err) = first_err {
            return Err(err);
        }
    }

    let file_jobs: Vec<(CloudNode, String)> = files
        .into_iter()
        .take(300)
        .filter_map(|f| {
            id_map
                .get(&f.parent_id)
                .cloned()
                .map(|mapped_parent| (f, mapped_parent))
        })
        .collect();

    if !file_jobs.is_empty() {
        let file_max_streams =
            crate::gdrive::auto_cloud_write_streams(file_copy_accts.len(), 0).max(1);
        let file_concurrency = file_max_streams.min(file_jobs.len()).max(1);
        let file_accts_ref = &file_copy_accts;
        let w_pkey_ref = w_pkey.as_str();
        let mut file_stream = stream::iter(file_jobs)
            .map(|(f, mapped_parent)| async move {
                coord
                    .gdrive
                    .copy_file_pooled(
                        file_accts_ref,
                        w_pkey_ref,
                        w_strat,
                        w_cd,
                        dst_drive_id,
                        &f.id,
                        &mapped_parent,
                        Some(&f.name),
                    )
                    .await
            })
            .buffer_unordered(file_concurrency);

        let mut first_err: Option<anyhow::Error> = None;
        while let Some(res) = file_stream.next().await {
            match res {
                Ok(cf) => {
                    if let Err(e) = coord.db.upsert_node(&cf).await {
                        if first_err.is_none() {
                            first_err = Some(e);
                        }
                    } else {
                        copied += 1;
                    }
                }
                Err(e) => {
                    if first_err.is_none() {
                        first_err = Some(e);
                    }
                }
            }
        }
        if let Some(err) = first_err {
            return Err(err);
        }
    }

    Ok((copied, new_root))
}

#[cfg(test)]
mod tests {
    use super::super::*;
    use super::*;
    use crate::db::Database;

    #[tokio::test]
    async fn test_local_transfer_items_rejects_collisions_without_overwriting() {
        let tmp = tempfile::tempdir().unwrap();
        let data_dir = tmp.path().join("data");
        let root = tmp.path().join("media");
        let src_dir = root.join("src");
        let dst_dir = root.join("dst");
        std::fs::create_dir_all(&data_dir).unwrap();
        std::fs::create_dir_all(&src_dir).unwrap();
        std::fs::create_dir_all(&dst_dir).unwrap();

        let src_file = src_dir.join("ep01.mkv");
        let dst_file = dst_dir.join("ep01.mkv");
        std::fs::write(&src_file, "NEW_CONTENT").unwrap();
        std::fs::write(&dst_file, "ORIGINAL_CONTENT").unwrap();

        let db = Database::open(&data_dir.join("collision.db")).unwrap();
        let mut cfg = db.load_config().unwrap();
        cfg.file_manager_roots.push(FileManagerRoot {
            id: "r-media".into(),
            name: "Media".into(),
            path: root.to_string_lossy().to_string(),
        });
        db.save_config(&cfg).await.unwrap();
        let gdrive = crate::gdrive::GoogleDriveHub::new("", 4.0).unwrap();
        let dispatcher = crate::integrations::IntegrationDispatcher::new().unwrap();
        let coord = SyncCoordinator::new(db, gdrive, dispatcher);

        let req = FmTransferReq {
            src_medium: "local".into(),
            src_drive_id: String::new(),
            item_ids: vec![src_file.to_string_lossy().to_string()],
            dst_medium: "local".into(),
            dst_drive_id: String::new(),
            dst_folder_id: String::new(),
            dst_path: dst_dir.to_string_lossy().to_string(),
            delete_source: false,
        };

        // Copy collision must fail and preserve both files
        let copy_res = transfer_items(&coord, &req, false).await.unwrap();
        assert_eq!(copy_res.succeeded, 0);
        assert_eq!(copy_res.failed, 1);
        assert_eq!(
            std::fs::read_to_string(&dst_file).unwrap(),
            "ORIGINAL_CONTENT"
        );
        assert_eq!(std::fs::read_to_string(&src_file).unwrap(), "NEW_CONTENT");

        // Move collision must fail and preserve both files
        let move_res = transfer_items(&coord, &req, true).await.unwrap();
        assert_eq!(move_res.succeeded, 0);
        assert_eq!(move_res.failed, 1);
        assert_eq!(
            std::fs::read_to_string(&dst_file).unwrap(),
            "ORIGINAL_CONTENT"
        );
        assert_eq!(std::fs::read_to_string(&src_file).unwrap(), "NEW_CONTENT");

        // Broken symlink at destination must also be treated as a collision (via symlink_metadata)
        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            let src_link_test = src_dir.join("broken_target.mkv");
            std::fs::write(&src_link_test, "SRC_DATA").unwrap();
            let dst_broken_link = dst_dir.join("broken_target.mkv");
            symlink(root.join("nonexistent_file.mkv"), &dst_broken_link).unwrap();

            let req_link = FmTransferReq {
                item_ids: vec![src_link_test.to_string_lossy().to_string()],
                ..req.clone()
            };
            let res_link = transfer_items(&coord, &req_link, false).await;
            assert!(
                res_link.is_err(),
                "transfer_items must reject broken symlink at destination"
            );
            assert!(std::fs::symlink_metadata(&dst_broken_link)
                .unwrap()
                .file_type()
                .is_symlink());
        }
    }

    #[tokio::test]
    async fn test_cloud_write_paths_enforce_read_only_lock_and_writable_pool() {
        let tmp = tempfile::tempdir().unwrap();
        let data_dir = tmp.path().join("data");
        let root = tmp.path().join("media");
        std::fs::create_dir_all(&data_dir).unwrap();
        std::fs::create_dir_all(&root).unwrap();
        let local_file = root.join("upload.nfo");
        std::fs::write(&local_file, "<movie/>").unwrap();

        let db = Database::open(&data_dir.join("ro_lock.db")).unwrap();
        let mut cfg = db.load_config().unwrap();
        cfg.file_manager_roots.push(FileManagerRoot {
            id: "r-media".into(),
            name: "Media".into(),
            path: root.to_string_lossy().to_string(),
        });
        db.save_config(&cfg).await.unwrap();

        let ro_acc = GoogleAccount {
            id: "acc-ro".into(),
            name: "ReadOnly".into(),
            email: "ro@local".into(),
            auth_type: GoogleAuthType::OAuth,
            client_id: "cid".into(),
            client_secret: "csec".into(),
            refresh_token: "rt".into(),
            sa_private_key: String::new(),
            sa_project_id: String::new(),
            sa_token_uri: String::new(),
            oauth_scopes: String::new(),
            qps_limit: None,
            enabled: true,
            read_only_lock: true,
            created_at: chrono::Utc::now(),
        };
        let rw_acc = GoogleAccount {
            id: "acc-rw".into(),
            name: "Writable".into(),
            email: "rw@local".into(),
            read_only_lock: false,
            ..ro_acc.clone()
        };
        db.upsert_account(&ro_acc).await.unwrap();
        db.upsert_account(&rw_acc).await.unwrap();

        let ro_drive = DriveRecord {
            drive_id: "drv-ro".into(),
            account_id: "acc-ro".into(),
            watch_account_id: String::new(),
            pool_id: String::new(),
            pull_concurrency_mode: "auto".into(),
            pull_concurrency: 0,
            pull_stream_cap: 0,
            pull_calibrated_at: None,
            drive_name: "LockedDrive".into(),
            remark: String::new(),
            is_team_drive: true,
            start_page_token: "1".into(),
            watch_channel_id: String::new(),
            watch_resource_id: String::new(),
            watch_expiration: None,
            total_nodes: 1,
            last_full_sync_at: None,
            last_inc_sync_at: None,
        };
        let rw_drive = DriveRecord {
            drive_id: "drv-rw".into(),
            account_id: "acc-rw".into(),
            drive_name: "WritableDrive".into(),
            ..ro_drive.clone()
        };
        db.upsert_drive(&ro_drive).await.unwrap();
        db.upsert_drive(&rw_drive).await.unwrap();

        let node = CloudNode {
            id: "node-1".into(),
            drive_id: "drv-ro".into(),
            parent_id: "drv-ro".into(),
            name: "movie.nfo".into(),
            mime_type: "text/plain".into(),
            is_dir: false,
            size: 16,
            md5_checksum: String::new(),
            modified_time: 1000,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
            trashed: false,
        };
        db.replace_drive_tree(&ro_drive, &[node]).await.unwrap();

        let gdrive = crate::gdrive::GoogleDriveHub::new("", 4.0).unwrap();
        let dispatcher = crate::integrations::IntegrationDispatcher::new().unwrap();
        let coord = SyncCoordinator::new(db.clone(), gdrive, dispatcher);

        // 1) Cloud mkdir
        let err = mkdir(
            &coord,
            &FmMkdirReq {
                medium: "gdrive".into(),
                drive_id: "drv-ro".into(),
                parent_id: "drv-ro".into(),
                parent_path: String::new(),
                name: "NewDir".into(),
            },
        )
        .await
        .unwrap_err();
        assert!(is_access_denied_error(&err.to_string()), "mkdir: {}", err);

        // 2) Cloud rename_item
        let err = rename_item(
            &coord,
            &FmRenameReq {
                medium: "gdrive".into(),
                drive_id: "drv-ro".into(),
                item_id: "node-1".into(),
                new_name: "renamed.nfo".into(),
            },
        )
        .await
        .unwrap_err();
        assert!(is_access_denied_error(&err.to_string()), "rename: {}", err);

        // 3) Cloud execute_batch_rename
        let err = execute_batch_rename(
            &coord,
            &FmBatchRenameExecuteReq {
                medium: "gdrive".into(),
                drive_id: "drv-ro".into(),
                items: vec![FmBatchRenamePreviewRow {
                    id: "node-1".into(),
                    old_name: "movie.nfo".into(),
                    new_name: "movie2.nfo".into(),
                    changed: true,
                    conflict: None,
                }],
            },
        )
        .await
        .unwrap_err();
        assert!(
            is_access_denied_error(&err.to_string()),
            "batch_rename: {}",
            err
        );

        // 4) Cloud delete_items
        let err = delete_items(
            &coord,
            &FmDeleteReq {
                medium: "gdrive".into(),
                drive_id: "drv-ro".into(),
                item_ids: vec!["node-1".into()],
            },
        )
        .await
        .unwrap_err();
        assert!(is_access_denied_error(&err.to_string()), "delete: {}", err);

        // 5) GDrive -> GDrive copy & move (to locked drive)
        let g2g_req = FmTransferReq {
            src_medium: "gdrive".into(),
            src_drive_id: "drv-ro".into(),
            item_ids: vec!["node-1".into()],
            dst_medium: "gdrive".into(),
            dst_drive_id: "drv-ro".into(),
            dst_folder_id: "drv-ro".into(),
            dst_path: String::new(),
            delete_source: false,
        };
        let err = transfer_items(&coord, &g2g_req, false).await.unwrap_err();
        assert!(
            is_access_denied_error(&err.to_string()),
            "g2g copy: {}",
            err
        );
        let err = transfer_items(&coord, &g2g_req, true).await.unwrap_err();
        assert!(
            is_access_denied_error(&err.to_string()),
            "g2g move: {}",
            err
        );

        // 6) Cross-drive move from locked source drive to writable destination drive
        let cross_move_req = FmTransferReq {
            dst_drive_id: "drv-rw".into(),
            dst_folder_id: "drv-rw".into(),
            ..g2g_req.clone()
        };
        let err = transfer_items(&coord, &cross_move_req, true)
            .await
            .unwrap_err();
        assert!(
            is_access_denied_error(&err.to_string()),
            "cross-drive move from locked source: {}",
            err
        );

        // 6b) Cross-drive move/delete_source with empty src_drive_id must be rejected
        let empty_src_req = FmTransferReq {
            src_drive_id: String::new(),
            dst_drive_id: "drv-rw".into(),
            dst_folder_id: "drv-rw".into(),
            delete_source: true,
            ..g2g_req.clone()
        };
        let err = transfer_items(&coord, &empty_src_req, true)
            .await
            .unwrap_err();
        assert!(
            is_access_denied_error(&err.to_string()),
            "empty src_drive_id move must be rejected: {}",
            err
        );
        let err = transfer_items(&coord, &empty_src_req, false)
            .await
            .unwrap_err();
        assert!(
            is_access_denied_error(&err.to_string()),
            "empty src_drive_id delete_source must be rejected: {}",
            err
        );

        // 6c) Spoofed src_drive_id="drv-rw" targeting node-1 (owned by drv-ro) must be rejected
        let spoofed_src_req = FmTransferReq {
            src_drive_id: "drv-rw".into(),
            dst_drive_id: "drv-rw".into(),
            dst_folder_id: "drv-rw".into(),
            delete_source: true,
            ..g2g_req.clone()
        };
        let err = transfer_items(&coord, &spoofed_src_req, true)
            .await
            .unwrap_err();
        assert!(
            is_access_denied_error(&err.to_string()),
            "spoofed src_drive_id move must be rejected: {}",
            err
        );
        let err = transfer_items(&coord, &spoofed_src_req, false)
            .await
            .unwrap_err();
        assert!(
            is_access_denied_error(&err.to_string()),
            "spoofed src_drive_id delete_source must be rejected: {}",
            err
        );

        // 7) Cloud save_file_content
        let err = save_file_content(
            &coord,
            &FmSaveContentReq {
                medium: "gdrive".into(),
                drive_id: "drv-ro".into(),
                item_id: "node-1".into(),
                content: "edited".into(),
            },
        )
        .await
        .unwrap_err();
        assert!(
            is_access_denied_error(&err.to_string()),
            "save_content: {}",
            err
        );

        // 8) Local -> GDrive upload to locked drive
        let err = transfer_items(
            &coord,
            &FmTransferReq {
                src_medium: "local".into(),
                src_drive_id: String::new(),
                item_ids: vec![local_file.to_string_lossy().to_string()],
                dst_medium: "gdrive".into(),
                dst_drive_id: "drv-ro".into(),
                dst_folder_id: "drv-ro".into(),
                dst_path: String::new(),
                delete_source: false,
            },
            false,
        )
        .await
        .unwrap_err();
        assert!(
            is_access_denied_error(&err.to_string()),
            "local->gdrive: {}",
            err
        );

        // 9) Binding a pool with a writable account allows resolve_drive_writable_pool_or_err to succeed
        db.upsert_pool(&AccountPool {
            id: "pool-rw".into(),
            name: "WritablePool".into(),
            description: String::new(),
            strategy: PoolScheduleStrategy::LeastInflight,
            max_concurrency: 4,
            cooldown_base_secs: 15,
            account_ids: vec!["acc-ro".into(), "acc-rw".into()],
            created_at: chrono::Utc::now(),
        })
        .await
        .unwrap();
        let mut pooled_drive = ro_drive.clone();
        pooled_drive.pool_id = "pool-rw".into();
        let (accts, _, _, _) =
            resolve_drive_writable_pool_or_err(&coord, &pooled_drive, &ro_acc, true, "test")
                .await
                .unwrap();
        assert_eq!(accts.len(), 1);
        assert_eq!(accts[0].id, "acc-rw");
    }

    #[tokio::test]
    async fn test_local_filemanager_async_ops_offloaded_end_to_end() {
        let tmp = tempfile::tempdir().unwrap();
        let data_dir = tmp.path().join("data");
        let root_dir = tmp.path().join("media");
        std::fs::create_dir_all(&data_dir).unwrap();
        std::fs::create_dir_all(&root_dir).unwrap();

        let db = crate::db::Database::open(&data_dir.join("strmflow.db")).unwrap();
        let mut cfg = db.load_config().unwrap();
        cfg.file_manager_roots.push(FileManagerRoot {
            id: "r1".into(),
            name: "Media".into(),
            path: root_dir.to_string_lossy().to_string(),
        });
        db.save_config(&cfg).await.unwrap();
        let coord = SyncCoordinator::new(
            db,
            crate::gdrive::GoogleDriveHub::new("", 4.0).unwrap(),
            crate::integrations::IntegrationDispatcher::new().unwrap(),
        );

        // 1. mkdir
        let sub = mkdir(
            &coord,
            &FmMkdirReq {
                medium: "local".into(),
                drive_id: String::new(),
                parent_id: String::new(),
                parent_path: root_dir.to_string_lossy().to_string(),
                name: "sub".into(),
            },
        )
        .await
        .unwrap();
        assert!(sub.is_dir);

        // 2. save_file_content
        let note_path = root_dir.join("note.txt");
        save_file_content(
            &coord,
            &FmSaveContentReq {
                medium: "local".into(),
                drive_id: String::new(),
                item_id: note_path.to_string_lossy().to_string(),
                content: "hello async world".into(),
            },
        )
        .await
        .unwrap();
        assert_eq!(
            std::fs::read_to_string(&note_path).unwrap(),
            "hello async world"
        );

        // 3. list_directory
        let listed = list_directory(
            &coord,
            &FmListQuery {
                medium: "local".into(),
                drive_id: String::new(),
                folder_id: String::new(),
                path: root_dir.to_string_lossy().to_string(),
                live: false,
            },
        )
        .await
        .unwrap();
        assert_eq!(listed.entries.len(), 2);

        // 4. rename_item
        rename_item(
            &coord,
            &FmRenameReq {
                medium: "local".into(),
                drive_id: String::new(),
                item_id: note_path.to_string_lossy().to_string(),
                new_name: "renamed.txt".into(),
            },
        )
        .await
        .unwrap();
        let renamed_path = root_dir.join("renamed.txt");
        assert!(renamed_path.exists());

        // 5. transfer_items (local copy into sub/)
        let copy_res = transfer_items(
            &coord,
            &FmTransferReq {
                src_medium: "local".into(),
                src_drive_id: String::new(),
                item_ids: vec![renamed_path.to_string_lossy().to_string()],
                dst_medium: "local".into(),
                dst_drive_id: String::new(),
                dst_folder_id: String::new(),
                dst_path: root_dir.join("sub").to_string_lossy().to_string(),
                delete_source: false,
            },
            false,
        )
        .await
        .unwrap();
        assert_eq!(copy_res.succeeded, 1);
        assert!(root_dir.join("sub").join("renamed.txt").exists());

        // 6. delete_items
        let del_res = delete_items(
            &coord,
            &FmDeleteReq {
                medium: "local".into(),
                drive_id: String::new(),
                item_ids: vec![
                    renamed_path.to_string_lossy().to_string(),
                    root_dir.join("sub").to_string_lossy().to_string(),
                ],
            },
        )
        .await
        .unwrap();
        assert_eq!(del_res.succeeded, 2);
        assert!(!renamed_path.exists());
        assert!(!root_dir.join("sub").exists());
    }

    #[tokio::test]
    async fn test_copy_cloud_folder_recursive_pooled_level_parallel_and_bounded() {
        use axum::{
            extract::Path as AxumPath,
            http::{HeaderMap, StatusCode},
            routing::post,
            Json, Router,
        };
        use parking_lot::Mutex;
        use std::collections::HashSet;
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::time::{Duration, Instant};

        let tmp = tempfile::tempdir().unwrap();
        let db = crate::db::Database::open(&tmp.path().join("fm_pool_copy.db")).unwrap();

        let make_acc = |id: &str, read_only: bool| GoogleAccount {
            id: id.into(),
            name: id.into(),
            email: format!("{}@example.com", id),
            auth_type: GoogleAuthType::OAuth,
            client_id: "cid".into(),
            client_secret: "csec".into(),
            refresh_token: "rt".into(),
            sa_private_key: String::new(),
            sa_project_id: String::new(),
            sa_token_uri: String::new(),
            oauth_scopes: String::new(),
            qps_limit: Some(200.0),
            enabled: true,
            read_only_lock: read_only,
            created_at: chrono::Utc::now(),
        };

        let acc_primary = make_acc("acc_primary", true); // read-only primary; pool accounts should be used
        let acc_w1 = make_acc("acc_w1", false);
        let acc_w2 = make_acc("acc_w2", false);
        db.upsert_account(&acc_primary).await.unwrap();
        db.upsert_account(&acc_w1).await.unwrap();
        db.upsert_account(&acc_w2).await.unwrap();

        let pool = AccountPool {
            id: "pool_copy_w".into(),
            name: "CopyWritePool".into(),
            description: String::new(),
            account_ids: vec![acc_w1.id.clone(), acc_w2.id.clone()],
            strategy: PoolScheduleStrategy::LeastInflight,
            max_concurrency: 8,
            cooldown_base_secs: 5,
            created_at: chrono::Utc::now(),
        };
        db.upsert_pool(&pool).await.unwrap();

        let dst_drive = DriveRecord {
            drive_id: "drv_dst".into(),
            drive_name: "DstDrive".into(),
            account_id: acc_primary.id.clone(),
            watch_account_id: String::new(),
            pool_id: pool.id.clone(),
            pull_concurrency_mode: "auto".into(),
            pull_concurrency: 0,
            pull_stream_cap: 0,
            pull_calibrated_at: None,
            remark: String::new(),
            is_team_drive: true,
            start_page_token: "1".into(),
            watch_channel_id: String::new(),
            watch_resource_id: String::new(),
            watch_expiration: None,
            last_full_sync_at: None,
            last_inc_sync_at: None,
            total_nodes: 0,
        };
        db.upsert_drive(&dst_drive).await.unwrap();

        // Seed 3-level source tree in SQLite: root -> 8 level-1 dirs -> 8 level-2 dirs -> 16 files.
        let src_root = CloudNode {
            id: "src_root".into(),
            drive_id: "drv_src".into(),
            parent_id: "drv_src".into(),
            name: "MediaPack".into(),
            is_dir: true,
            size: 0,
            mime_type: "application/vnd.google-apps.folder".into(),
            md5_checksum: String::new(),
            modified_time: 0,
            trashed: false,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
        };
        db.upsert_node(&src_root).await.unwrap();

        for i in 0..8usize {
            let l1_id = format!("src_l1_{}", i);
            db.upsert_node(&CloudNode {
                id: l1_id.clone(),
                drive_id: "drv_src".into(),
                parent_id: src_root.id.clone(),
                name: format!("Show_{}", i),
                is_dir: true,
                size: 0,
                mime_type: "application/vnd.google-apps.folder".into(),
                md5_checksum: String::new(),
                modified_time: 0,
                trashed: false,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
            })
            .await
            .unwrap();

            let l2_id = format!("src_l2_{}", i);
            db.upsert_node(&CloudNode {
                id: l2_id.clone(),
                drive_id: "drv_src".into(),
                parent_id: l1_id,
                name: "Season 1".into(),
                is_dir: true,
                size: 0,
                mime_type: "application/vnd.google-apps.folder".into(),
                md5_checksum: String::new(),
                modified_time: 0,
                trashed: false,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
            })
            .await
            .unwrap();

            for j in 0..2usize {
                db.upsert_node(&CloudNode {
                    id: format!("src_f_{}_{}", i, j),
                    drive_id: "drv_src".into(),
                    parent_id: l2_id.clone(),
                    name: format!("E{:02}.mkv", j + 1),
                    is_dir: false,
                    size: 1024,
                    mime_type: "video/x-matroska".into(),
                    md5_checksum: String::new(),
                    modified_time: 0,
                    trashed: false,
                    shortcut_target_id: String::new(),
                    shortcut_target_mime: String::new(),
                })
                .await
                .unwrap();
            }
        }

        // Mock Google Drive API tracking concurrency, parent-before-child ordering, and account distribution.
        let in_flight = Arc::new(AtomicUsize::new(0));
        let max_in_flight = Arc::new(AtomicUsize::new(0));
        let next_id = Arc::new(AtomicUsize::new(1));
        let created_ids = Arc::new(Mutex::new(HashSet::from(["dst_parent".to_string()])));
        let parent_order_violations = Arc::new(AtomicUsize::new(0));
        let seen_tokens = Arc::new(Mutex::new(HashSet::<String>::new()));

        let app = Router::new()
            .route(
                "/files",
                post({
                    let cur = in_flight.clone();
                    let mx = max_in_flight.clone();
                    let seq = next_id.clone();
                    let known = created_ids.clone();
                    let violations = parent_order_violations.clone();
                    let tokens = seen_tokens.clone();
                    move |headers: HeaderMap, Json(body): Json<serde_json::Value>| {
                        let cur = cur.clone();
                        let mx = mx.clone();
                        let seq = seq.clone();
                        let known = known.clone();
                        let violations = violations.clone();
                        let tokens = tokens.clone();
                        async move {
                            let now = cur.fetch_add(1, Ordering::SeqCst) + 1;
                            mx.fetch_max(now, Ordering::SeqCst);
                            if let Some(auth) = headers
                                .get(axum::http::header::AUTHORIZATION)
                                .and_then(|v| v.to_str().ok())
                            {
                                tokens.lock().insert(auth.to_string());
                            }
                            let parent = body["parents"][0].as_str().unwrap_or("").to_string();
                            if !known.lock().contains(&parent) {
                                violations.fetch_add(1, Ordering::SeqCst);
                            }
                            tokio::time::sleep(Duration::from_millis(45)).await;
                            let id = format!("dst_dir_{}", seq.fetch_add(1, Ordering::SeqCst));
                            known.lock().insert(id.clone());
                            cur.fetch_sub(1, Ordering::SeqCst);
                            (
                                StatusCode::OK,
                                Json(serde_json::json!({
                                    "id": id,
                                    "name": body["name"],
                                    "parents": [parent],
                                    "mimeType": "application/vnd.google-apps.folder",
                                    "size": "0"
                                })),
                            )
                        }
                    }
                }),
            )
            .route(
                "/files/:id/copy",
                post({
                    let cur = in_flight.clone();
                    let mx = max_in_flight.clone();
                    let seq = next_id.clone();
                    let known = created_ids.clone();
                    let violations = parent_order_violations.clone();
                    let tokens = seen_tokens.clone();
                    move |AxumPath(_src_id): AxumPath<String>,
                          headers: HeaderMap,
                          Json(body): Json<serde_json::Value>| {
                        let cur = cur.clone();
                        let mx = mx.clone();
                        let seq = seq.clone();
                        let known = known.clone();
                        let violations = violations.clone();
                        let tokens = tokens.clone();
                        async move {
                            let now = cur.fetch_add(1, Ordering::SeqCst) + 1;
                            mx.fetch_max(now, Ordering::SeqCst);
                            if let Some(auth) = headers
                                .get(axum::http::header::AUTHORIZATION)
                                .and_then(|v| v.to_str().ok())
                            {
                                tokens.lock().insert(auth.to_string());
                            }
                            let parent = body["parents"][0].as_str().unwrap_or("").to_string();
                            if !known.lock().contains(&parent) {
                                violations.fetch_add(1, Ordering::SeqCst);
                            }
                            tokio::time::sleep(Duration::from_millis(45)).await;
                            let id = format!("dst_file_{}", seq.fetch_add(1, Ordering::SeqCst));
                            cur.fetch_sub(1, Ordering::SeqCst);
                            (
                                StatusCode::OK,
                                Json(serde_json::json!({
                                    "id": id,
                                    "name": body["name"],
                                    "parents": [parent],
                                    "mimeType": "video/x-matroska",
                                    "size": "1024"
                                })),
                            )
                        }
                    }
                }),
            );

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let srv_handle = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let gdrive = crate::gdrive::GoogleDriveHub::new("", 200.0).unwrap();
        gdrive.set_test_drive_api_base(format!("http://{}", addr));
        gdrive.seed_test_access_token(&acc_w1.id, "tok_w1");
        gdrive.seed_test_access_token(&acc_w2.id, "tok_w2");
        let dispatcher = crate::integrations::IntegrationDispatcher::new().unwrap();
        let coord = SyncCoordinator::new(db, gdrive, dispatcher);

        let expected_stream_cap = crate::gdrive::auto_cloud_write_streams(2, 0);
        let t0 = Instant::now();
        let (copied, new_root) =
            copy_cloud_folder_recursive(&coord, &dst_drive, &acc_primary, &src_root, "dst_parent")
                .await
                .unwrap();
        let elapsed = t0.elapsed();
        srv_handle.abort();

        assert_eq!(copied, 33, "expected 1 root + 8 L1 + 8 L2 + 16 files = 33");
        assert_eq!(new_root.name, "MediaPack");
        assert_eq!(
            parent_order_violations.load(Ordering::SeqCst),
            0,
            "every folder and file must reference an already-created parent"
        );
        let peak = max_in_flight.load(Ordering::SeqCst);
        assert!(
            peak > 1,
            "expected parallel folder/file writes, peak={}",
            peak
        );
        assert!(
            peak <= expected_stream_cap,
            "peak in-flight {} exceeded auto_cloud_write_streams(2, 0) = {}",
            peak,
            expected_stream_cap
        );
        assert!(
            elapsed < Duration::from_millis(1000),
            "pooled parallel copy should finish much faster than serial (~1.48s), took {:?}",
            elapsed
        );
        {
            let tokens = seen_tokens.lock();
            assert!(
                tokens.contains("Bearer tok_w1") && tokens.contains("Bearer tok_w2"),
                "writes must be distributed across both write-pool accounts, saw: {:?}",
                *tokens
            );
        }

        let persisted = coord
            .db
            .list_subtree_files_with_rel_path(&dst_drive.drive_id, &new_root.id)
            .await
            .unwrap();
        assert_eq!(
            persisted.len(),
            32,
            "expected 32 descendant nodes persisted in SQLite"
        );
    }

    #[tokio::test]
    async fn test_copy_cloud_folder_recursive_respects_read_only_primary_account() {
        let tmp = tempfile::tempdir().unwrap();
        let db = crate::db::Database::open(&tmp.path().join("fm_ro_copy.db")).unwrap();

        let acc_ro = GoogleAccount {
            id: "acc_ro".into(),
            name: "ReadOnlyPrimary".into(),
            email: "ro@example.com".into(),
            auth_type: GoogleAuthType::OAuth,
            client_id: "cid".into(),
            client_secret: "csec".into(),
            refresh_token: "rt".into(),
            sa_private_key: String::new(),
            sa_project_id: String::new(),
            sa_token_uri: String::new(),
            oauth_scopes: String::new(),
            qps_limit: Some(10.0),
            enabled: true,
            read_only_lock: true,
            created_at: chrono::Utc::now(),
        };
        db.upsert_account(&acc_ro).await.unwrap();

        let dst_drive = DriveRecord {
            drive_id: "drv_ro".into(),
            drive_name: "RODrive".into(),
            account_id: acc_ro.id.clone(),
            watch_account_id: String::new(),
            pool_id: String::new(),
            pull_concurrency_mode: "auto".into(),
            pull_concurrency: 0,
            pull_stream_cap: 0,
            pull_calibrated_at: None,
            remark: String::new(),
            is_team_drive: true,
            start_page_token: "1".into(),
            watch_channel_id: String::new(),
            watch_resource_id: String::new(),
            watch_expiration: None,
            last_full_sync_at: None,
            last_inc_sync_at: None,
            total_nodes: 0,
        };
        db.upsert_drive(&dst_drive).await.unwrap();

        let src_root = CloudNode {
            id: "src_root_ro".into(),
            drive_id: "drv_src".into(),
            parent_id: "drv_src".into(),
            name: "Protected".into(),
            is_dir: true,
            size: 0,
            mime_type: "application/vnd.google-apps.folder".into(),
            md5_checksum: String::new(),
            modified_time: 0,
            trashed: false,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
        };

        let coord = SyncCoordinator::new(
            db,
            crate::gdrive::GoogleDriveHub::new("", 10.0).unwrap(),
            crate::integrations::IntegrationDispatcher::new().unwrap(),
        );
        let err = copy_cloud_folder_recursive(&coord, &dst_drive, &acc_ro, &src_root, "dst_parent")
            .await
            .unwrap_err();
        assert!(
            err.to_string().contains("无可用可写账号"),
            "expected read-only protection error, got: {}",
            err
        );
    }

    #[tokio::test]
    async fn test_copy_cloud_folder_recursive_cross_drive_filters_source_read_roles() {
        use axum::{
            extract::Path as AxumPath,
            http::{HeaderMap, StatusCode},
            routing::post,
            Json, Router,
        };
        use parking_lot::Mutex;
        use std::collections::HashSet;
        use std::sync::atomic::{AtomicUsize, Ordering};

        let tmp = tempfile::tempdir().unwrap();
        let db = crate::db::Database::open(&tmp.path().join("fm_xdrive_roles.db")).unwrap();

        let make_acc = |id: &str| GoogleAccount {
            id: id.into(),
            name: id.into(),
            email: format!("{}@example.com", id),
            auth_type: GoogleAuthType::OAuth,
            client_id: "cid".into(),
            client_secret: "csec".into(),
            refresh_token: "rt".into(),
            sa_private_key: String::new(),
            sa_project_id: String::new(),
            sa_token_uri: String::new(),
            oauth_scopes: String::new(),
            qps_limit: Some(200.0),
            enabled: true,
            read_only_lock: false,
            created_at: chrono::Utc::now(),
        };

        let acc_no_src = make_acc("acc_no_src");
        let acc_has_src = make_acc("acc_has_src");
        db.upsert_account(&acc_no_src).await.unwrap();
        db.upsert_account(&acc_has_src).await.unwrap();

        let pool = AccountPool {
            id: "pool_xdrive".into(),
            name: "XDrivePool".into(),
            description: String::new(),
            account_ids: vec![acc_no_src.id.clone(), acc_has_src.id.clone()],
            strategy: PoolScheduleStrategy::RoundRobin,
            max_concurrency: 4,
            cooldown_base_secs: 5,
            created_at: chrono::Utc::now(),
        };
        db.upsert_pool(&pool).await.unwrap();

        let dst_drive = DriveRecord {
            drive_id: "drv_dst".into(),
            drive_name: "DstDrive".into(),
            account_id: acc_no_src.id.clone(),
            watch_account_id: String::new(),
            pool_id: pool.id.clone(),
            pull_concurrency_mode: "auto".into(),
            pull_concurrency: 0,
            pull_stream_cap: 0,
            pull_calibrated_at: None,
            remark: String::new(),
            is_team_drive: true,
            start_page_token: "1".into(),
            watch_channel_id: String::new(),
            watch_resource_id: String::new(),
            watch_expiration: None,
            last_full_sync_at: None,
            last_inc_sync_at: None,
            total_nodes: 0,
        };
        db.upsert_drive(&dst_drive).await.unwrap();

        // acc_no_src cannot read drv_src; acc_has_src can read drv_src.
        db.upsert_account_drive_role(&crate::models::AccountDriveRole {
            account_id: acc_no_src.id.clone(),
            drive_id: "drv_src".into(),
            role: "no_access".into(),
            can_read: false,
            can_upload: false,
            can_trash_move: false,
            error: String::new(),
            checked_at: chrono::Utc::now(),
        })
        .await
        .unwrap();
        db.upsert_account_drive_role(&crate::models::AccountDriveRole {
            account_id: acc_has_src.id.clone(),
            drive_id: "drv_src".into(),
            role: "reader".into(),
            can_read: true,
            can_upload: false,
            can_trash_move: false,
            error: String::new(),
            checked_at: chrono::Utc::now(),
        })
        .await
        .unwrap();

        let src_root = CloudNode {
            id: "src_root".into(),
            drive_id: "drv_src".into(),
            parent_id: "drv_src".into(),
            name: "CrossDriveFolder".into(),
            is_dir: true,
            size: 0,
            mime_type: "application/vnd.google-apps.folder".into(),
            md5_checksum: String::new(),
            modified_time: 0,
            trashed: false,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
        };
        db.upsert_node(&src_root).await.unwrap();
        for i in 0..4usize {
            db.upsert_node(&CloudNode {
                id: format!("src_f_{}", i),
                drive_id: "drv_src".into(),
                parent_id: src_root.id.clone(),
                name: format!("movie_{}.mkv", i),
                is_dir: false,
                size: 512,
                mime_type: "video/x-matroska".into(),
                md5_checksum: String::new(),
                modified_time: 0,
                trashed: false,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
            })
            .await
            .unwrap();
        }

        let copy_tokens = Arc::new(Mutex::new(HashSet::<String>::new()));
        let folder_calls = Arc::new(AtomicUsize::new(0));
        let seq = Arc::new(AtomicUsize::new(1));

        let app = Router::new()
            .route(
                "/files",
                post({
                    let fc = folder_calls.clone();
                    let seq = seq.clone();
                    move |Json(body): Json<serde_json::Value>| {
                        let fc = fc.clone();
                        let seq = seq.clone();
                        async move {
                            fc.fetch_add(1, Ordering::SeqCst);
                            let id = format!("dst_dir_{}", seq.fetch_add(1, Ordering::SeqCst));
                            let parent = body["parents"][0].as_str().unwrap_or("").to_string();
                            (
                                StatusCode::OK,
                                Json(serde_json::json!({
                                    "id": id,
                                    "name": body["name"],
                                    "parents": [parent],
                                    "mimeType": "application/vnd.google-apps.folder",
                                    "size": "0"
                                })),
                            )
                        }
                    }
                }),
            )
            .route(
                "/files/:id/copy",
                post({
                    let tokens = copy_tokens.clone();
                    let seq = seq.clone();
                    move |AxumPath(_src_id): AxumPath<String>,
                          headers: HeaderMap,
                          Json(body): Json<serde_json::Value>| {
                        let tokens = tokens.clone();
                        let seq = seq.clone();
                        async move {
                            let auth = headers
                                .get(axum::http::header::AUTHORIZATION)
                                .and_then(|v| v.to_str().ok())
                                .unwrap_or("")
                                .to_string();
                            tokens.lock().insert(auth.clone());
                            if auth == "Bearer tok_no_src" {
                                return (
                                    StatusCode::NOT_FOUND,
                                    Json(serde_json::json!({"error": {"code": 404, "message": "File not found"}})),
                                );
                            }
                            let id = format!("dst_file_{}", seq.fetch_add(1, Ordering::SeqCst));
                            let parent = body["parents"][0].as_str().unwrap_or("").to_string();
                            (
                                StatusCode::OK,
                                Json(serde_json::json!({
                                    "id": id,
                                    "name": body["name"],
                                    "parents": [parent],
                                    "mimeType": "video/x-matroska",
                                    "size": "512"
                                })),
                            )
                        }
                    }
                }),
            );

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let srv_handle = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let gdrive = crate::gdrive::GoogleDriveHub::new("", 200.0).unwrap();
        gdrive.set_test_drive_api_base(format!("http://{}", addr));
        gdrive.seed_test_access_token(&acc_no_src.id, "tok_no_src");
        gdrive.seed_test_access_token(&acc_has_src.id, "tok_has_src");
        let coord = SyncCoordinator::new(
            db,
            gdrive,
            crate::integrations::IntegrationDispatcher::new().unwrap(),
        );

        let (copied, _) =
            copy_cloud_folder_recursive(&coord, &dst_drive, &acc_no_src, &src_root, "dst_parent")
                .await
                .unwrap();
        assert_eq!(copied, 5, "expected 1 root folder + 4 files copied");
        {
            let tokens = copy_tokens.lock();
            assert!(
                !tokens.contains("Bearer tok_no_src"),
                "account with cached can_read=false on src_drive must not be used for copy_file, saw: {:?}",
                *tokens
            );
            assert!(tokens.contains("Bearer tok_has_src"));
        }

        // Now mark acc_has_src as no_access on drv_src too: copy must bail before creating root folder.
        coord
            .db
            .upsert_account_drive_role(&crate::models::AccountDriveRole {
                account_id: acc_has_src.id.clone(),
                drive_id: "drv_src".into(),
                role: "no_access".into(),
                can_read: false,
                can_upload: false,
                can_trash_move: false,
                error: String::new(),
                checked_at: chrono::Utc::now(),
            })
            .await
            .unwrap();
        let before_folders = folder_calls.load(Ordering::SeqCst);
        let err =
            copy_cloud_folder_recursive(&coord, &dst_drive, &acc_no_src, &src_root, "dst_parent")
                .await
                .unwrap_err();
        srv_handle.abort();
        assert!(
            err.to_string().contains("读取权限"),
            "expected missing source read permission error, got: {}",
            err
        );
        assert_eq!(
            folder_calls.load(Ordering::SeqCst),
            before_folders,
            "must fail fast before creating orphaned destination folder when no account can read src_drive"
        );
    }

    #[tokio::test]
    async fn test_copy_cloud_folder_recursive_403_404_does_not_poison_dst_drive_pool() {
        use axum::{
            extract::Path as AxumPath,
            http::{HeaderMap, StatusCode},
            routing::post,
            Json, Router,
        };
        use std::sync::atomic::{AtomicUsize, Ordering};

        let tmp = tempfile::tempdir().unwrap();
        let db = crate::db::Database::open(&tmp.path().join("fm_no_poison.db")).unwrap();

        let make_acc = |id: &str| GoogleAccount {
            id: id.into(),
            name: id.into(),
            email: format!("{}@example.com", id),
            auth_type: GoogleAuthType::OAuth,
            client_id: "cid".into(),
            client_secret: "csec".into(),
            refresh_token: "rt".into(),
            sa_private_key: String::new(),
            sa_project_id: String::new(),
            sa_token_uri: String::new(),
            oauth_scopes: String::new(),
            qps_limit: Some(200.0),
            enabled: true,
            read_only_lock: false,
            created_at: chrono::Utc::now(),
        };

        let acc_w1 = make_acc("acc_w1");
        let acc_w2 = make_acc("acc_w2");
        db.upsert_account(&acc_w1).await.unwrap();
        db.upsert_account(&acc_w2).await.unwrap();

        let pool = AccountPool {
            id: "pool_no_poison".into(),
            name: "NoPoisonPool".into(),
            description: String::new(),
            account_ids: vec![acc_w1.id.clone(), acc_w2.id.clone()],
            strategy: PoolScheduleStrategy::Failover,
            max_concurrency: 4,
            cooldown_base_secs: 5,
            created_at: chrono::Utc::now(),
        };
        db.upsert_pool(&pool).await.unwrap();

        let dst_drive = DriveRecord {
            drive_id: "drv_dst".into(),
            drive_name: "DstDrive".into(),
            account_id: acc_w1.id.clone(),
            watch_account_id: String::new(),
            pool_id: pool.id.clone(),
            pull_concurrency_mode: "auto".into(),
            pull_concurrency: 0,
            pull_stream_cap: 0,
            pull_calibrated_at: None,
            remark: String::new(),
            is_team_drive: true,
            start_page_token: "1".into(),
            watch_channel_id: String::new(),
            watch_resource_id: String::new(),
            watch_expiration: None,
            last_full_sync_at: None,
            last_inc_sync_at: None,
            total_nodes: 0,
        };
        db.upsert_drive(&dst_drive).await.unwrap();

        let src_root = CloudNode {
            id: "src_root".into(),
            drive_id: "drv_src".into(),
            parent_id: "drv_src".into(),
            name: "PartialCopy".into(),
            is_dir: true,
            size: 0,
            mime_type: "application/vnd.google-apps.folder".into(),
            md5_checksum: String::new(),
            modified_time: 0,
            trashed: false,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
        };
        db.upsert_node(&src_root).await.unwrap();
        // One file fails with 403 on acc_w1 (unreadable cross-drive source) and succeeds on acc_w2;
        // another file returns 404 for all accounts (stale externally deleted source file).
        db.upsert_node(&CloudNode {
            id: "src_f_ok".into(),
            drive_id: "drv_src".into(),
            parent_id: src_root.id.clone(),
            name: "ok.mkv".into(),
            is_dir: false,
            size: 256,
            mime_type: "video/x-matroska".into(),
            md5_checksum: String::new(),
            modified_time: 0,
            trashed: false,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
        })
        .await
        .unwrap();
        db.upsert_node(&CloudNode {
            id: "src_f_stale_404".into(),
            drive_id: "drv_src".into(),
            parent_id: src_root.id.clone(),
            name: "deleted.mkv".into(),
            is_dir: false,
            size: 256,
            mime_type: "video/x-matroska".into(),
            md5_checksum: String::new(),
            modified_time: 0,
            trashed: false,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
        })
        .await
        .unwrap();

        let seq = Arc::new(AtomicUsize::new(1));
        let app = Router::new()
            .route(
                "/files",
                post({
                    let seq = seq.clone();
                    move |Json(body): Json<serde_json::Value>| {
                        let seq = seq.clone();
                        async move {
                            let id = format!("dst_dir_{}", seq.fetch_add(1, Ordering::SeqCst));
                            let parent = body["parents"][0].as_str().unwrap_or("").to_string();
                            (
                                StatusCode::OK,
                                Json(serde_json::json!({
                                    "id": id,
                                    "name": body["name"],
                                    "parents": [parent],
                                    "mimeType": "application/vnd.google-apps.folder",
                                    "size": "0"
                                })),
                            )
                        }
                    }
                }),
            )
            .route(
                "/files/:id/copy",
                post({
                    let seq = seq.clone();
                    move |AxumPath(src_id): AxumPath<String>,
                          headers: HeaderMap,
                          Json(body): Json<serde_json::Value>| {
                        let seq = seq.clone();
                        async move {
                            let auth = headers
                                .get(axum::http::header::AUTHORIZATION)
                                .and_then(|v| v.to_str().ok())
                                .unwrap_or("");
                            if src_id == "src_f_stale_404" {
                                return (
                                    StatusCode::NOT_FOUND,
                                    Json(serde_json::json!({
                                        "error": {"code": 404, "message": "File not found: src_f_stale_404"}
                                    })),
                                );
                            }
                            if auth == "Bearer tok_w1" {
                                return (
                                    StatusCode::FORBIDDEN,
                                    Json(serde_json::json!({
                                        "error": {"code": 403, "message": "insufficientFilePermissions"}
                                    })),
                                );
                            }
                            let id = format!("dst_file_{}", seq.fetch_add(1, Ordering::SeqCst));
                            let parent = body["parents"][0].as_str().unwrap_or("").to_string();
                            (
                                StatusCode::OK,
                                Json(serde_json::json!({
                                    "id": id,
                                    "name": body["name"],
                                    "parents": [parent],
                                    "mimeType": "video/x-matroska",
                                    "size": "256"
                                })),
                            )
                        }
                    }
                }),
            );

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let srv_handle = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let gdrive = crate::gdrive::GoogleDriveHub::new("", 200.0).unwrap();
        gdrive.set_test_drive_api_base(format!("http://{}", addr));
        gdrive.seed_test_access_token(&acc_w1.id, "tok_w1");
        gdrive.seed_test_access_token(&acc_w2.id, "tok_w2");
        let coord = SyncCoordinator::new(
            db,
            gdrive,
            crate::integrations::IntegrationDispatcher::new().unwrap(),
        );

        let err = copy_cloud_folder_recursive(&coord, &dst_drive, &acc_w1, &src_root, "dst_parent")
            .await
            .unwrap_err();
        assert!(
            err.to_string().contains("404"),
            "expected 404 error from stale source file, got: {}",
            err
        );

        // Both healthy dst_drive accounts must NOT have drv_dst in denied_drives.
        let snaps = coord
            .gdrive
            .get_account_health_snapshots(&[acc_w1.clone(), acc_w2.clone()]);
        for snap in &snaps {
            assert!(
                !snap.denied_drives.contains(&dst_drive.drive_id),
                "account {} must NOT be poisoned in denied_drives for {} after copy_file 403/404: {:?}",
                snap.account_id,
                dst_drive.drive_id,
                snap.denied_drives
            );
        }

        // Confirm subsequent write operations on dst_drive still succeed with acc_w1 and acc_w2.
        let follow_up = coord
            .gdrive
            .create_folder_pooled(
                std::slice::from_ref(&acc_w1),
                "write:pool_no_poison",
                PoolScheduleStrategy::Failover,
                5,
                &dst_drive.drive_id,
                "dst_parent",
                "StillWritable",
            )
            .await;
        srv_handle.abort();
        assert!(
            follow_up.is_ok(),
            "acc_w1 must remain usable for dst_drive writes after copy_file 403/404: {:?}",
            follow_up
        );

        // Confirm the succeeded file copy (ok.mkv) was drained and persisted to SQLite despite the 404 on deleted.mkv.
        let dst_nodes = coord
            .db
            .list_subtree_files_with_rel_path(&dst_drive.drive_id, "dst_dir_1")
            .await
            .unwrap();
        assert!(
            dst_nodes.iter().any(|(n, _)| n.name == "ok.mkv"),
            "already-succeeded copy ok.mkv should be persisted in SQLite before returning error"
        );
    }
}
