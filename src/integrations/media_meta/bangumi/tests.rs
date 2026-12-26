use super::super::types::{BangumiEpisodeInfo, BangumiSubjectDetail};
use super::client::{read_cached_json, write_cached_json, BGM_USER_AGENT};
use super::cover::fetch_bangumi_cover_bytes;
use super::search::search_anime_cached_with_base;
use super::subject::fetch_subject_and_episodes_cached_with_base;
use crate::db::Database;
use crate::integrations::IntegrationDispatcher;
use crate::models::MediaMetaCacheRecord;
use axum::extract::{Path, Query};
use axum::http::{HeaderMap, StatusCode};
use axum::routing::{get, post};
use axum::{Json, Router};
use chrono::Utc;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use tempfile::TempDir;

fn open_temp_db() -> (TempDir, Database) {
    let dir = TempDir::new().expect("temp dir");
    let db = Database::open(&dir.path().join("media_meta_bgm.db")).expect("open test db");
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

#[tokio::test]
async fn search_anime_blank_title_short_circuits() {
    let (_dir, db) = open_temp_db();
    let http = reqwest::Client::new();
    let res = search_anime_cached_with_base(&db, &http, "http://127.0.0.1:1", "   ", None, false)
        .await
        .expect("ok");
    assert_eq!(res, None);
}

#[tokio::test]
async fn search_anime_matches_year_falls_back_to_first_and_caches() {
    let (_dir, db) = open_temp_db();
    let http = reqwest::Client::new();
    let hits = Arc::new(AtomicUsize::new(0));
    let hits_clone = Arc::clone(&hits);

    let app = Router::new().route(
        "/v0/search/subjects",
        post(move |headers: HeaderMap, Json(body): Json<Value>| {
            let hits = Arc::clone(&hits_clone);
            async move {
                hits.fetch_add(1, Ordering::SeqCst);
                assert_eq!(
                    headers.get("user-agent").and_then(|v| v.to_str().ok()),
                    Some(BGM_USER_AGENT)
                );
                assert_eq!(body["filter"]["type"], json!([2]));
                Json(json!({
                    "data": [
                        { "id": 101, "date": "2020-04-01" },
                        { "id": 202, "date": "2023-09-29" }
                    ]
                }))
            }
        }),
    );
    let (base, server) = spawn_mock_server(app).await;

    let matched = search_anime_cached_with_base(&db, &http, &base, " Frieren ", Some(2023), false)
        .await
        .expect("search");
    assert_eq!(matched, Some(202));
    assert_eq!(hits.load(Ordering::SeqCst), 1);

    // Cache hit avoids a second HTTP request.
    let cached = search_anime_cached_with_base(&db, &http, &base, "frieren", Some(2023), false)
        .await
        .expect("cached");
    assert_eq!(cached, Some(202));
    assert_eq!(hits.load(Ordering::SeqCst), 1);

    // Force refresh bypasses the cache.
    let refreshed = search_anime_cached_with_base(&db, &http, &base, "frieren", Some(2023), true)
        .await
        .expect("refresh");
    assert_eq!(refreshed, Some(202));
    assert_eq!(hits.load(Ordering::SeqCst), 2);

    // Non-matching year falls back to the first candidate.
    let fallback = search_anime_cached_with_base(&db, &http, &base, "Frieren", Some(1999), false)
        .await
        .expect("fallback");
    assert_eq!(fallback, Some(101));

    server.abort();
}

#[tokio::test]
async fn search_anime_handles_empty_malformed_and_error_responses() {
    let (_dir, db) = open_temp_db();
    let http = reqwest::Client::new();

    let app = Router::new().route(
        "/v0/search/subjects",
        post(|Json(body): Json<Value>| async move {
            match body["keyword"].as_str().unwrap_or("") {
                "status_500" => (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "upstream error".to_string(),
                ),
                "bad_json" => (StatusCode::OK, "{not-valid-json".to_string()),
                "empty_data" => (StatusCode::OK, json!({ "data": [] }).to_string()),
                "non_array" => (StatusCode::OK, json!({ "data": "unexpected" }).to_string()),
                _ => (StatusCode::OK, json!({}).to_string()),
            }
        }),
    );
    let (base, server) = spawn_mock_server(app).await;

    for kw in [
        "status_500",
        "bad_json",
        "empty_data",
        "non_array",
        "missing",
    ] {
        let res = search_anime_cached_with_base(&db, &http, &base, kw, None, true)
            .await
            .expect("handled gracefully");
        assert_eq!(res, None, "keyword {kw} should resolve to None");
    }

    // Corrupt cached JSON falls back to network lookup cleanly.
    let now = Utc::now().timestamp();
    db.upsert_media_meta_cache(MediaMetaCacheRecord {
        cache_key: "bgm:search:empty_data:".to_string(),
        provider: "bangumi".to_string(),
        payload_json: "{corrupt".to_string(),
        fetched_at: now,
        expires_at: now + 3600,
    })
    .await
    .expect("seed corrupt cache");
    let recovered = search_anime_cached_with_base(&db, &http, &base, "empty_data", None, false)
        .await
        .expect("recovered");
    assert_eq!(recovered, None);

    server.abort();
}

#[tokio::test]
async fn fetch_subject_parses_fallbacks_and_sorts_episodes() {
    let (_dir, db) = open_temp_db();
    let http = reqwest::Client::new();
    let subj_hits = Arc::new(AtomicUsize::new(0));
    let subj_hits_clone = Arc::clone(&subj_hits);

    let app = Router::new()
        .route(
            "/v0/subjects/:id",
            get(move |Path(id): Path<i64>| {
                let hits = Arc::clone(&subj_hits_clone);
                async move {
                    hits.fetch_add(1, Ordering::SeqCst);
                    match id {
                        42 => (
                            StatusCode::OK,
                            Json(json!({
                                "name": "Sousou no Frieren",
                                "name_cn": "葬送的芙莉莲",
                                "date": "2023-09-29",
                                "eps": 2,
                                "images": {
                                    "common": "  https://lain.bgm.tv/pic/cover/c/42.jpg  "
                                }
                            })),
                        ),
                        43 => (
                            StatusCode::OK,
                            Json(json!({
                                "name": "Bad Poster",
                                "images": { "large": "javascript:alert(1)" }
                            })),
                        ),
                        _ => (StatusCode::NOT_FOUND, Json(json!({}))),
                    }
                }
            }),
        )
        .route(
            "/v0/episodes",
            get(|Query(q): Query<HashMap<String, String>>| async move {
                let sid = q.get("subject_id").map(String::as_str).unwrap_or("");
                if sid == "42" {
                    (
                        StatusCode::OK,
                        Json(json!({
                            "data": [
                                { "ep": 3, "name_cn": "   ", "name": "Ep Three", "airdate": "2023-10-13" },
                                { "sort": 1, "name_cn": "第一话", "name": "Ep One", "airdate": "2023-09-29" },
                                { "name": "Fallback Index Ep" }
                            ]
                        })),
                    )
                } else {
                    (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({})))
                }
            }),
        );
    let (base, server) = spawn_mock_server(app).await;

    assert_eq!(
        fetch_subject_and_episodes_cached_with_base(&db, &http, &base, 0, false)
            .await
            .expect("zero id"),
        None
    );

    let detail = fetch_subject_and_episodes_cached_with_base(&db, &http, &base, 42, false)
        .await
        .expect("fetch")
        .expect("some detail");
    assert_eq!(detail.id, 42);
    assert_eq!(detail.name, "Sousou no Frieren");
    assert_eq!(detail.name_cn, "葬送的芙莉莲");
    assert_eq!(detail.poster_url, "https://lain.bgm.tv/pic/cover/c/42.jpg");
    // total_episodes must be at least episodes.len() (3 > eps: 2).
    assert_eq!(detail.total_episodes, 3);
    assert_eq!(
        detail.episodes,
        vec![
            BangumiEpisodeInfo {
                sort: 1,
                ep: 1,
                name: "第一话".to_string(),
                airdate: "2023-09-29".to_string(),
            },
            BangumiEpisodeInfo {
                sort: 3,
                ep: 3,
                name: "Ep Three".to_string(),
                airdate: "2023-10-13".to_string(),
            },
            BangumiEpisodeInfo {
                sort: 3,
                ep: 3,
                name: "Fallback Index Ep".to_string(),
                airdate: String::new(),
            },
        ]
    );

    // Second call hits cache without another HTTP request.
    let cached = fetch_subject_and_episodes_cached_with_base(&db, &http, &base, 42, false)
        .await
        .expect("cached")
        .expect("some");
    assert_eq!(cached, detail);
    assert_eq!(subj_hits.load(Ordering::SeqCst), 1);

    // Non-http(s) poster URL is stripped and episode endpoint failure degrades to empty list.
    let detail43 = fetch_subject_and_episodes_cached_with_base(&db, &http, &base, 43, false)
        .await
        .expect("fetch 43")
        .expect("some 43");
    assert!(detail43.poster_url.is_empty());
    assert!(detail43.episodes.is_empty());
    assert_eq!(detail43.total_episodes, 0);

    // Missing subject returns None.
    assert_eq!(
        fetch_subject_and_episodes_cached_with_base(&db, &http, &base, 999, false)
            .await
            .expect("missing"),
        None
    );

    server.abort();
}

#[tokio::test]
async fn bangumi_cover_bytes_handles_invalid_id_cache_hit_and_empty_poster() {
    let (_dir, db) = open_temp_db();
    let http = reqwest::Client::new();
    let dispatcher = IntegrationDispatcher::new().expect("dispatcher");

    assert!(fetch_bangumi_cover_bytes(&dispatcher, &db, &http, 0)
        .await
        .is_none());
    assert!(fetch_bangumi_cover_bytes(&dispatcher, &db, &http, -5)
        .await
        .is_none());

    // Pre-seeded poster_cache hit returns immediately without network or DB.
    dispatcher
        .poster_cache
        .lock()
        .insert("bgm_cover|77".to_string(), vec![1, 2, 3], "image/jpeg");
    let hit = fetch_bangumi_cover_bytes(&dispatcher, &db, &http, 77)
        .await
        .expect("cached cover");
    assert_eq!(hit, (vec![1, 2, 3], "image/jpeg"));

    // Cached subject with blank poster_url returns None.
    let empty_poster_detail = BangumiSubjectDetail {
        id: 88,
        name: "No Cover".to_string(),
        poster_url: "   ".to_string(),
        ..Default::default()
    };
    write_cached_json(
        &db,
        "bgm:subject:88".to_string(),
        &empty_poster_detail,
        3600,
    )
    .await;
    assert_eq!(
        read_cached_json::<BangumiSubjectDetail>(&db, "bgm:subject:88", false)
            .await
            .expect("read cache"),
        Some(empty_poster_detail)
    );
    assert!(fetch_bangumi_cover_bytes(&dispatcher, &db, &http, 88)
        .await
        .is_none());
}
