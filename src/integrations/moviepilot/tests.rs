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

#[test]
fn test_extract_env_string_precedence_trimming_and_non_string_values() {
    let all_levels = json!({
        "data": { "KEY": "  from_data  " },
        "env": { "KEY": "from_env" },
        "KEY": "from_root"
    });
    assert_eq!(extract_env_string(&all_levels, "KEY"), "from_data");

    let whitespace_data = json!({
        "data": { "KEY": "   " },
        "env": { "KEY": "  from_env  " },
        "KEY": "from_root"
    });
    assert_eq!(extract_env_string(&whitespace_data, "KEY"), "from_env");

    let non_string_and_missing = json!({
        "data": { "KEY": 12345 },
        "env": { "KEY": true },
        "KEY": ["array"]
    });
    assert_eq!(extract_env_string(&non_string_and_missing, "KEY"), "");
    assert_eq!(extract_env_string(&non_string_and_missing, "MISSING"), "");
}

#[test]
fn test_parse_recognize_payload_edge_cases_aliases_and_boundaries() {
    assert!(parse_recognize_payload(&json!({})).is_none());
    assert!(parse_recognize_payload(&json!({
        "data": { "meta_info": null, "media_info": [] }
    }))
    .is_none());

    let wrapped = json!({
        "data": {
            "meta_info": {
                "resource_pix": "2160p",
                "edition": "Remux",
                "resource_effect": "DV HDR10",
                "releaseGroup": "  Framestor  "
            },
            "media_info": {
                "tmdbid": 0,
                "imdbid": "  tt1234567  ",
                "vote_average": 10.0,
                "year": 1900,
                "backdrop_image": "https://img.example/bg.jpg",
                "poster_image": "https://img.example/poster.jpg"
            }
        }
    });
    let parsed = parse_recognize_payload(&wrapped).expect("wrapped data payload must parse");
    assert_eq!(parsed.specs.resolution, "2160p");
    assert_eq!(parsed.specs.release_group, "Framestor");
    assert_eq!(parsed.tmdb_id, "");
    assert_eq!(parsed.imdb_id, "tt1234567");
    assert_eq!(parsed.rating, Some(10.0));
    assert_eq!(parsed.year, Some(1900));
    assert_eq!(parsed.backdrop_url, "https://img.example/bg.jpg");
    assert_eq!(parsed.poster_url, "https://img.example/poster.jpg");

    let out_of_bounds = json!({
        "data": "non-object-falls-back-to-root",
        "media_info": {
            "tmdb_id": -5,
            "vote_average": 0.0,
            "year": "1899",
            "poster_path": "/p.jpg"
        }
    });
    let parsed_oob = parse_recognize_payload(&out_of_bounds).expect("media-only payload parses");
    assert_eq!(parsed_oob.tmdb_id, "");
    assert_eq!(parsed_oob.rating, None);
    assert_eq!(parsed_oob.year, None);
    assert_eq!(parsed_oob.poster_url, "/p.jpg");

    let upper_oob = json!({
        "media_info": {
            "vote_average": 10.1,
            "year": "2101"
        }
    });
    let parsed_upper = parse_recognize_payload(&upper_oob).expect("upper bounds payload parses");
    assert_eq!(parsed_upper.rating, None);
    assert_eq!(parsed_upper.year, None);

    let upper_valid = json!({
        "meta_info": { "release_group": "TeamA" },
        "media_info": { "year": "2100", "vote_average": -1.5 }
    });
    let parsed_valid = parse_recognize_payload(&upper_valid).expect("upper valid year parses");
    assert_eq!(parsed_valid.specs.release_group, "TeamA");
    assert_eq!(parsed_valid.year, Some(2100));
    assert_eq!(parsed_valid.rating, None);
}

#[test]
fn test_normalized_base_url_rejects_malformed_and_preserves_ipv6() {
    assert!(normalized_base_url("   ").is_err());
    assert!(normalized_base_url("not-a-url").is_err());
    assert!(normalized_base_url("ws://127.0.0.1:3000").is_err());
    assert!(normalized_base_url("file:///etc/passwd").is_err());
    assert_eq!(
        normalized_base_url("http://127.0.0.1:3000///").unwrap(),
        "http://127.0.0.1:3000"
    );
    assert_eq!(
        normalized_base_url("http://[::1]:3000/mp/?q=1#h").unwrap(),
        "http://[::1]:3000/mp"
    );
}

#[test]
fn test_moviepilot_test_result_serialization_fields() {
    use super::client::MoviePilotTestResult;

    let res = MoviePilotTestResult {
        connected: true,
        movie_rename_format: "{{title}}".into(),
        tv_rename_format: "{{title}} S{{season}}".into(),
        message: "ok".into(),
    };
    let val = serde_json::to_value(&res).expect("MoviePilotTestResult must serialize");
    assert_eq!(val["connected"], true);
    assert_eq!(val["movie_rename_format"], "{{title}}");
    assert_eq!(val["tv_rename_format"], "{{title}} S{{season}}");
    assert_eq!(val["message"], "ok");
}

#[test]
fn test_moviepilot_cache_ttl_eviction_and_lock_pruning() {
    use super::cache::{
        get_moviepilot_recognize_lock, read_cached_moviepilot_recognize,
        write_cached_moviepilot_recognize, CachedMoviePilotRecognize, MoviePilotRecognizeKey,
        MOVIEPILOT_RECOGNIZE_CACHE_MAX_ENTRIES,
    };

    let dispatcher = IntegrationDispatcher::new().unwrap();
    let expired_key = MoviePilotRecognizeKey {
        base_url: "http://127.0.0.1:3000".into(),
        query_title: "expired".into(),
    };
    let expired_at = Instant::now()
        .checked_sub(Duration::from_millis(1))
        .unwrap_or_else(|| {
            let start = Instant::now();
            while start.elapsed().is_zero() {
                std::hint::spin_loop();
            }
            start
        });
    dispatcher.moviepilot_recognize_cache.write().insert(
        expired_key.clone(),
        CachedMoviePilotRecognize {
            value: None,
            cached_at: expired_at,
            ttl: Duration::ZERO,
        },
    );
    assert!(read_cached_moviepilot_recognize(&dispatcher, &expired_key).is_none());

    for i in 0..(MOVIEPILOT_RECOGNIZE_CACHE_MAX_ENTRIES + 8) {
        let key = MoviePilotRecognizeKey {
            base_url: "http://127.0.0.1:3000".into(),
            query_title: format!("title-{}", i),
        };
        write_cached_moviepilot_recognize(&dispatcher, key, None, Duration::from_secs(60));
    }
    assert_eq!(
        dispatcher.moviepilot_recognize_cache.read().len(),
        MOVIEPILOT_RECOGNIZE_CACHE_MAX_ENTRIES
    );

    // Updating an existing key at capacity must not shrink the cache.
    let existing_key = MoviePilotRecognizeKey {
        base_url: "http://127.0.0.1:3000".into(),
        query_title: format!("title-{}", MOVIEPILOT_RECOGNIZE_CACHE_MAX_ENTRIES + 7),
    };
    write_cached_moviepilot_recognize(
        &dispatcher,
        existing_key.clone(),
        None,
        Duration::from_secs(60),
    );
    assert_eq!(
        dispatcher.moviepilot_recognize_cache.read().len(),
        MOVIEPILOT_RECOGNIZE_CACHE_MAX_ENTRIES
    );
    assert!(read_cached_moviepilot_recognize(&dispatcher, &existing_key).is_some());

    // Lock table prunes unheld locks once it reaches capacity.
    for i in 0..=MOVIEPILOT_RECOGNIZE_CACHE_MAX_ENTRIES {
        let key = MoviePilotRecognizeKey {
            base_url: "http://127.0.0.1:3000".into(),
            query_title: format!("lock-{}", i),
        };
        let _lock = get_moviepilot_recognize_lock(&dispatcher, &key);
    }
    assert!(
        dispatcher.moviepilot_recognize_locks.lock().len()
            <= MOVIEPILOT_RECOGNIZE_CACHE_MAX_ENTRIES
    );
}

#[tokio::test]
async fn test_fetch_rename_formats_error_paths_headers_and_template_counts() {
    use axum::http::{HeaderMap, StatusCode};
    use axum::response::IntoResponse;
    use axum::{routing::get, Json, Router};
    use std::sync::atomic::{AtomicUsize, Ordering};

    let forbidden_hits = Arc::new(AtomicUsize::new(0));
    let seen_key = Arc::new(parking_lot::Mutex::new(Option::<String>::None));

    let app = Router::new()
        .route(
            "/forbidden/api/v1/system/env",
            get({
                let hits = Arc::clone(&forbidden_hits);
                move || async move {
                    hits.fetch_add(1, Ordering::SeqCst);
                    StatusCode::FORBIDDEN
                }
            }),
        )
        .route(
            "/notfound/api/v1/system/env",
            get(|| async { (StatusCode::NOT_FOUND, "missing endpoint") }),
        )
        .route(
            "/invalid-json/api/v1/system/env",
            get(|| async { (StatusCode::OK, "not-json") }),
        )
        .route(
            "/rejected/api/v1/system/env",
            get(|| async {
                (
                    StatusCode::OK,
                    Json(json!({ "success": false, "message": "token invalid" })),
                )
            }),
        )
        .route(
            "/rejected-default/api/v1/system/env",
            get(|| async { (StatusCode::OK, Json(json!({ "success": false }))) }),
        )
        .route(
            "/both/api/v1/system/env",
            get({
                let seen_key = Arc::clone(&seen_key);
                move |headers: HeaderMap| async move {
                    *seen_key.lock() = headers
                        .get("x-api-key")
                        .and_then(|v| v.to_str().ok())
                        .map(str::to_string);
                    (
                        StatusCode::OK,
                        Json(json!({
                            "success": true,
                            "data": {
                                "MOVIE_RENAME_FORMAT": "{{title}}",
                                "TV_RENAME_FORMAT": "{{title}} S{{season}}"
                            }
                        })),
                    )
                        .into_response()
                }
            }),
        )
        .route(
            "/empty/api/v1/system/env",
            get({
                let seen_key = Arc::clone(&seen_key);
                move |headers: HeaderMap| async move {
                    *seen_key.lock() = headers
                        .get("x-api-key")
                        .and_then(|v| v.to_str().ok())
                        .map(str::to_string);
                    (StatusCode::OK, Json(json!({ "success": true, "data": {} }))).into_response()
                }
            }),
        );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let dispatcher = IntegrationDispatcher::new().unwrap();
    let make_cfg = |prefix: &str, api_key: &str| MoviePilotConfig {
        enabled: true,
        host: format!("http://{}{}", addr, prefix),
        api_key: api_key.into(),
        timeout_seconds: 5,
        ..Default::default()
    };

    let err_403 = fetch_rename_formats(&dispatcher, &make_cfg("/forbidden", "k"))
        .await
        .unwrap_err();
    assert!(err_403.to_string().contains("403"));
    assert_eq!(forbidden_hits.load(Ordering::SeqCst), 1);

    let err_404 = fetch_rename_formats(&dispatcher, &make_cfg("/notfound", "k"))
        .await
        .unwrap_err();
    assert!(err_404.to_string().contains("404"));

    let err_json = fetch_rename_formats(&dispatcher, &make_cfg("/invalid-json", "k"))
        .await
        .unwrap_err();
    assert!(err_json.to_string().contains("解析 MoviePilot 响应失败"));

    let err_rej = fetch_rename_formats(&dispatcher, &make_cfg("/rejected", "k"))
        .await
        .unwrap_err();
    assert!(err_rej.to_string().contains("token invalid"));

    let err_rej_def = fetch_rename_formats(&dispatcher, &make_cfg("/rejected-default", "k"))
        .await
        .unwrap_err();
    assert!(err_rej_def.to_string().contains("接口返回失败"));

    let both = fetch_rename_formats(&dispatcher, &make_cfg("/both", "  trimmed-key  "))
        .await
        .unwrap();
    assert!(both.connected);
    assert!(both.message.contains("2 套重命名模板"));
    assert_eq!(seen_key.lock().as_deref(), Some("trimmed-key"));

    let empty = fetch_rename_formats(&dispatcher, &make_cfg("/empty", "   "))
        .await
        .unwrap();
    assert!(empty.connected);
    assert!(empty.message.contains("未在 /api/v1/system/env"));
    assert_eq!(*seen_key.lock(), None);

    dispatcher.update_outbound_policy(true, &[]);
    let err_policy = fetch_rename_formats(&dispatcher, &make_cfg("/both", "k"))
        .await
        .unwrap_err();
    assert!(!err_policy.to_string().is_empty());

    dispatcher.update_outbound_policy(false, &[]);
    let (_shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(true);
    dispatcher.set_shutdown_rx(shutdown_rx);
    let err_cancel = fetch_rename_formats(&dispatcher, &make_cfg("/both", "k"))
        .await
        .unwrap_err();
    assert!(err_cancel.to_string().contains("已取消"));

    server.abort();
}

#[tokio::test]
async fn test_recognize_media_fallback_guards_encoding_and_degradation() {
    use axum::extract::Query;
    use axum::http::{header::RETRY_AFTER, HeaderMap, StatusCode};
    use axum::response::IntoResponse;
    use axum::{routing::get, Json, Router};
    use std::collections::HashMap;
    use std::sync::atomic::{AtomicUsize, Ordering};

    let hits = Arc::new(AtomicUsize::new(0));
    let seen_title = Arc::new(parking_lot::Mutex::new(String::new()));
    let seen_key = Arc::new(parking_lot::Mutex::new(Option::<String>::None));

    let app = Router::new().route(
        "/api/v1/media/recognize",
        get({
            let hits = Arc::clone(&hits);
            let seen_title = Arc::clone(&seen_title);
            let seen_key = Arc::clone(&seen_key);
            move |headers: HeaderMap, Query(params): Query<HashMap<String, String>>| async move {
                hits.fetch_add(1, Ordering::SeqCst);
                let title = params.get("title").cloned().unwrap_or_default();
                *seen_title.lock() = title.clone();
                *seen_key.lock() = headers
                    .get("x-api-key")
                    .and_then(|v| v.to_str().ok())
                    .map(str::to_string);
                match title.as_str() {
                    "bad-json.mkv" => (StatusCode::OK, "{invalid").into_response(),
                    "rate-limited.mkv" => {
                        (StatusCode::TOO_MANY_REQUESTS, [(RETRY_AFTER, "45")]).into_response()
                    }
                    _ => (
                        StatusCode::OK,
                        Json(json!({ "media_info": { "tmdb_id": 777 } })),
                    )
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
    let base_cfg = MoviePilotConfig {
        enabled: true,
        host: format!("http://{}", addr),
        api_key: "   ".into(),
        enable_recognize_fallback: true,
        timeout_seconds: 5,
        ..Default::default()
    };

    // Guard short-circuits must not issue any HTTP requests.
    let disabled_cfg = MoviePilotConfig {
        enabled: false,
        ..base_cfg.clone()
    };
    assert!(
        recognize_media_fallback(&dispatcher, &disabled_cfg, "a.mkv")
            .await
            .is_none()
    );
    let no_fallback_cfg = MoviePilotConfig {
        enable_recognize_fallback: false,
        ..base_cfg.clone()
    };
    assert!(
        recognize_media_fallback(&dispatcher, &no_fallback_cfg, "a.mkv")
            .await
            .is_none()
    );
    assert!(recognize_media_fallback(&dispatcher, &base_cfg, "   ")
        .await
        .is_none());
    let bad_host_cfg = MoviePilotConfig {
        host: "ftp://invalid".into(),
        ..base_cfg.clone()
    };
    assert!(
        recognize_media_fallback(&dispatcher, &bad_host_cfg, "a.mkv")
            .await
            .is_none()
    );
    assert_eq!(hits.load(Ordering::SeqCst), 0);

    // Unicode and query-reserved characters must be URL-encoded cleanly, and blank API key omitted.
    let unicode_title = "葬送的芙莉莲 & 特别篇 #1.mkv";
    let ok = recognize_media_fallback(&dispatcher, &base_cfg, unicode_title)
        .await
        .expect("unicode title should succeed");
    assert_eq!(ok.tmdb_id, "777");
    assert_eq!(*seen_title.lock(), unicode_title);
    assert_eq!(*seen_key.lock(), None);

    // Invalid JSON degrades to None and negative-caches the result.
    assert!(
        recognize_media_fallback(&dispatcher, &base_cfg, "bad-json.mkv")
            .await
            .is_none()
    );
    let hits_after_bad_json = hits.load(Ordering::SeqCst);
    assert!(
        recognize_media_fallback(&dispatcher, &base_cfg, "bad-json.mkv")
            .await
            .is_none()
    );
    assert_eq!(hits.load(Ordering::SeqCst), hits_after_bad_json);

    // HTTP 429 with Retry-After clamps negative cache TTL between 15s and 60s.
    assert!(
        recognize_media_fallback(&dispatcher, &base_cfg, "rate-limited.mkv")
            .await
            .is_none()
    );
    {
        let cache = dispatcher.moviepilot_recognize_cache.read();
        let entry = cache
            .iter()
            .find(|(k, _)| k.query_title == "rate-limited.mkv")
            .map(|(_, v)| v.ttl)
            .expect("rate-limited title must be negative-cached");
        assert!(entry >= Duration::from_secs(40) && entry <= Duration::from_secs(60));
    }

    // Outbound policy block and cancellation both degrade cleanly to None.
    dispatcher.update_outbound_policy(true, &[]);
    assert!(
        recognize_media_fallback(&dispatcher, &base_cfg, "blocked.mkv")
            .await
            .is_none()
    );
    dispatcher.update_outbound_policy(false, &[]);
    let (_shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(true);
    dispatcher.set_shutdown_rx(shutdown_rx);
    assert!(
        recognize_media_fallback(&dispatcher, &base_cfg, "cancelled.mkv")
            .await
            .is_none()
    );

    server.abort();
}

#[tokio::test]
async fn test_moviepilot_redacts_api_key_in_error_messages() {
    use super::client::redact_api_key;
    use axum::{http::StatusCode, routing::get, Json, Router};

    let secret = "mp/secret+key=999";
    assert_eq!(
        redact_api_key("err mp/secret+key=999 and mp%2Fsecret%2Bkey%3D999", secret),
        "err [REDACTED] and [REDACTED]"
    );

    let app = Router::new().route(
        "/api/v1/system/env",
        get(|| async {
            (
                StatusCode::OK,
                Json(json!({
                    "success": false,
                    "message": "rejected key mp/secret+key=999"
                })),
            )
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
        api_key: secret.into(),
        timeout_seconds: 5,
        ..Default::default()
    };
    let err = fetch_rename_formats(&dispatcher, &cfg)
        .await
        .unwrap_err()
        .to_string();
    assert!(!err.contains(secret));
    assert!(err.contains("[REDACTED]"));

    server.abort();
}

#[tokio::test]
async fn test_moviepilot_hardening_credentials_control_chars_long_cjk_and_unsafe_media_urls() {
    use axum::{extract::Query, http::StatusCode, routing::get, Json, Router};
    use std::collections::HashMap;

    // Embedded credentials and control characters in host URL must be rejected.
    assert!(normalized_base_url("http://user:pass@127.0.0.1:3000").is_err());
    assert!(normalized_base_url("http://127.0.0.1:3000\r\nX-Test: 1").is_err());

    // Unsafe image schemes and protocol-relative URLs must be stripped from recognize payloads.
    let unsafe_payload = json!({
        "media_info": {
            "tmdb_id": 123,
            "backdrop_image": "javascript:alert(1)",
            "poster_image": "//evil.example/p.jpg"
        }
    });
    let parsed = parse_recognize_payload(&unsafe_payload).expect("payload parses");
    assert_eq!(parsed.tmdb_id, "123");
    assert!(parsed.backdrop_url.is_empty());
    assert!(parsed.poster_url.is_empty());

    let cred_payload = json!({
        "media_info": {
            "backdrop_path": "https://user:secret@img.example/bg.jpg",
            "poster_path": "/valid/relative/poster.jpg"
        }
    });
    let parsed_cred = parse_recognize_payload(&cred_payload).expect("cred payload parses");
    assert!(parsed_cred.backdrop_url.is_empty());
    assert_eq!(parsed_cred.poster_url, "/valid/relative/poster.jpg");

    let seen_len = Arc::new(parking_lot::Mutex::new(0usize));
    let seen_len_srv = Arc::clone(&seen_len);
    let app = Router::new()
        .route(
            "/api/v1/system/env",
            get(|| async {
                (
                    StatusCode::OK,
                    Json(json!({
                        "success": false,
                        "message": format!("secret_key_999 {}", "m".repeat(1000))
                    })),
                )
            }),
        )
        .route(
            "/api/v1/media/recognize",
            get(move |Query(q): Query<HashMap<String, String>>| {
                let seen_len = Arc::clone(&seen_len_srv);
                async move {
                    let title = q.get("title").cloned().unwrap_or_default();
                    *seen_len.lock() = title.chars().count();
                    Json(json!({ "media_info": { "tmdb_id": 888 } }))
                }
            }),
        );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let dispatcher = IntegrationDispatcher::new().unwrap();

    // Control characters in API key must fail cleanly without leaking the key.
    let ctrl_cfg = MoviePilotConfig {
        enabled: true,
        host: format!("http://{}", addr),
        api_key: "secret_ctrl\r\nkey".into(),
        enable_recognize_fallback: true,
        timeout_seconds: 5,
        ..Default::default()
    };
    let ctrl_err = fetch_rename_formats(&dispatcher, &ctrl_cfg)
        .await
        .unwrap_err()
        .to_string();
    assert!(!ctrl_err.contains("secret_ctrl"));
    assert!(recognize_media_fallback(&dispatcher, &ctrl_cfg, "test.mkv")
        .await
        .is_none());

    // Oversized success=false message must be both redacted and truncated.
    let cfg = MoviePilotConfig {
        enabled: true,
        host: format!("http://{}", addr),
        api_key: "secret_key_999".into(),
        enable_recognize_fallback: true,
        timeout_seconds: 5,
        ..Default::default()
    };
    let trunc_err = fetch_rename_formats(&dispatcher, &cfg)
        .await
        .unwrap_err()
        .to_string();
    assert!(!trunc_err.contains("secret_key_999"));
    assert!(trunc_err.contains("[REDACTED]"));
    assert!(trunc_err.len() < 400);

    // Long CJK filename is truncated at a valid UTF-8 char boundary (<= 512 chars).
    let long_cjk = "葬送的芙莉莲".repeat(200);
    let ok = recognize_media_fallback(&dispatcher, &cfg, &long_cjk)
        .await
        .expect("long CJK title should succeed");
    assert_eq!(ok.tmdb_id, "888");
    assert_eq!(*seen_len.lock(), 512);

    server.abort();
}
