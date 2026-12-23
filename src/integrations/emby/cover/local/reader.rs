use super::candidates::collect_candidate_dirs;
use crate::integrations::emby_dashboard::MAX_EMBY_POSTER_BYTES;
use std::path::{Path, PathBuf};

fn image_content_type_for_ext(ext: &str) -> Option<&'static str> {
    match ext.to_ascii_lowercase().as_str() {
        "jpg" | "jpeg" => Some("image/jpeg"),
        "png" => Some("image/png"),
        "webp" => Some("image/webp"),
        _ => None,
    }
}

fn read_matching_cover_in_dir(
    dir: &Path,
    canon_roots: &[PathBuf],
    stems: &[&str],
    item_stem_low: Option<&str>,
) -> Option<(Vec<u8>, &'static str)> {
    let rd = std::fs::read_dir(dir).ok()?;
    let mut matches: Vec<(usize, String, PathBuf, &'static str)> = Vec::new();
    for entry in rd.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let Some(ext) = path.extension().and_then(|s| s.to_str()) else {
            continue;
        };
        let Some(ctype) = image_content_type_for_ext(ext) else {
            continue;
        };
        let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        let stem_low = stem.to_ascii_lowercase();
        if let Some(rank) = stems.iter().position(|&wanted| {
            stem_low == wanted
                || item_stem_low
                    .is_some_and(|item_st| stem_low == format!("{}-{}", item_st, wanted))
        }) {
            matches.push((rank, stem_low, path, ctype));
        }
    }
    matches.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
    for (_, _, path, ctype) in matches {
        let Ok(canon_file) = crate::path_utils::canonicalize_clean(&path) else {
            continue;
        };
        if !canon_roots
            .iter()
            .any(|root| crate::path_utils::path_strictly_within(&canon_file, root))
        {
            continue;
        }
        let Ok(meta) = std::fs::metadata(&canon_file) else {
            continue;
        };
        if meta.len() == 0 || meta.len() > MAX_EMBY_POSTER_BYTES as u64 {
            continue;
        }
        if let Ok(bytes) = std::fs::read(&canon_file) {
            if !bytes.is_empty() && bytes.len() <= MAX_EMBY_POSTER_BYTES {
                return Some((bytes, ctype));
            }
        }
    }
    None
}

pub(in crate::integrations::emby) fn try_read_local_cover_bytes(
    item_path: &str,
    local_roots: &[String],
    prefer_backdrop: bool,
) -> Option<(Vec<u8>, &'static str)> {
    let canon_roots: Vec<PathBuf> = local_roots
        .iter()
        .map(|r| r.trim())
        .filter(|r| !r.is_empty())
        .filter_map(|r| crate::path_utils::canonicalize_clean(Path::new(r)).ok())
        .filter(|p| p.is_dir())
        .collect();
    if canon_roots.is_empty() {
        return None;
    }

    let trimmed = item_path.trim();
    if trimmed.is_empty() {
        return None;
    }

    let item_stem_low = Path::new(trimmed)
        .file_stem()
        .and_then(|s| s.to_str())
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty());

    let candidate_dirs = collect_candidate_dirs(trimmed, &canon_roots);
    let stems: &[&str] = if prefer_backdrop {
        &["backdrop", "fanart", "landscape", "thumb"]
    } else {
        &["poster", "folder", "cover"]
    };

    for dir in candidate_dirs {
        if let Some(found) =
            read_matching_cover_in_dir(&dir, &canon_roots, stems, item_stem_low.as_deref())
        {
            return Some(found);
        }
    }
    None
}
