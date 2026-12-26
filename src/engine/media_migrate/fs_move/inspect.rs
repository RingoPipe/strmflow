use super::super::strm_rewrite::is_strm_file;
use super::ops::is_inside_move_stash;
use super::LocalInspectCounts;
use crate::metadata::{extract_shared_episode_or_base_prefix, is_paired_to_stem};
use crate::path_utils::to_windows_io_path;
use std::path::Path;

fn count_dir_media(src_path: &Path, dst_path: Option<&Path>) -> LocalInspectCounts {
    let mut out = LocalInspectCounts::default();
    let src_io = to_windows_io_path(src_path);
    if !src_io.is_dir() {
        return out;
    }
    for entry in walkdir::WalkDir::new(src_io.as_ref())
        .follow_links(false)
        .into_iter()
        .flatten()
    {
        if !entry.file_type().is_file() {
            continue;
        }
        let Ok(rel) = entry.path().strip_prefix(src_io.as_ref()) else {
            continue;
        };
        if is_inside_move_stash(rel) {
            continue;
        }
        if is_strm_file(entry.path()) {
            out.strm_count += 1;
        } else {
            out.meta_count += 1;
            if let Some(d_base) = dst_path {
                if to_windows_io_path(&d_base.join(rel)).exists() {
                    out.conflict_count += 1;
                }
            }
        }
    }
    out
}

fn count_single_file_media(
    src_path: &Path,
    dst_path: Option<&Path>,
    item_name: &str,
) -> LocalInspectCounts {
    let mut out = LocalInspectCounts::default();
    let Some(src_dir) = src_path.parent() else {
        return out;
    };
    let dst_dir = dst_path.and_then(Path::parent);
    let stem = Path::new(item_name)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or(item_name);
    let shared_prefix = extract_shared_episode_or_base_prefix(stem);
    let expected_strm = format!("{}.strm", stem);
    let Ok(rd) = std::fs::read_dir(to_windows_io_path(src_dir)) else {
        return out;
    };
    for ent in rd.flatten() {
        if !ent.file_type().is_ok_and(|t| t.is_file()) {
            continue;
        }
        let fname = ent.file_name().to_string_lossy().to_string();
        if fname.eq_ignore_ascii_case(&expected_strm) {
            out.strm_count += 1;
            continue;
        }
        if Path::new(&fname)
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|ext| ext.eq_ignore_ascii_case("strm"))
        {
            continue;
        }
        let paired = is_paired_to_stem(&fname, stem)
            || shared_prefix
                .as_deref()
                .is_some_and(|pref| is_paired_to_stem(&fname, pref));
        if paired {
            out.meta_count += 1;
            if let Some(dd) = dst_dir {
                if to_windows_io_path(&dd.join(&fname)).exists() {
                    out.conflict_count += 1;
                }
            }
        }
    }
    out
}

pub(in crate::engine::media_migrate) fn count_local_media_for_item(
    src_path: &Path,
    dst_path: Option<&Path>,
    is_dir: bool,
    item_name: &str,
) -> LocalInspectCounts {
    if is_dir {
        count_dir_media(src_path, dst_path)
    } else {
        count_single_file_media(src_path, dst_path, item_name)
    }
}
