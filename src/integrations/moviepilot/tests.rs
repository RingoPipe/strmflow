use super::super::IntegrationDispatcher;
use super::client::{fetch_rename_formats, normalized_base_url, MOVIEPILOT_MAX_RESPONSE_BYTES};
use super::parse::{extract_env_string, parse_recognize_payload};
use super::recognize::{recognize_media_fallback, recognize_timeout};
use crate::models::MoviePilotConfig;
use serde_json::json;
use std::sync::Arc;
use std::time::{Duration, Instant};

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
