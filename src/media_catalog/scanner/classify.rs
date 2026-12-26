use crate::metadata::{parse_nfo_file, ParsedNfoMetadata};
use crate::models::SyncTask;
use crate::path_utils::to_windows_io_path;
use std::collections::HashSet;
use std::path::{Path, PathBuf};

pub(in crate::media_catalog) fn task_video_exts(task: &SyncTask) -> HashSet<String> {
    task.strm_exts
        .split(';')
        .map(|s| s.trim().trim_start_matches('.').to_ascii_lowercase())
        .filter(|s| !s.is_empty())
        .collect()
}

pub(in crate::media_catalog) fn is_video_name(name: &str, exts: &HashSet<String>) -> bool {
    Path::new(name)
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
        .is_some_and(|ext| exts.contains(&ext))
}

fn is_poster_filename(lower: &str) -> bool {
    let is_img = lower.ends_with(".jpg")
        || lower.ends_with(".jpeg")
        || lower.ends_with(".png")
        || lower.ends_with(".webp");
    is_img
        && (lower.starts_with("poster.")
            || lower.starts_with("folder.")
            || lower.starts_with("cover.")
            || lower.starts_with("fanart.")
            || lower.contains("poster"))
}

pub(in crate::media_catalog) fn is_movie_library_path(cloud_path: &str) -> bool {
    cloud_path.replace('\\', "/").split('/').any(|seg| {
        let lower = seg.trim().to_ascii_lowercase();
        matches!(
            lower.as_str(),
            "movie" | "movies" | "film" | "films" | "anime_movie" | "anime-movie"
        ) || seg.contains("电影")
            || seg.contains("剧场版")
    })
}

pub(in crate::media_catalog) fn has_explicit_tv_episode_tag(file_name: &str) -> bool {
    let lower = file_name.to_ascii_lowercase();
    let bytes = lower.as_bytes();
    for i in 0..bytes.len().saturating_sub(3) {
        if bytes[i] == b's' && bytes[i + 1].is_ascii_digit() {
            let mut j = i + 2;
            if j < bytes.len() && bytes[j].is_ascii_digit() {
                j += 1;
            }
            if j + 1 < bytes.len() && bytes[j] == b'e' && bytes[j + 1].is_ascii_digit() {
                return true;
            }
        }
    }
    file_name.contains('第')
        && (file_name.contains('集') || file_name.contains('话') || file_name.contains('話'))
}

const MAX_LOCAL_DIR_SCAN_ENTRIES: usize = 4096;

pub(in crate::media_catalog) fn scan_local_dir_fast(
    dir: &Path,
) -> (bool, Option<ParsedNfoMetadata>, bool, bool) {
    let dir_io = to_windows_io_path(dir);
    let Ok(dir_meta) = std::fs::symlink_metadata(dir_io.as_ref()) else {
        return (false, None, false, false);
    };
    if dir_meta.file_type().is_symlink() || !dir_meta.is_dir() {
        return (false, None, false, false);
    }
    let Ok(rd) = std::fs::read_dir(dir_io.as_ref()) else {
        return (false, None, false, false);
    };
    let mut has_poster = false;
    let mut tvshow_nfo: Option<PathBuf> = None;
    let mut movie_nfo: Option<PathBuf> = None;
    for ent in rd.flatten().take(MAX_LOCAL_DIR_SCAN_ENTRIES) {
        let Ok(ft) = ent.file_type() else {
            continue;
        };
        if !ft.is_file() || ft.is_symlink() {
            continue;
        }
        let fname = ent.file_name();
        let lower = fname.to_string_lossy().to_ascii_lowercase();
        if !has_poster && is_poster_filename(&lower) {
            has_poster = true;
        }
        if lower == "tvshow.nfo" {
            tvshow_nfo = Some(dir.join(&fname));
        } else if lower == "movie.nfo" {
            movie_nfo = Some(dir.join(&fname));
        }
    }
    let has_movie_nfo = movie_nfo.is_some();
    let has_tvshow_nfo = tvshow_nfo.is_some();
    let nfo = tvshow_nfo
        .as_deref()
        .and_then(parse_nfo_file)
        .or_else(|| movie_nfo.as_deref().and_then(parse_nfo_file));
    (has_poster, nfo, has_movie_nfo, has_tvshow_nfo)
}
