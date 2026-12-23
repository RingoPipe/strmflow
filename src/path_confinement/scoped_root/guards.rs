use super::ScopedRootValidator;
use crate::path_confinement::guard::{
    is_protected_system_path, is_protected_system_path_lexical, lexical_normalize,
    strip_windows_verbatim_prefix, ACCESS_DENIED_PREFIX,
};
use crate::path_utils::path_eq_or_starts_with;
use anyhow::{bail, Result};
use std::path::Path;

impl ScopedRootValidator {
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

    pub(super) fn check_guards(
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
}
