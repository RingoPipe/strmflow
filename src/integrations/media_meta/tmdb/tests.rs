use super::super::types::{
    TmdbEpisodeGroupBrief, TmdbEpisodeGroupDetail, TmdbEpisodeGroupSeason, TmdbEpisodeInfo,
    TmdbMovieSummary, TmdbSeasonBrief, TmdbTvSummary,
};
use super::client::{
    is_tmdb_series_ended, tmdb_get_json_with_base, ttl_for_ended, TmdbSeasonFetchParams,
};
use super::episode_groups::{
    fetch_episode_group_detail_cached_with_base, fetch_tv_episode_groups_cached_with_base,
};
use super::movie::fetch_movie_details_cached_with_base;
use super::search::{search_movie_cached_with_base, search_tv_cached_with_base};
use super::tv::{fetch_tv_details_cached_with_base, fetch_tv_season_cached_with_base};
use crate::db::Database;
use axum::extract::{Path, Query};
use axum::http::{HeaderMap, StatusCode};
use axum::routing::get;
use axum::{Json, Router};
use serde_json::json;
use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use tempfile::TempDir;

fn open_temp_db() -> (TempDir, Database) {
    let dir = TempDir::new().expect("temp dir");
    let db = Database::open(&dir.path().join("media_meta_tmdb.db")).expect("open test db");
    (dir, db)
}

async fn spawn_mock_server(app: Router) -> (String, tokio::task::JoinHandle<()>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind loopback");
    let addr = listener.local_addr().expect("local addr");
    let handle = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    (format!("http://{}", addr), handle)
}

#[test]
fn series_ended_status_and_ttl_helpers() {
    assert!(is_tmdb_series_ended("Ended"));
    assert!(is_tmdb_series_ended("  canceled "));
    assert!(is_tmdb_series_ended("CANCELLED"));
    assert!(!is_tmdb_series_ended("Returning Series"));
    assert!(!is_tmdb_series_ended("In Production"));
    assert!(!is_tmdb_series_ended(""));

    assert!(ttl_for_ended(true) > ttl_for_ended(false));
    assert_eq!(ttl_for_ended(true), 7 * 24 * 3600);
    assert_eq!(ttl_for_ended(false), 6 * 3600);
}

#[tokio::test]
async fn tmdb_get_json_handles_auth_modes_and_error_paths() {
    let http = reqwest::Client::new();
    let app = Router::new()
        .route(
            "/3/auth-check",
            get(
                |headers: HeaderMap, Query(q): Query<HashMap<String, String>>| async move {
                    let auth = headers
                        .get("authorization")
                        .and_then(|v| v.to_str().ok())
                        .unwrap_or("")
                        .to_string();
                    let api_key = q.get("api_key").cloned().unwrap_or_default();
                    let extra = q.get("language").cloned().unwrap_or_default();
                    Json(json!({ "auth": auth, "api_key": api_key, "language": extra }))
                },
            ),
        )
        .route(
            "/3/err-500",
            get(|| async { (StatusCode::INTERNAL_SERVER_ERROR, "boom") }),
        )
        .route(
            "/3/bad-json",
            get(|| async { (StatusCode::OK, "{invalid-json") }),
        );
    let (base, server) = spawn_mock_server(app).await;

    // Empty or whitespace API key returns None immediately.
    assert!(
        tmdb_get_json_with_base(&http, &base, "   ", "/3/auth-check", &[])
            .await
            .is_none()
    );

    // Short API key is sent as query parameter.
    let v3 = tmdb_get_json_with_base(
        &http,
        &base,
        "short_key_123",
        "/3/auth-check",
        &[("language", "zh-CN".to_string())],
    )
    .await
    .expect("v3 response");
    assert_eq!(v3["api_key"], "short_key_123");
    assert_eq!(v3["auth"], "");
    assert_eq!(v3["language"], "zh-CN");

    // JWT prefix or key longer than 64 chars uses Bearer authorization.
    let jwt = "eyJhbGciOiJIUzI1NiJ9.payload.sig";
    let v4 = tmdb_get_json_with_base(&http, &base, jwt, "/3/auth-check", &[])
        .await
        .expect("v4 response");
    assert_eq!(v4["auth"], format!("Bearer {}", jwt));
    assert_eq!(v4["api_key"], "");

    let long_key = "k".repeat(65);
    let long_resp = tmdb_get_json_with_base(&http, &base, &long_key, "/3/auth-check", &[])
        .await
        .expect("long key response");
    assert_eq!(long_resp["auth"], format!("Bearer {}", long_key));

    // Non-2xx status and malformed JSON both return None.
    assert!(
        tmdb_get_json_with_base(&http, &base, "key", "/3/err-500", &[])
            .await
            .is_none()
    );
    assert!(
        tmdb_get_json_with_base(&http, &base, "key", "/3/bad-json", &[])
            .await
            .is_none()
    );

    server.abort();
}

#[tokio::test]
async fn search_tv_and_movie_fallback_without_year_and_cache() {
    let (_dir, db) = open_temp_db();
    let http = reqwest::Client::new();
    let tv_hits = Arc::new(AtomicUsize::new(0));
    let tv_hits_c = Arc::clone(&tv_hits);

    let app = Router::new()
        .route(
            "/3/search/tv",
            get(move |Query(q): Query<HashMap<String, String>>| {
                let hits = Arc::clone(&tv_hits_c);
                async move {
                    hits.fetch_add(1, Ordering::SeqCst);
                    if q.contains_key("first_air_date_year") {
                        Json(json!({ "results": [] }))
                    } else if q.get("query").map(String::as_str) == Some("Malformed") {
                        Json(json!({ "results": "not-an-array" }))
                    } else {
                        Json(json!({ "results": [{ "id": 209867 }] }))
                    }
                }
            }),
        )
        .route(
            "/3/search/movie",
            get(|Query(q): Query<HashMap<String, String>>| async move {
                if q.contains_key("year") {
                    Json(json!({ "results": [] }))
                } else {
                    Json(json!({ "results": [{ "id": 129 }] }))
                }
            }),
        );
    let (base, server) = spawn_mock_server(app).await;

    // Blank title or blank API key returns Ok(None).
    assert_eq!(
        search_tv_cached_with_base(&db, &http, &base, "k", "   ", None, false)
            .await
            .expect("ok"),
        None
    );
    assert_eq!(
        search_movie_cached_with_base(&db, &http, &base, " ", "Spirited Away", None, false)
            .await
            .expect("ok"),
        None
    );

    // Year-filtered search misses, then falls back to unfiltered search and caches result.
    let tv_id = search_tv_cached_with_base(&db, &http, &base, "k", "Frieren", Some(2024), false)
        .await
        .expect("tv search");
    assert_eq!(tv_id, Some(209867));
    assert_eq!(tv_hits.load(Ordering::SeqCst), 2);

    // Subsequent call hits cache.
    let tv_cached =
        search_tv_cached_with_base(&db, &http, &base, "k", "frieren", Some(2024), false)
            .await
            .expect("tv cached");
    assert_eq!(tv_cached, Some(209867));
    assert_eq!(tv_hits.load(Ordering::SeqCst), 2);

    // Malformed results payload resolves to None cleanly.
    let malformed = search_tv_cached_with_base(&db, &http, &base, "k", "Malformed", None, false)
        .await
        .expect("malformed");
    assert_eq!(malformed, None);

    // Movie search year fallback.
    let movie_id =
        search_movie_cached_with_base(&db, &http, &base, "k", "Spirited Away", Some(2002), false)
            .await
            .expect("movie search");
    assert_eq!(movie_id, Some(129));

    server.abort();
}

#[tokio::test]
async fn fetch_movie_details_parses_fields_defaults_and_caches() {
    let (_dir, db) = open_temp_db();
    let http = reqwest::Client::new();
    let hits = Arc::new(AtomicUsize::new(0));
    let hits_c = Arc::clone(&hits);

    let app = Router::new().route(
        "/3/movie/:id",
        get(move |Path(id): Path<i64>| {
            let hits = Arc::clone(&hits_c);
            async move {
                hits.fetch_add(1, Ordering::SeqCst);
                match id {
                    129 => (
                        StatusCode::OK,
                        Json(json!({
                            "title": "千与千寻",
                            "original_title": "千と千尋の神隠し",
                            "release_date": "2001-07-20",
                            "overview": "经典动画电影",
                            "poster_path": "/poster.jpg",
                            "backdrop_path": "/backdrop.jpg",
                            "genres": [
                                { "id": 16, "name": "Animation" },
                                { "name": "missing-id" },
                                { "id": 14 }
                            ]
                        })),
                    ),
                    _ => (StatusCode::NOT_FOUND, Json(json!({}))),
                }
            }
        }),
    );
    let (base, server) = spawn_mock_server(app).await;

    assert_eq!(
        fetch_movie_details_cached_with_base(&db, &http, &base, "k", 0, false)
            .await
            .expect("ok"),
        None
    );
    assert_eq!(
        fetch_movie_details_cached_with_base(&db, &http, &base, "", 129, false)
            .await
            .expect("ok"),
        None
    );

    let movie = fetch_movie_details_cached_with_base(&db, &http, &base, "k", 129, false)
        .await
        .expect("movie")
        .expect("some");
    assert_eq!(
        movie,
        TmdbMovieSummary {
            id: 129,
            title: "千与千寻".to_string(),
            original_title: "千と千尋の神隠し".to_string(),
            status: "Released".to_string(),
            release_date: "2001-07-20".to_string(),
            overview: "经典动画电影".to_string(),
            poster_path: "/poster.jpg".to_string(),
            backdrop_path: "/backdrop.jpg".to_string(),
            genre_ids: vec![16, 14],
        }
    );
    assert_eq!(hits.load(Ordering::SeqCst), 1);

    // Cache hit avoids second HTTP request.
    let cached = fetch_movie_details_cached_with_base(&db, &http, &base, "k", 129, false)
        .await
        .expect("cached")
        .expect("some");
    assert_eq!(cached, movie);
    assert_eq!(hits.load(Ordering::SeqCst), 1);

    // Non-200 returns None.
    assert_eq!(
        fetch_movie_details_cached_with_base(&db, &http, &base, "k", 404, false)
            .await
            .expect("not found"),
        None
    );

    server.abort();
}

#[tokio::test]
async fn fetch_tv_details_and_season_parse_valid_and_partial_payloads() {
    let (_dir, db) = open_temp_db();
    let http = reqwest::Client::new();

    let app = Router::new()
        .route(
            "/3/tv/:id",
            get(|Path(id): Path<i64>| async move {
                if id == 209867 {
                    (
                        StatusCode::OK,
                        Json(json!({
                            "name": "葬送的芙莉莲",
                            "original_name": "葬送のフリーレン",
                            "status": "Ended",
                            "first_air_date": "2023-09-29",
                            "overview": "勇者一行之后的故事",
                            "poster_path": "/frieren.jpg",
                            "backdrop_path": "/bg.jpg",
                            "number_of_seasons": 1,
                            "number_of_episodes": 28,
                            "genres": [{ "id": 16 }, { "id": 18 }],
                            "origin_country": ["JP", 123],
                            "seasons": [
                                { "season_number": 1, "name": "Season 1", "episode_count": 28, "air_date": "2023-09-29", "poster_path": "/s1.jpg" },
                                { "name": "Missing Season Number" }
                            ]
                        })),
                    )
                } else {
                    (StatusCode::NOT_FOUND, Json(json!({})))
                }
            }),
        )
        .route(
            "/3/tv/:id/season/:sn",
            get(|Path((_id, sn)): Path<(i64, u32)>| async move {
                if sn == 1 {
                    (
                        StatusCode::OK,
                        Json(json!({
                            "episodes": [
                                { "episode_number": 1, "name": "冒险的终点", "air_date": "2023-09-29" },
                                { "name": "missing-episode-number" },
                                { "episode_number": 2 }
                            ]
                        })),
                    )
                } else {
                    (StatusCode::OK, Json(json!({})))
                }
            }),
        );
    let (base, server) = spawn_mock_server(app).await;

    let tv = fetch_tv_details_cached_with_base(&db, &http, &base, "k", 209867, false)
        .await
        .expect("tv")
        .expect("some");
    assert_eq!(
        tv,
        TmdbTvSummary {
            id: 209867,
            name: "葬送的芙莉莲".to_string(),
            original_name: "葬送のフリーレン".to_string(),
            status: "Ended".to_string(),
            first_air_date: "2023-09-29".to_string(),
            overview: "勇者一行之后的故事".to_string(),
            poster_path: "/frieren.jpg".to_string(),
            backdrop_path: "/bg.jpg".to_string(),
            number_of_seasons: 1,
            number_of_episodes: 28,
            seasons: vec![TmdbSeasonBrief {
                season_number: 1,
                name: "Season 1".to_string(),
                episode_count: 28,
                air_date: "2023-09-29".to_string(),
                poster_path: "/s1.jpg".to_string(),
            }],
            genre_ids: vec![16, 18],
            origin_countries: vec!["JP".to_string()],
        }
    );

    let season1 = fetch_tv_season_cached_with_base(
        &db,
        &http,
        TmdbSeasonFetchParams {
            api_base: &base,
            api_key: "k",
            tmdb_id: 209867,
            season_number: 1,
            ended: true,
            force_refresh: false,
        },
    )
    .await
    .expect("season 1")
    .expect("some");
    assert_eq!(
        season1,
        vec![
            TmdbEpisodeInfo {
                episode_number: 1,
                name: "冒险的终点".to_string(),
                air_date: "2023-09-29".to_string(),
            },
            TmdbEpisodeInfo {
                episode_number: 2,
                name: String::new(),
                air_date: String::new(),
            },
        ]
    );

    // Missing episodes array returns empty Vec wrapped in Some.
    let season2 = fetch_tv_season_cached_with_base(
        &db,
        &http,
        TmdbSeasonFetchParams {
            api_base: &base,
            api_key: "k",
            tmdb_id: 209867,
            season_number: 2,
            ended: false,
            force_refresh: false,
        },
    )
    .await
    .expect("season 2")
    .expect("some");
    assert!(season2.is_empty());

    server.abort();
}

#[tokio::test]
async fn fetch_episode_groups_and_detail_filter_and_sort() {
    let (_dir, db) = open_temp_db();
    let http = reqwest::Client::new();

    let app = Router::new()
        .route(
            "/3/tv/:id/episode_groups",
            get(|| async {
                Json(json!({
                    "results": [
                        { "id": "   ", "name": "Blank ID" },
                        { "id": "eg-1", "name": "Broadcast", "type": 6, "group_count": 2, "episode_count": 24, "description": "Original order" }
                    ]
                }))
            }),
        )
        .route(
            "/3/tv/episode_group/:gid",
            get(|| async {
                Json(json!({
                    "name": "Broadcast",
                    "type": 6,
                    "groups": [
                        {
                            "order": 2,
                            "name": "Cour 2",
                            "episodes": [
                                { "order": 1, "name": "Ep B", "air_date": "2024-01-12" },
                                { "order": 0, "name": "Ep A", "air_date": "2024-01-05" }
                            ]
                        },
                        {
                            "order": 1,
                            "name": "Cour 1",
                            "episodes": [
                                { "name": "Fallback Order Ep" }
                            ]
                        }
                    ]
                }))
            }),
        );
    let (base, server) = spawn_mock_server(app).await;

    assert!(
        fetch_tv_episode_groups_cached_with_base(&db, &http, &base, "k", 0, false)
            .await
            .expect("ok")
            .is_empty()
    );
    assert_eq!(
        fetch_episode_group_detail_cached_with_base(&db, &http, &base, "k", "   ", false, false)
            .await
            .expect("ok"),
        None
    );

    let list = fetch_tv_episode_groups_cached_with_base(&db, &http, &base, "k", 10, false)
        .await
        .expect("list");
    assert_eq!(
        list,
        vec![TmdbEpisodeGroupBrief {
            id: "eg-1".to_string(),
            name: "Broadcast".to_string(),
            group_type: 6,
            group_count: 2,
            episode_count: 24,
            description: "Original order".to_string(),
        }]
    );

    let detail =
        fetch_episode_group_detail_cached_with_base(&db, &http, &base, "k", " eg-1 ", true, false)
            .await
            .expect("detail")
            .expect("some");
    assert_eq!(
        detail,
        TmdbEpisodeGroupDetail {
            id: "eg-1".to_string(),
            name: "Broadcast".to_string(),
            group_type: 6,
            groups: vec![
                TmdbEpisodeGroupSeason {
                    order: 1,
                    name: "Cour 1".to_string(),
                    episodes: vec![TmdbEpisodeInfo {
                        episode_number: 1,
                        name: "Fallback Order Ep".to_string(),
                        air_date: String::new(),
                    }],
                },
                TmdbEpisodeGroupSeason {
                    order: 2,
                    name: "Cour 2".to_string(),
                    episodes: vec![
                        TmdbEpisodeInfo {
                            episode_number: 1,
                            name: "Ep A".to_string(),
                            air_date: "2024-01-05".to_string(),
                        },
                        TmdbEpisodeInfo {
                            episode_number: 2,
                            name: "Ep B".to_string(),
                            air_date: "2024-01-12".to_string(),
                        },
                    ],
                },
            ],
        }
    );

    server.abort();
}

#[tokio::test]
async fn tmdb_rejects_path_injection_handles_u64_overflow_and_does_not_cache_transient_errors() {
    let (_dir, db) = open_temp_db();
    let http = reqwest::Client::new();
    let search_hits = Arc::new(AtomicUsize::new(0));
    let search_hits_srv = Arc::clone(&search_hits);
    let eg_hits = Arc::new(AtomicUsize::new(0));
    let eg_hits_srv = Arc::clone(&eg_hits);

    let app = Router::new()
        .route(
            "/3/search/tv",
            get(move || {
                let hits = Arc::clone(&search_hits_srv);
                async move {
                    let n = hits.fetch_add(1, Ordering::SeqCst) + 1;
                    if n == 1 {
                        (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({})))
                    } else {
                        (StatusCode::OK, Json(json!({ "results": [{ "id": 999 }] })))
                    }
                }
            }),
        )
        .route(
            "/3/tv/episode_group/:gid",
            get(move || {
                let hits = Arc::clone(&eg_hits_srv);
                async move {
                    hits.fetch_add(1, Ordering::SeqCst);
                    Json(json!({
                        "name": "OverflowTest",
                        "type": 9_999_999_999u64,
                        "groups": [{
                            "order": 9_999_999_999u64,
                            "name": "G",
                            "episodes": [{ "order": 4_294_967_295u64, "name": "MaxEp" }]
                        }]
                    }))
                }
            }),
        );
    let (base, server) = spawn_mock_server(app).await;

    // Path traversal / query injection in group_id must be rejected without HTTP calls.
    for bad_gid in ["../account", "eg1?api_key=x", "eg1#frag", "eg 1"] {
        assert_eq!(
            fetch_episode_group_detail_cached_with_base(
                &db, &http, &base, "k", bad_gid, false, false
            )
            .await
            .expect("ok"),
            None
        );
    }
    assert_eq!(eg_hits.load(Ordering::SeqCst), 0);

    // Oversized u64 values in episode group response must not wrap or panic.
    let detail = fetch_episode_group_detail_cached_with_base(
        &db, &http, &base, "k", "eg_ok-1", false, false,
    )
    .await
    .expect("ok")
    .expect("detail");
    assert_eq!(detail.group_type, 0);
    assert_eq!(detail.groups[0].order, 0);
    assert_eq!(detail.groups[0].episodes[0].episode_number, u32::MAX);

    // Transient HTTP 500 on TMDB search must not be negative-cached.
    assert_eq!(
        search_tv_cached_with_base(&db, &http, &base, "k", "TransientShow", None, false)
            .await
            .expect("ok"),
        None
    );
    assert_eq!(
        search_tv_cached_with_base(&db, &http, &base, "k", "TransientShow", None, false)
            .await
            .expect("ok"),
        Some(999)
    );
    assert_eq!(search_hits.load(Ordering::SeqCst), 2);

    server.abort();
}

#[tokio::test]
async fn tmdb_hardening_rejects_control_char_keys_oversized_payloads_and_bounds_miss_ttl() {
    use super::client::{SEARCH_MISS_TTL_SECS, SEARCH_TTL_SECS, TMDB_MAX_RESPONSE_BYTES};
    use chrono::Utc;

    let (_dir, db) = open_temp_db();
    let http = reqwest::Client::new();
    let hits = Arc::new(AtomicUsize::new(0));
    let hits_srv = Arc::clone(&hits);

    let app = Router::new().route(
        "/3/search/tv",
        get(move |Query(q): Query<HashMap<String, String>>| {
            let hits = Arc::clone(&hits_srv);
            async move {
                hits.fetch_add(1, Ordering::SeqCst);
                match q.get("query").map(String::as_str) {
                    Some("OversizedShow") => (
                        StatusCode::OK,
                        format!(
                            "{{\"results\":[{{\"id\":1,\"name\":\"{}\"}}]}}",
                            "a".repeat(TMDB_MAX_RESPONSE_BYTES + 1024)
                        ),
                    ),
                    Some("MissShow") => (StatusCode::OK, json!({ "results": [] }).to_string()),
                    _ => (
                        StatusCode::OK,
                        json!({ "results": [{ "id": 555 }] }).to_string(),
                    ),
                }
            }
        }),
    );
    let (base, server) = spawn_mock_server(app).await;

    // API keys containing control characters must be rejected before issuing HTTP requests.
    assert!(
        tmdb_get_json_with_base(&http, &base, "bad\r\nkey", "/3/search/tv", &[])
            .await
            .is_none()
    );
    assert_eq!(hits.load(Ordering::SeqCst), 0);

    // Oversized group_id (> 128 bytes) must be rejected without HTTP calls.
    let huge_gid = "g".repeat(129);
    assert_eq!(
        fetch_episode_group_detail_cached_with_base(
            &db, &http, &base, "k", &huge_gid, false, false
        )
        .await
        .expect("ok"),
        None
    );

    // Oversized JSON response (> TMDB_MAX_RESPONSE_BYTES) must degrade cleanly to None.
    assert_eq!(
        search_tv_cached_with_base(&db, &http, &base, "k", "OversizedShow", None, false)
            .await
            .expect("ok"),
        None
    );

    // Negative search miss must be cached with SEARCH_MISS_TTL_SECS (< SEARCH_TTL_SECS).
    assert_eq!(
        search_tv_cached_with_base(&db, &http, &base, "k", "MissShow", None, false)
            .await
            .expect("ok"),
        None
    );
    let now = Utc::now().timestamp();
    let miss_rec = db
        .get_media_meta_cache("tmdb:search:tv:missshow:", now)
        .await
        .expect("db query")
        .expect("miss cache record");
    let miss_ttl = miss_rec.expires_at - miss_rec.fetched_at;
    assert_eq!(miss_ttl, SEARCH_MISS_TTL_SECS);
    assert!(miss_ttl < SEARCH_TTL_SECS);

    server.abort();
}
