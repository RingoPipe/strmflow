use super::super::normalize::{join_strm_target, normalize_match_path, strip_normalized_prefix};
use super::super::ManualEmbyTaskBinding;
use super::binding::{build_binding, collect_cloud_prefixes_for_mapping, is_better_match};
use crate::engine::SyncCoordinator;
use crate::models::{StrmMode, SyncTask};
use crate::strm::CloudUrlCodec;
use std::collections::HashMap;
use std::path::Path;

fn build_candidate_cloud_paths(decoded_norm: String, strm_strip_prefix: &str) -> Vec<String> {
    let mut candidate_cloud_paths = Vec::new();
    let strip_prefix_norm = strm_strip_prefix.trim().replace('\\', "/");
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
    candidate_cloud_paths
}

fn has_parent_traversal(rel: &str) -> bool {
    rel.split(['/', '\\']).any(|seg| seg == "..")
}

pub(in crate::api::integrations::emby_path) fn resolve_cloud_url_to_strm(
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
        let candidate_cloud_paths =
            build_candidate_cloud_paths(decoded_norm, &task.strm_strip_prefix);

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
                        if has_parent_traversal(rel) {
                            continue;
                        }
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
            let current = best
                .as_ref()
                .map(|(best_score, best_enabled, _, _)| (*best_score, *best_enabled));
            if is_better_match(current, score, task.enabled) {
                best = Some((score, task.enabled, target, binding));
            }
        }
    }
    best.map(|(_, _, target, binding)| (target, binding))
}

#[cfg(test)]
mod tests {
    use super::has_parent_traversal;

    #[test]
    fn has_parent_traversal_detects_unix_and_windows_dotdot_segments() {
        assert!(has_parent_traversal("../secret.mkv"));
        assert!(has_parent_traversal("Movies/../../etc/passwd"));
        assert!(has_parent_traversal("Movies\\..\\secret"));
        assert!(!has_parent_traversal("Movies/Show..2026/ep01.mkv"));
    }
}
