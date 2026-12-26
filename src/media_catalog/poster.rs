use super::poster_thumb::{
    build_local_thumb_cache_key, get_cached_poster_thumb, thumbnail_poster_with_cache,
    thumbnail_remote_poster_with_cache,
};
use crate::db::Database;
use crate::engine::SyncCoordinator;
use crate::integrations::fetch_tmdb_cover_bytes;
use crate::integrations::media_meta::{
    fetch_bangumi_cover_bytes, search_anime_cached, search_movie_cached, search_tv_cached,
};
use crate::models::{resolve_effective_tmdb_api_key, AppConfig, SyncTask};
use crate::path_utils::{canonicalize_clean, path_strictly_within, to_windows_io_path};
use std::io::Read;
use std::path::{Path, PathBuf};

const MAX_POSTER_BYTES: u64 = 12 * 1024 * 1024;
const MAX_POSTER_DIR_ENTRIES: usize = 2048;

#[derive(Debug, Clone, Default)]
pub struct CatalogPosterLookup<'a> {
    pub task_id: &'a str,
    pub rel_path: &'a str,
    pub tmdb_id: Option<i64>,
    pub bangumi_id: Option<i64>,
    pub title: &'a str,
    pub year: Option<u32>,
    pub media_kind: &'a str,
    pub target_width: Option<u32>,
}

fn content_type_for_path(path: &Path) -> Option<&'static str> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    match ext.as_str() {
        "jpg" | "jpeg" => Some("image/jpeg"),
        "png" => Some("image/png"),
        "webp" => Some("image/webp"),
        _ => None,
    }
}

fn rank_local_image_name(lower_name: &str) -> Option<u8> {
    if lower_name.starts_with("poster.") {
        return Some(1);
    }
    if lower_name.starts_with("folder.")
        || lower_name.starts_with("cover.")
        || lower_name.starts_with("show.")
    {
        return Some(2);
    }
    if lower_name.starts_with("season-all-poster.") || lower_name.starts_with("season01-poster.") {
        return Some(3);
    }
    if lower_name.contains("poster") {
        return Some(4);
    }
    if lower_name.starts_with("fanart.") || lower_name.starts_with("backdrop.") {
        return Some(6);
    }
    if lower_name.starts_with("landscape.")
        || lower_name.starts_with("thumb.")
        || lower_name.starts_with("banner.")
    {
        return Some(7);
    }
    None
}

pub(super) fn find_local_poster_in_dir(dir: &Path) -> Option<PathBuf> {
    let dir_io = to_windows_io_path(dir);
    if !dir_io.is_dir() {
        return None;
    }
    let Ok(rd) = std::fs::read_dir(dir_io.as_ref()) else {
        return None;
    };

    let mut best_direct: Option<(u8, String, PathBuf)> = None;
    let mut subdirs: Vec<PathBuf> = Vec::new();
    for entry in rd.flatten().take(MAX_POSTER_DIR_ENTRIES) {
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        if ft.is_symlink() {
            continue;
        }
        let full_path = dir.join(entry.file_name());
        let lower = entry.file_name().to_string_lossy().to_ascii_lowercase();
        if ft.is_file() {
            if content_type_for_path(&full_path).is_none() {
                continue;
            }
            if let Some(rank) = rank_local_image_name(&lower) {
                let replace = match &best_direct {
                    None => true,
                    Some((prev_rank, prev_name, _)) => {
                        rank < *prev_rank || (rank == *prev_rank && lower < *prev_name)
                    }
                };
                if replace {
                    best_direct = Some((rank, lower, full_path));
                }
            }
        } else if ft.is_dir() && !lower.starts_with('.') {
            subdirs.push(full_path);
        }
    }

    if best_direct.as_ref().is_some_and(|(rank, _, _)| *rank <= 4) {
        return best_direct.map(|(_, _, path)| path);
    }

    subdirs.sort();
    for sdir in subdirs.into_iter().take(12) {
        let Ok(srd) = std::fs::read_dir(to_windows_io_path(&sdir).as_ref()) else {
            continue;
        };
        let mut best_sub: Option<(u8, String, PathBuf)> = None;
        for ent in srd.flatten().take(MAX_POSTER_DIR_ENTRIES) {
            let Ok(ft) = ent.file_type() else {
                continue;
            };
            if !ft.is_file() || ft.is_symlink() {
                continue;
            }
            let full = sdir.join(ent.file_name());
            if content_type_for_path(&full).is_none() {
                continue;
            }
            let lower = ent.file_name().to_string_lossy().to_ascii_lowercase();
            if let Some(rank) = rank_local_image_name(&lower) {
                if rank <= 4 {
                    let replace = match &best_sub {
                        None => true,
                        Some((pr, pn, _)) => rank < *pr || (rank == *pr && lower < *pn),
                    };
                    if replace {
                        best_sub = Some((rank, lower, full));
                    }
                }
            }
        }
        if let Some((_, _, path)) = best_sub {
            return Some(path);
        }
    }

    best_direct.map(|(_, _, path)| path)
}

pub(super) fn collect_task_local_roots(task: &SyncTask) -> Vec<PathBuf> {
    let mut roots = Vec::new();
    let mut push_unique = |candidate: PathBuf| {
        if !roots.iter().any(|existing| existing == &candidate) {
            roots.push(candidate);
        }
    };
    let base = task.strm_output_dir.trim();
    if !base.is_empty() {
        push_unique(PathBuf::from(base));
    }
    for m in &task.folder_mappings {
        let sub = m.strm_sub_dir.trim();
        if !base.is_empty() {
            push_unique(SyncCoordinator::resolve_mapping_strm_root(
                Path::new(base),
                sub,
            ));
        } else if !sub.is_empty()
            && (Path::new(sub).is_absolute() || crate::path_utils::is_absolute_path_str(sub))
        {
            push_unique(PathBuf::from(sub));
        }
    }
    roots
}

pub(super) enum LocalPosterRead {
    Ready((Vec<u8>, &'static str)),
    NeedsResize {
        raw: Vec<u8>,
        mime: &'static str,
        cache_key: String,
    },
}

fn read_poster_at_rel_under_root_for_width(
    root: &Path,
    rel: &str,
    target_width: Option<u32>,
) -> Option<LocalPosterRead> {
    let target_width = target_width.filter(|&w| w > 0);
    let canon_root = canonicalize_clean(root).ok()?;
    let joined = SyncCoordinator::join_rel(root, rel).ok()?;
    let canon_dir = canonicalize_clean(&joined).ok()?;
    if !canon_dir.is_dir() || !path_strictly_within(&canon_dir, &canon_root) {
        return None;
    }
    let poster_path = find_local_poster_in_dir(&canon_dir)?;
    let canon_poster = canonicalize_clean(&poster_path).ok()?;
    if !path_strictly_within(&canon_poster, &canon_root) {
        return None;
    }
    let mime = content_type_for_path(&canon_poster)?;
    let io_path = to_windows_io_path(&canon_poster);
    let file = std::fs::File::open(io_path.as_ref()).ok()?;
    let meta = file.metadata().ok()?;
    if !meta.is_file() || meta.len() == 0 || meta.len() > MAX_POSTER_BYTES {
        return None;
    }
    let cache_key = target_width.map(|tw| build_local_thumb_cache_key(&canon_poster, &meta, tw));
    if let Some(ref key) = cache_key {
        if let Some(hit) = get_cached_poster_thumb(key) {
            return Some(LocalPosterRead::Ready(hit));
        }
    }
    let mut buf = Vec::with_capacity(meta.len() as usize);
    if file
        .take(MAX_POSTER_BYTES + 1)
        .read_to_end(&mut buf)
        .is_ok()
        && !buf.is_empty()
        && (buf.len() as u64) <= MAX_POSTER_BYTES
    {
        if let Some(key) = cache_key {
            return Some(LocalPosterRead::NeedsResize {
                raw: buf,
                mime,
                cache_key: key,
            });
        }
        return Some(LocalPosterRead::Ready((buf, mime)));
    }
    None
}

pub(super) fn read_confined_poster_under_roots_for_width(
    roots: &[PathBuf],
    rel_path: &str,
    target_width: Option<u32>,
) -> Option<LocalPosterRead> {
    let sanitized = Database::sanitize_drive_segment(rel_path);
    for root in roots {
        if let Some(hit) = read_poster_at_rel_under_root_for_width(root, rel_path, target_width) {
            return Some(hit);
        }
        if sanitized != rel_path {
            if let Some(hit) =
                read_poster_at_rel_under_root_for_width(root, &sanitized, target_width)
            {
                return Some(hit);
            }
        }
    }
    None
}

#[cfg(test)]
pub(super) fn read_confined_poster_under_roots(
    roots: &[PathBuf],
    rel_path: &str,
) -> Option<(Vec<u8>, &'static str)> {
    match read_confined_poster_under_roots_for_width(roots, rel_path, None)? {
        LocalPosterRead::Ready(res) => Some(res),
        LocalPosterRead::NeedsResize { raw, mime, .. } => Some((raw, mime)),
    }
}

async fn finalize_remote_poster(
    cover: (Vec<u8>, &'static str),
    target_width: Option<u32>,
) -> Option<(Vec<u8>, &'static str)> {
    if cover.0.is_empty() || (cover.0.len() as u64) > MAX_POSTER_BYTES {
        return None;
    }
    let Some(tw) = target_width.filter(|&w| w > 0) else {
        return Some(cover);
    };
    Some(thumbnail_remote_poster_with_cache(cover.0, cover.1, tw).await)
}

pub async fn resolve_catalog_poster_bytes(
    coord: &SyncCoordinator,
    cfg: &AppConfig,
    lookup: &CatalogPosterLookup<'_>,
) -> Option<(Vec<u8>, &'static str)> {
    let task_id = lookup.task_id.trim();
    let rel_path = lookup.rel_path.trim();
    let target_width = lookup.target_width.filter(|&w| w > 0);
    if !task_id.is_empty() && !rel_path.is_empty() {
        if let Ok(Some(task)) = coord.db.get_task(task_id).await {
            let roots = collect_task_local_roots(&task);
            let rel_owned = rel_path.to_string();
            if let Ok(Some(local_step)) = tokio::task::spawn_blocking(move || {
                read_confined_poster_under_roots_for_width(&roots, &rel_owned, target_width)
            })
            .await
            {
                return match local_step {
                    LocalPosterRead::Ready(hit) => Some(hit),
                    LocalPosterRead::NeedsResize {
                        raw,
                        mime,
                        cache_key,
                    } => {
                        let tw = target_width.unwrap_or(0);
                        if tw == 0 {
                            Some((raw, mime))
                        } else {
                            Some(thumbnail_poster_with_cache(raw, mime, cache_key, tw).await)
                        }
                    }
                };
            }
        }
    }

    let http = if cfg.strm_defaults.tmdb_use_google_proxy {
        coord.gdrive.get_client()
    } else {
        coord.dispatcher.lan_client.clone()
    };
    let is_movie = lookup.media_kind.eq_ignore_ascii_case("movie");
    let kind = if is_movie { "movie" } else { "tv" };
    let clean_title = lookup.title.trim();

    let api_key = resolve_effective_tmdb_api_key(cfg);
    if !api_key.is_empty() {
        let mut tmdb_id = lookup.tmdb_id.filter(|&id| id > 0);
        if tmdb_id.is_none() && !clean_title.is_empty() {
            tmdb_id = if is_movie {
                search_movie_cached(&coord.db, &http, api_key, clean_title, lookup.year, false)
                    .await
                    .ok()
                    .flatten()
            } else {
                search_tv_cached(&coord.db, &http, api_key, clean_title, lookup.year, false)
                    .await
                    .ok()
                    .flatten()
            };
        }
        if let Some(tid) = tmdb_id {
            if let Some(cover) = fetch_tmdb_cover_bytes(
                &coord.dispatcher,
                &http,
                api_key,
                kind,
                &tid.to_string(),
                false,
            )
            .await
            {
                if let Some(poster) = finalize_remote_poster(cover, target_width).await {
                    return Some(poster);
                }
            }
        }
    }

    if cfg.strm_defaults.enable_bangumi_fallback {
        let mut bangumi_id = lookup.bangumi_id.filter(|&id| id > 0);
        if bangumi_id.is_none() && !clean_title.is_empty() {
            bangumi_id = search_anime_cached(&coord.db, &http, clean_title, lookup.year, false)
                .await
                .ok()
                .flatten();
        }
        if let Some(bid) = bangumi_id {
            if let Some(cover) =
                fetch_bangumi_cover_bytes(&coord.dispatcher, &coord.db, &http, bid).await
            {
                if let Some(poster) = finalize_remote_poster(cover, target_width).await {
                    return Some(poster);
                }
            }
        }
    }

    tracing::debug!(
        task_id = %task_id,
        rel_path = %rel_path,
        title = %clean_title,
        media_kind = %kind,
        tmdb_id = ?lookup.tmdb_id,
        bangumi_id = ?lookup.bangumi_id,
        "Catalog poster not found across local, TMDB, and Bangumi tiers"
    );
    None
}
