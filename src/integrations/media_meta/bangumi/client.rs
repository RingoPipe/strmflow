use crate::db::Database;
use crate::models::MediaMetaCacheRecord;
use anyhow::Result;
use chrono::Utc;
use serde::{de::DeserializeOwned, Serialize};

pub(super) const BGM_API_BASE: &str = "https://api.bgm.tv";
pub(super) const BGM_USER_AGENT: &str = "StrmFlow/0.3 (https://github.com/RingoPipe/strmflow)";
pub(super) const BGM_MAX_RESPONSE_BYTES: usize = 2 * 1024 * 1024;
pub(super) const BGM_SEARCH_TTL_SECS: i64 = 24 * 3600;
pub(super) const BGM_SEARCH_MISS_TTL_SECS: i64 = 2 * 3600;
pub(super) const BGM_ERROR_COOLDOWN_SECS: i64 = 5 * 60;
pub(super) const BGM_SUBJECT_TTL_SECS: i64 = 12 * 3600;
pub(super) const BGM_RELATIONS_TTL_SECS: i64 = 24 * 3600;

pub fn build_bangumi_subject_cache_key(subject_id: i64) -> String {
    format!("bgm:subject:v2:{}", subject_id)
}

pub fn build_bangumi_rel_cache_key(subject_id: i64) -> String {
    format!("bgm:rel:v2:{}", subject_id)
}

fn now_epoch() -> i64 {
    Utc::now().timestamp()
}

pub(super) async fn read_cached_json<T: DeserializeOwned>(
    db: &Database,
    cache_key: &str,
    force_refresh: bool,
) -> Result<Option<T>> {
    if force_refresh {
        return Ok(None);
    }
    if let Some(rec) = db.get_media_meta_cache(cache_key, now_epoch()).await? {
        if let Ok(val) = serde_json::from_str::<T>(&rec.payload_json) {
            return Ok(Some(val));
        }
    }
    Ok(None)
}

pub(super) async fn write_cached_json<T: Serialize>(
    db: &Database,
    cache_key: String,
    value: &T,
    ttl_secs: i64,
) {
    let Ok(payload_json) = serde_json::to_string(value) else {
        return;
    };
    let now = now_epoch();
    let _ = db
        .upsert_media_meta_cache(MediaMetaCacheRecord {
            cache_key,
            provider: "bangumi".to_string(),
            payload_json,
            fetched_at: now,
            expires_at: now.saturating_add(ttl_secs),
        })
        .await;
}
