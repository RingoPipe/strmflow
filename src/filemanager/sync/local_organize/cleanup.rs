use super::scan::LocalMediaTreeIndex;
use crate::filemanager::blocking::check_blocking_fs_cancelled;
use crate::filemanager::security::path_to_display_slash;
use crate::filemanager::types::{FmLocalOrganizeItem, FmLocalOrganizeResp};
use crate::strm::file_ext_lower;
use anyhow::Result;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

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
    if std::fs::symlink_metadata(path)
        .map(|m| m.file_type().is_symlink())
        .unwrap_or(false)
    {
        resp.errors
            .push(format!("{}: 拒绝删除符号链接", path.display()));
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

pub(super) fn clean_zero_byte_files(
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
                path: path_to_display_slash(f),
                detail: "0 字节空文件".into(),
            });
        }
    }
    Ok(())
}

pub(super) fn clean_orphan_meta_files(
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
                path: path_to_display_slash(f),
                detail: "所在目录无对应视频或 STRM".into(),
            });
        }
    }
    Ok(())
}

pub(super) fn clean_empty_directories(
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
                .map(|mut rd| rd.all(|res| res.is_ok_and(|e| deleted_paths.contains(&e.path()))))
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
                path: path_to_display_slash(&d),
                detail: "空文件夹".into(),
            });
        }
    }
    Ok(())
}
