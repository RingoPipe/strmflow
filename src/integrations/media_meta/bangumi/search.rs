use super::client::{
    read_cached_json, write_cached_json, BGM_API_BASE, BGM_ERROR_COOLDOWN_SECS,
    BGM_MAX_RESPONSE_BYTES, BGM_SEARCH_MISS_TTL_SECS, BGM_SEARCH_TTL_SECS, BGM_USER_AGENT,
};
use crate::db::Database;
use crate::integrations::http::{drain_and_discard, read_bounded_json, MAX_DRAIN_BYTES};
use anyhow::Result;
use std::collections::{HashMap, HashSet};
use std::time::Duration;

const MIN_ACCEPT_SCORE: i32 = 55;
const STRONG_MATCH_SCORE: i32 = 95;
const MAX_COMPARE_KEY_CHARS: usize = 256;
const MAX_SCORED_CANDIDATES: usize = 50;

fn normalize_width_and_vulgar_fractions(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        match ch {
            '½' => out.push_str("1/2"),
            '¼' => out.push_str("1/4"),
            '¾' => out.push_str("3/4"),
            '\u{3000}' => out.push(' '),
            '\u{FF01}'..='\u{FF5E}' => {
                if let Some(ascii) = char::from_u32((ch as u32) - 0xFEE0) {
                    out.push(ascii);
                }
            }
            _ => out.push(ch),
        }
    }
    out
}

pub(super) fn normalize_search_keyword(raw: &str) -> String {
    let folded = normalize_width_and_vulgar_fractions(raw);
    let mut trimmed = folded.trim().to_string();
    // Strip trailing "(2024)" or "[2024]" year tags that reduce Bangumi search recall.
    for (open, close) in [('(', ')'), ('[', ']')] {
        if let Some(idx) = trimmed.rfind(open) {
            if idx > 0 {
                let tail = trimmed[idx..].trim();
                if tail.len() == 6
                    && tail.is_ascii()
                    && tail.starts_with(open)
                    && tail.ends_with(close)
                    && tail
                        .get(1..5)
                        .is_some_and(|year_str| year_str.bytes().all(|b| b.is_ascii_digit()))
                {
                    trimmed.truncate(idx);
                    trimmed = trimmed.trim().to_string();
                    break;
                }
            }
        }
    }
    trimmed
}

fn normalize_compare_key(raw: &str) -> String {
    let folded = normalize_width_and_vulgar_fractions(raw).to_lowercase();
    folded
        .chars()
        .filter(|c| c.is_alphanumeric() || *c == '/' || (*c as u32) >= 0x3000)
        .filter(|c| {
            !matches!(
                c,
                '！' | '？'
                    | '：'
                    | '，'
                    | '。'
                    | '、'
                    | '·'
                    | '・'
                    | '〜'
                    | '～'
                    | '—'
                    | '「'
                    | '」'
                    | '『'
                    | '』'
                    | '（'
                    | '）'
                    | '【'
                    | '】'
            )
        })
        .take(MAX_COMPARE_KEY_CHARS)
        .collect()
}

fn char_bigrams(s: &str) -> HashSet<(char, char)> {
    let chars: Vec<char> = s.chars().collect();
    let mut set = HashSet::new();
    for win in chars.windows(2) {
        set.insert((win[0], win[1]));
    }
    set
}

fn title_similarity_score(query_norm: &str, cand_norm: &str) -> i32 {
    if query_norm.is_empty() || cand_norm.is_empty() {
        return 0;
    }
    if query_norm == cand_norm {
        return 100;
    }
    let q_len = query_norm.chars().count();
    let c_len = cand_norm.chars().count();
    let min_len = q_len.min(c_len);
    let max_len = q_len.max(c_len);
    if min_len >= 2 && (cand_norm.contains(query_norm) || query_norm.contains(cand_norm)) {
        let ratio = min_len.saturating_mul(100) / max_len.max(1);
        let ratio_i32 = i32::try_from(ratio).unwrap_or(100);
        return (40 + (ratio_i32.saturating_mul(45)) / 100).min(85);
    }
    if min_len < 2 {
        return 0;
    }
    let q_bg = char_bigrams(query_norm);
    let c_bg = char_bigrams(cand_norm);
    if q_bg.is_empty() || c_bg.is_empty() {
        return 0;
    }
    let inter = q_bg.intersection(&c_bg).count();
    let union = q_bg.union(&c_bg).count();
    i32::try_from(inter.saturating_mul(70) / union.max(1)).unwrap_or(70)
}

fn parse_candidate_year(candidate: &serde_json::Value) -> Option<u32> {
    candidate
        .get("date")
        .and_then(|d| d.as_str())
        .and_then(|d| d.get(..4))
        .and_then(|y| y.parse::<u32>().ok())
}

fn score_candidate(
    candidate: &serde_json::Value,
    query_norms: &[String],
    year: Option<u32>,
) -> i32 {
    let name = candidate.get("name").and_then(|v| v.as_str()).unwrap_or("");
    let name_cn = candidate
        .get("name_cn")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let cand_norms = [normalize_compare_key(name), normalize_compare_key(name_cn)];

    let mut best_title = 0i32;
    for q in query_norms {
        for c in &cand_norms {
            best_title = best_title.max(title_similarity_score(q, c));
        }
    }
    if best_title < 35 {
        return best_title;
    }

    let mut score = best_title;
    if let (Some(target_y), Some(cand_y)) = (year, parse_candidate_year(candidate)) {
        let diff = target_y.abs_diff(cand_y);
        if diff == 0 {
            score += 35;
        } else if diff == 1 {
            score += 12;
        } else {
            score -= 25;
        }
    }

    let eps = candidate
        .get("total_episodes")
        .and_then(|v| v.as_u64())
        .or_else(|| candidate.get("eps").and_then(|v| v.as_u64()))
        .unwrap_or(0);
    if eps >= 6 {
        score += 5;
    }
    score
}

async fn query_bangumi_subjects(
    http: &reqwest::Client,
    api_base: &str,
    keyword: &str,
) -> Option<Vec<serde_json::Value>> {
    let url = format!("{}/v0/search/subjects?limit=10", api_base);
    let body = serde_json::json!({
        "keyword": keyword,
        "filter": {
            "type": [2]
        }
    });
    let resp = http
        .post(&url)
        .header("User-Agent", BGM_USER_AGENT)
        .timeout(Duration::from_secs(8))
        .json(&body)
        .send()
        .await
        .ok()?;
    if !resp.status().is_success() {
        drain_and_discard(resp, MAX_DRAIN_BYTES).await;
        return None;
    }
    let parsed: serde_json::Value = read_bounded_json(resp, BGM_MAX_RESPONSE_BYTES).await.ok()?;
    Some(
        parsed
            .get("data")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default(),
    )
}

pub fn build_bangumi_search_cache_key(
    title: &str,
    original_title: &str,
    year: Option<u32>,
) -> String {
    let t = normalize_compare_key(&normalize_search_keyword(title));
    let o = normalize_compare_key(&normalize_search_keyword(original_title));
    format!(
        "bgm:search2:{}:{}:{}",
        o,
        t,
        year.map(|y| y.to_string()).unwrap_or_default()
    )
}

pub async fn search_anime_cached(
    db: &Database,
    http: &reqwest::Client,
    title: &str,
    year: Option<u32>,
    force_refresh: bool,
) -> Result<Option<i64>> {
    search_anime_with_hints_cached(db, http, title, "", year, force_refresh).await
}

pub async fn search_anime_with_hints_cached(
    db: &Database,
    http: &reqwest::Client,
    title: &str,
    original_title: &str,
    year: Option<u32>,
    force_refresh: bool,
) -> Result<Option<i64>> {
    search_anime_with_hints_cached_with_base(
        db,
        http,
        BGM_API_BASE,
        title,
        original_title,
        year,
        force_refresh,
    )
    .await
}

#[cfg(test)]
pub(super) async fn search_anime_cached_with_base(
    db: &Database,
    http: &reqwest::Client,
    api_base: &str,
    title: &str,
    year: Option<u32>,
    force_refresh: bool,
) -> Result<Option<i64>> {
    search_anime_with_hints_cached_with_base(db, http, api_base, title, "", year, force_refresh)
        .await
}

pub(super) async fn search_anime_with_hints_cached_with_base(
    db: &Database,
    http: &reqwest::Client,
    api_base: &str,
    title: &str,
    original_title: &str,
    year: Option<u32>,
    force_refresh: bool,
) -> Result<Option<i64>> {
    let clean_title = normalize_search_keyword(title);
    let clean_orig = normalize_search_keyword(original_title);
    if clean_title.is_empty() && clean_orig.is_empty() {
        return Ok(None);
    }

    let cache_key = build_bangumi_search_cache_key(&clean_title, &clean_orig, year);
    if let Some(cached) = read_cached_json::<Option<i64>>(db, &cache_key, force_refresh).await? {
        return Ok(cached);
    }

    let mut keywords: Vec<String> = Vec::new();
    // Prefer Japanese/original title first for higher Bangumi accuracy.
    if !clean_orig.is_empty() {
        keywords.push(clean_orig.clone());
    }
    if !clean_title.is_empty()
        && !keywords
            .iter()
            .any(|k| k.eq_ignore_ascii_case(&clean_title))
    {
        keywords.push(clean_title.clone());
    }

    let query_norms: Vec<String> = keywords
        .iter()
        .map(|k| normalize_compare_key(k))
        .filter(|k| !k.is_empty())
        .collect();
    if query_norms.is_empty() {
        return Ok(None);
    }

    let mut scores_by_id: HashMap<i64, i32> = HashMap::new();
    let mut had_success_response = false;
    for kw in &keywords {
        let Some(candidates) = query_bangumi_subjects(http, api_base, kw).await else {
            continue;
        };
        had_success_response = true;
        let mut best_round = 0i32;
        for c in candidates.iter().take(MAX_SCORED_CANDIDATES) {
            let Some(id) = c.get("id").and_then(|v| v.as_i64()).filter(|&i| i > 0) else {
                continue;
            };
            let sc = score_candidate(c, &query_norms, year);
            best_round = best_round.max(sc);
            scores_by_id
                .entry(id)
                .and_modify(|prev| {
                    if sc > *prev {
                        *prev = sc;
                    }
                })
                .or_insert(sc);
        }
        if best_round >= STRONG_MATCH_SCORE {
            break;
        }
    }

    if !had_success_response {
        tracing::warn!(
            title = %clean_title,
            original_title = %clean_orig,
            "Bangumi 搜索远端不可用，已写入 5 分钟冷却缓存"
        );
        write_cached_json(db, cache_key, &Option::<i64>::None, BGM_ERROR_COOLDOWN_SECS).await;
        return Ok(None);
    }

    let picked = scores_by_id
        .into_iter()
        .filter(|(_, sc)| *sc >= MIN_ACCEPT_SCORE)
        .max_by(|(id_a, sc_a), (id_b, sc_b)| sc_a.cmp(sc_b).then_with(|| id_b.cmp(id_a)))
        .map(|(id, _)| id);

    tracing::debug!(
        title = %clean_title,
        original_title = %clean_orig,
        year = ?year,
        picked_id = ?picked,
        "Bangumi 搜索完成"
    );

    let ttl = if picked.is_some() {
        BGM_SEARCH_TTL_SECS
    } else {
        BGM_SEARCH_MISS_TTL_SECS
    };
    write_cached_json(db, cache_key, &picked, ttl).await;
    Ok(picked)
}
