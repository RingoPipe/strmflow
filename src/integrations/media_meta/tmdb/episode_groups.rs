use super::super::types::{
    TmdbEpisodeGroupBrief, TmdbEpisodeGroupDetail, TmdbEpisodeGroupSeason, TmdbEpisodeInfo,
};
use super::client::{
    read_cached_json, tmdb_get_json_with_base, ttl_for_ended, write_cached_json,
    write_fail_sentinel, SEARCH_TTL_SECS, TMDB_API_BASE,
};
use crate::db::Database;
use anyhow::Result;

pub async fn fetch_tv_episode_groups_cached(
    db: &Database,
    http: &reqwest::Client,
    api_key: &str,
    tmdb_id: i64,
    force_refresh: bool,
) -> Result<Vec<TmdbEpisodeGroupBrief>> {
    fetch_tv_episode_groups_cached_with_base(
        db,
        http,
        TMDB_API_BASE,
        api_key,
        tmdb_id,
        force_refresh,
    )
    .await
}

pub(super) async fn fetch_tv_episode_groups_cached_with_base(
    db: &Database,
    http: &reqwest::Client,
    api_base: &str,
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
    let Some(body) = tmdb_get_json_with_base(http, api_base, api_key, &path, &[]).await else {
        write_fail_sentinel(db, &cache_key).await;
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
                        group_type: g
                            .get("type")
                            .and_then(|v| v.as_u64())
                            .and_then(|n| u32::try_from(n).ok())
                            .unwrap_or(0),
                        group_count: g
                            .get("group_count")
                            .and_then(|v| v.as_u64())
                            .and_then(|n| u32::try_from(n).ok())
                            .unwrap_or(0),
                        episode_count: g
                            .get("episode_count")
                            .and_then(|v| v.as_u64())
                            .and_then(|n| u32::try_from(n).ok())
                            .unwrap_or(0),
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
    fetch_episode_group_detail_cached_with_base(
        db,
        http,
        TMDB_API_BASE,
        api_key,
        group_id,
        ended,
        force_refresh,
    )
    .await
}

pub(super) async fn fetch_episode_group_detail_cached_with_base(
    db: &Database,
    http: &reqwest::Client,
    api_base: &str,
    api_key: &str,
    group_id: &str,
    ended: bool,
    force_refresh: bool,
) -> Result<Option<TmdbEpisodeGroupDetail>> {
    let gid = group_id.trim();
    if gid.is_empty()
        || gid.len() > 128
        || !gid
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
        || api_key.trim().is_empty()
    {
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
    let Some(body) = tmdb_get_json_with_base(http, api_base, api_key, &path, &query).await else {
        write_fail_sentinel(db, &cache_key).await;
        return Ok(None);
    };
    let mut groups = body
        .get("groups")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .map(|g| {
                    let order = g
                        .get("order")
                        .and_then(|v| v.as_u64())
                        .and_then(|n| u32::try_from(n).ok())
                        .unwrap_or(0);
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
                                        .and_then(|n| u32::try_from(n).ok())
                                        .map(|n| n.saturating_add(1))
                                        .unwrap_or_else(|| {
                                            u32::try_from(idx).unwrap_or(u32::MAX).saturating_add(1)
                                        }),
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
        group_type: body
            .get("type")
            .and_then(|v| v.as_u64())
            .and_then(|n| u32::try_from(n).ok())
            .unwrap_or(0),
        groups,
    };
    write_cached_json(db, &cache_key, "tmdb", &detail, ttl_for_ended(ended)).await;
    Ok(Some(detail))
}
