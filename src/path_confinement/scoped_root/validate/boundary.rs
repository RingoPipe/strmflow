use super::super::ScopedRootValidator;
use crate::path_confinement::guard::canonicalize_clean;
use crate::path_utils::path_strictly_within;
use anyhow::{anyhow, bail, Result};
use std::ffi::OsStr;
use std::path::{Path, PathBuf};

impl ScopedRootValidator {
    pub(super) fn resolve_symlink_within_root(&self, path: &Path) -> Result<PathBuf> {
        let canon = canonicalize_clean(path)
            .map_err(|e| anyhow!("路径 '{}' 经过无法解析的符号链接：{}", path.display(), e))?;
        if !path_strictly_within(&canon, &self.resolved_base) {
            bail!(
                "符号链接 '{}' 越界超出根目录 '{}'",
                path.display(),
                self.base.display()
            );
        }
        self.check_guards(&canon, path, true)?;
        Ok(canon)
    }

    pub(super) fn resolve_traversed_within_root(&self, path: &Path) -> Result<PathBuf> {
        let canon = canonicalize_clean(path)?;
        if !path_strictly_within(&canon, &self.resolved_base) {
            bail!(
                "解析后的路径 '{}' 越界超出根目录 '{}'",
                path.display(),
                self.base.display()
            );
        }
        self.check_guards(&canon, path, true)?;
        Ok(canon)
    }

    pub(super) fn ensure_within_base(&self, candidate: &Path) -> Result<()> {
        if !path_strictly_within(candidate, &self.base) {
            bail!(
                "路径 '{}' 越界超出根目录 '{}'",
                candidate.display(),
                self.base.display()
            );
        }
        Ok(())
    }

    pub(super) fn check_resolved_candidate_guards(
        &self,
        parent_segments: &[&str],
        parent_resolved: Option<PathBuf>,
        leaf: &OsStr,
        candidate: &Path,
    ) -> Result<()> {
        let mut resolved_candidate = match parent_resolved {
            Some(rp) => rp,
            None => {
                let mut rp = self.resolved_base.clone();
                for seg in parent_segments {
                    rp.push(seg);
                }
                rp
            }
        };
        resolved_candidate.push(leaf);
        self.check_guards(&resolved_candidate, candidate, false)
    }
}
