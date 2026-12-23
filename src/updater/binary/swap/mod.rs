mod replace;
mod restart;
mod staging;
mod verify;

pub(super) use replace::is_transient_rename_lock_error;
#[cfg(test)]
pub(crate) use replace::rollback_rename_with_retry;
pub use replace::{replace_executable_atomically, restore_backup_executable};
pub use restart::perform_self_restart;
#[cfg(test)]
pub(super) use staging::copy_reader_to_synced_file;
pub use staging::{
    backup_path_for, cleanup_stale_backup, resolve_canonical_current_exe, resolve_canonical_exe,
};
pub use verify::smoke_test_binary;
#[cfg(all(unix, test))]
pub(crate) use verify::smoke_test_binary_with_timeout;
