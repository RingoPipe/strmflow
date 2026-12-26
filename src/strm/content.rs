use super::cloud_url::CloudUrlCodec;
use crate::models::{StrmMode, SyncTask};
use std::borrow::Cow;

/// Builds the exact `.strm` inner content for `local` or `cloud` (`cd2` / `alist` / `fastemby_redia` / `custom`)
pub fn build_strm_content(
    task: &SyncTask,
    full_cloud_or_source_path: &str,
    rel_path: &str,
) -> String {
    build_strm_content_with_windows_local(task, full_cloud_or_source_path, rel_path, cfg!(windows))
}

pub(crate) fn build_strm_content_with_windows_local(
    task: &SyncTask,
    full_cloud_or_source_path: &str,
    rel_path: &str,
    sanitize_windows_local: bool,
) -> String {
    match task.strm_mode {
        StrmMode::Local => {
            let root = task.local_mount_root.trim_end_matches(['/', '\\']);
            let trimmed_rel = rel_path.trim_start_matches(['/', '\\']);
            let rel: Cow<'_, str> = if sanitize_windows_local {
                Cow::Owned(crate::path_utils::sanitize_windows_local_rel_path(
                    trimmed_rel,
                ))
            } else {
                Cow::Borrowed(trimmed_rel)
            };
            if root.contains('\\') {
                format!("{}\\{}", root, rel.replace('/', "\\"))
            } else {
                format!("{}/{}", root, rel.replace('\\', "/"))
            }
        }
        StrmMode::Cloud => {
            let mut target = full_cloud_or_source_path.replace('\\', "/");
            let strip = task.strm_strip_prefix.trim().replace('\\', "/");
            if !strip.is_empty() && target.starts_with(&strip) {
                let rest = &target[strip.len()..];
                if strip.ends_with('/') || rest.is_empty() || rest.starts_with('/') {
                    target = rest.to_string();
                }
            }
            if !target.starts_with('/') {
                target = format!("/{}", target);
            }
            CloudUrlCodec::from_task(task).format_url(&target)
        }
    }
}
