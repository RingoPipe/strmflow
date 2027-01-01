use crate::db::Database;
use crate::integrations::http::{
    drain_and_discard, outcome_for_body_error, read_bounded_json, send_measured_deferred,
    IntegrationOutcome, IntegrationTarget, MAX_DRAIN_BYTES,
};
use crate::models::MediaMetaCacheRecord;
use chrono::Utc;
use serde::{de::DeserializeOwned, Serialize};
use std::time::{Duration, Instant};

pub(super) const TMDB_API_BASE: &str = "https://api.themoviedb.org";
pub(super) const TMDB_MAX_RESPONSE_BYTES: usize = 2 * 1024 * 1024;
pub(super) const SEARCH_TTL_SECS: i64 = 24 * 3600;
pub(super) const SEARCH_MISS_TTL_SECS: i64 = 2 * 3600;
pub(super) const TMDB_ERROR_COOLDOWN_SECS: i64 = 5 * 60;
const AIRING_TTL_SECS: i64 = 6 * 3600;
const ENDED_TTL_SECS: i64 = 7 * 24 * 3600;

pub fn build_tmdb_fail_sentinel_key(cache_key: &str) -> String {
    format!("tmdb:fail:{}", cache_key)
}

pub(super) async fn write_fail_sentinel(db: &Database, cache_key: &str) {
    let sentinel = build_tmdb_fail_sentinel_key(cache_key);
    write_cached_json(db, &sentinel, "tmdb", &true, TMDB_ERROR_COOLDOWN_SECS).await;
}

pub(super) struct TmdbSeasonFetchParams<'a> {
    pub(super) api_base: &'a str,
    pub(super) api_key: &'a str,
    pub(super) tmdb_id: i64,
    pub(super) season_number: u32,
    pub(super) ended: bool,
    pub(super) force_refresh: bool,
}

fn now_epoch() -> i64 {
    Utc::now().timestamp()
}

pub fn is_tmdb_series_ended(status: &str) -> bool {
    let s = status.trim().to_ascii_lowercase();
    s == "ended" || s == "canceled" || s == "cancelled"
}

pub(super) fn ttl_for_ended(ended: bool) -> i64 {
    if ended {
        ENDED_TTL_SECS
    } else {
        AIRING_TTL_SECS
    }
}

pub(super) async fn read_cached_json<T: DeserializeOwned>(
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

pub(super) async fn write_cached_json<T: Serialize>(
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
            expires_at: now.saturating_add(ttl_secs),
        })
        .await;
}

pub(super) async fn tmdb_get_json_with_base(
    http: &reqwest::Client,
    api_base: &str,
    api_key: &str,
    path: &str,
    extra_query: &[(&str, String)],
) -> Option<serde_json::Value> {
    let key = api_key.trim();
    if key.is_empty() || key.chars().any(|c| c.is_control()) {
        return None;
    }
    let is_bearer = key.starts_with("eyJ") || key.len() > 64;
    let url = format!("{}{}", api_base, path);
    let mut req = http.get(&url).timeout(Duration::from_secs(10));
    if is_bearer {
        req = req.bearer_auth(key);
    } else {
        req = req.query(&[("api_key", key)]);
    }
    if !extra_query.is_empty() {
        req = req.query(extra_query);
    }
    let started = Instant::now();
    let (resp, mut metric) = match send_measured_deferred(IntegrationTarget::Tmdb, req).await {
        Ok(pair) => pair,
        Err(err) => {
            tracing::warn!(
                path = path,
                latency_ms = started.elapsed().as_millis() as u64,
                error = %err,
                "TMDB 请求发送失败"
            );
            return None;
        }
    };
    let status = resp.status();
    if !status.is_success() {
        drain_and_discard(resp, MAX_DRAIN_BYTES).await;
        if status != reqwest::StatusCode::NOT_FOUND {
            tracing::warn!(
                path = path,
                status = status.as_u16(),
                latency_ms = started.elapsed().as_millis() as u64,
                "TMDB 请求返回异常状态码"
            );
        } else {
            tracing::debug!(
                path = path,
                status = status.as_u16(),
                latency_ms = started.elapsed().as_millis() as u64,
                "TMDB 资源未找到"
            );
        }
        return None;
    }
    match read_bounded_json::<serde_json::Value>(resp, TMDB_MAX_RESPONSE_BYTES).await {
        Ok(val) => {
            if let Some(m) = metric.take() {
                m.record(IntegrationOutcome::Success);
            }
            tracing::debug!(
                path = path,
                status = status.as_u16(),
                latency_ms = started.elapsed().as_millis() as u64,
                "TMDB 请求成功"
            );
            Some(val)
        }
        Err(err) => {
            if let Some(m) = metric.take() {
                m.record(outcome_for_body_error(&err));
            }
            tracing::warn!(
                path = path,
                latency_ms = started.elapsed().as_millis() as u64,
                error = %err,
                "TMDB 响应 JSON 解析失败"
            );
            None
        }
    }
}
