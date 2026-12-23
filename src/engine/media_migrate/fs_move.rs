use super::strm_rewrite::{is_strm_file, rewrite_strm_file_with_prefix};
use super::types::{LocalMoveConflictPolicy, NonTaskStrmMode, MOVE_STASH_DIR_NAME};
use crate::metadata::{extract_shared_episode_or_base_prefix, is_paired_to_stem, is_subtitle_file};
use crate::path_utils::{
    atomic_copy_file, create_dir_all_inheriting_perms, path_eq, path_strictly_within,
    sync_file_path_perms_from_parent, to_windows_io_path,
};
use anyhow::{Context, Result};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(super) struct LocalMoveCounts {
    pub moved_meta_files: usize,
    pub rewritten_strms: usize,
    pub removed_old_strms: usize,
    pub skipped_conflicts: usize,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(super) struct LocalInspectCounts {
    pub strm_count: usize,
    pub meta_count: usize,
    pub conflict_count: usize,
}

pub(super) fn is_inside_move_stash(path: &Path) -> bool {
    path.components()
        .any(|c| c.as_os_str().to_string_lossy() == MOVE_STASH_DIR_NAME)
}

fn should_overwrite_target(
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

pub(super) fn move_file_with_policy(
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

pub(super) fn prune_empty_dirs_up_to(start_dir: &Path, stop_root: &Path) {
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

#[allow(clippy::too_many_arguments)]
pub(super) fn move_local_folder_tree_with_options(
    src_dir: &Path,
    dst_dir: &Path,
    src_stop_root: &Path,
    policy: LocalMoveConflictPolicy,
    strm_mode: NonTaskStrmMode,
    rewrite_from: &str,
    rewrite_to: &str,
    protect_subtitles: bool,
) -> Result<LocalMoveCounts> {
    let mut counts = LocalMoveCounts::default();
    let src_io = to_windows_io_path(src_dir);
    if !src_io.is_dir() {
        return Ok(counts);
    }
    let mut dirs_to_prune: Vec<PathBuf> = Vec::new();
    for entry in walkdir::WalkDir::new(src_io.as_ref())
        .follow_links(false)
        .contents_first(true)
        .into_iter()
        .flatten()
    {
        let p = entry.path();
        let Ok(rel) = p.strip_prefix(src_io.as_ref()) else {
            continue;
        };
        if rel.as_os_str().is_empty() || is_inside_move_stash(rel) {
            continue;
        }
        let dst_p = dst_dir.join(rel);
        if entry.file_type().is_dir() {
            dirs_to_prune.push(src_dir.join(rel));
            continue;
        }
        if !entry.file_type().is_file() {
            continue;
        }
        let src_orig = src_dir.join(rel);
        if is_strm_file(&src_orig) {
            match strm_mode {
                NonTaskStrmMode::RegenerateByTask => {
                    if !path_eq(&src_orig, &dst_p) {
                        let _ = std::fs::remove_file(to_windows_io_path(&src_orig));
                    }
                    counts.removed_old_strms += 1;
                }
                NonTaskStrmMode::MetaOnly => {}
                NonTaskStrmMode::RewritePrefix => {
                    if path_eq(&src_orig, &dst_p) {
                        rewrite_strm_file_with_prefix(&src_orig, &dst_p, rewrite_from, rewrite_to)?;
                        counts.rewritten_strms += 1;
                    } else if should_overwrite_target(&src_orig, &dst_p, policy)? {
                        rewrite_strm_file_with_prefix(&src_orig, &dst_p, rewrite_from, rewrite_to)?;
                        let _ = std::fs::remove_file(to_windows_io_path(&src_orig));
                        counts.rewritten_strms += 1;
                    } else {
                        let _ = std::fs::remove_file(to_windows_io_path(&src_orig));
                        counts.skipped_conflicts += 1;
                    }
                }
            }
            continue;
        }
        if protect_subtitles
            && src_orig
                .file_name()
                .and_then(|n| n.to_str())
                .is_some_and(is_subtitle_file)
        {
            continue;
        }
        if move_file_with_policy(&src_orig, &dst_p, policy)? {
            counts.moved_meta_files += 1;
        } else {
            counts.skipped_conflicts += 1;
        }
    }
    for dir in dirs_to_prune {
        let _ = std::fs::remove_dir(to_windows_io_path(&dir));
    }
    prune_empty_dirs_up_to(src_dir, src_stop_root);
    Ok(counts)
}

pub(super) fn move_local_folder_tree(
    src_dir: &Path,
    dst_dir: &Path,
    src_stop_root: &Path,
    policy: LocalMoveConflictPolicy,
    strm_mode: NonTaskStrmMode,
    rewrite_from: &str,
    rewrite_to: &str,
) -> Result<LocalMoveCounts> {
    move_local_folder_tree_with_options(
        src_dir,
        dst_dir,
        src_stop_root,
        policy,
        strm_mode,
        rewrite_from,
        rewrite_to,
        false,
    )
}

#[allow(clippy::too_many_arguments)]
pub(super) fn move_single_video_paired_local_files_with_options(
    src_dir: &Path,
    dst_dir: &Path,
    video_name: &str,
    src_stop_root: &Path,
    policy: LocalMoveConflictPolicy,
    strm_mode: NonTaskStrmMode,
    rewrite_from: &str,
    rewrite_to: &str,
    protect_subtitles: bool,
) -> Result<LocalMoveCounts> {
    let mut counts = LocalMoveCounts::default();
    let src_io = to_windows_io_path(src_dir);
    if !src_io.is_dir() {
        return Ok(counts);
    }
    let stem = Path::new(video_name)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or(video_name);
    let shared_prefix = extract_shared_episode_or_base_prefix(stem);
    let expected_strm_name = format!("{}.strm", stem);

    let Ok(rd) = std::fs::read_dir(src_io.as_ref()) else {
        return Ok(counts);
    };
    for ent in rd.flatten() {
        let Ok(ft) = ent.file_type() else {
            continue;
        };
        if !ft.is_file() {
            continue;
        }
        let fname = ent.file_name().to_string_lossy().to_string();
        let src_file = src_dir.join(&fname);
        let dst_file = dst_dir.join(&fname);
        if fname.eq_ignore_ascii_case(&expected_strm_name) {
            match strm_mode {
                NonTaskStrmMode::RegenerateByTask => {
                    if !path_eq(&src_file, &dst_file) {
                        let _ = std::fs::remove_file(to_windows_io_path(&src_file));
                    }
                    counts.removed_old_strms += 1;
                }
                NonTaskStrmMode::MetaOnly => {}
                NonTaskStrmMode::RewritePrefix => {
                    if path_eq(&src_file, &dst_file) {
                        rewrite_strm_file_with_prefix(
                            &src_file,
                            &dst_file,
                            rewrite_from,
                            rewrite_to,
                        )?;
                        counts.rewritten_strms += 1;
                    } else if should_overwrite_target(&src_file, &dst_file, policy)? {
                        rewrite_strm_file_with_prefix(
                            &src_file,
                            &dst_file,
                            rewrite_from,
                            rewrite_to,
                        )?;
                        let _ = std::fs::remove_file(to_windows_io_path(&src_file));
                        counts.rewritten_strms += 1;
                    } else {
                        let _ = std::fs::remove_file(to_windows_io_path(&src_file));
                        counts.skipped_conflicts += 1;
                    }
                }
            }
            continue;
        }
        if is_strm_file(&src_file) {
            continue;
        }
        if protect_subtitles && is_subtitle_file(&fname) {
            continue;
        }
        let paired = is_paired_to_stem(&fname, stem)
            || shared_prefix
                .as_deref()
                .is_some_and(|pref| is_paired_to_stem(&fname, pref));
        if paired {
            if move_file_with_policy(&src_file, &dst_file, policy)? {
                counts.moved_meta_files += 1;
            } else {
                counts.skipped_conflicts += 1;
            }
        }
    }
    prune_empty_dirs_up_to(src_dir, src_stop_root);
    Ok(counts)
}

#[allow(clippy::too_many_arguments)]
pub(super) fn move_single_video_paired_local_files(
    src_dir: &Path,
    dst_dir: &Path,
    video_name: &str,
    src_stop_root: &Path,
    policy: LocalMoveConflictPolicy,
    strm_mode: NonTaskStrmMode,
    rewrite_from: &str,
    rewrite_to: &str,
) -> Result<LocalMoveCounts> {
    move_single_video_paired_local_files_with_options(
        src_dir,
        dst_dir,
        video_name,
        src_stop_root,
        policy,
        strm_mode,
        rewrite_from,
        rewrite_to,
        false,
    )
}

pub(super) fn count_local_media_for_item(
    src_path: &Path,
    dst_path: Option<&Path>,
    is_dir: bool,
    item_name: &str,
) -> LocalInspectCounts {
    let mut out = LocalInspectCounts::default();
    if is_dir {
        let src_io = to_windows_io_path(src_path);
        if !src_io.is_dir() {
            return out;
        }
        for entry in walkdir::WalkDir::new(src_io.as_ref())
            .follow_links(false)
            .into_iter()
            .flatten()
        {
            if !entry.file_type().is_file() {
                continue;
            }
            let Ok(rel) = entry.path().strip_prefix(src_io.as_ref()) else {
                continue;
            };
            if is_inside_move_stash(rel) {
                continue;
            }
            if is_strm_file(entry.path()) {
                out.strm_count += 1;
            } else {
                out.meta_count += 1;
                if let Some(d_base) = dst_path {
                    if to_windows_io_path(&d_base.join(rel)).exists() {
                        out.conflict_count += 1;
                    }
                }
            }
        }
        return out;
    }

    let Some(src_dir) = src_path.parent() else {
        return out;
    };
    let dst_dir = dst_path.and_then(Path::parent);
    let stem = Path::new(item_name)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or(item_name);
    let shared_prefix = extract_shared_episode_or_base_prefix(stem);
    let expected_strm = format!("{}.strm", stem);
    let Ok(rd) = std::fs::read_dir(to_windows_io_path(src_dir)) else {
        return out;
    };
    for ent in rd.flatten() {
        if !ent.file_type().is_ok_and(|t| t.is_file()) {
            continue;
        }
        let fname = ent.file_name().to_string_lossy().to_string();
        if fname.eq_ignore_ascii_case(&expected_strm) {
            out.strm_count += 1;
            continue;
        }
        if Path::new(&fname)
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|ext| ext.eq_ignore_ascii_case("strm"))
        {
            continue;
        }
        let paired = is_paired_to_stem(&fname, stem)
            || shared_prefix
                .as_deref()
                .is_some_and(|pref| is_paired_to_stem(&fname, pref));
        if paired {
            out.meta_count += 1;
            if let Some(dd) = dst_dir {
                if to_windows_io_path(&dd.join(&fname)).exists() {
                    out.conflict_count += 1;
                }
            }
        }
    }
    out
}

pub(super) fn stash_local_meta_to_dir(
    src_local: &Path,
    stash_dir: &Path,
    src_stop_root: &Path,
    is_dir: bool,
    item_name: &str,
    protect_subtitles: bool,
) -> Result<usize> {
    if is_dir {
        let counts = move_local_folder_tree_with_options(
            src_local,
            stash_dir,
            src_stop_root,
            LocalMoveConflictPolicy::Overwrite,
            NonTaskStrmMode::MetaOnly,
            "",
            "",
            protect_subtitles,
        )?;
        return Ok(counts.moved_meta_files);
    }
    let Some(src_dir) = src_local.parent() else {
        return Ok(0);
    };
    let counts = move_single_video_paired_local_files_with_options(
        src_dir,
        stash_dir,
        item_name,
        src_stop_root,
        LocalMoveConflictPolicy::Overwrite,
        NonTaskStrmMode::MetaOnly,
        "",
        "",
        protect_subtitles,
    )?;
    Ok(counts.moved_meta_files)
}

pub(super) fn reclaim_stashed_meta_to_target(
    stash_dir: &Path,
    dst_local_dir: &Path,
    policy: LocalMoveConflictPolicy,
) -> Result<LocalMoveCounts> {
    let counts = move_local_folder_tree(
        stash_dir,
        dst_local_dir,
        stash_dir.parent().unwrap_or(stash_dir),
        policy,
        NonTaskStrmMode::RegenerateByTask,
        "",
        "",
    )?;
    let _ = std::fs::remove_dir_all(to_windows_io_path(stash_dir));
    Ok(counts)
}
