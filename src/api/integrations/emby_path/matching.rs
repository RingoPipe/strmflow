use super::normalize::{join_strm_target, normalize_match_path, strip_normalized_prefix};
use super::ManualEmbyTaskBinding;
use crate::engine::SyncCoordinator;
use crate::models::{StrmMode, SyncTask, TaskFolderMapping};
use crate::strm::CloudUrlCodec;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

pub(super) fn build_binding(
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

fn collect_cloud_prefixes_for_mapping(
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

pub(super) fn resolve_cloud_url_to_strm(
    raw_url: &str,
    tasks: &[SyncTask],
    drive_names: &HashMap<&str, &str>,
) -> Option<(String, ManualEmbyTaskBinding)> {
    let mut best: Option<(usize, bool, String, ManualEmbyTaskBinding)> = None;
    for task in tasks {
        if task.strm_mode != StrmMode::Cloud || task.strm_output_dir.trim().is_empty() {
            continue;
        }
        let codec = CloudUrlCodec::from_task(task);
        let Some(decoded_path) = codec.parse_cloud_path(raw_url) else {
            continue;
        };
        let decoded_norm = normalize_match_path(&decoded_path);

        let mut candidate_cloud_paths = Vec::new();
        let strip_prefix_norm = task.strm_strip_prefix.trim().replace('\\', "/");
        let strip_prefix = strip_prefix_norm.trim_matches('/');
        if !strip_prefix.is_empty() {
            let reconstructed = if decoded_norm == "/" {
                format!("/{}", strip_prefix)
            } else {
                format!("/{}{}", strip_prefix, decoded_norm)
            };
            candidate_cloud_paths.push(normalize_match_path(&reconstructed));
        }
        candidate_cloud_paths.push(decoded_norm);

        let drive_name = drive_names
            .get(task.drive_id.as_str())
            .copied()
            .unwrap_or("");
        let mut best_mapping: Option<(usize, String, ManualEmbyTaskBinding)> = None;
        for mapping in task.effective_mappings() {
            let strm_root = SyncCoordinator::resolve_mapping_strm_root(
                Path::new(task.strm_output_dir.trim()),
                &mapping.strm_sub_dir,
            );
            let prefixes = collect_cloud_prefixes_for_mapping(drive_name, &mapping, true);
            for cloud_candidate in &candidate_cloud_paths {
                for prefix in &prefixes {
                    if let Some(rel) = strip_normalized_prefix(cloud_candidate, prefix) {
                        let score = prefix.len();
                        if best_mapping
                            .as_ref()
                            .is_none_or(|(best_score, _, _)| score > *best_score)
                        {
                            let target = join_strm_target(
                                &strm_root,
                                &task.strm_output_dir,
                                rel,
                                &task.strm_exts,
                            );
                            let binding =
                                build_binding(task, drive_name, &mapping, strm_root.clone(), rel);
                            best_mapping = Some((score, target, binding));
                        }
                    }
                }
            }
        }
        if let Some((_, target, binding)) = best_mapping {
            let score = codec.base_url.len() + codec.intermediate_prefix.len();
            let replace = match &best {
                None => true,
                Some((best_score, best_enabled, _, _)) => {
                    score > *best_score || (score == *best_score && task.enabled && !*best_enabled)
                }
            };
            if replace {
                best = Some((score, task.enabled, target, binding));
            }
        }
    }
    best.map(|(_, _, target, binding)| (target, binding))
}

pub(super) fn match_manual_emby_mount_path(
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
                let score = norm_mount.len();
                let replace = match &best_mount {
                    None => true,
                    Some((best_score, best_enabled, _, _)) => {
                        score > *best_score
                            || (score == *best_score && task.enabled && !*best_enabled)
                    }
                };
                if replace {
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

pub(super) fn match_manual_emby_cloud_path(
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
                    let score = prefix.len();
                    let replace = match &best_cloud {
                        None => true,
                        Some((best_score, best_enabled, _, _)) => {
                            score > *best_score
                                || (score == *best_score && task.enabled && !*best_enabled)
                        }
                    };
                    if replace {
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
