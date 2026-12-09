use super::rename::classify_media_kind;
use super::security::{
    canonicalize_clean, check_symlink_confined, check_symlink_confined_for_data_dir,
    collect_allowed_local_roots, is_path_within_allowed_roots,
    is_path_within_allowed_roots_for_data_dir, is_protected_system_path, path_to_display_slash,
    resolve_allowed_existing_path, resolve_allowed_existing_path_with_roots,
    resolve_allowed_existing_path_with_roots_for_data_dir, resolve_allowed_target_path_with_roots,
    ACCESS_DENIED_PREFIX,
};
use super::types::{
    FmBreadcrumb, FmEntry, FmListQuery, FmListResp, FmPreviewQuery, FmPreviewResp,
    FmSaveContentReq, FmSearchQuery, FmSearchResp, FmStorageMedium,
};
use super::{notify_rclone_paths, resolve_drive_writable_pool_or_err};
use crate::db::Database;
use crate::engine::SyncCoordinator;
use crate::integrations::RcloneRefreshHint;
use crate::models::*;
use crate::strm::file_ext_lower;
use anyhow::{anyhow, bail, Result};
use axum::body::{Body, Bytes};
use futures::StreamExt;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;
use tokio::io::AsyncReadExt;
use walkdir::WalkDir;

struct FmDriveCarrierMeta {
    account_name: String,
    account_email: String,
    pool_name: String,
    pool_size: usize,
    pool_projects: usize,
    read_only: bool,
    read_stream_summary: String,
    write_stream_summary: String,
}

async fn describe_drive_carrier(
    coord: &SyncCoordinator,
    drive: &DriveRecord,
    primary_acc: Option<&GoogleAccount>,
) -> FmDriveCarrierMeta {
    let account_name = primary_acc
        .map(|a| a.name.clone())
        .unwrap_or_else(|| "未绑定账号".into());
    let account_email = primary_acc
        .map(|a| mask_email(&a.email))
        .unwrap_or_default();

    let Some(acc) = primary_acc else {
        return FmDriveCarrierMeta {
            account_name,
            account_email,
            pool_name: String::new(),
            pool_size: 0,
            pool_projects: 0,
            read_only: true,
            read_stream_summary: "未绑定账号".into(),
            write_stream_summary: "只读（无主账号）".into(),
        };
    };

    let (read_accts, _, _, _, _) = coord.resolve_drive_read_pool(drive, acc).await;
    let pool_size = read_accts.len().max(1);
    let pool_projects = crate::gdrive::count_distinct_projects(&read_accts);
    let pool_name = if !drive.pool_id.trim().is_empty() {
        coord
            .db
            .get_pool(drive.pool_id.trim())
            .await
            .ok()
            .flatten()
            .map(|p| p.name)
            .unwrap_or_default()
    } else {
        String::new()
    };

    let dl_rec_cap = crate::gdrive::recommended_meta_download_stream_cap(pool_size, pool_projects);
    let dl_auto = crate::gdrive::auto_meta_download_streams(pool_size, pool_projects, 0);
    let read_stream_summary = if !pool_name.is_empty() && pool_size > 1 {
        format!(
            "号池「{}」({}号·{}项目) · 下载自动 {} 流 (上限 {} 流)",
            pool_name, pool_size, pool_projects, dl_auto, dl_rec_cap
        )
    } else {
        format!(
            "单账号「{}」· 下载自动 {} 流 (上限 {} 流)",
            account_name, dl_auto, dl_rec_cap
        )
    };

    let (write_accts, _, _, _) = coord.resolve_drive_write_pool(drive, acc, None, true).await;
    let write_n = write_accts.len();
    let effective_ro = acc.read_only_lock && write_n == 0;
    let write_stream_summary = if effective_ro {
        "只读锁定（仅可浏览与下载）".into()
    } else {
        let w_cap = crate::gdrive::recommended_cloud_write_stream_cap(write_n.max(1));
        let w_auto = crate::gdrive::auto_cloud_write_streams(write_n.max(1), 0);
        if write_n > 1 {
            format!(
                "可写载体 {} 号 · 写流自动 {} 流 (上限 {} 流)",
                write_n, w_auto, w_cap
            )
        } else {
            format!("单可写号 · 写流自动 {} 流 (上限 {} 流)", w_auto, w_cap)
        }
    };

    FmDriveCarrierMeta {
        account_name,
        account_email,
        pool_name,
        pool_size,
        pool_projects,
        read_only: effective_ro,
        read_stream_summary,
        write_stream_summary,
    }
}

pub async fn list_storage_media(coord: &SyncCoordinator) -> Result<Vec<FmStorageMedium>> {
    let cfg = coord.db.load_config()?;
    let (drives, accounts, tasks) = coord
        .db
        .run_blocking(move |db| {
            let drives = db.list_drives()?;
            let accounts = db.list_accounts()?;
            let tasks = db.list_tasks()?;
            Ok((drives, accounts, tasks))
        })
        .await?;

    let mut media: Vec<FmStorageMedium> = tokio::task::spawn_blocking(move || {
        let mut media: Vec<FmStorageMedium> = Vec::new();
        let mut seen_local: HashSet<String> = HashSet::new();

        let mut push_local =
            |id: String, group: &str, label: String, path_s: String, removable: bool| {
                let norm = path_s.trim().trim_end_matches(['/', '\\']).to_string();
                let norm = if norm.is_empty() && path_s.trim().starts_with('/') {
                    "/".to_string()
                } else {
                    norm
                };
                if norm.is_empty() || !seen_local.insert(norm.clone()) {
                    return;
                }
                let exists = Path::new(&norm).exists();
                media.push(FmStorageMedium {
                    id,
                    medium: "local".into(),
                    group: group.into(),
                    label,
                    subtitle: if exists {
                        norm.clone()
                    } else {
                        format!("{} (目录暂不存在)", norm)
                    },
                    root_path: norm,
                    drive_id: String::new(),
                    read_only: false,
                    removable,
                    exists,
                    account_name: String::new(),
                    account_email: String::new(),
                    pool_name: String::new(),
                    pool_size: 0,
                    pool_projects: 0,
                    read_stream_summary: String::new(),
                    write_stream_summary: String::new(),
                });
            };

        // 1. User custom local roots first
        for r in &cfg.file_manager_roots {
            push_local(r.id.clone(), "local", r.name.clone(), r.path.clone(), true);
        }

        // 2. Common container media root if present
        if Path::new("/Media").exists() {
            push_local(
                "auto-media".into(),
                "local",
                "媒体根目录 (/Media)".into(),
                "/Media".into(),
                false,
            );
        }

        // 3. Task STRM output dirs & local mount roots
        for t in &tasks {
            if !t.strm_output_dir.trim().is_empty() {
                push_local(
                    format!("task-strm-{}", t.id),
                    "local",
                    format!("STRM · {}", t.name),
                    t.strm_output_dir.clone(),
                    false,
                );
            }
            if !t.local_mount_root.trim().is_empty() {
                push_local(
                    format!("task-mnt-{}", t.id),
                    "mount",
                    format!("挂载 · {}", t.name),
                    t.local_mount_root.clone(),
                    false,
                );
            }
        }

        // 4. Default STRM output root
        if !cfg.strm_defaults.default_strm_output_root.trim().is_empty() {
            push_local(
                "default-strm".into(),
                "local",
                "默认 STRM 输出目录".into(),
                cfg.strm_defaults.default_strm_output_root.clone(),
                false,
            );
        }

        media
    })
    .await
    .map_err(|e| anyhow!("探测本地存储介质任务异常: {}", e))?;

    // 5. All Google Drive instances
    for d in drives {
        let acc = accounts.iter().find(|a| a.id == d.account_id);
        let meta = describe_drive_carrier(coord, &d, acc).await;
        let carrier_tag = if !meta.pool_name.is_empty() && meta.pool_size > 1 {
            format!("{} ({}号)", meta.pool_name, meta.pool_size)
        } else {
            meta.account_name.clone()
        };
        media.push(FmStorageMedium {
            id: format!("gd-{}", d.drive_id),
            medium: "gdrive".into(),
            group: "gdrive".into(),
            label: d.drive_name.clone(),
            subtitle: format!(
                "{} 节点 · {}{}",
                d.total_nodes,
                carrier_tag,
                if meta.read_only { " · 只读" } else { "" }
            ),
            root_path: format!("/{}", d.drive_name),
            drive_id: d.drive_id,
            read_only: meta.read_only,
            removable: false,
            exists: true,
            account_name: meta.account_name,
            account_email: meta.account_email,
            pool_name: meta.pool_name,
            pool_size: meta.pool_size,
            pool_projects: meta.pool_projects,
            read_stream_summary: meta.read_stream_summary,
            write_stream_summary: meta.write_stream_summary,
        });
    }

    Ok(media)
}

pub(super) fn build_local_breadcrumbs(dir: &Path) -> Vec<FmBreadcrumb> {
    let mut crumbs = Vec::new();
    let s = path_to_display_slash(dir);
    if s.starts_with('/') {
        crumbs.push(FmBreadcrumb {
            id: "/".into(),
            name: "/".into(),
            path: "/".into(),
        });
        let mut acc = String::new();
        for seg in s.split('/').filter(|x| !x.is_empty()) {
            acc.push('/');
            acc.push_str(seg);
            crumbs.push(FmBreadcrumb {
                id: acc.clone(),
                name: seg.to_string(),
                path: acc.clone(),
            });
        }
    } else {
        // Windows path like E:/symedia/...
        let mut acc = String::new();
        for (i, seg) in s.split('/').filter(|x| !x.is_empty()).enumerate() {
            if i == 0 {
                acc = format!("{}/", seg);
            } else {
                acc = format!("{}/{}", acc.trim_end_matches('/'), seg);
            }
            crumbs.push(FmBreadcrumb {
                id: acc.clone(),
                name: seg.to_string(),
                path: acc.clone(),
            });
        }
    }
    crumbs
}

fn read_strm_first_line(p: &Path) -> Option<String> {
    let txt = std::fs::read_to_string(p).ok()?;
    let line = txt.lines().next()?.trim().to_string();
    if line.is_empty() {
        None
    } else {
        Some(line)
    }
}

pub async fn list_directory(coord: &SyncCoordinator, q: &FmListQuery) -> Result<FmListResp> {
    if q.medium == "local" {
        let allowed_roots = collect_allowed_local_roots(coord).await?;
        let coord_c = coord.clone();
        let req_path = q.path.clone();
        return tokio::task::spawn_blocking(move || -> Result<FmListResp> {
            let target = if req_path.trim().is_empty() {
                let media_canon = canonicalize_clean(Path::new("/Media")).ok();
                if let Some(mc) = media_canon.filter(|m| allowed_roots.iter().any(|r| r == m)) {
                    mc
                } else if let Some(first) = allowed_roots.first() {
                    first.clone()
                } else {
                    bail!("{}未配置任何允许访问的本地根目录", ACCESS_DENIED_PREFIX);
                }
            } else {
                resolve_allowed_existing_path_with_roots(&coord_c, req_path.trim(), &allowed_roots)?
            };
            if !target.is_dir() {
                bail!("'{}' 不是目录", path_to_display_slash(&target));
            }
            let cur_norm = path_to_display_slash(&target);
            let mut entries = Vec::new();
            for rd in std::fs::read_dir(&target)? {
                let Ok(ent) = rd else { continue };
                let p = ent.path();
                // Never expose or follow symlinks that resolve outside allowed roots or into data_dir
                if check_symlink_confined(&coord_c, &p, &allowed_roots).is_err() {
                    continue;
                }
                if let Ok(canon_child) = canonicalize_clean(&p) {
                    if !is_path_within_allowed_roots(&coord_c, &canon_child, &allowed_roots) {
                        continue;
                    }
                }
                let name = ent.file_name().to_string_lossy().to_string();
                let meta = ent.metadata().ok();
                let is_dir = meta.as_ref().map(|m| m.is_dir()).unwrap_or(false);
                let size = if is_dir {
                    0
                } else {
                    meta.as_ref().map(|m| m.len() as i64).unwrap_or(0)
                };
                let modified_time = meta
                    .as_ref()
                    .and_then(|m| m.modified().ok())
                    .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                    .map(|d| d.as_secs() as i64)
                    .unwrap_or(0);
                let (ext, media_kind) = classify_media_kind(&name, is_dir);
                let strm_target = if media_kind == "strm" {
                    read_strm_first_line(&p)
                } else {
                    None
                };
                let full_s = path_to_display_slash(&p);
                entries.push(FmEntry {
                    id: full_s.clone(),
                    name,
                    path: full_s,
                    parent_id: cur_norm.clone(),
                    is_dir,
                    size,
                    modified_time,
                    ext,
                    media_kind,
                    strm_target,
                });
            }
            entries.sort_by(|a, b| {
                b.is_dir
                    .cmp(&a.is_dir)
                    .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
            });
            Ok(FmListResp {
                medium: "local".into(),
                drive_id: String::new(),
                current_id: cur_norm.clone(),
                current_path: cur_norm,
                source: "local".into(),
                read_only: false,
                account_name: String::new(),
                account_email: String::new(),
                pool_name: String::new(),
                pool_size: 0,
                pool_projects: 0,
                read_stream_summary: String::new(),
                write_stream_summary: String::new(),
                breadcrumbs: build_local_breadcrumbs(&target),
                entries,
            })
        })
        .await
        .map_err(|e| anyhow!("本地目录浏览任务异常: {}", e))?;
    }

    // Google Drive medium (tree-first + live API option)
    let drive_id_q = q.drive_id.trim().to_string();
    let (drive, acc) = coord
        .db
        .run_blocking(move |db| {
            let drive = db
                .get_drive(&drive_id_q)?
                .ok_or_else(|| anyhow!("网盘 '{}' 不存在", drive_id_q))?;
            let acc = db
                .get_account(&drive.account_id)?
                .ok_or_else(|| anyhow!("未找到网盘绑定账号"))?;
            Ok((drive, acc))
        })
        .await?;
    let fid = if q.folder_id.trim().is_empty() {
        drive.drive_id.clone()
    } else {
        q.folder_id.trim().to_string()
    };

    let (nodes, source, crumbs) = if q.live || drive.total_nodes == 0 {
        let live_nodes = coord
            .list_live_folder_children_for_drive(&drive, &acc, &fid)
            .await?;
        let drive_id_w = drive.drive_id.clone();
        let fid_w = fid.clone();
        let live_for_db = live_nodes.clone();
        let crumbs = coord
            .db
            .run_blocking_write(move |db| {
                let _ = db.replace_folder_direct_children(&drive_id_w, &fid_w, &live_for_db);
                let mut crumbs = Vec::new();
                let mut walk_id = fid_w;
                let mut guard = 0usize;
                while !walk_id.is_empty() && walk_id != drive_id_w && guard < 64 {
                    guard += 1;
                    if let Some(node) = db.get_node(&walk_id)? {
                        crumbs.push((
                            node.id.clone(),
                            Database::sanitize_drive_segment(&node.name),
                        ));
                        walk_id = node.parent_id;
                    } else {
                        break;
                    }
                }
                crumbs.reverse();
                Ok(crumbs)
            })
            .await?;
        (live_nodes, "live_api", crumbs)
    } else {
        let drive_id_r = drive.drive_id.clone();
        let fid_r = fid.clone();
        let (cached, crumbs) = coord
            .db
            .run_blocking(move |db| {
                let cached = db.browse_children(&drive_id_r, &fid_r)?;
                let mut crumbs = Vec::new();
                let mut walk_id = fid_r;
                let mut guard = 0usize;
                while !walk_id.is_empty() && walk_id != drive_id_r && guard < 64 {
                    guard += 1;
                    if let Some(node) = db.get_node(&walk_id)? {
                        crumbs.push((
                            node.id.clone(),
                            Database::sanitize_drive_segment(&node.name),
                        ));
                        walk_id = node.parent_id;
                    } else {
                        break;
                    }
                }
                crumbs.reverse();
                Ok((cached, crumbs))
            })
            .await?;
        (cached, "tree", crumbs)
    };
    let mut breadcrumbs = vec![FmBreadcrumb {
        id: drive.drive_id.clone(),
        name: drive.drive_name.clone(),
        path: format!("/{}", drive.drive_name),
    }];
    let mut acc_path = format!("/{}", drive.drive_name);
    for (nid, seg) in crumbs {
        acc_path = format!("{}/{}", acc_path, seg);
        breadcrumbs.push(FmBreadcrumb {
            id: nid,
            name: seg,
            path: acc_path.clone(),
        });
    }
    let current_path = acc_path;

    let mut entries = Vec::with_capacity(nodes.len());
    for n in nodes {
        let safe_name = Database::sanitize_drive_segment(&n.name);
        let (ext, media_kind) = classify_media_kind(&n.name, n.is_dir);
        let full_p = format!("{}/{}", current_path.trim_end_matches('/'), safe_name);
        entries.push(FmEntry {
            id: n.id,
            name: n.name,
            path: full_p,
            parent_id: fid.clone(),
            is_dir: n.is_dir,
            size: n.size,
            modified_time: n.modified_time,
            ext,
            media_kind,
            strm_target: None,
        });
    }

    let carrier = describe_drive_carrier(coord, &drive, Some(&acc)).await;
    Ok(FmListResp {
        medium: "gdrive".into(),
        drive_id: drive.drive_id,
        current_id: fid,
        current_path,
        source: source.into(),
        read_only: carrier.read_only,
        account_name: carrier.account_name,
        account_email: carrier.account_email,
        pool_name: carrier.pool_name,
        pool_size: carrier.pool_size,
        pool_projects: carrier.pool_projects,
        read_stream_summary: carrier.read_stream_summary,
        write_stream_summary: carrier.write_stream_summary,
        breadcrumbs,
        entries,
    })
}

pub async fn search_files(coord: &SyncCoordinator, q: &FmSearchQuery) -> Result<FmSearchResp> {
    if q.medium == "local" && !q.root_path.trim().is_empty() {
        let _ = resolve_allowed_existing_path(coord, q.root_path.trim()).await?;
    }
    let kw = q.q.trim();
    if kw.is_empty() {
        return Ok(FmSearchResp {
            medium: q.medium.clone(),
            query: String::new(),
            truncated: false,
            entries: Vec::new(),
        });
    }
    let limit = q.limit.clamp(1, 300);

    if q.medium == "local" {
        let allowed_roots = collect_allowed_local_roots(coord).await?;
        let data_dir = coord.db.data_dir().map(Path::to_path_buf);
        let root_path = q.root_path.clone();
        let kw_owned = kw.to_string();
        let kind = q.kind.clone();
        return tokio::task::spawn_blocking(move || {
            let root = resolve_allowed_existing_path_with_roots_for_data_dir(
                data_dir.as_deref(),
                root_path.trim(),
                &allowed_roots,
            )?;
            if !root.is_dir() {
                bail!("搜索根目录 '{}' 不是目录", root_path);
            }
            let kw_low = kw_owned.to_lowercase();
            let mut entries = Vec::new();
            let mut scanned = 0usize;
            let mut truncated = false;
            for entry in WalkDir::new(&root)
                .follow_links(false)
                .max_depth(12)
                .into_iter()
                .flatten()
            {
                if entry.depth() == 0 {
                    continue;
                }
                let p = entry.path();
                if check_symlink_confined_for_data_dir(data_dir.as_deref(), p, &allowed_roots)
                    .is_err()
                {
                    continue;
                }
                if let Ok(canon_p) = canonicalize_clean(p) {
                    if !is_path_within_allowed_roots_for_data_dir(
                        data_dir.as_deref(),
                        &canon_p,
                        &allowed_roots,
                    ) {
                        continue;
                    }
                } else {
                    continue;
                }
                scanned += 1;
                if scanned > 40_000 {
                    truncated = true;
                    break;
                }
                let name = entry.file_name().to_string_lossy().to_string();
                if !name.to_lowercase().contains(&kw_low) {
                    continue;
                }
                let is_dir = entry.file_type().is_dir();
                let (ext, media_kind) = classify_media_kind(&name, is_dir);
                let keep = match kind.as_str() {
                    "dir" => is_dir,
                    "video" => media_kind == "video",
                    "strm" => media_kind == "strm",
                    "subtitle" => media_kind == "subtitle",
                    "image" => media_kind == "image",
                    "meta" => matches!(ext.as_str(), ".nfo" | ".xml" | ".json" | ".txt"),
                    _ => true,
                };
                if !keep {
                    continue;
                }
                let meta = entry.metadata().ok();
                let size = if is_dir {
                    0
                } else {
                    meta.as_ref().map(|m| m.len() as i64).unwrap_or(0)
                };
                let modified_time = meta
                    .as_ref()
                    .and_then(|m| m.modified().ok())
                    .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                    .map(|d| d.as_secs() as i64)
                    .unwrap_or(0);
                let full_s = p.to_string_lossy().replace('\\', "/");
                let parent_s = p
                    .parent()
                    .map(|x| x.to_string_lossy().replace('\\', "/"))
                    .unwrap_or_default();
                let strm_target = if media_kind == "strm" {
                    read_strm_first_line(p)
                } else {
                    None
                };
                entries.push(FmEntry {
                    id: full_s.clone(),
                    name,
                    path: full_s,
                    parent_id: parent_s,
                    is_dir,
                    size,
                    modified_time,
                    ext,
                    media_kind,
                    strm_target,
                });
                if entries.len() >= limit {
                    truncated = true;
                    break;
                }
            }
            Ok(FmSearchResp {
                medium: "local".into(),
                query: kw_owned,
                truncated,
                entries,
            })
        })
        .await
        .map_err(|e| anyhow!("local search task failed: {}", e))?;
    }

    // GDrive indexed SQLite search
    let rows = coord
        .db
        .search_drive_nodes(q.drive_id.trim(), kw, q.kind.as_str(), limit + 1)
        .await?;
    let truncated = rows.len() > limit;
    let entries = rows
        .into_iter()
        .take(limit)
        .map(|(n, full_path)| {
            let (ext, media_kind) = classify_media_kind(&n.name, n.is_dir);
            FmEntry {
                id: n.id,
                name: n.name,
                path: full_path,
                parent_id: n.parent_id,
                is_dir: n.is_dir,
                size: n.size,
                modified_time: n.modified_time,
                ext,
                media_kind,
                strm_target: None,
            }
        })
        .collect();
    Ok(FmSearchResp {
        medium: "gdrive".into(),
        query: kw.to_string(),
        truncated,
        entries,
    })
}

pub async fn preview_file(coord: &SyncCoordinator, q: &FmPreviewQuery) -> Result<FmPreviewResp> {
    const MAX_TEXT_BYTES: usize = 2 * 1024 * 1024;
    if q.medium == "local" {
        let allowed_roots = collect_allowed_local_roots(coord).await?;
        let allowed_roots_c = allowed_roots.clone();
        let coord_c = coord.clone();
        let item_id = q.item_id.clone();
        let (p, name, size, ext, media_kind, path_s) =
            tokio::task::spawn_blocking(move || -> Result<_> {
                let p = resolve_allowed_existing_path_with_roots(
                    &coord_c,
                    item_id.trim(),
                    &allowed_roots_c,
                )?;
                if !p.is_file() {
                    bail!("文件 '{}' 不存在或不是普通文件", item_id);
                }
                let name = p
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_default();
                let size = p.metadata().map(|m| m.len() as i64).unwrap_or(0);
                let (ext, media_kind) = classify_media_kind(&name, false);
                let path_s = p.to_string_lossy().replace('\\', "/");
                Ok((p, name, size, ext, media_kind, path_s))
            })
            .await
            .map_err(|e| anyhow!("本地文件预览校验任务异常: {}", e))??;

        if media_kind == "image" && ext != ".svg" {
            return Ok(FmPreviewResp {
                name,
                path: path_s,
                preview_kind: "image".into(),
                ext,
                size,
                editable: false,
                content: String::new(),
                strm_target_exists: None,
                strm_target_note: None,
            });
        }
        if media_kind == "strm" || media_kind == "text" || media_kind == "subtitle" || ext == ".svg"
        {
            let file = tokio::fs::File::open(&p).await?;
            let mut bytes = Vec::with_capacity((size.max(0) as usize).min(MAX_TEXT_BYTES + 1));
            file.take((MAX_TEXT_BYTES + 1) as u64)
                .read_to_end(&mut bytes)
                .await?;
            let editable = bytes.len() <= MAX_TEXT_BYTES;
            let slice = if bytes.len() > MAX_TEXT_BYTES {
                &bytes[..MAX_TEXT_BYTES]
            } else {
                &bytes
            };
            let content = String::from_utf8_lossy(slice).to_string();
            let (strm_target_exists, strm_target_note) = if media_kind == "strm" {
                let first = content.lines().next().unwrap_or("").trim().to_string();
                if first.starts_with("http://") || first.starts_with("https://") {
                    (None, Some("云端直链 URL（无需检测本地挂载路径）".into()))
                } else if !first.is_empty() {
                    let coord_strm = coord.clone();
                    tokio::task::spawn_blocking(move || {
                        if resolve_allowed_target_path_with_roots(
                            &coord_strm,
                            &first,
                            &allowed_roots,
                        )
                        .is_err()
                        {
                            (
                                None,
                                Some(
                                    "指向的本地路径不在允许的根目录范围内，已跳过存在性检测".into(),
                                ),
                            )
                        } else {
                            let exists = resolve_allowed_existing_path_with_roots(
                                &coord_strm,
                                &first,
                                &allowed_roots,
                            )
                            .is_ok();
                            (
                                Some(exists),
                                Some(if exists {
                                    "指向的本地挂载文件存在，可正常播放".into()
                                } else {
                                    "指向的本地路径当前不存在（请检查 Rclone 挂载或重名目录）"
                                        .into()
                                }),
                            )
                        }
                    })
                    .await
                    .map_err(|e| anyhow!("STRM 目标检测任务异常: {}", e))?
                } else {
                    (Some(false), Some("STRM 内容为空".into()))
                }
            } else {
                (None, None)
            };
            return Ok(FmPreviewResp {
                name,
                path: path_s,
                preview_kind: "text".into(),
                ext,
                size,
                editable,
                content,
                strm_target_exists,
                strm_target_note,
            });
        }
        return Ok(FmPreviewResp {
            name,
            path: path_s,
            preview_kind: "binary".into(),
            ext,
            size,
            editable: false,
            content: String::new(),
            strm_target_exists: None,
            strm_target_note: None,
        });
    }

    // Google Drive preview
    let drive_id_q = q.drive_id.trim().to_string();
    let item_id_q = q.item_id.trim().to_string();
    let (drive, acc, node, full_p) = coord
        .db
        .run_blocking(move |db| {
            let drive = db
                .get_drive(&drive_id_q)?
                .ok_or_else(|| anyhow!("网盘不存在"))?;
            let acc = db
                .get_account(&drive.account_id)?
                .ok_or_else(|| anyhow!("未找到网盘绑定账号"))?;
            let node = db
                .get_node(&item_id_q)?
                .ok_or_else(|| anyhow!("云端文件不存在"))?;
            let full_p = db
                .resolve_node_path(&node.id)?
                .unwrap_or_else(|| format!("/{}/{}", drive.drive_name, node.name));
            Ok((drive, acc, node, full_p))
        })
        .await?;
    let (ext, media_kind) = classify_media_kind(&node.name, node.is_dir);

    if media_kind == "image" && ext != ".svg" {
        return Ok(FmPreviewResp {
            name: node.name,
            path: full_p,
            preview_kind: "image".into(),
            ext,
            size: node.size,
            editable: false,
            content: String::new(),
            strm_target_exists: None,
            strm_target_note: None,
        });
    }
    if (media_kind == "text" || media_kind == "subtitle" || media_kind == "strm" || ext == ".svg")
        && node.size <= MAX_TEXT_BYTES as i64
    {
        let bytes = coord
            .download_cloud_file_bytes(&drive, &acc, &node.id)
            .await?;
        let content = String::from_utf8_lossy(&bytes).to_string();
        let editable = !coord
            .resolve_drive_write_pool(&drive, &acc, None, false)
            .await
            .0
            .is_empty();
        return Ok(FmPreviewResp {
            name: node.name,
            path: full_p,
            preview_kind: "text".into(),
            ext,
            size: node.size,
            editable,
            content,
            strm_target_exists: None,
            strm_target_note: None,
        });
    }

    Ok(FmPreviewResp {
        name: node.name,
        path: full_p,
        preview_kind: "binary".into(),
        ext,
        size: node.size,
        editable: false,
        content: String::new(),
        strm_target_exists: None,
        strm_target_note: None,
    })
}

pub async fn save_file_content(coord: &SyncCoordinator, req: &FmSaveContentReq) -> Result<()> {
    if req.medium == "local" {
        let allowed_roots = collect_allowed_local_roots(coord).await?;
        let coord_c = coord.clone();
        let item_id = req.item_id.clone();
        let p = tokio::task::spawn_blocking(move || -> Result<PathBuf> {
            let p =
                resolve_allowed_target_path_with_roots(&coord_c, item_id.trim(), &allowed_roots)?;
            if is_protected_system_path(&p) {
                bail!("{}禁止写入受保护系统路径", ACCESS_DENIED_PREFIX);
            }
            if std::fs::symlink_metadata(&p)
                .map(|m| m.is_dir())
                .unwrap_or(false)
            {
                bail!("目标路径 '{}' 是目录，无法写入内容", item_id);
            }
            Ok(p)
        })
        .await
        .map_err(|e| anyhow!("本地写入路径校验任务异常: {}", e))??;
        tokio::fs::write(&p, req.content.as_bytes()).await?;
        return Ok(());
    }

    let drive_id_q = req.drive_id.trim().to_string();
    let item_id_q = req.item_id.trim().to_string();
    let (drive, acc, node) = coord
        .db
        .run_blocking(move |db| {
            let drive = db
                .get_drive(&drive_id_q)?
                .ok_or_else(|| anyhow!("网盘不存在"))?;
            let acc = db
                .get_account(&drive.account_id)?
                .ok_or_else(|| anyhow!("未找到网盘绑定账号"))?;
            let node = db
                .get_node(&item_id_q)?
                .ok_or_else(|| anyhow!("云端文件不存在"))?;
            Ok((drive, acc, node))
        })
        .await?;
    let (write_accts, _, _, _) =
        resolve_drive_writable_pool_or_err(coord, &drive, &acc, false, "编辑云端文件").await?;
    let write_acc = &write_accts[0];
    let updated = coord
        .gdrive
        .upload_metadata_file(
            write_acc,
            &drive.drive_id,
            &node.parent_id,
            Some(&node.id),
            &node.name,
            req.content.as_bytes(),
        )
        .await?;
    let np_opt = coord
        .db
        .run_blocking_write(move |db| {
            let _ = db.record_self_upload(&updated.id, &updated.md5_checksum);
            let _ = db.upsert_node(&updated);
            Ok(db.resolve_node_path(&updated.id).ok().flatten())
        })
        .await
        .ok()
        .flatten();
    if let Some(np) = np_opt {
        notify_rclone_paths(
            coord,
            vec![RcloneRefreshHint {
                path: np,
                is_dir: false,
                is_deleted: false,
            }],
        )
        .await;
    }
    Ok(())
}

pub async fn open_raw_stream(
    coord: &SyncCoordinator,
    q: &FmPreviewQuery,
) -> Result<(Body, String)> {
    const MAX_RAW_BYTES: u64 = 32 * 1024 * 1024;
    const RAW_STREAM_CHUNK_BYTES: usize = 64 * 1024;

    let guess_ct = |name: &str| -> String {
        match file_ext_lower(name).as_str() {
            ".jpg" | ".jpeg" => "image/jpeg",
            ".png" => "image/png",
            ".webp" => "image/webp",
            ".gif" => "image/gif",
            _ => "application/octet-stream",
        }
        .to_string()
    };

    if q.medium == "local" {
        let allowed_roots = collect_allowed_local_roots(coord).await?;
        let coord_c = coord.clone();
        let item_id = q.item_id.clone();
        let (p, name) = tokio::task::spawn_blocking(move || -> Result<(PathBuf, String)> {
            let p =
                resolve_allowed_existing_path_with_roots(&coord_c, item_id.trim(), &allowed_roots)?;
            if !p.is_file() {
                bail!("文件不存在或不是普通文件");
            }
            let sz = p.metadata().map(|m| m.len()).unwrap_or(0);
            if sz > MAX_RAW_BYTES {
                bail!("文件超过 32MB 预览上限");
            }
            let name = p
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_default();
            Ok((p, name))
        })
        .await
        .map_err(|e| anyhow!("本地原始文件校验任务异常: {}", e))??;

        let file = tokio::fs::File::open(&p).await?;
        let limited = file.take(MAX_RAW_BYTES);
        let stream = futures::stream::try_unfold(limited, |mut reader| async move {
            let mut buf = vec![0u8; RAW_STREAM_CHUNK_BYTES];
            let n = reader.read(&mut buf).await?;
            if n == 0 {
                Ok::<_, std::io::Error>(None)
            } else {
                buf.truncate(n);
                Ok(Some((Bytes::from(buf), reader)))
            }
        });
        return Ok((Body::from_stream(stream), guess_ct(&name)));
    }

    let drive_id_q = q.drive_id.trim().to_string();
    let item_id_q = q.item_id.trim().to_string();
    let (drive, acc, node) = coord
        .db
        .run_blocking(move |db| {
            let drive = db
                .get_drive(&drive_id_q)?
                .ok_or_else(|| anyhow!("网盘不存在"))?;
            let acc = db
                .get_account(&drive.account_id)?
                .ok_or_else(|| anyhow!("未找到网盘绑定账号"))?;
            let node = db
                .get_node(&item_id_q)?
                .ok_or_else(|| anyhow!("云端文件不存在"))?;
            Ok((drive, acc, node))
        })
        .await?;
    if node.size > MAX_RAW_BYTES as i64 {
        bail!("云端文件超过 32MB 预览上限");
    }
    let resp = coord
        .download_cloud_file_stream(&drive, &acc, &node.id)
        .await?;
    if resp.content_length().is_some_and(|len| len > MAX_RAW_BYTES) {
        bail!("云端文件超过 32MB 预览上限");
    }
    let upstream = resp.bytes_stream();
    let bounded = futures::stream::try_unfold((upstream, 0u64), |(mut st, mut sent)| async move {
        match st.next().await {
            Some(Ok(chunk)) => {
                sent = sent.saturating_add(chunk.len() as u64);
                if sent > MAX_RAW_BYTES {
                    return Err(std::io::Error::new(
                        std::io::ErrorKind::InvalidData,
                        "云端文件超过 32MB 预览上限",
                    ));
                }
                Ok(Some((chunk, (st, sent))))
            }
            Some(Err(e)) => Err(std::io::Error::other(e)),
            None => Ok(None),
        }
    });
    Ok((Body::from_stream(bounded), guess_ct(&node.name)))
}

#[cfg(test)]
mod tests {
    use super::super::*;
    use super::*;
    use crate::db::Database;

    #[tokio::test]
    async fn test_describe_drive_carrier_masks_account_email() {
        let tmp = std::env::temp_dir().join(format!(
            "strmflow_fm_mask_email_{}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&tmp).unwrap();
        let db = Database::open(&tmp.join("test.db")).unwrap();
        let gdrive = crate::gdrive::GoogleDriveHub::new("", 4.0).unwrap();
        let dispatcher = crate::integrations::IntegrationDispatcher::new().unwrap();
        let coord = SyncCoordinator::new(db, gdrive, dispatcher);

        let drive = DriveRecord {
            drive_id: "drv-email-1".into(),
            account_id: "acc-1".into(),
            watch_account_id: String::new(),
            pool_id: String::new(),
            pull_concurrency_mode: "auto".into(),
            pull_concurrency: 0,
            pull_stream_cap: 0,
            pull_calibrated_at: None,
            drive_name: "Media Drive".into(),
            remark: String::new(),
            is_team_drive: true,
            start_page_token: String::new(),
            last_full_sync_at: None,
            last_inc_sync_at: None,
            watch_channel_id: String::new(),
            watch_resource_id: String::new(),
            watch_expiration: None,
            total_nodes: 0,
        };
        let acc = GoogleAccount {
            id: "acc-1".into(),
            name: "Primary".into(),
            email: "alice.example99@gmail.com".into(),
            auth_type: GoogleAuthType::OAuth,
            client_id: "cid".into(),
            client_secret: "csec".into(),
            refresh_token: "rtok".into(),
            sa_private_key: String::new(),
            sa_project_id: String::new(),
            sa_token_uri: String::new(),
            qps_limit: None,
            enabled: true,
            read_only_lock: true,
            oauth_scopes: String::new(),
            created_at: chrono::Utc::now(),
        };

        let meta = describe_drive_carrier(&coord, &drive, Some(&acc)).await;
        assert_eq!(meta.account_email, "ali***99@gmail.com");
        assert!(!meta.account_email.contains("alice.example99"));

        let unbound = describe_drive_carrier(&coord, &drive, None).await;
        assert!(unbound.account_email.is_empty());

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[tokio::test]
    async fn storage_media_reports_exists_and_init_local_root_creates_missing_root() {
        let tmp = tempfile::tempdir().unwrap();
        let data_dir = tmp.path().join("data");
        let missing_root = tmp.path().join("fresh_strm_output");
        std::fs::create_dir_all(&data_dir).unwrap();

        let db = crate::db::Database::open(&data_dir.join("strmflow.db")).unwrap();
        let mut cfg = db.load_config().unwrap();
        cfg.strm_defaults.default_strm_output_root = missing_root.to_string_lossy().to_string();
        db.save_config(&cfg).await.unwrap();

        let gdrive = crate::gdrive::GoogleDriveHub::new("", 4.0).unwrap();
        let dispatcher = crate::integrations::IntegrationDispatcher::new().unwrap();
        let coord = SyncCoordinator::new(db, gdrive, dispatcher);
        let media = list_storage_media(&coord).await.unwrap();
        let default_strm = media
            .iter()
            .find(|m| m.id == "default-strm")
            .expect("default-strm medium should exist in list");
        assert!(
            !default_strm.exists,
            "missing default STRM root must report exists = false"
        );

        let created = init_local_root(&coord, &default_strm.root_path)
            .await
            .unwrap();
        assert!(!created.is_empty());
        assert!(missing_root.exists() && missing_root.is_dir());

        let media_after = list_storage_media(&coord).await.unwrap();
        let default_strm_after = media_after
            .iter()
            .find(|m| m.id == "default-strm")
            .expect("default-strm medium should exist after init");
        assert!(
            default_strm_after.exists,
            "initialized default STRM root must report exists = true"
        );

        // Unconfigured paths must be rejected
        let unconfigured = tmp.path().join("unconfigured_dir");
        let err = init_local_root(&coord, &unconfigured.to_string_lossy())
            .await
            .unwrap_err();
        assert!(err.to_string().contains(ACCESS_DENIED_PREFIX));
        assert!(!unconfigured.exists());
    }

    #[tokio::test]
    async fn test_preview_file_bounds_oversized_local_text_and_sets_editable() {
        const MAX_TEXT_BYTES: usize = 2 * 1024 * 1024;
        let tmp = tempfile::tempdir().unwrap();
        let data_dir = tmp.path().join("data");
        let root_dir = tmp.path().join("media");
        std::fs::create_dir_all(&data_dir).unwrap();
        std::fs::create_dir_all(&root_dir).unwrap();

        let big_file = root_dir.join("huge.log");
        let mut big_data = vec![b'A'; MAX_TEXT_BYTES];
        big_data.extend_from_slice(&vec![b'B'; 4096]);
        std::fs::write(&big_file, &big_data).unwrap();

        let small_file = root_dir.join("small.txt");
        std::fs::write(&small_file, b"hello strmflow").unwrap();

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

        let big_resp = preview_file(
            &coord,
            &FmPreviewQuery {
                medium: "local".into(),
                drive_id: String::new(),
                item_id: big_file.to_string_lossy().to_string(),
            },
        )
        .await
        .unwrap();
        assert_eq!(big_resp.preview_kind, "text");
        assert_eq!(big_resp.size, big_data.len() as i64);
        assert_eq!(big_resp.content.len(), MAX_TEXT_BYTES);
        assert!(
            !big_resp.editable,
            "oversized text file must not be editable"
        );
        assert!(big_resp.content.bytes().all(|b| b == b'A'));

        let small_resp = preview_file(
            &coord,
            &FmPreviewQuery {
                medium: "local".into(),
                drive_id: String::new(),
                item_id: small_file.to_string_lossy().to_string(),
            },
        )
        .await
        .unwrap();
        assert_eq!(small_resp.preview_kind, "text");
        assert_eq!(small_resp.content, "hello strmflow");
        assert!(small_resp.editable, "small text file must be editable");
    }

    #[tokio::test]
    async fn test_open_raw_stream_local_streaming_and_32mb_limit() {
        let tmp = tempfile::tempdir().unwrap();
        let data_dir = tmp.path().join("data");
        let root_dir = tmp.path().join("media");
        std::fs::create_dir_all(&data_dir).unwrap();
        std::fs::create_dir_all(&root_dir).unwrap();

        // 200 KiB PNG file (> 3x 64 KiB stream chunks)
        let img_path = root_dir.join("poster.png");
        let img_bytes: Vec<u8> = (0..(200 * 1024)).map(|i| (i % 251) as u8).collect();
        std::fs::write(&img_path, &img_bytes).unwrap();

        // Sparse > 32 MB file to verify limit enforcement without allocating 32 MB in RAM
        let huge_path = root_dir.join("oversized.jpg");
        let huge_f = std::fs::File::create(&huge_path).unwrap();
        huge_f.set_len(32 * 1024 * 1024 + 1).unwrap();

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

        let (body, ctype) = open_raw_stream(
            &coord,
            &FmPreviewQuery {
                medium: "local".into(),
                drive_id: String::new(),
                item_id: img_path.to_string_lossy().to_string(),
            },
        )
        .await
        .unwrap();
        assert_eq!(ctype, "image/png");
        let collected = axum::body::to_bytes(body, 1024 * 1024).await.unwrap();
        assert_eq!(collected.as_ref(), img_bytes.as_slice());

        let err = open_raw_stream(
            &coord,
            &FmPreviewQuery {
                medium: "local".into(),
                drive_id: String::new(),
                item_id: huge_path.to_string_lossy().to_string(),
            },
        )
        .await
        .expect_err("files over 32MB must be rejected");
        assert!(err.to_string().contains("32MB"));
    }
}
