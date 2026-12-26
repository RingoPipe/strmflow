use crate::integrations::emby_dashboard::{fetch_cached_image_url_unlocked, get_poster_fetch_lock};
use crate::integrations::http::{
    drain_and_discard, outcome_for_body_error, read_bounded_json, send_measured_deferred,
    validate_target_url, IntegrationOutcome, IntegrationTarget, MAX_DRAIN_BYTES,
    MAX_JSON_RESPONSE_BYTES,
};
use crate::integrations::IntegrationDispatcher;
use std::time::Duration;

pub(in super::super) fn is_safe_tmdb_image_path(raw: &str) -> bool {
    let s = raw.trim();
    s.starts_with('/')
        && s.len() >= 4
        && s.len() <= 128
        && !s.contains("..")
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'/' | b'.' | b'_' | b'-'))
}

pub(crate) async fn fetch_tmdb_cover_bytes(
    dispatcher: &IntegrationDispatcher,
    http_client: &reqwest::Client,
    tmdb_api_key: &str,
    media_kind: &str,
    tmdb_id: &str,
    prefer_backdrop: bool,
) -> Option<(Vec<u8>, &'static str)> {
    let key = tmdb_api_key.trim();
    let tid = tmdb_id.trim();
    if key.is_empty()
        || tid.is_empty()
        || tid.len() > 16
        || !tid.chars().all(|c| c.is_ascii_digit())
    {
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
    validate_target_url(dispatcher, IntegrationTarget::Tmdb, &meta_url).ok()?;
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
