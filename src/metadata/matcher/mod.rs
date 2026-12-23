mod patterns;
mod surviving;
mod tracking;

pub use patterns::{
    extract_shared_episode_or_base_prefix, is_paired_to_stem, is_stream_tech_cache,
    is_subtitle_file,
};
pub(super) use patterns::{matches_any_paired_stem, FOLDER_PUBLIC_FILES, FOLDER_PUBLIC_SUBDIRS};
pub use surviving::{
    count_surviving_main_strms, count_surviving_main_strms_up_to, has_any_surviving_main_strm,
    has_surviving_main_strm,
};
pub(super) use surviving::{
    has_surviving_main_strm_excluding, has_surviving_main_strm_excluding_set,
    is_ignored_aux_dirname,
};
pub(super) use tracking::tracked_read_dir;
#[cfg(test)]
pub(crate) use tracking::{
    test_count_surviving_calls_for_dir, test_read_dir_calls_for_dir,
    test_reset_count_surviving_calls_for_dir, test_reset_read_dir_calls_for_dir,
};
