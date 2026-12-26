mod cloud_url;
mod content;
mod filter;
mod io;

pub use crate::path_confinement::{safe_join_under_root, ScopedRootValidator};

pub use cloud_url::{encode_url_path_preserving_slashes, CloudUrlCodec, CloudUrlEncodeMode};
pub use content::build_strm_content;
#[cfg(test)]
pub(crate) use content::build_strm_content_with_windows_local;
pub use filter::{
    file_ext_lower, is_bdmv_or_dvd_fragment, is_excluded_by_keywords, parse_ext_set, parse_keywords,
};
pub use io::{
    safe_join_under_root_async, target_strm_file_path, target_strm_file_path_async,
    validate_target_strm_paths_batch_async, write_strm_if_changed, write_strm_if_changed_async,
    StrmWriteOutcome,
};

#[cfg(test)]
use anyhow::Result;
#[cfg(test)]
use std::path::{Path, PathBuf};

#[cfg(test)]
#[path = "../unit_tests/strm.rs"]
mod tests;

#[cfg(test)]
mod coverage_tests;
