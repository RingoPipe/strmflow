mod context;
mod mutation;
mod resolve;

pub use context::{
    check_symlink_confined_for_data_dir, is_path_within_allowed_roots_for_data_dir,
    LocalConfinementContext,
};
pub use mutation::{
    resolve_allowed_existing_mutation_path_with_roots_for_data_dir,
    resolve_allowed_existing_strict_descendant_with_roots_for_data_dir, ResolvedLocalMutationPath,
};
pub use resolve::{
    resolve_allowed_existing_path_with_roots_for_data_dir,
    resolve_allowed_target_path_with_roots_for_data_dir,
};
