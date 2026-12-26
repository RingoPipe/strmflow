use super::super::ScopedRootValidator;
use crate::path_confinement::guard::canonicalize_clean;
use crate::path_utils::to_windows_io_path;
use anyhow::{anyhow, bail, Result};
use std::path::Path;

impl ScopedRootValidator {
    pub(super) fn validate_leaf(&self, candidate: &Path, traversed_symlink: bool) -> Result<()> {
        // Always inspect the final leaf path and never cache leaf files or symlinks.
        match std::fs::symlink_metadata(to_windows_io_path(candidate)) {
            Ok(meta) => {
                if meta.file_type().is_symlink() {
                    self.resolve_symlink_within_root(candidate)?;
                } else if traversed_symlink {
                    self.resolve_traversed_within_root(candidate)?;
                } else if cfg!(windows) && self.data_dir.is_some() && meta.is_dir() {
                    let canon = canonicalize_clean(candidate)?;
                    self.check_guards(&canon, candidate, false)?;
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotADirectory => {
                if self.allowed_roots.is_some() {
                    bail!("父路径 '{}' 不是目录", candidate.display());
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => {
                return Err(anyhow!("检查路径 '{}' 失败：{}", candidate.display(), e));
            }
        }
        Ok(())
    }
}
