use super::super::normalize::normalize_match_path;
use super::super::ManualEmbyTaskBinding;
use crate::engine::SyncCoordinator;
use crate::models::{SyncTask, TaskFolderMapping};
use std::path::PathBuf;

pub(in crate::api::integrations::emby_path) fn build_binding(
    task: &SyncTask,
    drive_name: &str,
    mapping: &TaskFolderMapping,
    strm_root: PathBuf,
    rel: &str,
) -> ManualEmbyTaskBinding {
    let monitor_prefix =
        SyncCoordinator::normalize_monitor_prefix(drive_name.trim(), mapping.cloud_path.trim());
    let mount_root = SyncCoordinator::resolve_mapping_mount_root(task, drive_name.trim(), mapping);
    ManualEmbyTaskBinding {
        task_id: task.id.clone(),
        drive_id: task.drive_id.clone(),
        strm_root,
        mount_root,
        monitor_prefix,
        rel_path: rel.trim_matches(['/', '\\']).replace('\\', "/"),
    }
}

pub(super) fn collect_cloud_prefixes_for_mapping(
    drive_name: &str,
    mapping: &TaskFolderMapping,
    allow_root: bool,
) -> Vec<String> {
    let mut prefixes = Vec::new();
    let mut push_unique = |candidate: String| {
        if candidate.is_empty() || (!allow_root && candidate == "/") {
            return;
        }
        if !prefixes.contains(&candidate) {
            prefixes.push(candidate);
        }
    };
    let trimmed_cloud = mapping.cloud_path.trim();
    if !drive_name.trim().is_empty() {
        let full = SyncCoordinator::normalize_monitor_prefix(drive_name.trim(), trimmed_cloud);
        let drive_prefix = format!("/{}/", drive_name.trim());
        if let Some(rest) = full.strip_prefix(&drive_prefix) {
            push_unique(normalize_match_path(&format!("/{}", rest)));
        }
        push_unique(normalize_match_path(&full));
    }
    if !trimmed_cloud.is_empty() {
        let raw_norm = normalize_match_path(trimmed_cloud);
        if raw_norm.starts_with('/') {
            push_unique(raw_norm);
        } else {
            push_unique(normalize_match_path(&format!("/{}", raw_norm)));
        }
    } else if allow_root {
        push_unique("/".to_string());
    }
    prefixes
}

pub(super) fn is_better_match(current: Option<(usize, bool)>, score: usize, enabled: bool) -> bool {
    match current {
        None => true,
        Some((best_score, best_enabled)) => {
            score > best_score || (score == best_score && enabled && !best_enabled)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{collect_cloud_prefixes_for_mapping, is_better_match};
    use crate::models::TaskFolderMapping;

    fn make_mapping(cloud_path: &str) -> TaskFolderMapping {
        TaskFolderMapping {
            cloud_folder_id: String::new(),
            cloud_path: cloud_path.to_string(),
            strm_sub_dir: String::new(),
            local_mount_path: String::new(),
        }
    }

    #[test]
    fn collect_cloud_prefixes_deduplicates_and_respects_allow_root() {
        let root_mapping = make_mapping("");
        assert_eq!(
            collect_cloud_prefixes_for_mapping("", &root_mapping, false),
            Vec::<String>::new()
        );
        assert_eq!(
            collect_cloud_prefixes_for_mapping("", &root_mapping, true),
            vec!["/".to_string()]
        );

        let nested_mapping = make_mapping("Movies/4K");
        let prefixes = collect_cloud_prefixes_for_mapping("MediaDrive", &nested_mapping, false);
        assert_eq!(
            prefixes,
            vec![
                "/Movies/4K".to_string(),
                "/MediaDrive/Movies/4K".to_string()
            ]
        );
    }

    #[test]
    fn is_better_match_prefers_higher_score_and_enabled_on_tie() {
        assert!(is_better_match(None, 5, false));
        assert!(is_better_match(Some((5, true)), 10, false));
        assert!(!is_better_match(Some((10, false)), 5, true));
        assert!(is_better_match(Some((10, false)), 10, true));
        assert!(!is_better_match(Some((10, true)), 10, true));
        assert!(!is_better_match(Some((10, true)), 10, false));
    }
}
