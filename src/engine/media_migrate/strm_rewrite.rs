use crate::models::{SyncTask, TaskFolderMapping};
use crate::path_utils::{create_dir_all_inheriting_perms, norm_slash_path, to_windows_io_path};
use crate::strm::{
    build_strm_content, file_ext_lower, is_bdmv_or_dvd_fragment, is_excluded_by_keywords,
    parse_ext_set, parse_keywords, target_strm_file_path, write_strm_if_changed,
};
use anyhow::Result;
use std::collections::HashSet;
use std::path::{Path, PathBuf};

pub(super) fn is_strm_file(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("strm"))
}

pub(super) fn task_video_ext_set(task: &SyncTask) -> HashSet<String> {
    parse_ext_set(&task.strm_exts)
}

pub(super) fn task_exclude_keywords(task: &SyncTask) -> Vec<String> {
    parse_keywords(&task.exclude_keywords)
}

pub(super) fn is_video_file_for_task(name: &str, video_exts: &HashSet<String>) -> bool {
    let ext = file_ext_lower(name);
    !ext.is_empty() && video_exts.contains(&ext)
}

pub(super) fn should_generate_strm_for_file(
    task: &SyncTask,
    video_exts: &HashSet<String>,
    exclude_kws: &[String],
    name: &str,
    rel_path: &str,
    size_bytes: i64,
) -> bool {
    if !is_video_file_for_task(name, video_exts) {
        return false;
    }
    if is_bdmv_or_dvd_fragment(rel_path) {
        return false;
    }
    if is_excluded_by_keywords(rel_path, exclude_kws) {
        return false;
    }
    let min_bytes = task.min_video_size_mb.saturating_mul(1024 * 1024);
    !(min_bytes > 0 && size_bytes > 0 && (size_bytes as u64) < min_bytes)
}

pub(super) fn scoped_task_for_mapping(
    task: &SyncTask,
    drive_name: &str,
    mapping: &TaskFolderMapping,
) -> SyncTask {
    let mut scoped = task.clone();
    scoped.local_mount_root =
        crate::engine::SyncCoordinator::resolve_mapping_mount_root(task, drive_name, mapping);
    scoped
}

pub(super) fn regenerate_strm_for_task_file(
    scoped_task: &SyncTask,
    mapping_strm_root: &Path,
    full_cloud_path: &str,
    rel_path: &str,
) -> Result<PathBuf> {
    let strm_path = target_strm_file_path(mapping_strm_root, rel_path)?;
    if let Some(parent) = strm_path.parent() {
        create_dir_all_inheriting_perms(parent)?;
    }
    let content = build_strm_content(scoped_task, full_cloud_path, rel_path);
    let _ = write_strm_if_changed(
        &strm_path,
        &content,
        scoped_task.force_overwrite_strm,
        false,
    )?;
    Ok(strm_path)
}

pub(super) fn rewrite_strm_file_with_prefix(
    src_strm: &Path,
    dst_strm: &Path,
    from_prefix: &str,
    to_prefix: &str,
) -> Result<bool> {
    let raw = std::fs::read_to_string(to_windows_io_path(src_strm))?;
    let trimmed_from = from_prefix.trim();
    let trimmed_to = to_prefix.trim();
    let rewritten = if !trimmed_from.is_empty() {
        rewrite_single_strm_content(&raw, trimmed_from, trimmed_to)
    } else {
        raw.clone()
    };
    if let Some(parent) = dst_strm.parent() {
        create_dir_all_inheriting_perms(parent)?;
    }
    let _ = write_strm_if_changed(
        dst_strm,
        rewritten.trim_end_matches(['\r', '\n']),
        true,
        false,
    )?;
    Ok(rewritten != raw)
}

pub(super) fn rewrite_single_strm_content(raw: &str, from_prefix: &str, to_prefix: &str) -> String {
    let trimmed = raw.trim();
    if let Some(rest) = trimmed.strip_prefix(from_prefix) {
        return format!("{}{}", to_prefix, rest);
    }
    let norm_raw = norm_slash_path(trimmed);
    let norm_from = norm_slash_path(from_prefix);
    let norm_to = norm_slash_path(to_prefix);
    if !norm_from.is_empty() {
        if let Some(rest) = norm_raw.strip_prefix(&norm_from) {
            return format!("{}{}", norm_to, rest);
        }
    }
    trimmed.to_string()
}
