mod apply;
mod archive;
mod assets;
mod cleanup;
mod download;
mod swap;
#[cfg(test)]
mod tests;

pub use apply::{
    apply_native_binary_update, apply_native_binary_update_with_cancel, BinaryUpdateSpec,
};
#[cfg(test)]
pub(crate) use archive::extract_binary_from_archive_with_limit;
#[cfg(test)]
pub(crate) use assets::verify_sha256_hex;
pub use assets::{current_release_asset_spec, release_asset_spec_for, verify_sha256_sums};
pub use cleanup::{
    cleanup_stale_update_artifacts, cleanup_stale_update_artifacts_in, spawn_stale_backup_cleanup,
    UpdaterCleanupReport, SELF_UPDATE_TEMP_DIR_PREFIX,
};
#[cfg(test)]
pub(crate) use download::{download_file_with_sha256, download_text_with_limit};
#[cfg(test)]
pub(crate) use swap::rollback_rename_with_retry;
#[cfg(all(unix, test))]
pub(crate) use swap::smoke_test_binary_with_timeout;
pub use swap::{
    backup_path_for, cleanup_stale_backup, perform_self_restart, replace_executable_atomically,
    resolve_canonical_current_exe, resolve_canonical_exe, restore_backup_executable,
    smoke_test_binary,
};
