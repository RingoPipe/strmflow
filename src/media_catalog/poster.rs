use crate::engine::SyncCoordinator;
use crate::integrations::fetch_tmdb_cover_bytes;
use crate::models::{resolve_effective_tmdb_api_key, AppConfig, SyncTask};
use crate::path_utils::{canonicalize_clean, path_strictly_within, to_windows_io_path};
use std::io::Read;
use std::path::{Path, PathBuf};

const MAX_POSTER_BYTES: u64 = 5 * 1024 * 1024;

const DIRECT_POSTER_NAMES: &[&str] = &[
    "poster.jpg",
    "poster.jpeg",
    "poster.png",
    "poster.webp",
    "folder.jpg",
    "folder.jpeg",
    "folder.png",
    "folder.webp",
    "cover.jpg",
    "cover.jpeg",
    "cover.png",
    "cover.webp",
    "season-all-poster.jpg",
    "season-all-poster.png",
    "season-all-poster.webp",
    "season01-poster.jpg",
    "season01-poster.png",
    "season01-poster.webp",
    "fanart.jpg",
    "fanart.jpeg",
    "fanart.png",
    "fanart.webp",
];

fn content_type_for_path(path: &Path) -> Option<&'static str> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    match ext.as_str() {
        "jpg" | "jpeg" => Some("image/jpeg"),
        "png" => Some("image/png"),
        "webp" => Some("image/webp"),
        _ => None,
    }
}

pub(super) fn find_local_poster_in_dir(dir: &Path) -> Option<PathBuf> {
    let dir_io = to_windows_io_path(dir);
    if !dir_io.is_dir() {
        return None;
    }
    for name in DIRECT_POSTER_NAMES {
        let cand = dir.join(name);
        if to_windows_io_path(&cand).is_file() {
            return Some(cand);
        }
    }
    let Ok(rd) = std::fs::read_dir(dir_io.as_ref()) else {
        return None;
    };
    let mut season_dirs: Vec<PathBuf> = Vec::new();
    for entry in rd.flatten() {
        let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
        if let Ok(ft) = entry.file_type() {
            if ft.is_file()
                && content_type_for_path(&entry.path()).is_some()
                && (name.contains("poster") || name.starts_with("folder."))
            {
                return Some(dir.join(entry.file_name()));
            }
            if ft.is_dir() && (name.starts_with("season") || name.starts_with('s')) {
                season_dirs.push(dir.join(entry.file_name()));
            }
        }
    }
    season_dirs.sort();
    for sdir in season_dirs {
        for name in [
            "poster.jpg",
            "poster.jpeg",
            "poster.png",
            "poster.webp",
            "folder.jpg",
            "folder.png",
        ] {
            let cand = sdir.join(name);
            if to_windows_io_path(&cand).is_file() {
                return Some(cand);
            }
        }
    }
    None
}

fn collect_task_local_roots(task: &SyncTask) -> Vec<PathBuf> {
    let mut roots = Vec::new();
    let base = task.strm_output_dir.trim();
    if !base.is_empty() {
        roots.push(PathBuf::from(base));
    }
    for m in &task.folder_mappings {
        let sub = m.strm_sub_dir.trim();
        if !base.is_empty() {
            roots.push(SyncCoordinator::resolve_mapping_strm_root(
                Path::new(base),
                sub,
            ));
        } else if !sub.is_empty()
            && (Path::new(sub).is_absolute() || crate::path_utils::is_absolute_path_str(sub))
        {
            roots.push(PathBuf::from(sub));
        }
    }
    roots
}

pub(super) fn read_confined_poster_under_roots(
    roots: &[PathBuf],
    rel_path: &str,
) -> Option<(Vec<u8>, &'static str)> {
    for root in roots {
        let Ok(canon_root) = canonicalize_clean(root) else {
            continue;
        };
        let Ok(joined) = SyncCoordinator::join_rel(root, rel_path) else {
            continue;
        };
        let Ok(canon_dir) = canonicalize_clean(&joined) else {
            continue;
        };
        if !canon_dir.is_dir() || !path_strictly_within(&canon_dir, &canon_root) {
            continue;
        }
        let Some(poster_path) = find_local_poster_in_dir(&canon_dir) else {
            continue;
        };
        let Ok(canon_poster) = canonicalize_clean(&poster_path) else {
            continue;
        };
        if !path_strictly_within(&canon_poster, &canon_root) {
            continue;
        }
        let Some(mime) = content_type_for_path(&canon_poster) else {
            continue;
        };
        let io_path = to_windows_io_path(&canon_poster);
        let Ok(meta) = std::fs::metadata(io_path.as_ref()) else {
            continue;
        };
        if meta.len() == 0 || meta.len() > MAX_POSTER_BYTES {
            continue;
        }
        let Ok(file) = std::fs::File::open(io_path.as_ref()) else {
            continue;
        };
        let mut buf = Vec::with_capacity(meta.len() as usize);
        if file.take(MAX_POSTER_BYTES).read_to_end(&mut buf).is_ok() && !buf.is_empty() {
            return Some((buf, mime));
        }
    }
    None
}

pub async fn resolve_catalog_poster_bytes(
    coord: &SyncCoordinator,
    cfg: &AppConfig,
    task_id: &str,
    rel_path: &str,
    tmdb_id: Option<i64>,
    media_kind: &str,
) -> Option<(Vec<u8>, &'static str)> {
    if !task_id.trim().is_empty() && !rel_path.trim().is_empty() {
        if let Ok(Some(task)) = coord.db.get_task(task_id).await {
            let roots = collect_task_local_roots(&task);
            let rel_owned = rel_path.trim().to_string();
            if let Ok(Some(local_bytes)) = tokio::task::spawn_blocking(move || {
                read_confined_poster_under_roots(&roots, &rel_owned)
            })
            .await
            {
                return Some(local_bytes);
            }
        }
    }

    if let Some(tid) = tmdb_id.filter(|&id| id > 0) {
        let api_key = resolve_effective_tmdb_api_key(cfg);
        if !api_key.is_empty() {
            let http = if cfg.strm_defaults.tmdb_use_google_proxy {
                coord.gdrive.get_client()
            } else {
                coord.dispatcher.lan_client.clone()
            };
            let kind = if media_kind.eq_ignore_ascii_case("movie") {
                "movie"
            } else {
                "tv"
            };
            return fetch_tmdb_cover_bytes(
                &coord.dispatcher,
                &http,
                api_key,
                kind,
                &tid.to_string(),
                false,
            )
            .await;
        }
    }
    None
}
