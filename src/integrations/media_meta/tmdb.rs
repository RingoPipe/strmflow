use super::types::{
    TmdbEpisodeGroupBrief, TmdbEpisodeGroupDetail, TmdbEpisodeGroupSeason, TmdbEpisodeInfo,
    TmdbMovieSummary, TmdbSeasonBrief, TmdbTvSummary,
};
use crate::db::Database;
use crate::integrations::http::{
    drain_and_discard, outcome_for_body_error, read_bounded_json, send_measured_deferred,
    IntegrationOutcome, IntegrationTarget, MAX_DRAIN_BYTES, MAX_JSON_RESPONSE_BYTES,
};
use crate::models::MediaMetaCacheRecord;
use anyhow::Result;
use chrono::Utc;
use serde::{de::DeserializeOwned, Serialize};
use std::time::Duration;

const TMDB_API_BASE: &str = "https://api.themoviedb.org";
const SEARCH_TTL_SECS: i64 = 24 * 3600;
const AIRING_TTL_SECS: i64 = 6 * 3600;
const ENDED_TTL_SECS: i64 = 7 * 24 * 3600;

fn now_epoch() -> i64 {
    Utc::now().timestamp()
}

pub fn is_tmdb_series_ended(status: &str) -> bool {
    let s = status.trim().to_ascii_lowercase();
    s == "ended" || s == "canceled" || s == "cancelled"
}

fn ttl_for_ended(ended: bool) -> i64 {
    if ended {
        ENDED_TTL_SECS
    } else {
        AIRING_TTL_SECS
    }
}

async fn read_cached_json<T: DeserializeOwned>(
    db: &Database,
    cache_key: &str,
    force_refresh: bool,
) -> Option<T> {
    if force_refresh {
        return None;
    }
    let rec = db
        .get_media_meta_cache(cache_key, now_epoch())
        .await
        .ok()??;
    serde_json::from_str::<T>(&rec.payload_json).ok()
}

async fn write_cached_json<T: Serialize>(
    db: &Database,
    cache_key: &str,
    provider: &str,
    value: &T,
    ttl_secs: i64,
) {
    let Ok(payload_json) = serde_json::to_string(value) else {
        return;
    };
    let now = now_epoch();
    let _ = db
        .upsert_media_meta_cache(MediaMetaCacheRecord {
            cache_key: cache_key.to_string(),
            provider: provider.to_string(),
            payload_json,
            fetched_at: now,
            expires_at: now + ttl_secs,
        })
        .await;
}

async fn tmdb_get_json(
    http: &reqwest::Client,
    api_key: &str,
    path: &str,
    extra_query: &[(&str, String)],
) -> Option<serde_json::Value> {
    let key = api_key.trim();
    if key.is_empty() {
        return None;
    }
    let is_bearer = key.starts_with("eyJ") || key.len() > 64;
    let url = format!("{}{}", TMDB_API_BASE, path);
    let mut req = http.get(&url).timeout(Duration::from_secs(10));
    if is_bearer {
        req = req.bearer_auth(key);
    } else {
        req = req.query(&[("api_key", key)]);
    }
    if !extra_query.is_empty() {
        req = req.query(extra_query);
    }
    let (resp, mut metric) = send_measured_deferred(IntegrationTarget::Tmdb, req)
        .await
        .ok()?;
    if !resp.status().is_success() {
        drain_and_discard(resp, MAX_DRAIN_BYTES).await;
        return None;
    }
    match read_bounded_json::<serde_json::Value>(resp, MAX_JSON_RESPONSE_BYTES).await {
        Ok(val) => {
            if let Some(m) = metric.take() {
                m.record(IntegrationOutcome::Success);
            }
            Some(val)
        }
        Err(err) => {
            if let Some(m) = metric.take() {
                m.record(outcome_for_body_error(&err));
            }
            None
        }
    }
}

pub async fn search_tv_cached(
    db: &Database,
    http: &reqwest::Client,
    api_key: &str,
    title: &str,
    year: Option<u32>,
    force_refresh: bool,
) -> Result<Option<i64>> {
    let clean = title.trim();
    if clean.is_empty() || api_key.trim().is_empty() {
        return Ok(None);
    }
    let cache_key = format!(
        "tmdb:search:tv:{}:{}",
        clean.to_ascii_lowercase(),
        year.map(|y| y.to_string()).unwrap_or_default()
    );
    if let Some(cached) = read_cached_json::<Option<i64>>(db, &cache_key, force_refresh).await {
        return Ok(cached);
    }
    let mut query = vec![
        ("query", clean.to_string()),
        ("language", "zh-CN".to_string()),
        ("include_adult", "false".to_string()),
    ];
    if let Some(y) = year {
        query.push(("first_air_date_year", y.to_string()));
    }
    let mut found_id = tmdb_get_json(http, api_key, "/3/search/tv", &query)
        .await
        .and_then(|v| {
            v.get("results")
                .and_then(|r| r.as_array())
                .and_then(|arr| arr.first())
                .and_then(|item| item.get("id"))
                .and_then(|id| id.as_i64())
        });
    if found_id.is_none() && year.is_some() {
        let fallback_query = vec![
            ("query", clean.to_string()),
            ("language", "zh-CN".to_string()),
            ("include_adult", "false".to_string()),
        ];
        found_id = tmdb_get_json(http, api_key, "/3/search/tv", &fallback_query)
            .await
            .and_then(|v| {
                v.get("results")
                    .and_then(|r| r.as_array())
                    .and_then(|arr| arr.first())
                    .and_then(|item| item.get("id"))
                    .and_then(|id| id.as_i64())
            });
    }
    write_cached_json(db, &cache_key, "tmdb", &found_id, SEARCH_TTL_SECS).await;
    Ok(found_id)
}

pub async fn search_movie_cached(
    db: &Database,
    http: &reqwest::Client,
    api_key: &str,
    title: &str,
    year: Option<u32>,
    force_refresh: bool,
) -> Result<Option<i64>> {
    let clean = title.trim();
    if clean.is_empty() || api_key.trim().is_empty() {
        return Ok(None);
    }
    let cache_key = format!(
        "tmdb:search:movie:{}:{}",
        clean.to_ascii_lowercase(),
        year.map(|y| y.to_string()).unwrap_or_default()
    );
    if let Some(cached) = read_cached_json::<Option<i64>>(db, &cache_key, force_refresh).await {
        return Ok(cached);
    }
    let mut query = vec![
        ("query", clean.to_string()),
        ("language", "zh-CN".to_string()),
        ("include_adult", "false".to_string()),
    ];
    if let Some(y) = year {
        query.push(("year", y.to_string()));
    }
    let mut found_id = tmdb_get_json(http, api_key, "/3/search/movie", &query)
        .await
        .and_then(|v| {
            v.get("results")
                .and_then(|r| r.as_array())
                .and_then(|arr| arr.first())
                .and_then(|item| item.get("id"))
                .and_then(|id| id.as_i64())
        });
    if found_id.is_none() && year.is_some() {
        let fallback_query = vec![
            ("query", clean.to_string()),
            ("language", "zh-CN".to_string()),
            ("include_adult", "false".to_string()),
        ];
        found_id = tmdb_get_json(http, api_key, "/3/search/movie", &fallback_query)
            .await
            .and_then(|v| {
                v.get("results")
                    .and_then(|r| r.as_array())
                    .and_then(|arr| arr.first())
                    .and_then(|item| item.get("id"))
                    .and_then(|id| id.as_i64())
            });
    }
    write_cached_json(db, &cache_key, "tmdb", &found_id, SEARCH_TTL_SECS).await;
    Ok(found_id)
}

pub async fn fetch_movie_details_cached(
    db: &Database,
    http: &reqwest::Client,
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
    let Some(body) = tmdb_get_json(http, api_key, &path, &query).await else {
        return Ok(None);
    };
    let genre_ids = body
        .get("genres")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|g| g.get("id").and_then(|id| id.as_u64()).map(|n| n as u32))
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

pub async fn fetch_tv_details_cached(
    db: &Database,
    http: &reqwest::Client,
    api_key: &str,
    tmdb_id: i64,
    force_refresh: bool,
) -> Result<Option<TmdbTvSummary>> {
    if tmdb_id <= 0 || api_key.trim().is_empty() {
        return Ok(None);
    }
    let cache_key = format!("tmdb:tv:{}", tmdb_id);
    if let Some(cached) = read_cached_json::<TmdbTvSummary>(db, &cache_key, force_refresh).await {
        return Ok(Some(cached));
    }
    let path = format!("/3/tv/{}", tmdb_id);
    let query = vec![("language", "zh-CN".to_string())];
    let Some(body) = tmdb_get_json(http, api_key, &path, &query).await else {
        return Ok(None);
    };
    let seasons = body
        .get("seasons")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|s| {
                    let sn = s.get("season_number")?.as_u64()? as u32;
                    Some(TmdbSeasonBrief {
                        season_number: sn,
                        name: s
                            .get("name")
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .to_string(),
                        episode_count: s.get("episode_count").and_then(|v| v.as_u64()).unwrap_or(0)
                            as u32,
                        air_date: s
                            .get("air_date")
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .to_string(),
                        poster_path: s
                            .get("poster_path")
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .to_string(),
                    })
                })
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    let genre_ids = body
        .get("genres")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|g| g.get("id").and_then(|id| id.as_u64()).map(|n| n as u32))
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    let origin_countries = body
        .get("origin_country")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|c| c.as_str().map(str::to_string))
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();

    let summary = TmdbTvSummary {
        id: tmdb_id,
        name: body
            .get("name")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string(),
        original_name: body
            .get("original_name")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string(),
        status: body
            .get("status")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string(),
        first_air_date: body
            .get("first_air_date")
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
        number_of_seasons: body
            .get("number_of_seasons")
            .and_then(|v| v.as_u64())
            .unwrap_or(0) as u32,
        number_of_episodes: body
            .get("number_of_episodes")
            .and_then(|v| v.as_u64())
            .unwrap_or(0) as u32,
        seasons,
        genre_ids,
        origin_countries,
    };
    let ended = is_tmdb_series_ended(&summary.status);
    write_cached_json(db, &cache_key, "tmdb", &summary, ttl_for_ended(ended)).await;
    Ok(Some(summary))
}

pub async fn fetch_tv_season_cached(
    db: &Database,
    http: &reqwest::Client,
    api_key: &str,
    tmdb_id: i64,
    season_number: u32,
    ended: bool,
    force_refresh: bool,
) -> Result<Option<Vec<TmdbEpisodeInfo>>> {
    if tmdb_id <= 0 || api_key.trim().is_empty() {
        return Ok(None);
    }
    let cache_key = format!("tmdb:tv:{}:s:{}", tmdb_id, season_number);
    if let Some(cached) =
        read_cached_json::<Vec<TmdbEpisodeInfo>>(db, &cache_key, force_refresh).await
    {
        return Ok(Some(cached));
    }
    let path = format!("/3/tv/{}/season/{}", tmdb_id, season_number);
    let query = vec![("language", "zh-CN".to_string())];
    let Some(body) = tmdb_get_json(http, api_key, &path, &query).await else {
        return Ok(None);
    };
    let eps = body
        .get("episodes")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|e| {
                    let ep_num = e.get("episode_number")?.as_u64()? as u32;
                    Some(TmdbEpisodeInfo {
                        episode_number: ep_num,
                        name: e
                            .get("name")
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .to_string(),
                        air_date: e
                            .get("air_date")
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .to_string(),
                    })
                })
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    write_cached_json(db, &cache_key, "tmdb", &eps, ttl_for_ended(ended)).await;
    Ok(Some(eps))
}

pub async fn fetch_tv_episode_groups_cached(
    db: &Database,
    http: &reqwest::Client,
    api_key: &str,
    tmdb_id: i64,
    force_refresh: bool,
) -> Result<Vec<TmdbEpisodeGroupBrief>> {
    if tmdb_id <= 0 || api_key.trim().is_empty() {
        return Ok(Vec::new());
    }
    let cache_key = format!("tmdb:tv:{}:eg_list", tmdb_id);
    if let Some(cached) =
        read_cached_json::<Vec<TmdbEpisodeGroupBrief>>(db, &cache_key, force_refresh).await
    {
        return Ok(cached);
    }
    let path = format!("/3/tv/{}/episode_groups", tmdb_id);
    let Some(body) = tmdb_get_json(http, api_key, &path, &[]).await else {
        return Ok(Vec::new());
    };
    let groups = body
        .get("results")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|g| {
                    let id = g.get("id")?.as_str()?.trim().to_string();
                    if id.is_empty() {
                        return None;
                    }
                    Some(TmdbEpisodeGroupBrief {
                        id,
                        name: g
                            .get("name")
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .to_string(),
                        group_type: g.get("type").and_then(|v| v.as_u64()).unwrap_or(0) as u32,
                        group_count: g.get("group_count").and_then(|v| v.as_u64()).unwrap_or(0)
                            as u32,
                        episode_count: g.get("episode_count").and_then(|v| v.as_u64()).unwrap_or(0)
                            as u32,
                        description: g
                            .get("description")
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .to_string(),
                    })
                })
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    write_cached_json(db, &cache_key, "tmdb", &groups, SEARCH_TTL_SECS).await;
    Ok(groups)
}

pub async fn fetch_episode_group_detail_cached(
    db: &Database,
    http: &reqwest::Client,
    api_key: &str,
    group_id: &str,
    ended: bool,
    force_refresh: bool,
) -> Result<Option<TmdbEpisodeGroupDetail>> {
    let gid = group_id.trim();
    if gid.is_empty() || api_key.trim().is_empty() {
        return Ok(None);
    }
    let cache_key = format!("tmdb:eg:{}", gid);
    if let Some(cached) =
        read_cached_json::<TmdbEpisodeGroupDetail>(db, &cache_key, force_refresh).await
    {
        return Ok(Some(cached));
    }
    let path = format!("/3/tv/episode_group/{}", gid);
    let query = vec![("language", "zh-CN".to_string())];
    let Some(body) = tmdb_get_json(http, api_key, &path, &query).await else {
        return Ok(None);
    };
    let mut groups = body
        .get("groups")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .map(|g| {
                    let order = g.get("order").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
                    let name = g
                        .get("name")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string();
                    let mut episodes = g
                        .get("episodes")
                        .and_then(|v| v.as_array())
                        .map(|earr| {
                            earr.iter()
                                .enumerate()
                                .map(|(idx, e)| TmdbEpisodeInfo {
                                    episode_number: e
                                        .get("order")
                                        .and_then(|v| v.as_u64())
                                        .map(|n| (n as u32) + 1)
                                        .unwrap_or((idx as u32) + 1),
                                    name: e
                                        .get("name")
                                        .and_then(|v| v.as_str())
                                        .unwrap_or("")
                                        .to_string(),
                                    air_date: e
                                        .get("air_date")
                                        .and_then(|v| v.as_str())
                                        .unwrap_or("")
                                        .to_string(),
                                })
                                .collect::<Vec<_>>()
                        })
                        .unwrap_or_default();
                    episodes.sort_by_key(|e| e.episode_number);
                    TmdbEpisodeGroupSeason {
                        order,
                        name,
                        episodes,
                    }
                })
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    groups.sort_by_key(|g| g.order);
    let detail = TmdbEpisodeGroupDetail {
        id: gid.to_string(),
        name: body
            .get("name")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string(),
        group_type: body.get("type").and_then(|v| v.as_u64()).unwrap_or(0) as u32,
        groups,
    };
    write_cached_json(db, &cache_key, "tmdb", &detail, ttl_for_ended(ended)).await;
    Ok(Some(detail))
}
