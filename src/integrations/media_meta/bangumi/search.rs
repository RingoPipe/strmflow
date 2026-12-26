use super::client::{
    read_cached_json, write_cached_json, BGM_API_BASE, BGM_SEARCH_TTL_SECS, BGM_USER_AGENT,
};
use crate::db::Database;
use crate::integrations::http::{
    drain_and_discard, read_bounded_json, MAX_DRAIN_BYTES, MAX_JSON_RESPONSE_BYTES,
};
use anyhow::Result;
use std::time::Duration;

pub async fn search_anime_cached(
    db: &Database,
    http: &reqwest::Client,
    title: &str,
    year: Option<u32>,
    force_refresh: bool,
) -> Result<Option<i64>> {
    search_anime_cached_with_base(db, http, BGM_API_BASE, title, year, force_refresh).await
}

pub(super) async fn search_anime_cached_with_base(
    db: &Database,
    http: &reqwest::Client,
    api_base: &str,
    title: &str,
    year: Option<u32>,
    force_refresh: bool,
) -> Result<Option<i64>> {
    let clean = title.trim();
    if clean.is_empty() {
        return Ok(None);
    }
    let cache_key = format!(
        "bgm:search:{}:{}",
        clean.to_ascii_lowercase(),
        year.map(|y| y.to_string()).unwrap_or_default()
    );
    if let Some(cached) = read_cached_json::<Option<i64>>(db, &cache_key, force_refresh).await? {
        return Ok(cached);
    }

    let url = format!("{}/v0/search/subjects?limit=5", api_base);
    let body = serde_json::json!({
        "keyword": clean,
        "filter": {
            "type": [2]
        }
    });
    let resp = match http
        .post(&url)
        .header("User-Agent", BGM_USER_AGENT)
        .timeout(Duration::from_secs(8))
        .json(&body)
        .send()
        .await
    {
        Ok(r) => r,
        Err(_) => return Ok(None),
    };
    if !resp.status().is_success() {
        drain_and_discard(resp, MAX_DRAIN_BYTES).await;
        return Ok(None);
    }
    let parsed: serde_json::Value = match read_bounded_json(resp, MAX_JSON_RESPONSE_BYTES).await {
        Ok(v) => v,
        Err(_) => return Ok(None),
    };
    let candidates = parsed
        .get("data")
        .and_then(|v| v.as_array())
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    let mut picked = None;
    if let Some(y) = year {
        let prefix = y.to_string();
        for c in candidates {
            if c.get("date")
                .and_then(|d| d.as_str())
                .is_some_and(|d| d.starts_with(&prefix))
            {
                picked = c.get("id").and_then(|v| v.as_i64());
                break;
            }
        }
    }
    if picked.is_none() {
        picked = candidates
            .first()
            .and_then(|c| c.get("id"))
            .and_then(|v| v.as_i64());
    }
    write_cached_json(db, cache_key, &picked, BGM_SEARCH_TTL_SECS).await;
    Ok(picked)
}
