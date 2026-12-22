#![warn(clippy::too_many_lines)]

mod atomic_io;
mod compare;
mod perms;
mod sanitize;
mod slash;
mod windows_io;

pub use atomic_io::{
    atomic_copy_file, atomic_copy_file_no_clobber, atomic_copy_file_no_clobber_cancellable,
    atomic_write_file, atomic_write_file_synced, compact_temp_token, replace_file_atomically,
    unique_sibling_tmp_path, ATOMIC_TMP_FILE_PREFIX, ATOMIC_TMP_FILE_SUFFIX,
    LEGACY_ATOMIC_TMP_FILE_PREFIX,
};
pub use compare::{
    component_eq_case_insensitive, path_eq, path_eq_or_starts_with,
    path_eq_or_starts_with_case_insensitive, path_lookup_key, path_lookup_key_for_mode,
    path_strictly_within, PathLookupKey, PathLookupMode, PathLookupSet,
};
pub use perms::{
    create_dir_all_inheriting_perms, create_dir_all_inheriting_perms_async,
    sync_dir_perms_from_parent, sync_file_path_perms_from_parent, sync_file_perms_from_parent,
};
pub use sanitize::{
    is_windows_reserved_device_name, sanitize_local_segment, sanitize_windows_local_rel_path,
    sanitize_windows_local_segment, segment_needs_windows_sanitize_fallback,
};
pub use slash::{
    classify_slash_path_root, is_absolute_path_str, is_strict_descendant_normalized,
    is_strict_descendant_path, norm_slash_path, norm_slash_path_cow, parent_slash_path,
    posix_parent_dir, AncestorPrefixSet, SlashPathRoot,
};
pub use windows_io::{
    canonicalize_clean, has_windows_unc_device_prefix, strip_windows_verbatim_prefix,
    strip_windows_verbatim_prefix_str, to_windows_io_path,
};

#[cfg(test)]
pub(crate) use atomic_io::ATOMIC_COPY_CHUNK_BYTES;
#[cfg(test)]
mod tests;
