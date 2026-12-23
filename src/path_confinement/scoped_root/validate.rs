use super::ScopedRootValidator;
use crate::path_confinement::guard::canonicalize_clean;
use crate::path_utils::{path_eq, path_strictly_within, to_windows_io_path};
use anyhow::{anyhow, bail, Result};
use std::ffi::OsStr;
use std::path::{Path, PathBuf};

struct ValidatedParent {
    path: PathBuf,
    resolved: Option<PathBuf>,
    traversed_symlink: bool,
}

impl ScopedRootValidator {
    fn validate_parent_segments(&mut self, parent_segments: &[&str]) -> Result<ValidatedParent> {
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
                                        "路径 '{}' 经过无法解析的符号链接：{}",
                                        cur.display(),
                                        e
                                    )
                                })?;
                                if !path_strictly_within(&canon, &self.resolved_base) {
                                    bail!(
                                        "符号链接 '{}' 越界超出根目录 '{}'",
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
                                            "解析后的路径 '{}' 越界超出根目录 '{}'",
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
                                            "解析后的路径 '{}' 越界超出根目录 '{}'",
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
                            return Err(anyhow!("检查路径 '{}' 失败：{}", cur.display(), e));
                        }
                    }
                }
                resolved_parent = Some(cur_resolved);
            }
        }

        Ok(ValidatedParent {
            path: parent_path,
            resolved: resolved_parent,
            traversed_symlink,
        })
    }

    fn validate_leaf(&self, candidate: &Path, traversed_symlink: bool) -> Result<()> {
        // Always inspect the final leaf path and never cache leaf files or symlinks.
        match std::fs::symlink_metadata(to_windows_io_path(candidate)) {
            Ok(meta) => {
                if meta.file_type().is_symlink() {
                    let canon = canonicalize_clean(candidate).map_err(|e| {
                        anyhow!(
                            "路径 '{}' 经过无法解析的符号链接：{}",
                            candidate.display(),
                            e
                        )
                    })?;
                    if !path_strictly_within(&canon, &self.resolved_base) {
                        bail!(
                            "符号链接 '{}' 越界超出根目录 '{}'",
                            candidate.display(),
                            self.base.display()
                        );
                    }
                    self.check_guards(&canon, candidate, true)?;
                } else if traversed_symlink {
                    let canon = canonicalize_clean(candidate)?;
                    if !path_strictly_within(&canon, &self.resolved_base) {
                        bail!(
                            "解析后的路径 '{}' 越界超出根目录 '{}'",
                            candidate.display(),
                            self.base.display()
                        );
                    }
                    self.check_guards(&canon, candidate, true)?;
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

    pub(super) fn validate_segments(
        &mut self,
        parent_segments: &[&str],
        leaf: &OsStr,
    ) -> Result<PathBuf> {
        let parent = self.validate_parent_segments(parent_segments)?;
        let mut candidate = parent.path;
        candidate.push(leaf);
        if !path_strictly_within(&candidate, &self.base) {
            bail!(
                "路径 '{}' 越界超出根目录 '{}'",
                candidate.display(),
                self.base.display()
            );
        }

        self.validate_leaf(&candidate, parent.traversed_symlink)?;

        if self.data_dir.is_some() || parent.traversed_symlink {
            let mut resolved_candidate = match parent.resolved {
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
}
