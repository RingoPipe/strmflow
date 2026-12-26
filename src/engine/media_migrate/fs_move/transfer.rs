use super::super::strm_rewrite::is_strm_file;
use super::super::types::{LocalMoveConflictPolicy, NonTaskStrmMode};
use super::ops::{
    handle_strm_file, is_inside_move_stash, move_file_with_policy, prune_empty_dirs_up_to,
};
use super::LocalMoveCounts;
use crate::metadata::{extract_shared_episode_or_base_prefix, is_paired_to_stem, is_subtitle_file};
use crate::path_utils::to_windows_io_path;
use anyhow::Result;
use std::path::{Path, PathBuf};

#[allow(clippy::too_many_arguments)]
pub(in crate::engine::media_migrate) fn move_local_folder_tree_with_options(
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
            handle_strm_file(
                &src_orig,
                &dst_p,
                policy,
                strm_mode,
                rewrite_from,
                rewrite_to,
                &mut counts,
            )?;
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

pub(in crate::engine::media_migrate) fn move_local_folder_tree(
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
pub(in crate::engine::media_migrate) fn move_single_video_paired_local_files_with_options(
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
            handle_strm_file(
                &src_file,
                &dst_file,
                policy,
                strm_mode,
                rewrite_from,
                rewrite_to,
                &mut counts,
            )?;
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
pub(in crate::engine::media_migrate) fn move_single_video_paired_local_files(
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
