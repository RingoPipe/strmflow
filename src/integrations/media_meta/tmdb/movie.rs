use super::super::types::TmdbMovieSummary;
use super::client::{
    read_cached_json, tmdb_get_json_with_base, ttl_for_ended, write_cached_json,
    write_fail_sentinel, TMDB_API_BASE,
};
use crate::db::Database;
use anyhow::Result;

pub async fn fetch_movie_details_cached(
    db: &Database,
    http: &reqwest::Client,
    api_key: &str,
    tmdb_id: i64,
    force_refresh: bool,
) -> Result<Option<TmdbMovieSummary>> {
    fetch_movie_details_cached_with_base(db, http, TMDB_API_BASE, api_key, tmdb_id, force_refresh)
        .await
}

pub(super) async fn fetch_movie_details_cached_with_base(
    db: &Database,
    http: &reqwest::Client,
    api_base: &str,
    api_key: &str,
    tmdb_id: i64,
    force_refresh: bool,
) -> Result<Option<TmdbMovieSummary>> {
    if tmdb_id <= 0 || api_key.trim().is_empty() {
        return Ok(None);
    }
    let cache_key = format!("tmdb:movie:{}", tmdb_id);
    if let Some(cached) = read_cached_json::<TmdbMovieSummary>(db, &cache_key, force_refresh).await
    {
        return Ok(Some(cached));
    }
    let path = format!("/3/movie/{}", tmdb_id);
    let query = vec![("language", "zh-CN".to_string())];
    let Some(body) = tmdb_get_json_with_base(http, api_base, api_key, &path, &query).await else {
        write_fail_sentinel(db, &cache_key).await;
        return Ok(None);
    };
    let genre_ids = body
        .get("genres")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|g| {
                    g.get("id")
                        .and_then(|id| id.as_u64())
                        .and_then(|n| u32::try_from(n).ok())
                })
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    let summary = TmdbMovieSummary {
        id: tmdb_id,
        title: body
            .get("title")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string(),
        original_title: body
            .get("original_title")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string(),
        status: body
            .get("status")
            .and_then(|v| v.as_str())
            .unwrap_or("Released")
            .to_string(),
        release_date: body
            .get("release_date")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string(),
        overview: body
            .get("overview")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string(),
        poster_path: body
            .get("poster_path")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string(),
        backdrop_path: body
            .get("backdrop_path")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string(),
        genre_ids,
    };
    let released = summary.status.eq_ignore_ascii_case("released");
    write_cached_json(db, &cache_key, "tmdb", &summary, ttl_for_ended(released)).await;
    Ok(Some(summary))
}
