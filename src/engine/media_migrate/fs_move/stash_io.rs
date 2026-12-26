use super::super::types::{LocalMoveConflictPolicy, NonTaskStrmMode};
use super::transfer::{move_local_folder_tree, move_single_video_paired_local_files};
use super::{LocalMoveCounts, LocalMoveOptions};
use crate::path_utils::to_windows_io_path;
use anyhow::Result;
use std::path::Path;

pub(in crate::engine::media_migrate) fn stash_local_meta_to_dir(
    src_local: &Path,
    stash_dir: &Path,
    src_stop_root: &Path,
    is_dir: bool,
    item_name: &str,
    protect_subtitles: bool,
) -> Result<usize> {
    let opts = LocalMoveOptions::new(
        LocalMoveConflictPolicy::Overwrite,
        NonTaskStrmMode::MetaOnly,
        "",
        "",
    )
    .with_protect_subtitles(protect_subtitles);
    if is_dir {
        let counts = move_local_folder_tree(src_local, stash_dir, src_stop_root, opts)?;
        return Ok(counts.moved_meta_files);
    }
    let Some(src_dir) = src_local.parent() else {
        return Ok(0);
    };
    let counts =
        move_single_video_paired_local_files(src_dir, stash_dir, item_name, src_stop_root, opts)?;
    Ok(counts.moved_meta_files)
}

pub(in crate::engine::media_migrate) fn reclaim_stashed_meta_to_target(
    stash_dir: &Path,
    dst_local_dir: &Path,
    policy: LocalMoveConflictPolicy,
) -> Result<LocalMoveCounts> {
    let opts = LocalMoveOptions::new(policy, NonTaskStrmMode::RegenerateByTask, "", "");
    let counts = move_local_folder_tree(
        stash_dir,
        dst_local_dir,
        stash_dir.parent().unwrap_or(stash_dir),
        opts,
    )?;
    let _ = std::fs::remove_dir_all(to_windows_io_path(stash_dir));
    Ok(counts)
}
