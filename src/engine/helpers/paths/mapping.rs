use crate::engine::SyncCoordinator;
use crate::models::{SyncTask, TaskFolderMapping};
use crate::path_confinement::join_rel_path;
use crate::strm::safe_join_under_root_async;
use anyhow::Result;
use std::path::{Path, PathBuf};

impl SyncCoordinator {
    pub fn resolve_mapping_strm_root(base_strm_dir: &Path, strm_sub_dir: &str) -> PathBuf {
        let sub = strm_sub_dir.trim();
        if sub.is_empty() {
            return base_strm_dir.to_path_buf();
        }
        let sub_path = Path::new(sub);
        if sub_path.is_absolute() || crate::path_utils::is_absolute_path_str(sub) {
            return sub_path.to_path_buf();
        }
        Self::join_rel(base_strm_dir, sub).unwrap_or_else(|e| {
            tracing::warn!(
                sub = %sub,
                error = %e,
                "Unsafe strm_sub_dir rejected; falling back to base_strm_dir"
            );
            base_strm_dir.to_path_buf()
        })
    }

    pub(in crate::engine) async fn resolve_mapping_strm_root_async(
        base_strm_dir: &Path,
        strm_sub_dir: &str,
    ) -> PathBuf {
        let sub = strm_sub_dir.trim();
        if sub.is_empty() {
            return base_strm_dir.to_path_buf();
        }
        let sub_path = Path::new(sub);
        if sub_path.is_absolute() || crate::path_utils::is_absolute_path_str(sub) {
            return sub_path.to_path_buf();
        }
        Self::join_rel_async(base_strm_dir.to_path_buf(), sub.to_string())
            .await
            .unwrap_or_else(|e| {
                tracing::warn!(
                    sub = %sub,
                    error = %e,
                    "Unsafe strm_sub_dir rejected; falling back to base_strm_dir"
                );
                base_strm_dir.to_path_buf()
            })
    }

    pub fn resolve_mapping_mount_root(
        task: &SyncTask,
        drive_name: &str,
        mapping: &TaskFolderMapping,
    ) -> String {
        if !mapping.local_mount_path.trim().is_empty() {
            return mapping.local_mount_path.trim().to_string();
        }
        if task.folder_mappings.is_empty() || task.local_mount_root.trim().is_empty() {
            return task.local_mount_root.trim().to_string();
        }
        let prefix = Self::normalize_monitor_prefix(drive_name, &mapping.cloud_path);
        let drive_root = format!("/{}", drive_name);
        let rel_under_drive = if prefix == drive_root {
            ""
        } else if let Some(rest) = prefix.strip_prefix(&format!("{}/", drive_root)) {
            rest
        } else {
            prefix.trim_matches('/')
        };
        if rel_under_drive.is_empty() {
            task.local_mount_root.trim().to_string()
        } else {
            let base = task.local_mount_root.trim().trim_end_matches(['/', '\\']);
            if base.contains('\\') {
                format!("{}\\{}", base, rel_under_drive.replace('/', "\\"))
            } else {
                format!("{}/{}", base, rel_under_drive)
            }
        }
    }

    pub(in crate::engine) fn join_rel(base: &Path, rel: &str) -> Result<PathBuf> {
        join_rel_path(base, rel)
    }

    pub(in crate::engine) async fn join_rel_async(base: PathBuf, rel: String) -> Result<PathBuf> {
        safe_join_under_root_async(base, rel).await
    }
}
