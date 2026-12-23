use crate::integrations::emby_dashboard::MAX_EMBY_POSTER_BYTES;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

pub(in super::super) async fn read_local_cover_with_guard(
    item_path: String,
    local_roots: Vec<String>,
    prefer_backdrop: bool,
    blocking_fs_semaphore: Option<Arc<tokio::sync::Semaphore>>,
    timeout: Duration,
) -> Option<(Vec<u8>, &'static str)> {
    let deadline = tokio::time::Instant::now() + timeout;
    let permit = match blocking_fs_semaphore {
        Some(sem) => match tokio::time::timeout_at(deadline, sem.acquire_owned()).await {
            Ok(Ok(permit)) => Some(permit),
            Ok(Err(_)) => return None,
            Err(_) => {
                tracing::debug!(
                    "Local cover scan timed out waiting for blocking_fs_semaphore; falling back to remote cover"
                );
                return None;
            }
        },
        None => None,
    };

    let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
    if remaining.is_zero() {
        return None;
    }

    let join = tokio::task::spawn_blocking(move || {
        let _permit = permit;
        try_read_local_cover_bytes(&item_path, &local_roots, prefer_backdrop)
    });
    match tokio::time::timeout(remaining, join).await {
        Ok(Ok(res)) => res,
        Ok(Err(_)) => None,
        Err(_) => {
            tracing::debug!("Local cover scan timed out; falling back to remote cover");
            None
        }
    }
}

fn image_content_type_for_ext(ext: &str) -> Option<&'static str> {
    match ext.to_ascii_lowercase().as_str() {
        "jpg" | "jpeg" => Some("image/jpeg"),
        "png" => Some("image/png"),
        "webp" => Some("image/webp"),
        _ => None,
    }
}

fn collect_candidate_dirs(trimmed: &str, canon_roots: &[PathBuf]) -> Vec<PathBuf> {
    let mut candidate_dirs: Vec<PathBuf> = Vec::new();
    let push_confined_dir = |cand: &Path, out: &mut Vec<PathBuf>| {
        let Ok(canon) = crate::path_utils::canonicalize_clean(cand) else {
            return;
        };
        if !canon.is_dir() {
            return;
        }
        if canon_roots
            .iter()
            .any(|root| crate::path_utils::path_strictly_within(&canon, root))
            && !out
                .iter()
                .any(|existing| crate::path_utils::path_eq(existing, &canon))
        {
            out.push(canon);
        }
    };

    let direct_path = Path::new(trimmed);
    if let Some(parent) = direct_path.parent() {
        push_confined_dir(parent, &mut candidate_dirs);
        if let Some(grand) = parent.parent() {
            push_confined_dir(grand, &mut candidate_dirs);
        }
    }

    let norm = trimmed.replace('\\', "/");
    let norm_segs: Vec<&str> = norm
        .split('/')
        .map(str::trim)
        .filter(|s| {
            !s.is_empty()
                && *s != "."
                && *s != ".."
                && !(s.len() == 2
                    && s.as_bytes()[0].is_ascii_alphabetic()
                    && s.as_bytes()[1] == b':')
        })
        .collect();
    if norm_segs.len() >= 2 {
        let dir_segs = &norm_segs[..norm_segs.len() - 1];
        for root_path in canon_roots {
            let max_tail = dir_segs.len().min(4);
            for tail_len in (1..=max_tail).rev() {
                if tail_len == 1 {
                    let leaf = dir_segs[dir_segs.len() - 1].to_ascii_lowercase();
                    if leaf.starts_with("season") || leaf == "specials" || leaf == "extras" {
                        continue;
                    }
                }
                let mut cand = root_path.clone();
                for seg in &dir_segs[dir_segs.len() - tail_len..] {
                    cand.push(seg);
                }
                if cand.is_dir() {
                    push_confined_dir(&cand, &mut candidate_dirs);
                    if let Some(parent) = cand.parent() {
                        if !crate::path_utils::path_eq(parent, root_path.as_path()) {
                            push_confined_dir(parent, &mut candidate_dirs);
                        }
                    }
                    break;
                }
            }
        }
    }

    candidate_dirs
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

pub(in super::super) fn try_read_local_cover_bytes(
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
