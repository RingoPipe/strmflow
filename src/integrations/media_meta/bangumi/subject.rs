use super::super::types::{BangumiEpisodeInfo, BangumiSubjectDetail};
use super::client::{
    read_cached_json, write_cached_json, BGM_API_BASE, BGM_SUBJECT_TTL_SECS, BGM_USER_AGENT,
};
use crate::db::Database;
use crate::integrations::http::{
    drain_and_discard, read_bounded_json, MAX_DRAIN_BYTES, MAX_JSON_RESPONSE_BYTES,
};
use anyhow::Result;
use std::time::Duration;

async fn fetch_subject_episodes(
    http: &reqwest::Client,
    api_base: &str,
    subject_id: i64,
) -> Vec<BangumiEpisodeInfo> {
    let eps_url = format!(
        "{}/v0/episodes?subject_id={}&type=0&limit=200",
        api_base, subject_id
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
    episodes
}

pub async fn fetch_subject_and_episodes_cached(
    db: &Database,
    http: &reqwest::Client,
    subject_id: i64,
    force_refresh: bool,
) -> Result<Option<BangumiSubjectDetail>> {
    fetch_subject_and_episodes_cached_with_base(db, http, BGM_API_BASE, subject_id, force_refresh)
        .await
}

pub(super) async fn fetch_subject_and_episodes_cached_with_base(
    db: &Database,
    http: &reqwest::Client,
    api_base: &str,
    subject_id: i64,
    force_refresh: bool,
) -> Result<Option<BangumiSubjectDetail>> {
    if subject_id <= 0 {
        return Ok(None);
    }
    let cache_key = format!("bgm:subject:{}", subject_id);
    if let Some(cached) =
        read_cached_json::<BangumiSubjectDetail>(db, &cache_key, force_refresh).await?
    {
        return Ok(Some(cached));
    }

    let subj_url = format!("{}/v0/subjects/{}", api_base, subject_id);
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

    let episodes = fetch_subject_episodes(http, api_base, subject_id).await;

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
    write_cached_json(db, cache_key, &detail, BGM_SUBJECT_TTL_SECS).await;
    Ok(Some(detail))
}
