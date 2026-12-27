use super::super::types::{TmdbEpisodeInfo, TmdbSeasonBrief, TmdbTvSummary};
use super::client::{
    is_tmdb_series_ended, read_cached_json, tmdb_get_json_with_base, ttl_for_ended,
    write_cached_json, write_fail_sentinel, TmdbSeasonFetchParams, TMDB_API_BASE,
};
use crate::db::Database;
use anyhow::Result;

pub async fn fetch_tv_details_cached(
    db: &Database,
    http: &reqwest::Client,
    api_key: &str,
    tmdb_id: i64,
    force_refresh: bool,
) -> Result<Option<TmdbTvSummary>> {
    fetch_tv_details_cached_with_base(db, http, TMDB_API_BASE, api_key, tmdb_id, force_refresh)
        .await
}

pub(super) async fn fetch_tv_details_cached_with_base(
    db: &Database,
    http: &reqwest::Client,
    api_base: &str,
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
    let Some(body) = tmdb_get_json_with_base(http, api_base, api_key, &path, &query).await else {
        write_fail_sentinel(db, &cache_key).await;
        return Ok(None);
    };
    let seasons = body
        .get("seasons")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|s| {
                    let sn = u32::try_from(s.get("season_number")?.as_u64()?).ok()?;
                    Some(TmdbSeasonBrief {
                        season_number: sn,
                        name: s
                            .get("name")
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .to_string(),
                        episode_count: s
                            .get("episode_count")
                            .and_then(|v| v.as_u64())
                            .and_then(|n| u32::try_from(n).ok())
                            .unwrap_or(0),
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
                .filter_map(|g| {
                    g.get("id")
                        .and_then(|id| id.as_u64())
                        .and_then(|n| u32::try_from(n).ok())
                })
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
            .and_then(|n| u32::try_from(n).ok())
            .unwrap_or(0),
        number_of_episodes: body
            .get("number_of_episodes")
            .and_then(|v| v.as_u64())
            .and_then(|n| u32::try_from(n).ok())
            .unwrap_or(0),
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
    fetch_tv_season_cached_with_base(
        db,
        http,
        TmdbSeasonFetchParams {
            api_base: TMDB_API_BASE,
            api_key,
            tmdb_id,
            season_number,
            ended,
            force_refresh,
        },
    )
    .await
}

pub(super) async fn fetch_tv_season_cached_with_base(
    db: &Database,
    http: &reqwest::Client,
    params: TmdbSeasonFetchParams<'_>,
) -> Result<Option<Vec<TmdbEpisodeInfo>>> {
    if params.tmdb_id <= 0 || params.api_key.trim().is_empty() {
        return Ok(None);
    }
    let cache_key = format!("tmdb:tv:{}:s:{}", params.tmdb_id, params.season_number);
    if let Some(cached) =
        read_cached_json::<Vec<TmdbEpisodeInfo>>(db, &cache_key, params.force_refresh).await
    {
        return Ok(Some(cached));
    }
    let path = format!("/3/tv/{}/season/{}", params.tmdb_id, params.season_number);
    let query = vec![("language", "zh-CN".to_string())];
    let Some(body) =
        tmdb_get_json_with_base(http, params.api_base, params.api_key, &path, &query).await
    else {
        write_fail_sentinel(db, &cache_key).await;
        return Ok(None);
    };
    let eps = body
        .get("episodes")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|e| {
                    let ep_num = u32::try_from(e.get("episode_number")?.as_u64()?).ok()?;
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
    write_cached_json(db, &cache_key, "tmdb", &eps, ttl_for_ended(params.ended)).await;
    Ok(Some(eps))
}
