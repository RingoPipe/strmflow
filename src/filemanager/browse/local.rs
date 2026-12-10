use super::super::rename::classify_media_kind;
use super::super::security::{
    canonicalize_clean, check_symlink_confined, check_symlink_confined_for_data_dir,
    collect_allowed_local_roots, is_path_within_allowed_roots,
    is_path_within_allowed_roots_for_data_dir, path_to_display_slash,
    resolve_allowed_existing_path_with_roots,
    resolve_allowed_existing_path_with_roots_for_data_dir, ACCESS_DENIED_PREFIX,
};
use super::super::types::{
    FmBreadcrumb, FmEntry, FmListQuery, FmListResp, FmSearchQuery, FmSearchResp, FmStorageMedium,
};
use crate::engine::SyncCoordinator;
use crate::models::{AppConfig, SyncTask};
use anyhow::{anyhow, bail, Result};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;
use walkdir::{DirEntry, WalkDir};

fn push_local_medium(
    media: &mut Vec<FmStorageMedium>,
    seen_local: &mut HashSet<String>,
    id: String,
    group: &str,
    label: String,
    path_s: String,
    removable: bool,
) {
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
}

pub(super) async fn collect_local_storage_media(
    cfg: AppConfig,
    tasks: Vec<SyncTask>,
) -> Result<Vec<FmStorageMedium>> {
    tokio::task::spawn_blocking(move || {
        let mut media: Vec<FmStorageMedium> = Vec::new();
        let mut seen_local: HashSet<String> = HashSet::new();

        // 1. User custom local roots first
        for r in &cfg.file_manager_roots {
            push_local_medium(
                &mut media,
                &mut seen_local,
                r.id.clone(),
                "local",
                r.name.clone(),
                r.path.clone(),
                true,
            );
        }

        // 2. Common container media root if present
        if Path::new("/Media").exists() {
            push_local_medium(
                &mut media,
                &mut seen_local,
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
                push_local_medium(
                    &mut media,
                    &mut seen_local,
                    format!("task-strm-{}", t.id),
                    "local",
                    format!("STRM · {}", t.name),
                    t.strm_output_dir.clone(),
                    false,
                );
            }
            if !t.local_mount_root.trim().is_empty() {
                push_local_medium(
                    &mut media,
                    &mut seen_local,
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
            push_local_medium(
                &mut media,
                &mut seen_local,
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
    .map_err(|e| anyhow!("探测本地存储介质任务异常: {}", e))
}

pub(in crate::filemanager) fn build_local_breadcrumbs(dir: &Path) -> Vec<FmBreadcrumb> {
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
        return crumbs;
    }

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

fn resolve_local_list_target(
    coord: &SyncCoordinator,
    req_path: &str,
    allowed_roots: &[PathBuf],
) -> Result<PathBuf> {
    if !req_path.trim().is_empty() {
        return resolve_allowed_existing_path_with_roots(coord, req_path.trim(), allowed_roots);
    }
    let media_canon = canonicalize_clean(Path::new("/Media")).ok();
    if let Some(mc) = media_canon.filter(|m| allowed_roots.iter().any(|r| r == m)) {
        return Ok(mc);
    }
    if let Some(first) = allowed_roots.first() {
        return Ok(first.clone());
    }
    bail!("{}未配置任何允许访问的本地根目录", ACCESS_DENIED_PREFIX)
}

fn build_local_dir_entry(
    coord: &SyncCoordinator,
    ent: std::fs::DirEntry,
    cur_norm: &str,
    allowed_roots: &[PathBuf],
) -> Option<FmEntry> {
    let p = ent.path();
    // Never expose or follow symlinks that resolve outside allowed roots or into data_dir
    if check_symlink_confined(coord, &p, allowed_roots).is_err() {
        return None;
    }
    if let Ok(canon_child) = canonicalize_clean(&p) {
        if !is_path_within_allowed_roots(coord, &canon_child, allowed_roots) {
            return None;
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
    Some(FmEntry {
        id: full_s.clone(),
        name,
        path: full_s,
        parent_id: cur_norm.to_string(),
        is_dir,
        size,
        modified_time,
        ext,
        media_kind,
        strm_target,
    })
}

pub(super) async fn list_local_directory(
    coord: &SyncCoordinator,
    q: &FmListQuery,
) -> Result<FmListResp> {
    let allowed_roots = collect_allowed_local_roots(coord).await?;
    let coord_c = coord.clone();
    let req_path = q.path.clone();
    tokio::task::spawn_blocking(move || -> Result<FmListResp> {
        let target = resolve_local_list_target(&coord_c, &req_path, &allowed_roots)?;
        if !target.is_dir() {
            bail!("'{}' 不是目录", path_to_display_slash(&target));
        }
        let cur_norm = path_to_display_slash(&target);
        let mut entries = Vec::new();
        for rd in std::fs::read_dir(&target)? {
            let Ok(ent) = rd else { continue };
            if let Some(item) = build_local_dir_entry(&coord_c, ent, &cur_norm, &allowed_roots) {
                entries.push(item);
            }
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
    .map_err(|e| anyhow!("本地目录浏览任务异常: {}", e))?
}

fn matches_search_kind(kind: &str, is_dir: bool, media_kind: &str, ext: &str) -> bool {
    match kind {
        "dir" => is_dir,
        "video" => media_kind == "video",
        "strm" => media_kind == "strm",
        "subtitle" => media_kind == "subtitle",
        "image" => media_kind == "image",
        "meta" => matches!(ext, ".nfo" | ".xml" | ".json" | ".txt"),
        _ => true,
    }
}

fn build_local_search_entry(entry: &DirEntry, kw_low: &str, kind: &str) -> Option<FmEntry> {
    let p = entry.path();
    let name = entry.file_name().to_string_lossy().to_string();
    if !name.to_lowercase().contains(kw_low) {
        return None;
    }
    let is_dir = entry.file_type().is_dir();
    let (ext, media_kind) = classify_media_kind(&name, is_dir);
    if !matches_search_kind(kind, is_dir, &media_kind, ext.as_str()) {
        return None;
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
    Some(FmEntry {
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
    })
}

fn is_confined_search_path(data_dir: Option<&Path>, p: &Path, allowed_roots: &[PathBuf]) -> bool {
    if check_symlink_confined_for_data_dir(data_dir, p, allowed_roots).is_err() {
        return false;
    }
    let Ok(canon_p) = canonicalize_clean(p) else {
        return false;
    };
    is_path_within_allowed_roots_for_data_dir(data_dir, &canon_p, allowed_roots)
}

pub(super) async fn search_local_files(
    coord: &SyncCoordinator,
    q: &FmSearchQuery,
    kw: &str,
    limit: usize,
) -> Result<FmSearchResp> {
    let allowed_roots = collect_allowed_local_roots(coord).await?;
    let data_dir = coord.db.data_dir().map(Path::to_path_buf);
    let root_path = q.root_path.clone();
    let kw_owned = kw.to_string();
    let kind = q.kind.clone();
    tokio::task::spawn_blocking(move || {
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
            if entry.depth() == 0
                || !is_confined_search_path(data_dir.as_deref(), entry.path(), &allowed_roots)
            {
                continue;
            }
            scanned += 1;
            if scanned > 40_000 {
                truncated = true;
                break;
            }
            if let Some(item) = build_local_search_entry(&entry, &kw_low, kind.as_str()) {
                entries.push(item);
                if entries.len() >= limit {
                    truncated = true;
                    break;
                }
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
    .map_err(|e| anyhow!("local search task failed: {}", e))?
}
