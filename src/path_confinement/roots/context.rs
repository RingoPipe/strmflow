use crate::path_confinement::guard::{
    canonicalize_clean, is_in_data_dir_path, is_protected_canonical_path, is_protected_system_path,
    lexical_normalize, strip_trailing_separators, strip_windows_verbatim_prefix,
    ACCESS_DENIED_PREFIX,
};
use crate::path_utils::{path_eq, path_eq_or_starts_with, to_windows_io_path};
use anyhow::{anyhow, bail, Result};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub struct LocalConfinementContext {
    allowed_roots: Vec<PathBuf>,
    data_dir_candidates: Vec<PathBuf>,
}

impl LocalConfinementContext {
    pub fn new(data_dir: Option<&Path>, allowed_roots: Vec<PathBuf>) -> Self {
        let mut data_dir_candidates = Vec::new();
        if let Some(dd) = data_dir {
            let clean_dd = lexical_normalize(&strip_windows_verbatim_prefix(dd));
            if !clean_dd.as_os_str().is_empty() {
                if let Ok(canon_dd) = canonicalize_clean(&clean_dd) {
                    if !path_eq(&canon_dd, &clean_dd) {
                        data_dir_candidates.push(canon_dd);
                    }
                }
                data_dir_candidates.push(clean_dd);
            }
        }
        Self {
            allowed_roots,
            data_dir_candidates,
        }
    }

    pub fn is_canonical_path_allowed(&self, canonical_path: &Path) -> bool {
        if is_protected_canonical_path(canonical_path) {
            return false;
        }
        let clean_p = lexical_normalize(&strip_windows_verbatim_prefix(canonical_path));
        !self
            .data_dir_candidates
            .iter()
            .any(|dd| path_eq_or_starts_with(&clean_p, dd))
            && self
                .allowed_roots
                .iter()
                .any(|root| path_eq_or_starts_with(&clean_p, root))
    }

    pub fn check_symlink_target(&self, p: &Path) -> Result<PathBuf> {
        let canon = canonicalize_clean(p).map_err(|_| {
            anyhow!(
                "{}拒绝跟随无效或越界符号链接 '{}'",
                ACCESS_DENIED_PREFIX,
                p.display()
            )
        })?;
        if !self.is_canonical_path_allowed(&canon) {
            bail!(
                "{}拒绝跟随指向允许根目录之外的符号链接 '{}'",
                ACCESS_DENIED_PREFIX,
                p.display()
            );
        }
        Ok(canon)
    }
}

pub fn is_path_within_allowed_roots_for_data_dir(
    data_dir: Option<&Path>,
    canonical_path: &Path,
    allowed_roots: &[PathBuf],
) -> bool {
    !is_protected_system_path(canonical_path)
        && !is_in_data_dir_path(data_dir, canonical_path)
        && allowed_roots
            .iter()
            .any(|root| path_eq_or_starts_with(canonical_path, root))
}

pub fn check_symlink_confined_for_data_dir(
    data_dir: Option<&Path>,
    p: &Path,
    allowed_roots: &[PathBuf],
) -> Result<bool> {
    let stripped = strip_trailing_separators(p);
    let meta = std::fs::symlink_metadata(to_windows_io_path(&stripped))?;
    if meta.file_type().is_symlink() {
        let canon = canonicalize_clean(&stripped).map_err(|_| {
            anyhow!(
                "{}拒绝跟随无效或越界符号链接 '{}'",
                ACCESS_DENIED_PREFIX,
                p.display()
            )
        })?;
        if !is_path_within_allowed_roots_for_data_dir(data_dir, &canon, allowed_roots) {
            bail!(
                "{}拒绝跟随指向允许根目录之外的符号链接 '{}'",
                ACCESS_DENIED_PREFIX,
                p.display()
            );
        }
        return Ok(true);
    }
    Ok(false)
}
