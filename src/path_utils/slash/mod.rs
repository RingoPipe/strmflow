mod ancestor_set;
mod normalize;
mod root;

pub use ancestor_set::AncestorPrefixSet;
pub use normalize::{
    is_strict_descendant_normalized, is_strict_descendant_path, norm_slash_path,
    norm_slash_path_cow, parent_slash_path, posix_parent_dir,
};
pub use root::{classify_slash_path_root, is_absolute_path_str, SlashPathRoot};
