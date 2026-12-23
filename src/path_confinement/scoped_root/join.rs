use super::ScopedRootValidator;
use crate::path_confinement::rel_path::{sanitize_rel_for_windows, validate_and_split_rel};
use anyhow::{anyhow, Result};
use std::borrow::Cow;
use std::ffi::OsStr;
use std::path::PathBuf;

impl ScopedRootValidator {
    /// Safely joins a relative path under `base`, rejecting traversal, root/prefix components,
    /// NUL bytes, symlink escapes, and any configured `allowed_roots`/`data_dir` violations.
    pub fn safe_join(&mut self, rel: &str) -> Result<PathBuf> {
        self.safe_join_with_mode(rel, cfg!(windows))
    }

    pub(crate) fn safe_join_with_mode(
        &mut self,
        rel: &str,
        windows_local_sanitize: bool,
    ) -> Result<PathBuf> {
        let prepared: Cow<'_, str> = if windows_local_sanitize {
            Cow::Owned(sanitize_rel_for_windows(rel)?)
        } else {
            Cow::Borrowed(rel)
        };
        let normalized: Cow<'_, str> = if prepared.contains('\\') {
            Cow::Owned(prepared.replace('\\', "/"))
        } else {
            Cow::Borrowed(prepared.as_ref())
        };
        let segments = validate_and_split_rel(prepared.as_ref(), &normalized)?;
        let (leaf, parent_segments) = segments
            .split_last()
            .ok_or_else(|| anyhow!("相对路径不能为空"))?;
        self.validate_segments(parent_segments, OsStr::new(leaf))
    }

    /// Computes the target `.strm` filename lexically before touching the filesystem, then
    /// validates parent directories and the final `.strm` leaf in a single pass.
    pub fn target_strm_path(&mut self, rel_path: &str) -> Result<PathBuf> {
        self.target_strm_path_with_mode(rel_path, cfg!(windows))
    }

    pub(crate) fn target_strm_path_with_mode(
        &mut self,
        rel_path: &str,
        windows_local_sanitize: bool,
    ) -> Result<PathBuf> {
        let prepared: Cow<'_, str> = if windows_local_sanitize {
            Cow::Owned(sanitize_rel_for_windows(rel_path)?)
        } else {
            Cow::Borrowed(rel_path)
        };
        let normalized: Cow<'_, str> = if prepared.contains('\\') {
            Cow::Owned(prepared.replace('\\', "/"))
        } else {
            Cow::Borrowed(prepared.as_ref())
        };
        let segments = validate_and_split_rel(prepared.as_ref(), &normalized)?;
        let (last_seg, parent_segments) = segments
            .split_last()
            .ok_or_else(|| anyhow!("相对路径不能为空"))?;
        let mut strm_leaf = PathBuf::from(last_seg);
        strm_leaf.set_extension("strm");
        self.validate_segments(parent_segments, strm_leaf.as_os_str())
    }
}
