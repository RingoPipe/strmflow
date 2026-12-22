use crate::models::{EmbyServerConfig, MoviePilotConfig};
use std::sync::Arc;
use std::time::Duration;

use super::super::emby_dashboard::{
    fetch_cached_image_url_unlocked, get_poster_fetch_lock, MAX_EMBY_POSTER_BYTES,
};
use super::super::http::{
    drain_and_discard, outcome_for_body_error, read_bounded_json, send_measured_deferred,
    IntegrationOutcome, IntegrationTarget, MAX_DRAIN_BYTES, MAX_JSON_RESPONSE_BYTES,
};
use super::super::IntegrationDispatcher;

pub(super) const DEFAULT_LOCAL_COVER_TIMEOUT: Duration = Duration::from_secs(2);

pub struct EmbyCoverFetchOptions<'a> {
    pub poster_style: &'a str,
    pub tmdb_api_key: &'a str,
    pub local_roots: &'a [String],
    pub moviepilot: Option<&'a MoviePilotConfig>,
    pub blocking_fs_semaphore: Option<Arc<tokio::sync::Semaphore>>,
    pub local_cover_timeout: Option<Duration>,
}

pub(super) fn resolve_emby_enrichment_target<'a>(
    servers: &'a [EmbyServerConfig],
    payload: &serde_json::Value,
    server_id_hint: Option<&str>,
) -> (Option<&'a EmbyServerConfig>, &'a str) {
    let hints = super::super::extract_emby_webhook_server_hints(payload, server_id_hint);
    match super::super::resolve_emby_enrichment_server(servers, hints) {
        super::super::EmbyServerResolution::Matched(srv) => {
            let api_srv =
                (!srv.host.trim().is_empty() && !srv.api_key.trim().is_empty()).then_some(srv);
            (api_srv, srv.public_host.as_str())
        }
        super::super::EmbyServerResolution::ExplicitServerUnknown => (None, ""),
        super::super::EmbyServerResolution::None => {
            let public_link = servers
                .iter()
                .find(|s| s.enabled)
                .map(|s| s.public_host.as_str())
                .unwrap_or("");
            (None, public_link)
        }
    }
}

pub(crate) fn select_emby_public_link_for_webhook<'a>(
    servers: &'a [EmbyServerConfig],
    payload: &serde_json::Value,
    server_id_hint: Option<&str>,
) -> &'a str {
    resolve_emby_enrichment_target(servers, payload, server_id_hint).1
}

pub(super) async fn read_local_cover_with_guard(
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

pub(super) fn is_safe_tmdb_image_path(raw: &str) -> bool {
    let s = raw.trim();
    s.starts_with('/')
        && s.len() >= 4
        && s.len() <= 128
        && !s.contains("..")
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'/' | b'.' | b'_' | b'-'))
}

pub(super) fn try_read_local_cover_bytes(
    item_path: &str,
    local_roots: &[String],
    prefer_backdrop: bool,
) -> Option<(Vec<u8>, &'static str)> {
    use std::path::{Path, PathBuf};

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
        for root_path in &canon_roots {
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

    let stems: &[&str] = if prefer_backdrop {
        &["backdrop", "fanart", "landscape", "thumb"]
    } else {
        &["poster", "folder", "cover"]
    };

    for dir in candidate_dirs {
        let Ok(rd) = std::fs::read_dir(&dir) else {
            continue;
        };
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
                        .as_deref()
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
    }
    None
}

pub(in crate::integrations) async fn fetch_tmdb_cover_bytes(
    dispatcher: &IntegrationDispatcher,
    http_client: &reqwest::Client,
    tmdb_api_key: &str,
    media_kind: &str,
    tmdb_id: &str,
    prefer_backdrop: bool,
) -> Option<(Vec<u8>, &'static str)> {
    let key = tmdb_api_key.trim();
    let tid = tmdb_id.trim();
    if key.is_empty() || tid.is_empty() || !tid.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let kind = if media_kind.eq_ignore_ascii_case("movie") {
        "movie"
    } else {
        "tv"
    };
    let cache_key = format!(
        "tmdb_cover|{}|{}|{}",
        kind,
        tid,
        if prefer_backdrop {
            "backdrop"
        } else {
            "poster"
        }
    );
    if let Some(hit) = dispatcher.poster_cache.lock().get_fresh(&cache_key) {
        return Some(hit);
    }

    let key_lock = get_poster_fetch_lock(dispatcher, &cache_key);
    let _flight_guard = key_lock.lock().await;
    if let Some(hit) = dispatcher.poster_cache.lock().get_fresh(&cache_key) {
        return Some(hit);
    }
    let _permit = dispatcher.remote_cover_semaphore.acquire().await.ok()?;

    #[cfg(test)]
    let (tmdb_api_base, tmdb_image_base) = (
        dispatcher
            .tmdb_api_base
            .as_deref()
            .unwrap_or("https://api.themoviedb.org")
            .trim_end_matches('/'),
        dispatcher
            .tmdb_image_base
            .as_deref()
            .unwrap_or("https://image.tmdb.org")
            .trim_end_matches('/'),
    );
    #[cfg(not(test))]
    let (tmdb_api_base, tmdb_image_base) = ("https://api.themoviedb.org", "https://image.tmdb.org");

    let is_bearer_token = key.starts_with("eyJ") || key.len() > 64;
    let meta_url = format!("{}/3/{}/{}", tmdb_api_base, kind, tid);
    let mut req = http_client.get(&meta_url).timeout(Duration::from_secs(8));
    if is_bearer_token {
        req = req.bearer_auth(key);
    } else {
        req = req.query(&[("api_key", key)]);
    }
    let (resp, mut pending_metric) = send_measured_deferred(IntegrationTarget::Tmdb, req)
        .await
        .ok()?;
    if !resp.status().is_success() {
        drain_and_discard(resp, MAX_DRAIN_BYTES).await;
        return None;
    }
    let body: serde_json::Value = match read_bounded_json(resp, MAX_JSON_RESPONSE_BYTES).await {
        Ok(val) => {
            if let Some(m) = pending_metric.take() {
                m.record(IntegrationOutcome::Success);
            }
            val
        }
        Err(err) => {
            if let Some(m) = pending_metric.take() {
                m.record(outcome_for_body_error(&err));
            }
            tracing::warn!(
                media_kind = %kind,
                tmdb_id = %tid,
                error = %err,
                "TMDB metadata JSON response read or parse failed"
            );
            return None;
        }
    };
    let backdrop_path = body
        .get("backdrop_path")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| is_safe_tmdb_image_path(s));
    let poster_path = body
        .get("poster_path")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| is_safe_tmdb_image_path(s));

    let image_url = if prefer_backdrop {
        backdrop_path
            .map(|p| format!("{}/t/p/w1280{}", tmdb_image_base, p))
            .or_else(|| poster_path.map(|p| format!("{}/t/p/w780{}", tmdb_image_base, p)))
    } else {
        poster_path
            .map(|p| format!("{}/t/p/w780{}", tmdb_image_base, p))
            .or_else(|| backdrop_path.map(|p| format!("{}/t/p/w1280{}", tmdb_image_base, p)))
    }?;

    fetch_cached_image_url_unlocked(
        dispatcher,
        http_client,
        IntegrationTarget::Tmdb,
        &cache_key,
        &image_url,
    )
    .await
    .ok()
}
