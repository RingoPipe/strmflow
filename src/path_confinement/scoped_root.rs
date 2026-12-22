use super::guard::{
    canonicalize_clean, is_protected_system_path, is_protected_system_path_lexical,
    lexical_normalize, strip_windows_verbatim_prefix, ACCESS_DENIED_PREFIX,
};
use super::rel_path::{
    resolve_with_existing_ancestor, sanitize_rel_for_windows, validate_and_split_rel,
};
use crate::path_utils::{
    path_eq, path_eq_or_starts_with, path_strictly_within, to_windows_io_path,
};
use anyhow::{anyhow, bail, Result};
use std::borrow::Cow;
use std::collections::HashSet;
use std::ffi::OsStr;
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

    /// Returns the number of verified non-symlink parent directories currently cached.
    pub fn verified_dir_count(&self) -> usize {
        self.verified_dirs.len()
    }

    fn is_in_data_dir(&self, resolved: &Path) -> bool {
        let clean_p = lexical_normalize(&strip_windows_verbatim_prefix(resolved));
        if let Some(ref dd) = self.data_dir {
            if path_eq_or_starts_with(&clean_p, dd) {
                return true;
            }
        }
        if let Some(ref canon_dd) = self.resolved_data_dir {
            if path_eq_or_starts_with(&clean_p, canon_dd) {
                return true;
            }
        }
        false
    }

    fn check_guards(
        &self,
        resolved: &Path,
        display_path: &Path,
        check_fs_protected: bool,
    ) -> Result<()> {
        if self.allowed_roots.is_some() {
            let protected = if check_fs_protected {
                is_protected_system_path(resolved)
            } else {
                is_protected_system_path_lexical(resolved)
            };
            if protected {
                bail!(
                    "{}禁止访问受保护的系统路径 '{}'",
                    ACCESS_DENIED_PREFIX,
                    display_path.display()
                );
            }
        }
        if self.is_in_data_dir(resolved) {
            bail!(
                "{}禁止访问应用数据目录 '{}'",
                ACCESS_DENIED_PREFIX,
                display_path.display()
            );
        }
        if let Some(ref roots) = self.allowed_roots {
            if !roots
                .iter()
                .any(|root| path_eq_or_starts_with(resolved, root))
            {
                bail!(
                    "{}路径 '{}' 不在允许的本地根目录范围内",
                    ACCESS_DENIED_PREFIX,
                    display_path.display()
                );
            }
        }
        Ok(())
    }

    fn validate_segments(&mut self, parent_segments: &[&str], leaf: &OsStr) -> Result<PathBuf> {
        let mut parent_path = self.base.clone();
        let mut traversed_symlink = false;
        let mut resolved_parent: Option<PathBuf> = None;

        if !parent_segments.is_empty() {
            for seg in parent_segments {
                parent_path.push(seg);
            }
            if !self.verified_dirs.contains(&parent_path) {
                let mut cur = self.base.clone();
                let mut cur_resolved = self.resolved_base.clone();
                let mut missing = false;
                for seg in parent_segments {
                    cur.push(seg);
                    if missing {
                        cur_resolved.push(seg);
                        continue;
                    }
                    if !traversed_symlink && self.verified_dirs.contains(&cur) {
                        cur_resolved.push(seg);
                        continue;
                    }
                    match std::fs::symlink_metadata(to_windows_io_path(&cur)) {
                        Ok(meta) => {
                            if meta.file_type().is_symlink() {
                                traversed_symlink = true;
                                let canon = canonicalize_clean(&cur).map_err(|e| {
                                    anyhow!(
                                        "path '{}' traverses unresolvable symlink: {}",
                                        cur.display(),
                                        e
                                    )
                                })?;
                                if !path_strictly_within(&canon, &self.resolved_base) {
                                    bail!(
                                        "symlink '{}' escapes root '{}'",
                                        cur.display(),
                                        self.base.display()
                                    );
                                }
                                self.check_guards(&canon, &cur, true)?;
                                if self.allowed_roots.is_some()
                                    && !to_windows_io_path(&canon).is_dir()
                                {
                                    bail!("父路径 '{}' 不是目录", canon.display());
                                }
                                cur_resolved = canon;
                            } else if meta.is_dir() {
                                if traversed_symlink {
                                    let canon = canonicalize_clean(&cur)?;
                                    if !path_strictly_within(&canon, &self.resolved_base) {
                                        bail!(
                                            "resolved path '{}' escapes root '{}'",
                                            cur.display(),
                                            self.base.display()
                                        );
                                    }
                                    self.check_guards(&canon, &cur, true)?;
                                    cur_resolved = canon;
                                } else if cfg!(windows) && self.data_dir.is_some() {
                                    let canon = canonicalize_clean(&cur)?;
                                    self.check_guards(&canon, &cur, false)?;
                                    let expected = cur_resolved.join(seg);
                                    let matches_expected = path_eq(&canon, &expected);
                                    cur_resolved = canon;
                                    if matches_expected {
                                        self.verified_dirs.insert(cur.clone());
                                    }
                                } else {
                                    cur_resolved.push(seg);
                                    self.check_guards(&cur_resolved, &cur, false)?;
                                    self.verified_dirs.insert(cur.clone());
                                }
                            } else {
                                if traversed_symlink {
                                    let canon = canonicalize_clean(&cur)?;
                                    if !path_strictly_within(&canon, &self.resolved_base) {
                                        bail!(
                                            "resolved path '{}' escapes root '{}'",
                                            cur.display(),
                                            self.base.display()
                                        );
                                    }
                                    self.check_guards(&canon, &cur, true)?;
                                    cur_resolved = canon;
                                } else {
                                    cur_resolved.push(seg);
                                    self.check_guards(&cur_resolved, &cur, false)?;
                                }
                                if self.allowed_roots.is_some() {
                                    bail!("父路径 '{}' 不是目录", cur_resolved.display());
                                }
                                missing = true;
                            }
                        }
                        Err(e) if e.kind() == std::io::ErrorKind::NotADirectory => {
                            if self.allowed_roots.is_some() {
                                bail!("父路径 '{}' 不是目录", cur.display());
                            }
                            cur_resolved.push(seg);
                            missing = true;
                        }
                        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                            cur_resolved.push(seg);
                            missing = true;
                        }
                        Err(e) => {
                            return Err(anyhow!(
                                "failed to inspect path '{}': {}",
                                cur.display(),
                                e
                            ));
                        }
                    }
                }
                resolved_parent = Some(cur_resolved);
            }
        }

        let mut candidate = parent_path;
        candidate.push(leaf);
        if !path_strictly_within(&candidate, &self.base) {
            bail!(
                "path '{}' escapes root '{}'",
                candidate.display(),
                self.base.display()
            );
        }

        // Always inspect the final leaf path and never cache leaf files or symlinks.
        match std::fs::symlink_metadata(to_windows_io_path(&candidate)) {
            Ok(meta) => {
                if meta.file_type().is_symlink() {
                    let canon = canonicalize_clean(&candidate).map_err(|e| {
                        anyhow!(
                            "path '{}' traverses unresolvable symlink: {}",
                            candidate.display(),
                            e
                        )
                    })?;
                    if !path_strictly_within(&canon, &self.resolved_base) {
                        bail!(
                            "symlink '{}' escapes root '{}'",
                            candidate.display(),
                            self.base.display()
                        );
                    }
                    self.check_guards(&canon, &candidate, true)?;
                } else if traversed_symlink {
                    let canon = canonicalize_clean(&candidate)?;
                    if !path_strictly_within(&canon, &self.resolved_base) {
                        bail!(
                            "resolved path '{}' escapes root '{}'",
                            candidate.display(),
                            self.base.display()
                        );
                    }
                    self.check_guards(&canon, &candidate, true)?;
                } else if cfg!(windows) && self.data_dir.is_some() && meta.is_dir() {
                    let canon = canonicalize_clean(&candidate)?;
                    self.check_guards(&canon, &candidate, false)?;
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotADirectory => {
                if self.allowed_roots.is_some() {
                    bail!("父路径 '{}' 不是目录", candidate.display());
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => {
                return Err(anyhow!(
                    "failed to inspect path '{}': {}",
                    candidate.display(),
                    e
                ));
            }
        }

        if self.data_dir.is_some() || traversed_symlink {
            let mut resolved_candidate = match resolved_parent {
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
            self.check_guards(&resolved_candidate, &candidate, false)?;
        }

        Ok(candidate)
    }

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
            .ok_or_else(|| anyhow!("relative path is empty"))?;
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
            .ok_or_else(|| anyhow!("relative path is empty"))?;
        let mut strm_leaf = PathBuf::from(last_seg);
        strm_leaf.set_extension("strm");
        self.validate_segments(parent_segments, strm_leaf.as_os_str())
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
