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

    pub(crate) fn join_rel(base: &Path, rel: &str) -> Result<PathBuf> {
        join_rel_path(base, rel)
    }

    pub(in crate::engine) async fn join_rel_async(base: PathBuf, rel: String) -> Result<PathBuf> {
        safe_join_under_root_async(base, rel).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolve_mapping_strm_root_handles_empty_relative_absolute_and_traversal() {
        let tmp = tempfile::TempDir::new().unwrap();
        let base = tmp.path().join("strm_base");
        std::fs::create_dir_all(&base).unwrap();

        assert_eq!(
            SyncCoordinator::resolve_mapping_strm_root(&base, "   "),
            base
        );
        assert_eq!(
            SyncCoordinator::resolve_mapping_strm_root(&base, "movies/4k"),
            base.join("movies").join("4k")
        );
        assert_eq!(
            SyncCoordinator::resolve_mapping_strm_root(&base, "../escape"),
            base
        );

        let abs = tmp.path().join("override_abs");
        assert_eq!(
            SyncCoordinator::resolve_mapping_strm_root(&base, abs.to_string_lossy().as_ref()),
            abs
        );
    }

    #[tokio::test]
    async fn resolve_mapping_strm_root_async_rejects_traversal_and_joins_safe_subpath() {
        let tmp = tempfile::TempDir::new().unwrap();
        let base = tmp.path().join("strm_async");
        std::fs::create_dir_all(&base).unwrap();

        assert_eq!(
            SyncCoordinator::resolve_mapping_strm_root_async(&base, "../escape").await,
            base
        );
        assert_eq!(
            SyncCoordinator::resolve_mapping_strm_root_async(&base, "tv/season1").await,
            base.join("tv").join("season1")
        );
    }

    #[test]
    fn resolve_mapping_mount_root_handles_explicit_unix_and_windows_roots() {
        let mapping = TaskFolderMapping {
            cloud_path: "/Media/Movies/4K".to_string(),
            cloud_folder_id: String::new(),
            strm_sub_dir: String::new(),
            local_mount_path: String::new(),
        };
        let mut task = SyncTask {
            local_mount_root: "/mnt/gdrive/".to_string(),
            folder_mappings: vec![mapping.clone()],
            ..Default::default()
        };
        assert_eq!(
            SyncCoordinator::resolve_mapping_mount_root(&task, "Media", &mapping),
            "/mnt/gdrive/Movies/4K"
        );

        task.local_mount_root = r"Z:\gdrive\".to_string();
        assert_eq!(
            SyncCoordinator::resolve_mapping_mount_root(&task, "Media", &mapping),
            r"Z:\gdrive\Movies\4K"
        );

        let explicit = TaskFolderMapping {
            cloud_path: "/Media/Movies".to_string(),
            cloud_folder_id: String::new(),
            strm_sub_dir: String::new(),
            local_mount_path: "  /custom/mount  ".to_string(),
        };
        assert_eq!(
            SyncCoordinator::resolve_mapping_mount_root(&task, "Media", &explicit),
            "/custom/mount"
        );
    }
}
