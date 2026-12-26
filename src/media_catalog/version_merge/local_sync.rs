use crate::engine::SyncCoordinator;
use crate::filemanager::validate_single_name;
use crate::metadata::is_paired_to_stem;
use crate::models::{DriveRecord, SyncTask};
use crate::path_utils::{norm_slash_path, to_windows_io_path};
use std::path::{Path, PathBuf};

pub(in crate::media_catalog) fn resolve_local_dir_for_cloud_file(
    drive: &DriveRecord,
    task: &SyncTask,
    cloud_file_path: &str,
) -> Option<PathBuf> {
    let norm_file = norm_slash_path(cloud_file_path);
    let parent_cloud = norm_file.rsplit_once('/').map(|(p, _)| p).unwrap_or("");
    let local_base = task.strm_output_dir.trim();

    let mut prefixes: Vec<(String, PathBuf)> = Vec::new();
    let monitor = norm_slash_path(&task.cloud_monitor_path);
    if !monitor.is_empty() && !local_base.is_empty() {
        prefixes.push((monitor, PathBuf::from(local_base)));
    }
    for m in &task.folder_mappings {
        let cp = norm_slash_path(&m.cloud_path);
        let sub = m.strm_sub_dir.trim();
        if !cp.is_empty() && !local_base.is_empty() {
            prefixes.push((
                cp,
                SyncCoordinator::resolve_mapping_strm_root(Path::new(local_base), sub),
            ));
        }
    }
    if prefixes.is_empty() && !local_base.is_empty() {
        prefixes.push((
            format!("/{}", drive.drive_name.trim_matches('/')),
            PathBuf::from(local_base),
        ));
    }
    prefixes.sort_by_key(|a| std::cmp::Reverse(a.0.len()));

    for (prefix, root) in prefixes {
        let p = prefix.trim_end_matches('/');
        if parent_cloud.eq_ignore_ascii_case(p) {
            return Some(root);
        }
        let with_slash = format!("{}/", p);
        if parent_cloud.len() >= with_slash.len()
            && parent_cloud[..with_slash.len()].eq_ignore_ascii_case(&with_slash)
        {
            let rel = &parent_cloud[with_slash.len()..];
            if let Ok(joined) = SyncCoordinator::join_rel(&root, rel) {
                return Some(joined);
            }
        }
    }
    None
}

pub(in crate::media_catalog) fn rename_local_strm_and_paired_meta(
    dir: &Path,
    old_video_name: &str,
    new_video_name: &str,
) -> (usize, usize) {
    let dir_io = to_windows_io_path(dir);
    if !dir_io.is_dir() {
        return (0, 0);
    }
    let old_stem = Path::new(old_video_name)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or(old_video_name);
    let new_stem = Path::new(new_video_name)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or(new_video_name);

    let mut renamed_strms = 0usize;
    let mut renamed_meta = 0usize;

    let old_strm = dir.join(format!("{}.strm", old_stem));
    let new_strm = dir.join(format!("{}.strm", new_stem));
    if to_windows_io_path(&old_strm).is_file() && !to_windows_io_path(&new_strm).exists() {
        if let Ok(content) = std::fs::read_to_string(to_windows_io_path(&old_strm)) {
            let updated = if content.contains(old_video_name) {
                content.replace(old_video_name, new_video_name)
            } else {
                let enc_old: String =
                    url::form_urlencoded::byte_serialize(old_video_name.as_bytes()).collect();
                let enc_new: String =
                    url::form_urlencoded::byte_serialize(new_video_name.as_bytes()).collect();
                content.replace(&enc_old, &enc_new)
            };
            let _ = std::fs::write(to_windows_io_path(&old_strm), updated);
        }
        if std::fs::rename(to_windows_io_path(&old_strm), to_windows_io_path(&new_strm)).is_ok() {
            renamed_strms += 1;
        }
    }

    if let Ok(rd) = std::fs::read_dir(dir_io.as_ref()) {
        for ent in rd.flatten() {
            if !ent.file_type().map(|t| t.is_file()).unwrap_or(false) {
                continue;
            }
            let fname = ent.file_name().to_string_lossy().to_string();
            if fname.to_ascii_lowercase().ends_with(".strm") {
                continue;
            }
            if !is_paired_to_stem(&fname, old_stem) {
                continue;
            }
            if let Some(rest) = fname.strip_prefix(old_stem) {
                let next_meta_name = format!("{}{}", new_stem, rest);
                if validate_single_name(&next_meta_name).is_ok() {
                    let src_m = dir.join(&fname);
                    let dst_m = dir.join(&next_meta_name);
                    if !to_windows_io_path(&dst_m).exists()
                        && std::fs::rename(to_windows_io_path(&src_m), to_windows_io_path(&dst_m))
                            .is_ok()
                    {
                        renamed_meta += 1;
                    }
                }
            }
        }
    }
    (renamed_strms, renamed_meta)
}
