use super::client::{
    read_cached_json, tmdb_get_json_with_base, write_cached_json, write_fail_sentinel,
    SEARCH_MISS_TTL_SECS, SEARCH_TTL_SECS, TMDB_API_BASE,
};
use crate::db::Database;
use anyhow::Result;

fn extract_first_result_id(body: serde_json::Value) -> Option<i64> {
    body.get("results")
        .and_then(|r| r.as_array())
        .and_then(|arr| arr.first())
        .and_then(|item| item.get("id"))
        .and_then(|id| id.as_i64())
        .filter(|&id| id > 0)
}

pub async fn search_tv_cached(
    db: &Database,
    http: &reqwest::Client,
    api_key: &str,
    title: &str,
    year: Option<u32>,
    force_refresh: bool,
) -> Result<Option<i64>> {
    search_tv_cached_with_base(db, http, TMDB_API_BASE, api_key, title, year, force_refresh).await
}

pub(super) async fn search_tv_cached_with_base(
    db: &Database,
    http: &reqwest::Client,
    api_base: &str,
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
        clean.to_lowercase(),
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
    let mut had_success_response = false;
    let mut found_id =
        match tmdb_get_json_with_base(http, api_base, api_key, "/3/search/tv", &query).await {
            Some(body) => {
                had_success_response = true;
                extract_first_result_id(body)
            }
            None => None,
        };
    if found_id.is_none() && year.is_some() {
        let fallback_query = vec![
            ("query", clean.to_string()),
            ("language", "zh-CN".to_string()),
            ("include_adult", "false".to_string()),
        ];
        if let Some(body) =
            tmdb_get_json_with_base(http, api_base, api_key, "/3/search/tv", &fallback_query).await
        {
            had_success_response = true;
            found_id = extract_first_result_id(body);
        }
    }
    if had_success_response {
        let ttl = if found_id.is_some() {
            SEARCH_TTL_SECS
        } else {
            SEARCH_MISS_TTL_SECS
        };
        write_cached_json(db, &cache_key, "tmdb", &found_id, ttl).await;
    } else {
        write_fail_sentinel(db, &cache_key).await;
    }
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
    search_movie_cached_with_base(db, http, TMDB_API_BASE, api_key, title, year, force_refresh)
        .await
}

pub(super) async fn search_movie_cached_with_base(
    db: &Database,
    http: &reqwest::Client,
    api_base: &str,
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
        clean.to_lowercase(),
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
    let mut had_success_response = false;
    let mut found_id =
        match tmdb_get_json_with_base(http, api_base, api_key, "/3/search/movie", &query).await {
            Some(body) => {
                had_success_response = true;
                extract_first_result_id(body)
            }
            None => None,
        };
    if found_id.is_none() && year.is_some() {
        let fallback_query = vec![
            ("query", clean.to_string()),
            ("language", "zh-CN".to_string()),
            ("include_adult", "false".to_string()),
        ];
        if let Some(body) =
            tmdb_get_json_with_base(http, api_base, api_key, "/3/search/movie", &fallback_query)
                .await
        {
            had_success_response = true;
            found_id = extract_first_result_id(body);
        }
    }
    if had_success_response {
        let ttl = if found_id.is_some() {
            SEARCH_TTL_SECS
        } else {
            SEARCH_MISS_TTL_SECS
        };
        write_cached_json(db, &cache_key, "tmdb", &found_id, ttl).await;
    } else {
        write_fail_sentinel(db, &cache_key).await;
    }
    Ok(found_id)
}
