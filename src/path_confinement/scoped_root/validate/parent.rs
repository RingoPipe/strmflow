use super::super::ScopedRootValidator;
use crate::path_confinement::guard::canonicalize_clean;
use crate::path_utils::{path_eq, to_windows_io_path};
use anyhow::{anyhow, bail, Result};
use std::fs::Metadata;
use std::path::PathBuf;

pub(super) struct ValidatedParent {
    pub(super) path: PathBuf,
    pub(super) resolved: Option<PathBuf>,
    pub(super) traversed_symlink: bool,
}

struct ParentWalkState {
    cur: PathBuf,
    cur_resolved: PathBuf,
    traversed_symlink: bool,
    missing: bool,
}

impl ScopedRootValidator {
    fn validate_existing_parent_entry(
        &mut self,
        state: &mut ParentWalkState,
        seg: &str,
        meta: &Metadata,
    ) -> Result<()> {
        if meta.file_type().is_symlink() {
            state.traversed_symlink = true;
            let canon = self.resolve_symlink_within_root(&state.cur)?;
            if self.allowed_roots.is_some() && !to_windows_io_path(&canon).is_dir() {
                bail!("父路径 '{}' 不是目录", canon.display());
            }
            state.cur_resolved = canon;
        } else if meta.is_dir() {
            if state.traversed_symlink {
                state.cur_resolved = self.resolve_traversed_within_root(&state.cur)?;
            } else if cfg!(windows) && self.data_dir.is_some() {
                let canon = canonicalize_clean(&state.cur)?;
                self.check_guards(&canon, &state.cur, false)?;
                let expected = state.cur_resolved.join(seg);
                let matches_expected = path_eq(&canon, &expected);
                state.cur_resolved = canon;
                if matches_expected {
                    self.verified_dirs.insert(state.cur.clone());
                }
            } else {
                state.cur_resolved.push(seg);
                self.check_guards(&state.cur_resolved, &state.cur, false)?;
                self.verified_dirs.insert(state.cur.clone());
            }
        } else {
            if state.traversed_symlink {
                state.cur_resolved = self.resolve_traversed_within_root(&state.cur)?;
            } else {
                state.cur_resolved.push(seg);
                self.check_guards(&state.cur_resolved, &state.cur, false)?;
            }
            if self.allowed_roots.is_some() {
                bail!("父路径 '{}' 不是目录", state.cur_resolved.display());
            }
            state.missing = true;
        }
        Ok(())
    }

    pub(super) fn validate_parent_segments(
        &mut self,
        parent_segments: &[&str],
    ) -> Result<ValidatedParent> {
        let mut parent_path = self.base.clone();
        let mut traversed_symlink = false;
        let mut resolved_parent: Option<PathBuf> = None;

        if !parent_segments.is_empty() {
            for seg in parent_segments {
                parent_path.push(seg);
            }
            if !self.verified_dirs.contains(&parent_path) {
                let mut state = ParentWalkState {
                    cur: self.base.clone(),
                    cur_resolved: self.resolved_base.clone(),
                    traversed_symlink: false,
                    missing: false,
                };
                for seg in parent_segments {
                    state.cur.push(seg);
                    if state.missing {
                        state.cur_resolved.push(seg);
                        continue;
                    }
                    if !state.traversed_symlink && self.verified_dirs.contains(&state.cur) {
                        state.cur_resolved.push(seg);
                        continue;
                    }
                    match std::fs::symlink_metadata(to_windows_io_path(&state.cur)) {
                        Ok(meta) => {
                            self.validate_existing_parent_entry(&mut state, seg, &meta)?;
                        }
                        Err(e) if e.kind() == std::io::ErrorKind::NotADirectory => {
                            if self.allowed_roots.is_some() {
                                bail!("父路径 '{}' 不是目录", state.cur.display());
                            }
                            state.cur_resolved.push(seg);
                            state.missing = true;
                        }
                        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                            state.cur_resolved.push(seg);
                            state.missing = true;
                        }
                        Err(e) => {
                            return Err(anyhow!("检查路径 '{}' 失败：{}", state.cur.display(), e));
                        }
                    }
                }
                traversed_symlink = state.traversed_symlink;
                resolved_parent = Some(state.cur_resolved);
            }
        }

        Ok(ValidatedParent {
            path: parent_path,
            resolved: resolved_parent,
            traversed_symlink,
        })
    }
}
