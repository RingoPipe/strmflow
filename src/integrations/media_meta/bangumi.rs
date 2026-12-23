use super::types::{BangumiEpisodeInfo, BangumiSubjectDetail};
use crate::db::Database;
use crate::integrations::emby_dashboard::fetch_cached_image_url;
use crate::integrations::http::{
    drain_and_discard, read_bounded_json, IntegrationTarget, MAX_DRAIN_BYTES,
    MAX_JSON_RESPONSE_BYTES,
};
use crate::integrations::IntegrationDispatcher;
use crate::models::MediaMetaCacheRecord;
use anyhow::Result;
use chrono::Utc;
use std::time::Duration;

const BGM_API_BASE: &str = "https://api.bgm.tv";
const BGM_USER_AGENT: &str = "StrmFlow/0.3 (https://github.com/RingoPipe/strmflow)";
const BGM_SEARCH_TTL_SECS: i64 = 24 * 3600;
const BGM_SUBJECT_TTL_SECS: i64 = 12 * 3600;

fn now_epoch() -> i64 {
    Utc::now().timestamp()
}

pub async fn search_anime_cached(
    db: &Database,
    http: &reqwest::Client,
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
    if !force_refresh {
        if let Some(rec) = db.get_media_meta_cache(&cache_key, now_epoch()).await? {
            if let Ok(val) = serde_json::from_str::<Option<i64>>(&rec.payload_json) {
                return Ok(val);
            }
        }
    }

    let url = format!("{}/v0/search/subjects?limit=5", BGM_API_BASE);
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
        .cloned()
        .unwrap_or_default();
    let mut picked = None;
    if let Some(y) = year {
        let prefix = y.to_string();
        for c in &candidates {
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
    if let Ok(payload_json) = serde_json::to_string(&picked) {
        let now = now_epoch();
        let _ = db
            .upsert_media_meta_cache(MediaMetaCacheRecord {
                cache_key,
                provider: "bangumi".to_string(),
                payload_json,
                fetched_at: now,
                expires_at: now + BGM_SEARCH_TTL_SECS,
            })
            .await;
    }
    Ok(picked)
}

pub async fn fetch_subject_and_episodes_cached(
    db: &Database,
    http: &reqwest::Client,
    subject_id: i64,
    force_refresh: bool,
) -> Result<Option<BangumiSubjectDetail>> {
    if subject_id <= 0 {
        return Ok(None);
    }
    let cache_key = format!("bgm:subject:{}", subject_id);
    if !force_refresh {
        if let Some(rec) = db.get_media_meta_cache(&cache_key, now_epoch()).await? {
            if let Ok(val) = serde_json::from_str::<BangumiSubjectDetail>(&rec.payload_json) {
                return Ok(Some(val));
            }
        }
    }

    let subj_url = format!("{}/v0/subjects/{}", BGM_API_BASE, subject_id);
    let subj_resp = match http
        .get(&subj_url)
        .header("User-Agent", BGM_USER_AGENT)
        .timeout(Duration::from_secs(8))
        .send()
        .await
    {
        Ok(r) => r,
        Err(_) => return Ok(None),
    };
    if !subj_resp.status().is_success() {
        drain_and_discard(subj_resp, MAX_DRAIN_BYTES).await;
        return Ok(None);
    }
    let subj: serde_json::Value = match read_bounded_json(subj_resp, MAX_JSON_RESPONSE_BYTES).await
    {
        Ok(v) => v,
        Err(_) => return Ok(None),
    };

    let eps_url = format!(
        "{}/v0/episodes?subject_id={}&type=0&limit=200",
        BGM_API_BASE, subject_id
    );
    let mut episodes = Vec::new();
    if let Ok(ep_resp) = http
        .get(&eps_url)
        .header("User-Agent", BGM_USER_AGENT)
        .timeout(Duration::from_secs(8))
        .send()
        .await
    {
        if ep_resp.status().is_success() {
            if let Ok(ep_val) =
                read_bounded_json::<serde_json::Value>(ep_resp, MAX_JSON_RESPONSE_BYTES).await
            {
                if let Some(arr) = ep_val.get("data").and_then(|v| v.as_array()) {
                    for (idx, item) in arr.iter().enumerate() {
                        let ep_num =
                            item.get("ep")
                                .and_then(|v| v.as_u64())
                                .or_else(|| item.get("sort").and_then(|v| v.as_u64()))
                                .unwrap_or((idx as u64) + 1) as u32;
                        let sort = item
                            .get("sort")
                            .and_then(|v| v.as_u64())
                            .unwrap_or(ep_num as u64) as u32;
                        episodes.push(BangumiEpisodeInfo {
                            sort,
                            ep: ep_num,
                            name: item
                                .get("name_cn")
                                .and_then(|v| v.as_str())
                                .filter(|s| !s.trim().is_empty())
                                .or_else(|| item.get("name").and_then(|v| v.as_str()))
                                .unwrap_or("")
                                .to_string(),
                            airdate: item
                                .get("airdate")
                                .and_then(|v| v.as_str())
                                .unwrap_or("")
                                .to_string(),
                        });
                    }
                }
            }
        } else {
            drain_and_discard(ep_resp, MAX_DRAIN_BYTES).await;
        }
    }
    episodes.sort_by_key(|e| e.ep);

    let total_episodes = subj
        .get("total_episodes")
        .and_then(|v| v.as_u64())
        .or_else(|| subj.get("eps").and_then(|v| v.as_u64()))
        .unwrap_or(episodes.len() as u64) as u32;

    let poster_url = subj
        .get("images")
        .and_then(|imgs| {
            imgs.get("large")
                .or_else(|| imgs.get("common"))
                .or_else(|| imgs.get("medium"))
                .and_then(|v| v.as_str())
        })
        .map(str::trim)
        .filter(|u| u.starts_with("https://") || u.starts_with("http://"))
        .unwrap_or("")
        .to_string();

    let detail = BangumiSubjectDetail {
        id: subject_id,
        name: subj
            .get("name")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string(),
        name_cn: subj
            .get("name_cn")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string(),
        date: subj
            .get("date")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string(),
        poster_url,
        total_episodes: total_episodes.max(episodes.len() as u32),
        episodes,
    };
    if let Ok(payload_json) = serde_json::to_string(&detail) {
        let now = now_epoch();
        let _ = db
            .upsert_media_meta_cache(MediaMetaCacheRecord {
                cache_key,
                provider: "bangumi".to_string(),
                payload_json,
                fetched_at: now,
                expires_at: now + BGM_SUBJECT_TTL_SECS,
            })
            .await;
    }
    Ok(Some(detail))
}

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
