mod data_dir;
mod normalize;
mod protected;

#[cfg(test)]
mod tests;

pub use crate::path_utils::{
    canonicalize_clean, strip_windows_verbatim_prefix, strip_windows_verbatim_prefix_str,
};
use anyhow::{bail, Result};

#[cfg(test)]
pub(crate) use data_dir::is_ancestor_of_data_dir_path;
pub use data_dir::is_in_data_dir_path;
pub(crate) use data_dir::{is_in_data_dir_lexical, overlaps_data_dir_path};
pub(super) use normalize::has_parent_dir_component;
pub(crate) use normalize::lexical_normalize;
pub use normalize::{
    default_log_dir_canonical, is_direct_symlink, path_to_display_slash, strip_trailing_separators,
};
#[cfg(test)]
pub(super) use protected::is_allowed_macos_temp_path;
pub(super) use protected::is_protected_canonical_path;
pub use protected::{is_protected_system_path, is_protected_system_path_lexical};

pub const ACCESS_DENIED_PREFIX: &str = "访问被拒绝：";

pub fn is_access_denied_error(msg: &str) -> bool {
    msg.starts_with(ACCESS_DENIED_PREFIX)
}

fn is_bidi_control_char(c: char) -> bool {
    matches!(c, '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}')
}

pub fn validate_single_name(name: &str) -> Result<String> {
    let trimmed = name.trim();
    if trimmed.is_empty()
        || trimmed == "."
        || trimmed == ".."
        || trimmed.contains('/')
        || trimmed.contains('\\')
        || trimmed.contains('\0')
        || trimmed
            .chars()
            .any(|c| c.is_control() || is_bidi_control_char(c))
    {
        bail!("文件名 '{}' 不合法（不能包含路径分隔符或为空）", name);
    }
    Ok(trimmed.to_string())
}
