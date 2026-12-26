mod inspect;
mod ops;
mod stash_io;
mod transfer;

use super::types::{LocalMoveConflictPolicy, NonTaskStrmMode};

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

#[derive(Debug, Clone, Copy)]
pub(super) struct LocalMoveOptions<'a> {
    pub policy: LocalMoveConflictPolicy,
    pub strm_mode: NonTaskStrmMode,
    pub rewrite_from: &'a str,
    pub rewrite_to: &'a str,
    pub protect_subtitles: bool,
}

impl<'a> LocalMoveOptions<'a> {
    pub(super) const fn new(
        policy: LocalMoveConflictPolicy,
        strm_mode: NonTaskStrmMode,
        rewrite_from: &'a str,
        rewrite_to: &'a str,
    ) -> Self {
        Self {
            policy,
            strm_mode,
            rewrite_from,
            rewrite_to,
            protect_subtitles: false,
        }
    }

    pub(super) const fn with_protect_subtitles(mut self, protect_subtitles: bool) -> Self {
        self.protect_subtitles = protect_subtitles;
        self
    }
}

pub(super) use inspect::count_local_media_for_item;
#[cfg(test)]
pub(super) use ops::{is_inside_move_stash, move_file_with_policy, prune_empty_dirs_up_to};
pub(super) use stash_io::{reclaim_stashed_meta_to_target, stash_local_meta_to_dir};
pub(super) use transfer::{move_local_folder_tree, move_single_video_paired_local_files};
