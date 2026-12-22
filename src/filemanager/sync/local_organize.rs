use super::super::blocking::{
    check_blocking_fs_cancelled, run_blocking_fs_cancellable, BlockingFsTier,
};
use super::super::rename::VIDEO_EXTS;
use super::super::security::{
    check_symlink_confined_for_data_dir, collect_allowed_local_roots, is_protected_system_path,
    path_to_display_slash, resolve_allowed_existing_path_with_roots_for_data_dir,
    ACCESS_DENIED_PREFIX,
};
use super::super::types::{FmLocalOrganizeItem, FmLocalOrganizeReq, FmLocalOrganizeResp};
use crate::engine::SyncCoordinator;
use crate::strm::file_ext_lower;
use anyhow::{bail, Result};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use walkdir::WalkDir;

const META_ORGANIZE_EXTS: &[&str] = &[
    ".nfo", ".jpg", ".jpeg", ".png", ".webp", ".tbn", ".svg", ".ass", ".srt", ".ssa", ".sup",
];
const SHOW_ROOT_META_NAMES: &[&str] = &[
    "tvshow.nfo",
    "poster.jpg",
    "poster.png",
    "fanart.jpg",
    "fanart.png",
    "banner.jpg",
    "clearlogo.png",
    "clearart.png",
    "landscape.jpg",
    "thumb.jpg",
    "folder.jpg",
];

struct LocalMediaTreeIndex {
    dirs_with_media: HashSet<PathBuf>,
    dirs_with_descendant_media: HashSet<PathBuf>,
    all_files: Vec<PathBuf>,
    all_dirs: Vec<PathBuf>,
}

fn mark_ancestors_with_media(
    root: &Path,
    parent: &Path,
    dirs_with_descendant_media: &mut HashSet<PathBuf>,
) {
    let mut cur = parent.to_path_buf();
    while cur.starts_with(root) {
        dirs_with_descendant_media.insert(cur.clone());
        match cur.parent() {
            Some(pp) if pp != cur => cur = pp.to_path_buf(),
            _ => break,
        }
    }
}

fn index_local_media_tree(
    root: &Path,
    data_dir: Option<&Path>,
    allowed_roots: &[PathBuf],
    errors: &mut Vec<String>,
    cancel: &AtomicBool,
) -> Result<LocalMediaTreeIndex> {
    let mut index = LocalMediaTreeIndex {
        dirs_with_media: HashSet::new(),
        dirs_with_descendant_media: HashSet::new(),
        all_files: Vec::new(),
        all_dirs: Vec::new(),
    };

    for entry in WalkDir::new(root).follow_links(false).into_iter().flatten() {
        check_blocking_fs_cancelled(cancel, "本地目录整理")?;
        let p = entry.path().to_path_buf();
        if let Err(e) = check_symlink_confined_for_data_dir(data_dir, &p, allowed_roots) {
            errors.push(e.to_string());
            continue;
        }
        if entry.path_is_symlink() {
            // Never follow or delete symlinks during local organize
            continue;
        }
        if entry.file_type().is_dir() {
            if p != root {
                index.all_dirs.push(p);
            }
            continue;
        }
        if !entry.file_type().is_file() {
            continue;
        }
        let fname = entry.file_name().to_string_lossy();
        let ext = file_ext_lower(&fname);
        if ext == ".strm" || VIDEO_EXTS.contains(&ext.as_str()) {
            if let Some(parent) = p.parent() {
                index.dirs_with_media.insert(parent.to_path_buf());
                mark_ancestors_with_media(root, parent, &mut index.dirs_with_descendant_media);
            }
        }
        index.all_files.push(p);
    }

    Ok(index)
}

fn delete_or_record_file(
    path: &Path,
    dry_run: bool,
    deleted_paths: &mut HashSet<PathBuf>,
    resp: &mut FmLocalOrganizeResp,
) {
    if dry_run {
        deleted_paths.insert(path.to_path_buf());
        return;
    }
    match std::fs::remove_file(path) {
        Ok(_) => {
            resp.deleted_total += 1;
            deleted_paths.insert(path.to_path_buf());
        }
        Err(e) => resp.errors.push(format!("{}: {}", path.display(), e)),
    }
}

fn clean_zero_byte_files(
    all_files: &[PathBuf],
    dry_run: bool,
    deleted_paths: &mut HashSet<PathBuf>,
    resp: &mut FmLocalOrganizeResp,
    cancel: &AtomicBool,
) -> Result<()> {
    for f in all_files {
        check_blocking_fs_cancelled(cancel, "本地目录整理")?;
        let is_zero = std::fs::symlink_metadata(f)
            .map(|m| !m.file_type().is_symlink() && m.len() == 0)
            .unwrap_or(false);
        if !is_zero {
            continue;
        }
        resp.zero_files += 1;
        delete_or_record_file(f, dry_run, deleted_paths, resp);
        if resp.items.len() < 300 {
            resp.items.push(FmLocalOrganizeItem {
                kind: "zero_file".into(),
                path: f.to_string_lossy().replace('\\', "/"),
                detail: "0 字节空文件".into(),
            });
        }
    }
    Ok(())
}

fn clean_orphan_meta_files(
    index: &LocalMediaTreeIndex,
    dry_run: bool,
    deleted_paths: &mut HashSet<PathBuf>,
    resp: &mut FmLocalOrganizeResp,
    cancel: &AtomicBool,
) -> Result<()> {
    for f in &index.all_files {
        check_blocking_fs_cancelled(cancel, "本地目录整理")?;
        if deleted_paths.contains(f) {
            continue;
        }
        let fname = f
            .file_name()
            .map(|n| n.to_string_lossy().to_lowercase())
            .unwrap_or_default();
        let ext = file_ext_lower(&fname);
        if !META_ORGANIZE_EXTS.contains(&ext.as_str()) {
            continue;
        }
        let Some(parent) = f.parent() else { continue };
        if index.dirs_with_media.contains(parent) {
            continue;
        }
        // Protect show-root metadata if any child Season folder still has media
        if SHOW_ROOT_META_NAMES.contains(&fname.as_str())
            && index.dirs_with_descendant_media.contains(parent)
        {
            continue;
        }
        resp.orphan_metas += 1;
        delete_or_record_file(f, dry_run, deleted_paths, resp);
        if resp.items.len() < 300 {
            resp.items.push(FmLocalOrganizeItem {
                kind: "orphan_meta".into(),
                path: f.to_string_lossy().replace('\\', "/"),
                detail: "所在目录无对应视频或 STRM".into(),
            });
        }
    }
    Ok(())
}

fn clean_empty_directories(
    mut all_dirs: Vec<PathBuf>,
    dry_run: bool,
    deleted_paths: &mut HashSet<PathBuf>,
    resp: &mut FmLocalOrganizeResp,
    cancel: &AtomicBool,
) -> Result<()> {
    all_dirs.sort_by_key(|a| std::cmp::Reverse(a.components().count()));
    for d in all_dirs {
        check_blocking_fs_cancelled(cancel, "本地目录整理")?;
        let is_empty_after = if dry_run {
            std::fs::read_dir(&d)
                .map(|rd| rd.flatten().all(|e| deleted_paths.contains(&e.path())))
                .unwrap_or(false)
        } else {
            std::fs::read_dir(&d)
                .map(|mut rd| rd.next().is_none())
                .unwrap_or(false)
        };
        if !is_empty_after {
            continue;
        }
        resp.empty_dirs += 1;
        if dry_run {
            deleted_paths.insert(d.clone());
        } else {
            match std::fs::remove_dir(&d) {
                Ok(_) => {
                    resp.deleted_total += 1;
                    deleted_paths.insert(d.clone());
                }
                Err(e) => resp.errors.push(format!("{}: {}", d.display(), e)),
            }
        }
        if resp.items.len() < 300 {
            resp.items.push(FmLocalOrganizeItem {
                kind: "empty_dir".into(),
                path: d.to_string_lossy().replace('\\', "/"),
                detail: "空文件夹".into(),
            });
        }
    }
    Ok(())
}

pub async fn organize_local_dir(
    coord: &SyncCoordinator,
    req: &FmLocalOrganizeReq,
) -> Result<FmLocalOrganizeResp> {
    let allowed_roots = collect_allowed_local_roots(coord).await?;
    let data_dir = coord.db.data_dir().map(Path::to_path_buf);
    let root_path = req.root_path.clone();
    let dry_run = req.dry_run;
    let clean_zero_files = req.clean_zero_files;
    let clean_orphan_metas = req.clean_orphan_metas;
    let clean_empty_dirs = req.clean_empty_dirs;

    run_blocking_fs_cancellable(
        coord,
        BlockingFsTier::Bulk,
        "本地目录整理",
        move |cancel| {
            check_blocking_fs_cancelled(&cancel, "本地目录整理")?;
            let root = resolve_allowed_existing_path_with_roots_for_data_dir(
                data_dir.as_deref(),
                root_path.trim(),
                &allowed_roots,
            )?;
            if is_protected_system_path(&root) {
                bail!("{}禁止对系统根目录执行整理", ACCESS_DENIED_PREFIX);
            }
            if !root.is_dir() {
                bail!("本地目录 '{}' 不是目录", root_path);
            }

            let mut resp = FmLocalOrganizeResp {
                root_path: path_to_display_slash(&root),
                dry_run,
                empty_dirs: 0,
                orphan_metas: 0,
                zero_files: 0,
                deleted_total: 0,
                items: Vec::new(),
                errors: Vec::new(),
            };

            let index = index_local_media_tree(
                &root,
                data_dir.as_deref(),
                &allowed_roots,
                &mut resp.errors,
                &cancel,
            )?;
            let mut deleted_paths: HashSet<PathBuf> = HashSet::new();

            if clean_zero_files {
                clean_zero_byte_files(
                    &index.all_files,
                    dry_run,
                    &mut deleted_paths,
                    &mut resp,
                    &cancel,
                )?;
            }
            if clean_orphan_metas {
                clean_orphan_meta_files(&index, dry_run, &mut deleted_paths, &mut resp, &cancel)?;
            }
            if clean_empty_dirs {
                clean_empty_directories(
                    index.all_dirs,
                    dry_run,
                    &mut deleted_paths,
                    &mut resp,
                    &cancel,
                )?;
            }

            Ok(resp)
        },
    )
    .await
}
