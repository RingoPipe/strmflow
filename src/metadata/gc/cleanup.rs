use super::super::matcher::{
    is_subtitle_file, tracked_read_dir, FOLDER_PUBLIC_FILES, FOLDER_PUBLIC_SUBDIRS,
};
use crate::path_utils::{canonicalize_clean, path_strictly_within, to_windows_io_path};
use anyhow::Result;
use regex::Regex;
use std::collections::HashSet;
use std::path::{Component, Path, PathBuf};
use std::sync::OnceLock;

pub(super) fn is_safely_within_root(dir: &Path, strm_root: &Path) -> bool {
    if dir.components().any(|c| matches!(c, Component::ParentDir))
        || !path_strictly_within(dir, strm_root)
    {
        return false;
    }
    let Ok(rel) = dir.strip_prefix(strm_root) else {
        return false;
    };
    let mut cur = strm_root.to_path_buf();
    for comp in rel.components() {
        match comp {
            Component::Normal(seg) => {
                cur.push(seg);
                let io_cur = to_windows_io_path(&cur);
                match std::fs::symlink_metadata(io_cur.as_ref()) {
                    Ok(meta) if meta.file_type().is_symlink() => return false,
                    Ok(_) => {}
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => break,
                    Err(_) => return false,
                }
            }
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => return false,
        }
    }
    let Ok(canon_root) = canonicalize_clean(strm_root) else {
        return false;
    };
    let io_dir = to_windows_io_path(dir);
    if std::fs::symlink_metadata(io_dir.as_ref()).is_ok() {
        let Ok(canon_dir) = canonicalize_clean(dir) else {
            return false;
        };
        if !path_strictly_within(&canon_dir, &canon_root) {
            return false;
        }
    }
    true
}

pub(super) fn clean_folder_public_assets_from_entries(
    folder: &Path,
    entries: &[(PathBuf, String, bool)],
    protect_subtitles: bool,
    clean_empty_folder: bool,
    dry_run: bool,
    removed: &mut Vec<PathBuf>,
    removed_set: &mut HashSet<PathBuf>,
) -> Result<()> {
    for (p, fname, is_dir) in entries {
        if removed_set.contains(p)
            || (!dry_run && std::fs::symlink_metadata(to_windows_io_path(p).as_ref()).is_err())
        {
            continue;
        }
        let name_lower = fname.to_lowercase();
        if *is_dir {
            if FOLDER_PUBLIC_SUBDIRS.contains(&name_lower.as_str()) {
                remove_path(p, dry_run)?;
                if removed_set.insert(p.clone()) {
                    removed.push(p.clone());
                }
            }
        } else {
            if protect_subtitles && is_subtitle_file(&name_lower) {
                continue;
            }
            if FOLDER_PUBLIC_FILES.contains(&name_lower.as_str())
                || name_lower.starts_with("season")
                || name_lower.ends_with(".nfo")
                || name_lower.ends_with("-mediainfo.json")
                || name_lower.ends_with(".bif")
            {
                remove_path(p, dry_run)?;
                if removed_set.insert(p.clone()) {
                    removed.push(p.clone());
                }
            }
        }
    }

    if clean_empty_folder
        && !dry_run
        && std::fs::remove_dir(to_windows_io_path(folder).as_ref()).is_ok()
    {
        let folder_buf = folder.to_path_buf();
        if removed_set.insert(folder_buf.clone()) {
            removed.push(folder_buf);
        }
    }
    Ok(())
}

pub(super) fn clean_folder_public_assets_dedup(
    folder: &Path,
    protect_subtitles: bool,
    clean_empty_folder: bool,
    dry_run: bool,
    removed: &mut Vec<PathBuf>,
    removed_set: &mut HashSet<PathBuf>,
) -> Result<()> {
    let io_folder = to_windows_io_path(folder);
    let Ok(meta) = std::fs::symlink_metadata(io_folder.as_ref()) else {
        return Ok(());
    };
    if meta.file_type().is_symlink() || !meta.is_dir() {
        return Ok(());
    }
    let mut entries: Vec<(PathBuf, String, bool)> = Vec::new();
    for entry in tracked_read_dir(folder)? {
        let entry = entry?;
        let p = entry.path();
        let is_dir = entry.file_type().is_ok_and(|ft| ft.is_dir());
        let fname = entry.file_name().to_string_lossy().to_string();
        entries.push((p, fname, is_dir));
    }
    clean_folder_public_assets_from_entries(
        folder,
        &entries,
        protect_subtitles,
        clean_empty_folder,
        dry_run,
        removed,
        removed_set,
    )
}

pub(in crate::metadata) fn clean_folder_public_assets(
    folder: &Path,
    protect_subtitles: bool,
    clean_empty_folder: bool,
    dry_run: bool,
    removed: &mut Vec<PathBuf>,
) -> Result<()> {
    let mut removed_set: HashSet<PathBuf> = removed.iter().cloned().collect();
    clean_folder_public_assets_dedup(
        folder,
        protect_subtitles,
        clean_empty_folder,
        dry_run,
        removed,
        &mut removed_set,
    )
}

pub(in crate::metadata) fn parse_season_number(dir: &Path) -> Option<u32> {
    static S_RE: OnceLock<Regex> = OnceLock::new();
    let re = S_RE.get_or_init(|| {
        Regex::new(r"(?i)^season\s*(\d+)$|^s(\d+)$").expect("valid season directory regex")
    });
    let name = dir.file_name()?.to_str()?;
    let caps = re.captures(name.trim())?;
    caps.get(1)
        .or_else(|| caps.get(2))?
        .as_str()
        .parse::<u32>()
        .ok()
}

pub(super) fn remove_path(p: &Path, dry_run: bool) -> Result<()> {
    if dry_run {
        return Ok(());
    }
    let io_p = crate::path_utils::to_windows_io_path(p);
    let meta = match std::fs::symlink_metadata(io_p.as_ref()) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e.into()),
    };
    let ft = meta.file_type();
    #[cfg(windows)]
    {
        use std::os::windows::fs::FileTypeExt;
        if ft.is_symlink_dir() {
            std::fs::remove_dir(io_p.as_ref())?;
            return Ok(());
        }
    }
    if !ft.is_symlink() && meta.is_dir() {
        std::fs::remove_dir_all(io_p.as_ref())?;
    } else {
        std::fs::remove_file(io_p.as_ref())?;
    }
    Ok(())
}
