use super::super::normalize::{join_strm_target, normalize_match_path, strip_normalized_prefix};
use super::super::ManualEmbyTaskBinding;
use super::binding::{build_binding, collect_cloud_prefixes_for_mapping, is_better_match};
use crate::engine::SyncCoordinator;
use crate::models::SyncTask;
use std::collections::HashMap;
use std::path::Path;

fn has_parent_traversal(rel: &str) -> bool {
    rel.split(['/', '\\']).any(|seg| seg == "..")
}

pub(in crate::api::integrations::emby_path) fn match_manual_emby_mount_path(
    norm_input: &str,
    tasks: &[SyncTask],
    drive_names: &HashMap<&str, &str>,
) -> Option<(String, ManualEmbyTaskBinding)> {
    let mut best_mount: Option<(usize, bool, String, ManualEmbyTaskBinding)> = None;
    for task in tasks {
        if task.strm_output_dir.trim().is_empty() {
            continue;
        }
        let drive_name = drive_names
            .get(task.drive_id.as_str())
            .copied()
            .unwrap_or("");
        for mapping in task.effective_mappings() {
            let mount_root =
                SyncCoordinator::resolve_mapping_mount_root(task, drive_name, &mapping);
            let norm_mount = normalize_match_path(&mount_root);
            if norm_mount.is_empty() || norm_mount == "/" {
                continue;
            }
            let strm_root = SyncCoordinator::resolve_mapping_strm_root(
                Path::new(task.strm_output_dir.trim()),
                &mapping.strm_sub_dir,
            );
            let norm_strm = normalize_match_path(&strm_root.to_string_lossy());
            if norm_strm.is_empty() || norm_strm == norm_mount {
                continue;
            }
            if let Some(rel) = strip_normalized_prefix(norm_input, &norm_mount) {
                if has_parent_traversal(rel) {
                    continue;
                }
                let score = norm_mount.len();
                let current = best_mount
                    .as_ref()
                    .map(|(best_score, best_enabled, _, _)| (*best_score, *best_enabled));
                if is_better_match(current, score, task.enabled) {
                    let target =
                        join_strm_target(&strm_root, &task.strm_output_dir, rel, &task.strm_exts);
                    let binding = build_binding(task, drive_name, &mapping, strm_root, rel);
                    best_mount = Some((score, task.enabled, target, binding));
                }
            }
        }
    }
    best_mount.map(|(_, _, target, binding)| (target, binding))
}

pub(in crate::api::integrations::emby_path) fn match_manual_emby_cloud_path(
    norm_input: &str,
    tasks: &[SyncTask],
    drive_names: &HashMap<&str, &str>,
) -> Option<(String, ManualEmbyTaskBinding)> {
    let mut best_cloud: Option<(usize, bool, String, ManualEmbyTaskBinding)> = None;
    for task in tasks {
        if task.strm_output_dir.trim().is_empty() {
            continue;
        }
        let drive_name = drive_names
            .get(task.drive_id.as_str())
            .copied()
            .unwrap_or("");
        for mapping in task.effective_mappings() {
            let strm_root = SyncCoordinator::resolve_mapping_strm_root(
                Path::new(task.strm_output_dir.trim()),
                &mapping.strm_sub_dir,
            );
            for prefix in collect_cloud_prefixes_for_mapping(drive_name, &mapping, false) {
                if let Some(rel) = strip_normalized_prefix(norm_input, &prefix) {
                    if has_parent_traversal(rel) {
                        continue;
                    }
                    let score = prefix.len();
                    let current = best_cloud
                        .as_ref()
                        .map(|(best_score, best_enabled, _, _)| (*best_score, *best_enabled));
                    if is_better_match(current, score, task.enabled) {
                        let target = join_strm_target(
                            &strm_root,
                            &task.strm_output_dir,
                            rel,
                            &task.strm_exts,
                        );
                        let binding =
                            build_binding(task, drive_name, &mapping, strm_root.clone(), rel);
                        best_cloud = Some((score, task.enabled, target, binding));
                    }
                }
            }
        }
    }
    best_cloud.map(|(_, _, target, binding)| (target, binding))
}
