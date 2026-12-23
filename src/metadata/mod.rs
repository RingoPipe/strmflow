mod folder_delete;
mod gc;
mod matcher;
mod nfo;
mod sync;
#[cfg(test)]
mod tests;

pub use folder_delete::{
    smart_delete_local_folder_subtree, smart_delete_local_folder_subtree_async,
    SmartFolderDeleteResult,
};
pub use gc::{
    gc_after_strm_deleted, gc_after_strms_deleted_batch, gc_after_strms_deleted_batch_async,
};
pub use matcher::{
    count_surviving_main_strms, count_surviving_main_strms_up_to,
    extract_shared_episode_or_base_prefix, has_any_surviving_main_strm, has_surviving_main_strm,
    is_paired_to_stem, is_stream_tech_cache, is_subtitle_file,
};
#[cfg(test)]
pub(crate) use matcher::{
    test_count_surviving_calls_for_dir, test_read_dir_calls_for_dir,
    test_reset_count_surviving_calls_for_dir, test_reset_read_dir_calls_for_dir,
};
pub use nfo::{parse_nfo_file, parse_nfo_str, ParsedNfoMetadata};
pub use sync::{
    compute_file_md5, compute_file_md5_async, evaluate_alive_metadata,
    evaluate_cloud_alive_metadata, AliveMetaDecision, AliveMetaInput, CloudAliveMetaInput,
};
#[cfg(test)]
pub(crate) use sync::{test_md5_calls_for_path, test_reset_md5_calls_for_path};
