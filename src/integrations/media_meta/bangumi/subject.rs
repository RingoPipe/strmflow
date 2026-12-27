use super::super::types::{BangumiEpisodeInfo, BangumiSubjectDetail};
use super::client::{
    read_cached_json, write_cached_json, BGM_API_BASE, BGM_MAX_RESPONSE_BYTES,
    BGM_RELATIONS_TTL_SECS, BGM_SUBJECT_TTL_SECS, BGM_USER_AGENT,
};
use crate::db::Database;
use crate::integrations::http::{drain_and_discard, read_bounded_json, MAX_DRAIN_BYTES};
use anyhow::Result;
use std::collections::{BTreeMap, HashSet};
use std::time::Duration;

const MAX_SEQUEL_CHAIN_DEPTH: u32 = 8;
const MAX_BGM_EPISODES: usize = 1000;

fn is_valid_http_poster_url(raw: &str) -> bool {
    if raw.is_empty() || raw.chars().any(|c| c.is_control()) {
        return false;
    }
    let Ok(parsed) = url::Url::parse(raw) else {
        return false;
    };
    matches!(parsed.scheme(), "http" | "https")
        && parsed.host_str().is_some_and(|h| !h.trim().is_empty())
        && parsed.username().is_empty()
        && parsed.password().is_none()
}

async fn fetch_subject_episodes(
    http: &reqwest::Client,
    api_base: &str,
    subject_id: i64,
) -> (Vec<BangumiEpisodeInfo>, Option<u32>) {
    let eps_url = format!(
        "{}/v0/episodes?subject_id={}&type=0&limit=200",
        api_base, subject_id
    );
    let mut episodes = Vec::new();
    let mut type0_total: Option<u32> = None;
    if let Ok(ep_resp) = http
        .get(&eps_url)
        .header("User-Agent", BGM_USER_AGENT)
        .timeout(Duration::from_secs(8))
        .send()
        .await
    {
        if ep_resp.status().is_success() {
            if let Ok(ep_val) =
                read_bounded_json::<serde_json::Value>(ep_resp, BGM_MAX_RESPONSE_BYTES).await
            {
                type0_total = ep_val
                    .get("total")
                    .and_then(|v| v.as_u64())
                    .and_then(|n| u32::try_from(n).ok())
                    .filter(|&n| n > 0);
                if let Some(arr) = ep_val.get("data").and_then(|v| v.as_array()) {
                    for (idx, item) in arr.iter().take(MAX_BGM_EPISODES).enumerate() {
                        let ep_num = item
                            .get("ep")
                            .and_then(|v| v.as_u64())
                            .or_else(|| item.get("sort").and_then(|v| v.as_u64()))
                            .and_then(|n| u32::try_from(n).ok())
                            .unwrap_or_else(|| {
                                u32::try_from(idx).unwrap_or(u32::MAX).saturating_add(1)
                            });
                        let sort = item
                            .get("sort")
                            .and_then(|v| v.as_u64())
                            .and_then(|n| u32::try_from(n).ok())
                            .unwrap_or(ep_num);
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
    (episodes, type0_total)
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
    let subj: serde_json::Value = match read_bounded_json(subj_resp, BGM_MAX_RESPONSE_BYTES).await {
        Ok(v) => v,
        Err(_) => return Ok(None),
    };

    let (episodes, ep_type0_total) = fetch_subject_episodes(http, api_base, subject_id).await;

    // Bangumi `eps` counts main episodes only, whereas `total_episodes` includes OP/ED/SP chapters.
    let episodes_len_u32 = u32::try_from(episodes.len()).unwrap_or(u32::MAX);
    let total_episodes = subj
        .get("eps")
        .and_then(|v| v.as_u64())
        .and_then(|n| u32::try_from(n).ok())
        .filter(|&n| n > 0)
        .or(ep_type0_total)
        .or_else(|| {
            if episodes.is_empty() {
                subj.get("total_episodes")
                    .and_then(|v| v.as_u64())
                    .and_then(|n| u32::try_from(n).ok())
                    .filter(|&n| n > 0)
            } else {
                Some(episodes_len_u32)
            }
        })
        .unwrap_or(episodes_len_u32);

    let poster_url = subj
        .get("images")
        .and_then(|imgs| {
            imgs.get("large")
                .or_else(|| imgs.get("common"))
                .or_else(|| imgs.get("medium"))
                .and_then(|v| v.as_str())
        })
        .map(str::trim)
        .filter(|u| is_valid_http_poster_url(u))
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
        total_episodes: total_episodes.max(episodes_len_u32),
        episodes,
    };
    write_cached_json(db, cache_key, &detail, BGM_SUBJECT_TTL_SECS).await;
    Ok(Some(detail))
}

fn has_standalone_token(lower: &str, token: &str) -> bool {
    lower
        .split(|c: char| !c.is_ascii_alphanumeric())
        .any(|part| part == token)
}

fn is_non_tv_spin_off_title(name: &str, name_cn: &str) -> bool {
    let combined = format!("{} {}", name, name_cn).to_ascii_lowercase();
    combined.contains("ova")
        || combined.contains("oad")
        || combined.contains("剧场版")
        || combined.contains("劇場版")
        || combined.contains("movie")
        || combined.contains("特别篇")
        || combined.contains("特別編")
        || has_standalone_token(&combined, "sp")
}

pub fn pick_sequel_id_from_relations_json(val: &serde_json::Value) -> Option<i64> {
    let arr = val.as_array()?;
    let mut tv_candidates: Vec<i64> = Vec::new();
    let mut fallback_candidates: Vec<i64> = Vec::new();
    for item in arr {
        let relation = item.get("relation").and_then(|v| v.as_str()).unwrap_or("");
        let subject_type = item.get("type").and_then(|v| v.as_i64()).unwrap_or(0);
        let Some(id) = item.get("id").and_then(|v| v.as_i64()).filter(|&i| i > 0) else {
            continue;
        };
        if subject_type != 2 || relation.trim() != "续集" {
            continue;
        }
        let name = item.get("name").and_then(|v| v.as_str()).unwrap_or("");
        let name_cn = item.get("name_cn").and_then(|v| v.as_str()).unwrap_or("");
        if is_non_tv_spin_off_title(name, name_cn) {
            fallback_candidates.push(id);
        } else {
            tv_candidates.push(id);
        }
    }
    tv_candidates
        .into_iter()
        .min()
        .or_else(|| fallback_candidates.into_iter().min())
}

pub async fn fetch_subject_sequel_id_cached(
    db: &Database,
    http: &reqwest::Client,
    subject_id: i64,
    force_refresh: bool,
) -> Result<Option<i64>> {
    fetch_subject_sequel_id_cached_with_base(db, http, BGM_API_BASE, subject_id, force_refresh)
        .await
}

pub(super) async fn fetch_subject_sequel_id_cached_with_base(
    db: &Database,
    http: &reqwest::Client,
    api_base: &str,
    subject_id: i64,
    force_refresh: bool,
) -> Result<Option<i64>> {
    if subject_id <= 0 {
        return Ok(None);
    }
    let cache_key = format!("bgm:rel:{}", subject_id);
    if let Some(cached) = read_cached_json::<Option<i64>>(db, &cache_key, force_refresh).await? {
        return Ok(cached);
    }

    let rel_url = format!("{}/v0/subjects/{}/relations", api_base, subject_id);
    let resp = match http
        .get(&rel_url)
        .header("User-Agent", BGM_USER_AGENT)
        .timeout(Duration::from_secs(8))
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
    let val: serde_json::Value = match read_bounded_json(resp, BGM_MAX_RESPONSE_BYTES).await {
        Ok(v) => v,
        Err(_) => return Ok(None),
    };
    let sequel_id = pick_sequel_id_from_relations_json(&val);
    write_cached_json(db, cache_key, &sequel_id, BGM_RELATIONS_TTL_SECS).await;
    Ok(sequel_id)
}

pub async fn resolve_bangumi_season_subjects_cached(
    db: &Database,
    http: &reqwest::Client,
    root_subject: BangumiSubjectDetail,
    max_season: u32,
    force_refresh: bool,
) -> BTreeMap<u32, BangumiSubjectDetail> {
    resolve_bangumi_season_subjects_cached_with_base(
        db,
        http,
        BGM_API_BASE,
        root_subject,
        max_season,
        force_refresh,
    )
    .await
}

pub(super) async fn resolve_bangumi_season_subjects_cached_with_base(
    db: &Database,
    http: &reqwest::Client,
    api_base: &str,
    root_subject: BangumiSubjectDetail,
    max_season: u32,
    force_refresh: bool,
) -> BTreeMap<u32, BangumiSubjectDetail> {
    let mut by_season = BTreeMap::new();
    let mut visited = HashSet::new();
    let mut current_id = root_subject.id;
    visited.insert(current_id);
    by_season.insert(1, root_subject);

    let limit = max_season.min(MAX_SEQUEL_CHAIN_DEPTH);
    for season_num in 2..=limit {
        let Ok(Some(next_id)) =
            fetch_subject_sequel_id_cached_with_base(db, http, api_base, current_id, force_refresh)
                .await
        else {
            break;
        };
        if !visited.insert(next_id) {
            break;
        }
        let Ok(Some(detail)) =
            fetch_subject_and_episodes_cached_with_base(db, http, api_base, next_id, force_refresh)
                .await
        else {
            break;
        };
        current_id = next_id;
        by_season.insert(season_num, detail);
    }
    by_season
}
