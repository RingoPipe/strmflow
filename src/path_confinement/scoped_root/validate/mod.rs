mod boundary;
mod leaf;
mod parent;

use super::ScopedRootValidator;
use anyhow::Result;
use std::ffi::OsStr;
use std::path::PathBuf;

impl ScopedRootValidator {
    pub(super) fn validate_segments(
        &mut self,
        parent_segments: &[&str],
        leaf: &OsStr,
    ) -> Result<PathBuf> {
        let parent = self.validate_parent_segments(parent_segments)?;
        let mut candidate = parent.path;
        candidate.push(leaf);
        self.ensure_within_base(&candidate)?;

        self.validate_leaf(&candidate, parent.traversed_symlink)?;

        if self.data_dir.is_some() || parent.traversed_symlink {
            self.check_resolved_candidate_guards(
                parent_segments,
                parent.resolved,
                leaf,
                &candidate,
            )?;
        }

        Ok(candidate)
    }
}
