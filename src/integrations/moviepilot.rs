use super::http::{
    circuit_breaker_target_key, drain_and_discard, outcome_for_body_error, parse_retry_after,
    read_bounded_json, read_bounded_text, send_measured_with_retry, validate_target_url,
    CancelSignal, IntegrationOutcome, IntegrationTarget, ResiliencePolicy, RetrySendError,
    MAX_DRAIN_BYTES,
};
use super::IntegrationDispatcher;
use crate::models::{parse_specs_from_text, MoviePilotConfig, ParsedMediaSpecs};
use anyhow::{anyhow, bail, Result};
use chrono::Utc;
use serde::Serialize;
use serde_json::Value;
use std::sync::Arc;
use std::time::{Duration, Instant};

pub(super) const MOVIEPILOT_RECOGNIZE_CACHE_MAX_ENTRIES: usize = 256;
pub(super) const MOVIEPILOT_RECOGNIZE_CACHE_TTL: Duration = Duration::from_secs(60);
pub(super) const MOVIEPILOT_RECOGNIZE_NEGATIVE_CACHE_TTL: Duration = Duration::from_secs(15);
pub(super) const MAX_CONCURRENT_MOVIEPILOT_RECOGNIZE: usize = 4;
const MOVIEPILOT_MAX_RESPONSE_BYTES: usize = 512 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(super) struct MoviePilotRecognizeKey {
    pub(super) base_url: String,
    pub(super) query_title: String,
}

#[derive(Debug, Clone)]
pub(super) struct CachedMoviePilotRecognize {
    pub(super) value: Option<MoviePilotRecognizeFallback>,
    pub(super) cached_at: Instant,
    pub(super) ttl: Duration,
}

#[derive(Debug, Clone, Serialize)]
pub struct MoviePilotTestResult {
    pub connected: bool,
    pub movie_rename_format: String,
    pub tv_rename_format: String,
    pub message: String,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct MoviePilotRecognizeFallback {
    pub specs: ParsedMediaSpecs,
    pub rating: Option<f64>,
    pub tmdb_id: String,
    pub imdb_id: String,
    pub overview: String,
    pub backdrop_url: String,
    pub poster_url: String,
    pub year: Option<u32>,
}

fn normalized_base_url(raw: &str) -> Result<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        bail!("请先填写 MoviePilot / NEO 服务地址");
    }
    let mut parsed = url::Url::parse(trimmed)
        .map_err(|_| anyhow!("MoviePilot 服务地址必须为有效的 http:// 或 https:// URL"))?;
    match parsed.scheme() {
        "http" | "https" => {}
        _ => bail!("MoviePilot 服务地址必须以 http:// 或 https:// 开头"),
    }
    if parsed
        .host_str()
        .map(|h| h.trim().is_empty())
        .unwrap_or(true)
    {
        bail!("MoviePilot 服务地址缺少有效主机名");
    }
    parsed.set_query(None);
    parsed.set_fragment(None);
    Ok(parsed.as_str().trim_end_matches('/').to_string())
}

fn extract_env_string(root: &Value, key: &str) -> String {
    let candidates = [
        root.get("data").and_then(|d| d.get(key)),
        root.get("env").and_then(|d| d.get(key)),
        root.get(key),
    ];
    for cand in candidates {
        if let Some(s) = cand.and_then(|v| v.as_str()) {
            let trimmed = s.trim();
            if !trimmed.is_empty() {
                return trimmed.to_string();
            }
        }
    }
    String::new()
}

pub(super) async fn fetch_rename_formats(
    dispatcher: &IntegrationDispatcher,
    cfg: &MoviePilotConfig,
) -> Result<MoviePilotTestResult> {
    let base = normalized_base_url(&cfg.host)?;
    let url = format!("{}/api/v1/system/env", base);
    validate_target_url(dispatcher, IntegrationTarget::MoviePilot, &url).inspect_err(|e| {
        tracing::warn!(
            error = %e,
            "MoviePilot rename formats request blocked by outbound policy"
        );
    })?;

    let timeout = Duration::from_secs(cfg.timeout_seconds.clamp(3, 15));
    let api_key = cfg.api_key.trim();
    let mut cancel = CancelSignal::from_dispatcher(dispatcher, None);

    let (resp, mut pending_metric) = send_measured_with_retry(
        dispatcher,
        IntegrationTarget::MoviePilot,
        &base,
        ResiliencePolicy::moviepilot_retry(),
        &mut cancel,
        || {
            let mut req = dispatcher
                .lan_client
                .get(&url)
                .header("Accept", "application/json")
                .timeout(timeout);
            if !api_key.is_empty() {
                req = req.header("X-API-KEY", api_key);
            }
            req
        },
    )
    .await
    .map_err(|e| match e {
        RetrySendError::Transport(err) => {
            let sanitized = err.without_url();
            tracing::warn!(
                error = %sanitized,
                "MoviePilot rename formats request failed"
            );
            anyhow!("连接 MoviePilot 失败：{}", sanitized)
        }
        RetrySendError::CircuitOpen { retry_after } => {
            let secs = retry_after.as_secs().max(1);
            tracing::warn!(
                retry_after_secs = secs,
                "MoviePilot rename formats request fast-failed by circuit breaker"
            );
            anyhow!("MoviePilot 熔断保护中，请 {} 秒后重试", secs)
        }
        RetrySendError::Cancelled => anyhow!("MoviePilot 请求已取消"),
    })?;
    let status = resp.status();
    if status == reqwest::StatusCode::UNAUTHORIZED || status == reqwest::StatusCode::FORBIDDEN {
        drain_and_discard(resp, MAX_DRAIN_BYTES).await;
        tracing::warn!(
            status = status.as_u16(),
            "MoviePilot rename formats authentication failed"
        );
        bail!(
            "MoviePilot 鉴权失败 (HTTP {})，请检查 API Key (API_TOKEN)",
            status.as_u16()
        );
    }
    if !status.is_success() {
        let body = read_bounded_text(resp, MAX_DRAIN_BYTES)
            .await
            .unwrap_or_default();
        tracing::warn!(
            status = status.as_u16(),
            "MoviePilot rename formats returned non-success status"
        );
        bail!(
            "MoviePilot 返回异常状态 HTTP {}：{}",
            status.as_u16(),
            body.chars().take(160).collect::<String>()
        );
    }

    let json: Value = match read_bounded_json::<Value>(resp, MOVIEPILOT_MAX_RESPONSE_BYTES).await {
        Ok(val) => val,
        Err(e) => {
            if let Some(m) = pending_metric.take() {
                m.record(outcome_for_body_error(&e));
            }
            tracing::warn!(
                status = status.as_u16(),
                error = %e,
                "MoviePilot rename formats response read or parse failed"
            );
            return Err(anyhow!("解析 MoviePilot 响应失败：{}", e));
        }
    };
    if json.get("success").and_then(|v| v.as_bool()) == Some(false) {
        if let Some(m) = pending_metric.take() {
            m.record(IntegrationOutcome::AppError);
        }
        let msg = json
            .get("message")
            .and_then(|v| v.as_str())
            .unwrap_or("接口返回失败");
        tracing::warn!(
            status = status.as_u16(),
            reason = %msg,
            "MoviePilot rename formats API returned success=false"
        );
        bail!("MoviePilot 接口拒绝：{}", msg);
    }
    if let Some(m) = pending_metric.take() {
        m.record(IntegrationOutcome::Success);
    }

    let movie_fmt = extract_env_string(&json, "MOVIE_RENAME_FORMAT");
    let tv_fmt = extract_env_string(&json, "TV_RENAME_FORMAT");
    let mut count = 0;
    if !movie_fmt.is_empty() {
        count += 1;
    }
    if !tv_fmt.is_empty() {
        count += 1;
    }
    let message = if count > 0 {
        format!("连接成功，已读取 {} 套重命名模板", count)
    } else {
        "连接成功（未在 /api/v1/system/env 中检测到自定义重命名模板）".to_string()
    };

    Ok(MoviePilotTestResult {
        connected: true,
        movie_rename_format: movie_fmt,
        tv_rename_format: tv_fmt,
        message,
    })
}

fn json_str_field(obj: &Value, keys: &[&str]) -> String {
    for &k in keys {
        if let Some(v) = obj.get(k) {
            if let Some(s) = v.as_str() {
                let t = s.trim();
                if !t.is_empty() {
                    return t.to_string();
                }
            } else if let Some(n) = v.as_i64() {
                if n > 0 {
                    return n.to_string();
                }
            }
        }
    }
    String::new()
}

pub(crate) fn parse_recognize_payload(json: &Value) -> Option<MoviePilotRecognizeFallback> {
    let root = json.get("data").filter(|v| v.is_object()).unwrap_or(json);
    let meta = root.get("meta_info").filter(|v| v.is_object());
    let media = root.get("media_info").filter(|v| v.is_object());
    if meta.is_none() && media.is_none() {
        return None;
    }

    let mut out = MoviePilotRecognizeFallback::default();

    if let Some(m) = meta {
        let mut combined_tokens = Vec::new();
        for key in [
            "resource_pix",
            "resource_type",
            "edition",
            "video_encode",
            "audio_encode",
            "resource_effect",
        ] {
            let v = json_str_field(m, &[key]);
            if !v.is_empty() {
                combined_tokens.push(v);
            }
        }
        if !combined_tokens.is_empty() {
            out.specs
                .merge_fallback(parse_specs_from_text(&combined_tokens.join(" "), false));
        }
        let team = json_str_field(m, &["resource_team", "release_group", "releaseGroup"]);
        if !team.is_empty() {
            out.specs.release_group = team;
        }
    }

    if let Some(mi) = media {
        if let Some(score) = mi.get("vote_average").and_then(|v| v.as_f64()) {
            if score > 0.0 && score <= 10.0 {
                out.rating = Some(score);
            }
        }
        out.tmdb_id = json_str_field(mi, &["tmdb_id", "tmdbid"]);
        out.imdb_id = json_str_field(mi, &["imdb_id", "imdbid"]);
        out.overview = json_str_field(mi, &["overview"]);
        out.backdrop_url = json_str_field(mi, &["backdrop_path", "backdrop_image"]);
        out.poster_url = json_str_field(mi, &["poster_path", "poster_image"]);
        let year_str = json_str_field(mi, &["year"]);
        if let Ok(y) = year_str.parse::<u32>() {
            if (1900..=2100).contains(&y) {
                out.year = Some(y);
            }
        }
    }

    Some(out)
}

fn get_moviepilot_recognize_lock(
    dispatcher: &IntegrationDispatcher,
    key: &MoviePilotRecognizeKey,
) -> Arc<tokio::sync::Mutex<()>> {
    let mut locks = dispatcher.moviepilot_recognize_locks.lock();
    if locks.len() >= MOVIEPILOT_RECOGNIZE_CACHE_MAX_ENTRIES {
        locks.retain(|_, lock| Arc::strong_count(lock) > 1);
    }
    Arc::clone(
        locks
            .entry(key.clone())
            .or_insert_with(|| Arc::new(tokio::sync::Mutex::new(()))),
    )
}

fn read_cached_moviepilot_recognize(
    dispatcher: &IntegrationDispatcher,
    key: &MoviePilotRecognizeKey,
) -> Option<Option<MoviePilotRecognizeFallback>> {
    let guard = dispatcher.moviepilot_recognize_cache.read();
    guard.get(key).and_then(|entry| {
        if entry.cached_at.elapsed() <= entry.ttl {
            Some(entry.value.clone())
        } else {
            None
        }
    })
}

fn write_cached_moviepilot_recognize(
    dispatcher: &IntegrationDispatcher,
    key: MoviePilotRecognizeKey,
    value: Option<MoviePilotRecognizeFallback>,
    ttl: Duration,
) {
    let mut guard = dispatcher.moviepilot_recognize_cache.write();
    guard.retain(|_, entry| entry.cached_at.elapsed() <= entry.ttl);
    while !guard.contains_key(&key) && guard.len() >= MOVIEPILOT_RECOGNIZE_CACHE_MAX_ENTRIES {
        let Some(oldest_key) = guard
            .iter()
            .min_by_key(|(_, entry)| entry.cached_at)
            .map(|(k, _)| k.clone())
        else {
            break;
        };
        guard.remove(&oldest_key);
    }
    guard.insert(
        key,
        CachedMoviePilotRecognize {
            value,
            cached_at: Instant::now(),
            ttl,
        },
    );
}

pub(crate) async fn recognize_media_fallback(
    dispatcher: &IntegrationDispatcher,
    cfg: &MoviePilotConfig,
    title_or_filename: &str,
) -> Option<MoviePilotRecognizeFallback> {
    if !cfg.enabled || !cfg.enable_recognize_fallback {
        return None;
    }
    let query_title = title_or_filename.trim();
    if query_title.is_empty() {
        return None;
    }
    let base = normalized_base_url(&cfg.host).ok()?;
    let encoded = url::form_urlencoded::byte_serialize(query_title.as_bytes()).collect::<String>();
    let url = format!("{}/api/v1/media/recognize?title={}", base, encoded);
    if let Err(e) = validate_target_url(dispatcher, IntegrationTarget::MoviePilot, &url) {
        tracing::warn!(
            error = %e,
            "MoviePilot recognize fallback blocked by outbound policy"
        );
        return None;
    }

    let cache_key = MoviePilotRecognizeKey {
        base_url: base,
        query_title: query_title.to_string(),
    };
    if let Some(hit) = read_cached_moviepilot_recognize(dispatcher, &cache_key) {
        return hit;
    }

    let breaker_key = circuit_breaker_target_key(&cache_key.base_url);
    if dispatcher
        .circuit_breakers
        .is_open(IntegrationTarget::MoviePilot, &breaker_key)
        .is_some()
    {
        return None;
    }

    let key_lock = get_moviepilot_recognize_lock(dispatcher, &cache_key);
    let _flight_guard = key_lock.lock().await;
    if let Some(hit) = read_cached_moviepilot_recognize(dispatcher, &cache_key) {
        return hit;
    }
    if dispatcher
        .circuit_breakers
        .is_open(IntegrationTarget::MoviePilot, &breaker_key)
        .is_some()
    {
        return None;
    }

    let mut cancel = CancelSignal::from_dispatcher(dispatcher, None);
    let _permit = tokio::select! {
        biased;
        _ = cancel.cancelled() => return None,
        permit = dispatcher.moviepilot_recognize_semaphore.acquire() => permit.ok()?,
    };

    let timeout = recognize_timeout(cfg.timeout_seconds);
    let api_key = cfg.api_key.trim();

    let (resp, mut pending_metric) = match send_measured_with_retry(
        dispatcher,
        IntegrationTarget::MoviePilot,
        &cache_key.base_url,
        ResiliencePolicy::moviepilot_fallback(),
        &mut cancel,
        || {
            let mut req = dispatcher
                .lan_client
                .get(&url)
                .header("Accept", "application/json")
                .timeout(timeout);
            if !api_key.is_empty() {
                req = req.header("X-API-KEY", api_key);
            }
            req
        },
    )
    .await
    {
        Ok((r, pending)) if r.status().is_success() => (r, pending),
        Ok((r, _)) => {
            let status = r.status();
            let neg_ttl = if status == reqwest::StatusCode::TOO_MANY_REQUESTS {
                parse_retry_after(r.headers(), Utc::now())
                    .map(|d| {
                        d.clamp(
                            MOVIEPILOT_RECOGNIZE_NEGATIVE_CACHE_TTL,
                            MOVIEPILOT_RECOGNIZE_CACHE_TTL,
                        )
                    })
                    .unwrap_or(MOVIEPILOT_RECOGNIZE_NEGATIVE_CACHE_TTL)
            } else {
                MOVIEPILOT_RECOGNIZE_NEGATIVE_CACHE_TTL
            };
            drain_and_discard(r, MAX_DRAIN_BYTES).await;
            tracing::warn!(
                status = status.as_u16(),
                "MoviePilot recognize fallback returned non-success status"
            );
            write_cached_moviepilot_recognize(dispatcher, cache_key, None, neg_ttl);
            return None;
        }
        Err(RetrySendError::Transport(e)) => {
            tracing::warn!(
                error = %e.without_url(),
                "MoviePilot recognize fallback request failed, degrading gracefully"
            );
            write_cached_moviepilot_recognize(
                dispatcher,
                cache_key,
                None,
                MOVIEPILOT_RECOGNIZE_NEGATIVE_CACHE_TTL,
            );
            return None;
        }
        Err(RetrySendError::CircuitOpen { retry_after }) => {
            tracing::debug!(
                retry_after_secs = retry_after.as_secs().max(1),
                "MoviePilot recognize fallback skipped by open circuit breaker"
            );
            return None;
        }
        Err(RetrySendError::Cancelled) => return None,
    };

    let status = resp.status();
    let json = match read_bounded_json::<Value>(resp, MOVIEPILOT_MAX_RESPONSE_BYTES).await {
        Ok(val) => val,
        Err(e) => {
            if let Some(m) = pending_metric.take() {
                m.record(outcome_for_body_error(&e));
            }
            tracing::warn!(
                status = status.as_u16(),
                error = %e,
                "MoviePilot recognize fallback returned invalid JSON"
            );
            write_cached_moviepilot_recognize(
                dispatcher,
                cache_key,
                None,
                MOVIEPILOT_RECOGNIZE_NEGATIVE_CACHE_TTL,
            );
            return None;
        }
    };
    if json.get("success").and_then(|v| v.as_bool()) == Some(false) {
        if let Some(m) = pending_metric.take() {
            m.record(IntegrationOutcome::AppError);
        }
        let reason = json
            .get("message")
            .and_then(|v| v.as_str())
            .unwrap_or("unknown");
        tracing::warn!(
            status = status.as_u16(),
            reason = %reason,
            "MoviePilot recognize fallback API returned success=false"
        );
        write_cached_moviepilot_recognize(
            dispatcher,
            cache_key,
            None,
            MOVIEPILOT_RECOGNIZE_NEGATIVE_CACHE_TTL,
        );
        return None;
    }
    if let Some(m) = pending_metric.take() {
        m.record(IntegrationOutcome::Success);
    }
    let Some(parsed) = parse_recognize_payload(&json) else {
        write_cached_moviepilot_recognize(
            dispatcher,
            cache_key,
            None,
            MOVIEPILOT_RECOGNIZE_NEGATIVE_CACHE_TTL,
        );
        return None;
    };
    write_cached_moviepilot_recognize(
        dispatcher,
        cache_key,
        Some(parsed.clone()),
        MOVIEPILOT_RECOGNIZE_CACHE_TTL,
    );
    Some(parsed)
}

fn recognize_timeout(timeout_seconds: u64) -> Duration {
    Duration::from_secs(timeout_seconds.clamp(1, 15))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn test_extract_env_string_supports_nested_and_flat_payloads() {
        let nested = json!({
            "success": true,
            "data": {
                "MOVIE_RENAME_FORMAT": "{{title}} ({{year}})/{{title}} {{videoFormat}}{{fileExt}}",
                "TV_RENAME_FORMAT": "{{title}}/Season {{season}}/{{title}} {{season_episode}}{{fileExt}}"
            }
        });
        assert_eq!(
            extract_env_string(&nested, "MOVIE_RENAME_FORMAT"),
            "{{title}} ({{year}})/{{title}} {{videoFormat}}{{fileExt}}"
        );
        assert_eq!(
            extract_env_string(&nested, "TV_RENAME_FORMAT"),
            "{{title}}/Season {{season}}/{{title}} {{season_episode}}{{fileExt}}"
        );

        let flat = json!({
            "MOVIE_RENAME_FORMAT": "{{title}}{{fileExt}}"
        });
        assert_eq!(
            extract_env_string(&flat, "MOVIE_RENAME_FORMAT"),
            "{{title}}{{fileExt}}"
        );
    }

    #[test]
    fn test_parse_recognize_payload_extracts_meta_and_media_fields() {
        let payload = json!({
            "meta_info": {
                "resource_pix": "1080p",
                "resource_type": "WEB-DL",
                "video_encode": "HEVC",
                "audio_encode": "FLAC",
                "resource_team": "Moozzi2"
            },
            "media_info": {
                "tmdb_id": 1814870,
                "imdb_id": "tt37741133",
                "vote_average": 7.8,
                "year": "2025",
                "overview": "OVA bonus episode",
                "backdrop_path": "https://image.tmdb.org/t/p/original/demo.jpg"
            }
        });
        let parsed = parse_recognize_payload(&payload).expect("should parse MP recognize response");
        assert_eq!(parsed.specs.resolution, "1080p");
        assert_eq!(parsed.specs.source, "WEB-DL");
        assert_eq!(parsed.specs.video_codec, "HEVC");
        assert_eq!(parsed.specs.audio_codec, "FLAC");
        assert_eq!(parsed.specs.release_group, "Moozzi2");
        assert_eq!(parsed.rating, Some(7.8));
        assert_eq!(parsed.tmdb_id, "1814870");
        assert_eq!(parsed.imdb_id, "tt37741133");
        assert_eq!(parsed.year, Some(2025));
        assert_eq!(
            parsed.backdrop_url,
            "https://image.tmdb.org/t/p/original/demo.jpg"
        );
    }

    #[tokio::test]
    async fn test_recognize_media_fallback_caches_and_coalesces_concurrent_requests() {
        use axum::{routing::get, Json, Router};
        use std::sync::atomic::{AtomicUsize, Ordering};

        let hits = Arc::new(AtomicUsize::new(0));
        let hits_srv = Arc::clone(&hits);
        let app = Router::new().route(
            "/api/v1/media/recognize",
            get(move || {
                let hits = Arc::clone(&hits_srv);
                async move {
                    hits.fetch_add(1, Ordering::SeqCst);
                    tokio::time::sleep(Duration::from_millis(60)).await;
                    Json(json!({
                        "meta_info": {
                            "resource_pix": "1080p",
                            "resource_team": "SubGroup"
                        },
                        "media_info": {
                            "tmdb_id": 998877,
                            "vote_average": 8.4,
                            "overview": "Recognized overview"
                        }
                    }))
                }
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let dispatcher = IntegrationDispatcher::new().unwrap();
        let cfg = MoviePilotConfig {
            enabled: true,
            host: format!("http://{}", addr),
            api_key: "mp-key".into(),
            enable_recognize_fallback: true,
            timeout_seconds: 5,
            ..Default::default()
        };

        let mut joins = Vec::new();
        for _ in 0..6 {
            let disp = dispatcher.clone();
            let cfg_c = cfg.clone();
            joins.push(tokio::spawn(async move {
                recognize_media_fallback(&disp, &cfg_c, "Show.S01E01.1080p.mkv")
                    .await
                    .expect("expected MoviePilot recognize result")
            }));
        }
        for j in joins {
            let res = j.await.unwrap();
            assert_eq!(res.tmdb_id, "998877");
            assert_eq!(res.specs.release_group, "SubGroup");
        }
        assert_eq!(
            hits.load(Ordering::SeqCst),
            1,
            "concurrent recognize_media_fallback calls must coalesce into one upstream request"
        );

        let cached = recognize_media_fallback(&dispatcher, &cfg, "Show.S01E01.1080p.mkv")
            .await
            .expect("cached result should be returned");
        assert_eq!(cached.tmdb_id, "998877");
        assert_eq!(
            hits.load(Ordering::SeqCst),
            1,
            "repeated recognize_media_fallback call within TTL must hit cache"
        );

        dispatcher.update_outbound_policy(false, &[]);
        let refreshed = recognize_media_fallback(&dispatcher, &cfg, "Show.S01E01.1080p.mkv")
            .await
            .expect("refreshed result should be returned");
        assert_eq!(refreshed.tmdb_id, "998877");
        assert_eq!(
            hits.load(Ordering::SeqCst),
            2,
            "update_outbound_policy must invalidate MoviePilot recognize cache"
        );

        server.abort();
    }

    #[test]
    fn test_recognize_timeout_clamps_to_configured_1_to_15_seconds() {
        assert_eq!(recognize_timeout(0), Duration::from_secs(1));
        assert_eq!(recognize_timeout(1), Duration::from_secs(1));
        assert_eq!(recognize_timeout(10), Duration::from_secs(10));
        assert_eq!(recognize_timeout(11), Duration::from_secs(11));
        assert_eq!(recognize_timeout(15), Duration::from_secs(15));
        assert_eq!(recognize_timeout(30), Duration::from_secs(15));
    }

    #[test]
    fn test_normalized_base_url_handles_case_insensitive_scheme_and_strips_query_fragment() {
        assert_eq!(
            normalized_base_url("HTTP://127.0.0.1:3000/sub/?a=1#frag").unwrap(),
            "http://127.0.0.1:3000/sub"
        );
        assert_eq!(
            normalized_base_url("  HTTPS://mp.example.com:8443/?token=abc#top  ").unwrap(),
            "https://mp.example.com:8443"
        );
        assert!(normalized_base_url("").is_err());
        assert!(normalized_base_url("ftp://127.0.0.1:3000").is_err());
        assert!(normalized_base_url("http://").is_err());
    }

    #[tokio::test]
    async fn test_moviepilot_rejects_oversized_response_bodies_over_512_kib() {
        use axum::{routing::get, Router};

        let oversized_payload = format!(
            "{{\"success\":true,\"data\":{{\"MOVIE_RENAME_FORMAT\":\"{}\"}}}}",
            "a".repeat(MOVIEPILOT_MAX_RESPONSE_BYTES + 1024)
        );
        let payload_env = oversized_payload.clone();
        let payload_rec = oversized_payload;

        let app = Router::new()
            .route(
                "/api/v1/system/env",
                get(move || {
                    let body = payload_env.clone();
                    async move { body }
                }),
            )
            .route(
                "/api/v1/media/recognize",
                get(move || {
                    let body = payload_rec.clone();
                    async move { body }
                }),
            );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let dispatcher = IntegrationDispatcher::new().unwrap();
        let cfg = MoviePilotConfig {
            enabled: true,
            host: format!("HTTP://{}/?ignored=1#frag", addr),
            api_key: "mp-key".into(),
            enable_recognize_fallback: true,
            timeout_seconds: 5,
            ..Default::default()
        };

        let env_err = fetch_rename_formats(&dispatcher, &cfg)
            .await
            .expect_err("responses > 512 KiB must fail in fetch_rename_formats");
        assert!(
            env_err.to_string().contains("exceeds"),
            "unexpected error: {}",
            env_err
        );

        let rec = recognize_media_fallback(&dispatcher, &cfg, "Oversized.S01E01.1080p.mkv").await;
        assert!(
            rec.is_none(),
            "responses > 512 KiB must degrade cleanly to None in recognize_media_fallback"
        );

        server.abort();
    }

    #[tokio::test]
    async fn test_fetch_rename_formats_retries_transient_5xx_and_429_but_not_401() {
        use axum::http::header::RETRY_AFTER;
        use axum::http::StatusCode;
        use axum::response::IntoResponse;
        use axum::{routing::get, Json, Router};
        use std::sync::atomic::{AtomicUsize, Ordering};

        let retry_hits = Arc::new(AtomicUsize::new(0));
        let auth_hits = Arc::new(AtomicUsize::new(0));
        let app = Router::new()
            .route(
                "/flaky/api/v1/system/env",
                get({
                    let hits = Arc::clone(&retry_hits);
                    move || async move {
                        let n = hits.fetch_add(1, Ordering::SeqCst) + 1;
                        if n == 1 {
                            StatusCode::BAD_GATEWAY.into_response()
                        } else if n == 2 {
                            (
                                StatusCode::TOO_MANY_REQUESTS,
                                [(RETRY_AFTER, "1")],
                                Json(json!({ "success": false })),
                            )
                                .into_response()
                        } else {
                            (
                                StatusCode::OK,
                                Json(json!({
                                    "success": true,
                                    "data": {
                                        "MOVIE_RENAME_FORMAT": "{{title}} ({{year}}){{fileExt}}"
                                    }
                                })),
                            )
                                .into_response()
                        }
                    }
                }),
            )
            .route(
                "/auth/api/v1/system/env",
                get({
                    let hits = Arc::clone(&auth_hits);
                    move || async move {
                        hits.fetch_add(1, Ordering::SeqCst);
                        StatusCode::UNAUTHORIZED
                    }
                }),
            );

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let dispatcher = IntegrationDispatcher::new().unwrap();
        let flaky_cfg = MoviePilotConfig {
            enabled: true,
            host: format!("http://{}/flaky", addr),
            api_key: "mp-key".into(),
            timeout_seconds: 5,
            ..Default::default()
        };
        let t0 = Instant::now();
        let res = fetch_rename_formats(&dispatcher, &flaky_cfg)
            .await
            .expect("fetch_rename_formats must recover after transient 502 and 429");
        assert!(res.connected);
        assert_eq!(res.movie_rename_format, "{{title}} ({{year}}){{fileExt}}");
        assert_eq!(retry_hits.load(Ordering::SeqCst), 3);
        assert!(
            t0.elapsed() >= Duration::from_millis(900),
            "429 Retry-After: 1 must be honored"
        );

        let auth_cfg = MoviePilotConfig {
            enabled: true,
            host: format!("http://{}/auth", addr),
            api_key: "bad-key".into(),
            timeout_seconds: 5,
            ..Default::default()
        };
        let err = fetch_rename_formats(&dispatcher, &auth_cfg)
            .await
            .expect_err("HTTP 401 must fail");
        assert!(err.to_string().contains("401"));
        assert_eq!(
            auth_hits.load(Ordering::SeqCst),
            1,
            "HTTP 401 must not be retried"
        );

        server.abort();
    }

    #[tokio::test]
    async fn test_recognize_media_fallback_negative_cache_coalesces_concurrent_failures() {
        use axum::extract::Query;
        use axum::http::StatusCode;
        use axum::response::IntoResponse;
        use axum::{routing::get, Json, Router};
        use std::collections::HashMap;
        use std::sync::atomic::{AtomicUsize, Ordering};

        let hits = Arc::new(AtomicUsize::new(0));
        let app = Router::new().route(
            "/api/v1/media/recognize",
            get({
                let hits = Arc::clone(&hits);
                move |Query(params): Query<HashMap<String, String>>| async move {
                    hits.fetch_add(1, Ordering::SeqCst);
                    tokio::time::sleep(Duration::from_millis(60)).await;
                    match params.get("title").map(String::as_str).unwrap_or_default() {
                        "Fail500.mkv" => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
                        "Fail429.mkv" => StatusCode::TOO_MANY_REQUESTS.into_response(),
                        "FailFalse.mkv" => (
                            StatusCode::OK,
                            Json(json!({ "success": false, "message": "not found" })),
                        )
                            .into_response(),
                        _ => (StatusCode::OK, Json(json!({ "success": true, "data": {} })))
                            .into_response(),
                    }
                }
            }),
        );

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let dispatcher = IntegrationDispatcher::new().unwrap();
        let cfg = MoviePilotConfig {
            enabled: true,
            host: format!("http://{}", addr),
            api_key: "mp-key".into(),
            enable_recognize_fallback: true,
            timeout_seconds: 5,
            ..Default::default()
        };

        for (idx, title) in [
            "Fail500.mkv",
            "Fail429.mkv",
            "FailFalse.mkv",
            "EmptyPayload.mkv",
        ]
        .into_iter()
        .enumerate()
        {
            if idx == 2 {
                // Reset breaker after 2 server/429 failures so success=false and empty payload are exercised directly.
                dispatcher.update_outbound_policy(false, &[]);
            }
            let before = hits.load(Ordering::SeqCst);
            let mut joins = Vec::new();
            for _ in 0..5 {
                let disp = dispatcher.clone();
                let cfg_c = cfg.clone();
                let t = title.to_string();
                joins.push(tokio::spawn(async move {
                    recognize_media_fallback(&disp, &cfg_c, &t).await
                }));
            }
            for j in joins {
                assert!(j.await.unwrap().is_none());
            }
            assert_eq!(
                hits.load(Ordering::SeqCst) - before,
                1,
                "concurrent waiters for '{}' must coalesce via negative cache",
                title
            );
        }

        server.abort();
    }

    #[tokio::test]
    async fn test_recognize_media_fallback_circuit_breaker_fast_fails_distinct_titles() {
        use axum::http::StatusCode;
        use axum::response::IntoResponse;
        use axum::{routing::get, Json, Router};
        use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

        let hits = Arc::new(AtomicUsize::new(0));
        let healthy = Arc::new(AtomicBool::new(false));
        let app = Router::new().route(
            "/api/v1/media/recognize",
            get({
                let hits = Arc::clone(&hits);
                let healthy = Arc::clone(&healthy);
                move || async move {
                    hits.fetch_add(1, Ordering::SeqCst);
                    if !healthy.load(Ordering::SeqCst) {
                        StatusCode::SERVICE_UNAVAILABLE.into_response()
                    } else {
                        (
                            StatusCode::OK,
                            Json(json!({
                                "media_info": {
                                    "tmdb_id": 424242,
                                    "overview": "Recovered"
                                }
                            })),
                        )
                            .into_response()
                    }
                }
            }),
        );

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let dispatcher = IntegrationDispatcher::new().unwrap();
        let cfg = MoviePilotConfig {
            enabled: true,
            host: format!("http://{}", addr),
            api_key: "mp-key".into(),
            enable_recognize_fallback: true,
            timeout_seconds: 5,
            ..Default::default()
        };

        for i in 0..8 {
            let title = format!("Outage.Title.{}.mkv", i);
            assert!(recognize_media_fallback(&dispatcher, &cfg, &title)
                .await
                .is_none());
        }
        assert_eq!(
            hits.load(Ordering::SeqCst),
            3,
            "host circuit breaker must open after 3 failures and fast-fail distinct titles"
        );

        healthy.store(true, Ordering::SeqCst);
        dispatcher.update_outbound_policy(false, &[]);
        let recovered = recognize_media_fallback(&dispatcher, &cfg, "Recovered.Title.mkv")
            .await
            .expect("clearing policy must allow recovered MoviePilot calls");
        assert_eq!(recovered.tmdb_id, "424242");

        server.abort();
    }
}
