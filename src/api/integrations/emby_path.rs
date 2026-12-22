use crate::engine::SyncCoordinator;
use crate::models::{DriveRecord, StrmMode, SyncTask, TaskFolderMapping};
use crate::strm::CloudUrlCodec;
use std::collections::HashMap;
use std::path::Path;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct ResolvedManualEmbyPath {
    pub(super) effective_path: String,
    pub(super) rewritten_from: Option<&'static str>,
}

fn unwrap_quoted_path(raw: &str) -> &str {
    let trimmed = raw.trim();
    if trimmed.len() >= 2
        && ((trimmed.starts_with('"') && trimmed.ends_with('"'))
            || (trimmed.starts_with('\'') && trimmed.ends_with('\'')))
    {
        trimmed[1..trimmed.len() - 1].trim()
    } else {
        trimmed
    }
}

fn strip_trailing_slashes(path: &str) -> String {
    let trimmed = path.trim();
    if trimmed == "/" || trimmed == "\\" {
        return trimmed.to_string();
    }
    if trimmed.len() == 3
        && trimmed.as_bytes()[1] == b':'
        && matches!(trimmed.as_bytes()[2], b'/' | b'\\')
    {
        return trimmed.to_string();
    }
    let stripped = trimmed.trim_end_matches(['/', '\\']);
    if stripped.is_empty() && trimmed.starts_with('/') {
        "/".to_string()
    } else {
        stripped.to_string()
    }
}

fn normalize_match_path(path: &str) -> String {
    let replaced = path.trim().replace('\\', "/");
    let mut collapsed = String::with_capacity(replaced.len());
    let mut prev_slash = false;
    for ch in replaced.chars() {
        if ch == '/' {
            if !prev_slash {
                collapsed.push('/');
            }
            prev_slash = true;
        } else {
            collapsed.push(ch);
            prev_slash = false;
        }
    }
    strip_trailing_slashes(&collapsed)
}

fn strip_normalized_prefix<'a>(norm_path: &'a str, norm_prefix: &str) -> Option<&'a str> {
    if norm_prefix.is_empty() {
        return None;
    }
    if norm_path == norm_prefix {
        return Some("");
    }
    if norm_prefix == "/" {
        return norm_path.strip_prefix('/');
    }
    norm_path
        .strip_prefix(norm_prefix)
        .and_then(|rest| rest.strip_prefix('/'))
}

fn rewrite_video_ext_to_strm(rel: &str, strm_exts: &str) -> String {
    let Some(dot_idx) = rel.rfind('.') else {
        return rel.to_string();
    };
    let last_slash = rel.rfind(['/', '\\']);
    if last_slash.is_some_and(|slash_idx| dot_idx <= slash_idx + 1) {
        return rel.to_string();
    }
    let ext = &rel[dot_idx..];
    if ext.eq_ignore_ascii_case(".strm") {
        return rel.to_string();
    }
    let matches_video = strm_exts.split([';', ',']).any(|raw_ext| {
        let trimmed = raw_ext.trim();
        if trimmed.is_empty() {
            return false;
        }
        if trimmed.starts_with('.') {
            ext.eq_ignore_ascii_case(trimmed)
        } else {
            ext[1..].eq_ignore_ascii_case(trimmed)
        }
    });
    if matches_video {
        format!("{}.strm", &rel[..dot_idx])
    } else {
        rel.to_string()
    }
}

fn join_strm_target(
    strm_root: &Path,
    task_strm_output_dir: &str,
    rel: &str,
    strm_exts: &str,
) -> String {
    let base_trimmed = task_strm_output_dir.trim();
    let use_backslash = base_trimmed.contains('\\')
        && !base_trimmed.contains('/')
        && !base_trimmed.starts_with('/');
    let sep = if use_backslash { "\\" } else { "/" };
    let root_raw = strm_root.to_string_lossy();
    let root_norm = if use_backslash {
        root_raw.replace('/', "\\")
    } else {
        root_raw.replace('\\', "/")
    };
    let root_clean = strip_trailing_slashes(&root_norm);
    let rel_clean = rel.trim_matches(['/', '\\']);
    if rel_clean.is_empty() {
        return root_clean;
    }
    let rewritten_rel = rewrite_video_ext_to_strm(rel_clean, strm_exts);
    let rel_joined = if use_backslash {
        rewritten_rel.replace('/', "\\")
    } else {
        rewritten_rel.replace('\\', "/")
    };
    if root_clean == "/" || root_clean.ends_with(['/', '\\']) {
        format!("{}{}", root_clean, rel_joined)
    } else {
        format!("{}{}{}", root_clean, sep, rel_joined)
    }
}

pub(super) fn is_http_url(input: &str) -> bool {
    let lower = input.to_ascii_lowercase();
    lower.starts_with("http://") || lower.starts_with("https://")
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

fn resolve_cloud_url_to_strm(
    raw_url: &str,
    tasks: &[SyncTask],
    drive_names: &HashMap<&str, &str>,
) -> Option<String> {
    let mut best: Option<(usize, bool, String)> = None;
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
        let mut best_mapping: Option<(usize, String)> = None;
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
                            .is_none_or(|(best_score, _)| score > *best_score)
                        {
                            let target = join_strm_target(
                                &strm_root,
                                &task.strm_output_dir,
                                rel,
                                &task.strm_exts,
                            );
                            best_mapping = Some((score, target));
                        }
                    }
                }
            }
        }
        if let Some((_, target)) = best_mapping {
            let score = codec.base_url.len() + codec.intermediate_prefix.len();
            let replace = match &best {
                None => true,
                Some((best_score, best_enabled, _)) => {
                    score > *best_score || (score == *best_score && task.enabled && !*best_enabled)
                }
            };
            if replace {
                best = Some((score, task.enabled, target));
            }
        }
    }
    best.map(|(_, _, target)| target)
}

fn match_manual_emby_mount_path(
    norm_input: &str,
    tasks: &[SyncTask],
    drive_names: &HashMap<&str, &str>,
) -> Option<String> {
    let mut best_mount: Option<(usize, bool, String)> = None;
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
                    Some((best_score, best_enabled, _)) => {
                        score > *best_score
                            || (score == *best_score && task.enabled && !*best_enabled)
                    }
                };
                if replace {
                    best_mount = Some((
                        score,
                        task.enabled,
                        join_strm_target(&strm_root, &task.strm_output_dir, rel, &task.strm_exts),
                    ));
                }
            }
        }
    }
    best_mount.map(|(_, _, target)| target)
}

fn match_manual_emby_cloud_path(
    norm_input: &str,
    tasks: &[SyncTask],
    drive_names: &HashMap<&str, &str>,
) -> Option<String> {
    let mut best_cloud: Option<(usize, bool, String)> = None;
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
                        Some((best_score, best_enabled, _)) => {
                            score > *best_score
                                || (score == *best_score && task.enabled && !*best_enabled)
                        }
                    };
                    if replace {
                        best_cloud = Some((
                            score,
                            task.enabled,
                            join_strm_target(
                                &strm_root,
                                &task.strm_output_dir,
                                rel,
                                &task.strm_exts,
                            ),
                        ));
                    }
                }
            }
        }
    }
    best_cloud.map(|(_, _, target)| target)
}

pub(super) fn resolve_manual_emby_refresh_path(
    raw_path: &str,
    tasks: &[SyncTask],
    drives: &[DriveRecord],
) -> ResolvedManualEmbyPath {
    let unwrapped = unwrap_quoted_path(raw_path);
    if unwrapped.is_empty() {
        return ResolvedManualEmbyPath {
            effective_path: String::new(),
            rewritten_from: None,
        };
    }

    let drive_names: HashMap<&str, &str> = drives
        .iter()
        .map(|d| (d.drive_id.as_str(), d.drive_name.as_str()))
        .collect();

    if is_http_url(unwrapped) {
        if let Some(target) = resolve_cloud_url_to_strm(unwrapped, tasks, &drive_names) {
            return ResolvedManualEmbyPath {
                effective_path: target,
                rewritten_from: Some("云端直链"),
            };
        }
        return ResolvedManualEmbyPath {
            effective_path: unwrapped.to_string(),
            rewritten_from: None,
        };
    }

    let clean_passthrough = strip_trailing_slashes(unwrapped);
    let norm_input = normalize_match_path(&clean_passthrough);

    // Preserve inputs already pointing inside any configured STRM output root.
    for task in tasks {
        if task.strm_output_dir.trim().is_empty() {
            continue;
        }
        for mapping in task.effective_mappings() {
            let strm_root = SyncCoordinator::resolve_mapping_strm_root(
                Path::new(task.strm_output_dir.trim()),
                &mapping.strm_sub_dir,
            );
            let norm_strm = normalize_match_path(&strm_root.to_string_lossy());
            if !norm_strm.is_empty()
                && norm_strm != "/"
                && strip_normalized_prefix(&norm_input, &norm_strm).is_some()
            {
                return ResolvedManualEmbyPath {
                    effective_path: clean_passthrough,
                    rewritten_from: None,
                };
            }
        }
    }

    if let Some(target) = match_manual_emby_mount_path(&norm_input, tasks, &drive_names) {
        return ResolvedManualEmbyPath {
            effective_path: target,
            rewritten_from: Some("挂载路径"),
        };
    }

    if norm_input.starts_with('/') {
        if let Some(target) = match_manual_emby_cloud_path(&norm_input, tasks, &drive_names) {
            return ResolvedManualEmbyPath {
                effective_path: target,
                rewritten_from: Some("云端路径"),
            };
        }
    }

    ResolvedManualEmbyPath {
        effective_path: clean_passthrough,
        rewritten_from: None,
    }
}
