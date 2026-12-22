mod roots;
#[cfg(test)]
mod tests;

use crate::engine::SyncCoordinator;
use crate::path_confinement::{
    default_log_dir_canonical, is_in_data_dir_path, validate_local_root_with_policy,
    validate_log_dir_with_policy, LocalConfinementPolicy,
};
use anyhow::Result;
use std::path::{Path, PathBuf};

#[cfg(test)]
pub(super) use crate::path_confinement::resolve_allowed_existing_strict_descendant_with_roots_for_data_dir;
pub use crate::path_confinement::{
    canonicalize_clean, is_access_denied_error, is_direct_symlink, is_protected_system_path,
    is_protected_system_path_lexical, path_to_display_slash, strip_trailing_separators,
    strip_windows_verbatim_prefix, strip_windows_verbatim_prefix_str,
    validate_mount_sign_file_lexical, validate_mount_sign_file_with_policy, validate_single_name,
    LocalConfinementContext, MountSignFilePolicy, ResolvedLocalMutationPath, ACCESS_DENIED_PREFIX,
};
pub(super) use crate::path_confinement::{
    check_symlink_confined_for_data_dir, is_path_within_allowed_roots_for_data_dir,
    resolve_allowed_existing_mutation_path_with_roots_for_data_dir,
    resolve_allowed_existing_path_with_roots_for_data_dir,
    resolve_allowed_target_path_with_roots_for_data_dir,
};
pub(super) use roots::{
    check_symlink_confined, ensure_tree_has_no_escaping_symlinks_cancellable,
    is_path_within_allowed_roots, resolve_allowed_existing_mutation_path_with_roots,
    resolve_allowed_existing_path_with_roots, resolve_allowed_target_path_with_roots,
};
pub use roots::{
    collect_allowed_local_roots, init_local_root, resolve_allowed_existing_path,
    resolve_allowed_target_path,
};

pub fn is_in_data_dir(coord: &SyncCoordinator, p: &Path) -> bool {
    is_in_data_dir_path(coord.db.data_dir(), p)
}

pub fn has_operator_allowed_local_roots(coord: &SyncCoordinator) -> bool {
    LocalConfinementPolicy::from_coordinator(coord).has_operator_restrictions()
}

pub fn resolve_operator_allowed_local_bases(coord: &SyncCoordinator) -> Vec<PathBuf> {
    LocalConfinementPolicy::from_coordinator(coord).resolve_operator_allowed_local_bases()
}

/// Validates a configured local root (for `POST /api/fm/roots`, `PUT /api/config`,
/// `POST/PUT /api/tasks`, and `collect_allowed_local_roots`).
pub fn validate_configured_local_root(
    coord: &SyncCoordinator,
    raw_path: &str,
    require_existing: bool,
) -> Result<PathBuf> {
    let policy = LocalConfinementPolicy::from_coordinator(coord);
    validate_local_root_with_policy(&policy, raw_path, require_existing)
}

/// Validates a configured `logging.log_dir` path against protected system paths,
/// `--data-dir`, direct symlinks, and operator `STRMFLOW_ALLOWED_LOCAL_ROOTS`.
pub fn validate_log_dir(coord: &SyncCoordinator, raw_path: &str) -> Result<PathBuf> {
    let policy = LocalConfinementPolicy::from_coordinator(coord);
    let default_log_dir = default_log_dir_canonical();
    validate_log_dir_with_policy(&policy, raw_path, default_log_dir.as_deref())
}

#[allow(dead_code)]
pub fn validate_mount_sign_file(coord: &SyncCoordinator, raw_path: &str) -> Result<PathBuf> {
    let policy = MountSignFilePolicy::from_coordinator(coord);
    validate_mount_sign_file_with_policy(&policy, raw_path)
}
