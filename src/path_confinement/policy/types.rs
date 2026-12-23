use super::super::guard::{canonicalize_clean, is_protected_system_path, overlaps_data_dir_path};
use crate::path_utils::{path_eq, to_windows_io_path};
use std::path::{Path, PathBuf};

/// Coordinator-free snapshot of local root and log directory confinement policy.
#[derive(Clone, Debug, Default)]
pub struct LocalConfinementPolicy {
    pub data_dir: Option<PathBuf>,
    pub allowed_local_roots: Vec<PathBuf>,
}

impl LocalConfinementPolicy {
    pub fn new(data_dir: Option<PathBuf>, allowed_local_roots: Vec<PathBuf>) -> Self {
        Self {
            data_dir,
            allowed_local_roots,
        }
    }

    pub fn has_operator_restrictions(&self) -> bool {
        self.allowed_local_roots
            .iter()
            .any(|p| !p.to_string_lossy().trim().is_empty())
    }

    pub fn resolve_operator_allowed_local_bases(&self) -> Vec<PathBuf> {
        resolve_operator_allowed_local_bases_for_policy(
            self.data_dir.as_deref(),
            &self.allowed_local_roots,
        )
    }
}

/// Snapshot of the mount `sign_file` confinement policy that can be safely moved
/// into `tokio::task::spawn_blocking` without holding references to `SyncCoordinator`.
#[derive(Clone, Debug, Default)]
pub struct MountSignFilePolicy {
    pub data_dir: Option<PathBuf>,
    pub raw_data_dir: Option<PathBuf>,
    pub allowed_local_roots: Vec<PathBuf>,
}

impl MountSignFilePolicy {
    pub fn new(
        data_dir: Option<PathBuf>,
        raw_data_dir: Option<PathBuf>,
        allowed_local_roots: Vec<PathBuf>,
    ) -> Self {
        Self {
            data_dir,
            raw_data_dir,
            allowed_local_roots,
        }
    }

    pub fn has_operator_restrictions(&self) -> bool {
        self.allowed_local_roots
            .iter()
            .any(|p| !p.to_string_lossy().trim().is_empty())
    }
}

pub fn resolve_operator_allowed_local_bases_for_policy(
    data_dir: Option<&Path>,
    allowed_local_roots: &[PathBuf],
) -> Vec<PathBuf> {
    let mut bases: Vec<PathBuf> = Vec::new();
    for raw in allowed_local_roots {
        let raw_s = raw.to_string_lossy();
        let trimmed = raw_s.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Ok(canon) = canonicalize_clean(Path::new(trimmed)) else {
            continue;
        };
        if !to_windows_io_path(&canon).is_dir() {
            continue;
        }
        if is_protected_system_path(&canon) || overlaps_data_dir_path(data_dir, &canon) {
            continue;
        }
        if !bases.iter().any(|b| path_eq(b, &canon)) {
            bases.push(canon);
        }
    }
    bases
}
