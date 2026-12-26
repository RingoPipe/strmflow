mod inspect;
mod ops;
mod stash_io;
mod transfer;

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

pub(super) use inspect::count_local_media_for_item;
#[allow(unused_imports)]
pub(super) use ops::{is_inside_move_stash, move_file_with_policy, prune_empty_dirs_up_to};
pub(super) use stash_io::{reclaim_stashed_meta_to_target, stash_local_meta_to_dir};
#[allow(unused_imports)]
pub(super) use transfer::{
    move_local_folder_tree, move_local_folder_tree_with_options,
    move_single_video_paired_local_files, move_single_video_paired_local_files_with_options,
};
