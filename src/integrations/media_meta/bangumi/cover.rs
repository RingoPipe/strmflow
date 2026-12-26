use super::subject::fetch_subject_and_episodes_cached;
use crate::db::Database;
use crate::integrations::emby_dashboard::fetch_cached_image_url;
use crate::integrations::http::IntegrationTarget;
use crate::integrations::IntegrationDispatcher;

pub async fn fetch_bangumi_cover_bytes(
    dispatcher: &IntegrationDispatcher,
    db: &Database,
    http: &reqwest::Client,
    subject_id: i64,
) -> Option<(Vec<u8>, &'static str)> {
    if subject_id <= 0 {
        return None;
    }
    let cache_key = format!("bgm_cover|{}", subject_id);
    if let Some(hit) = dispatcher.poster_cache.lock().get_fresh(&cache_key) {
        return Some(hit);
    }
    let detail = fetch_subject_and_episodes_cached(db, http, subject_id, false)
        .await
        .ok()??;
    let url = detail.poster_url.trim();
    if url.is_empty() {
        return None;
    }
    fetch_cached_image_url(dispatcher, http, IntegrationTarget::Tmdb, &cache_key, url)
        .await
        .ok()
}
