mod guard;
mod policy;
mod rel_path;
mod roots;
mod scoped_root;

pub use guard::{
    canonicalize_clean, default_log_dir_canonical, is_access_denied_error, is_direct_symlink,
    is_in_data_dir_path, is_protected_system_path, is_protected_system_path_lexical,
    path_to_display_slash, strip_trailing_separators, strip_windows_verbatim_prefix,
    strip_windows_verbatim_prefix_str, validate_single_name, ACCESS_DENIED_PREFIX,
};
pub use policy::{
    resolve_operator_allowed_local_bases_for_policy, validate_local_root_with_policy,
    validate_log_dir_with_policy, validate_mount_sign_file_lexical,
    validate_mount_sign_file_with_policy, LocalConfinementPolicy, MountSignFilePolicy,
};
pub use roots::{
    check_symlink_confined_for_data_dir, is_path_within_allowed_roots_for_data_dir,
    resolve_allowed_existing_mutation_path_with_roots_for_data_dir,
    resolve_allowed_existing_path_with_roots_for_data_dir,
    resolve_allowed_existing_strict_descendant_with_roots_for_data_dir,
    resolve_allowed_target_path_with_roots_for_data_dir, LocalConfinementContext,
    ResolvedLocalMutationPath,
};
pub use scoped_root::{join_rel_path, safe_join_under_root, ScopedRootValidator};

#[cfg(test)]
pub(crate) use guard::{
    is_ancestor_of_data_dir_path, is_in_data_dir_lexical, overlaps_data_dir_path,
};
#[cfg(test)]
mod tests;
