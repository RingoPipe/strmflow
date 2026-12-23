#![warn(clippy::too_many_lines)]

mod guards;
mod join;
mod validate;

use crate::path_confinement::guard::{
    is_protected_system_path, lexical_normalize, strip_windows_verbatim_prefix,
    ACCESS_DENIED_PREFIX,
};
use crate::path_confinement::rel_path::resolve_with_existing_ancestor;
use anyhow::{bail, Result};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

/// Batch-scoped path validator anchored to a single root directory.
///
/// Resolves `base` once at creation via `canonicalize_clean`, caches verified non-symlink
/// parent directories for the lifetime of a single sync or transfer batch, and performs
/// single-pass lexical + symlink-confinement checks on each candidate path.
#[derive(Debug, Clone)]
pub struct ScopedRootValidator {
    base: PathBuf,
    resolved_base: PathBuf,
    allowed_roots: Option<Vec<PathBuf>>,
    data_dir: Option<PathBuf>,
    resolved_data_dir: Option<PathBuf>,
    verified_dirs: HashSet<PathBuf>,
}

impl ScopedRootValidator {
    /// Creates a validator rooted at `base` without `allowed_roots` or `data_dir` guards.
    pub fn new(base: &Path) -> Result<Self> {
        Self::with_guards(base, None, None)
    }

    /// Creates a validator rooted at `base` with optional `allowed_roots` and `data_dir` guards,
    /// verifying root containment once at creation time.
    pub fn with_guards(
        base: &Path,
        allowed_roots: Option<Vec<PathBuf>>,
        data_dir: Option<PathBuf>,
    ) -> Result<Self> {
        let raw_clean_base = strip_windows_verbatim_prefix(base);
        if allowed_roots.is_some() && is_protected_system_path(&raw_clean_base) {
            bail!(
                "{}禁止访问受保护的系统路径 '{}'",
                ACCESS_DENIED_PREFIX,
                base.display()
            );
        }
        let resolved_base = resolve_with_existing_ancestor(&raw_clean_base)?;
        let clean_base = lexical_normalize(&raw_clean_base);
        let normalized_allowed_roots = allowed_roots.map(|roots| {
            roots
                .into_iter()
                .map(|r| lexical_normalize(&strip_windows_verbatim_prefix(&r)))
                .collect::<Vec<_>>()
        });
        let clean_data_dir =
            data_dir.map(|dd| lexical_normalize(&strip_windows_verbatim_prefix(&dd)));
        let resolved_data_dir = clean_data_dir
            .as_deref()
            .and_then(|dd| resolve_with_existing_ancestor(dd).ok());

        let validator = Self {
            base: clean_base,
            resolved_base,
            allowed_roots: normalized_allowed_roots,
            data_dir: clean_data_dir,
            resolved_data_dir,
            verified_dirs: HashSet::new(),
        };
        validator.check_guards(&validator.resolved_base, &validator.base, true)?;
        Ok(validator)
    }

    pub fn base(&self) -> &Path {
        &self.base
    }

    pub fn resolved_base(&self) -> &Path {
        &self.resolved_base
    }

    #[cfg(all(test, any(windows, target_os = "macos")))]
    pub(crate) fn set_resolved_base_for_test(&mut self, resolved_base: PathBuf) {
        self.resolved_base = resolved_base;
    }

    /// Returns the number of verified non-symlink parent directories currently cached.
    pub fn verified_dir_count(&self) -> usize {
        self.verified_dirs.len()
    }
}

/// Safely joins a relative path under `base`, rejecting traversal (`..`), current-dir (`.`),
/// absolute/root/prefix components, NUL bytes, and symlink escapes.
pub fn safe_join_under_root(base: &Path, rel: &str) -> Result<PathBuf> {
    ScopedRootValidator::new(base)?.safe_join(rel)
}

/// Alias of [`safe_join_under_root`] retained for callers migrating from `path_utils::join_rel_path`.
pub fn join_rel_path(base: &Path, rel: &str) -> Result<PathBuf> {
    safe_join_under_root(base, rel)
}
