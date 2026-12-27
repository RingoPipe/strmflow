use super::super::types::{BangumiEpisodeInfo, BangumiSubjectDetail};
use super::client::{read_cached_json, write_cached_json, BGM_USER_AGENT};
use super::cover::fetch_bangumi_cover_bytes;
use super::search::{
    build_bangumi_search_cache_key, search_anime_cached_with_base,
    search_anime_with_hints_cached_with_base,
};
use super::subject::{
    fetch_subject_and_episodes_cached_with_base, resolve_bangumi_season_subjects_cached_with_base,
};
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
                        { "id": 101, "name": "Frieren", "date": "2020-04-01" },
                        { "id": 202, "name": "Frieren", "date": "2023-09-29" }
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
        cache_key: build_bangumi_search_cache_key("empty_data", "", None),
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

#[tokio::test]
async fn search_anime_prefers_original_title_normalizes_fractions_and_disambiguates_year() {
    let (_dir, db) = open_temp_db();
    let http = reqwest::Client::new();
    let seen_keywords = Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
    let seen_clone = Arc::clone(&seen_keywords);

    let app = Router::new().route(
        "/v0/search/subjects",
        post(move |Json(body): Json<Value>| {
            let seen = Arc::clone(&seen_clone);
            async move {
                let kw = body["keyword"].as_str().unwrap_or("").to_string();
                seen.lock().expect("lock").push(kw.clone());
                if kw == "らんま1/2" {
                    Json(json!({
                        "data": [
                            { "id": 1989, "name": "らんま1/2", "name_cn": "乱马1/2", "date": "1989-04-15", "eps": 161 },
                            { "id": 2024, "name": "らんま1/2", "name_cn": "乱马1/2", "date": "2024-10-05", "eps": 12 }
                        ]
                    }))
                } else {
                    Json(json!({
                        "data": [
                            { "id": 9999, "name": "Unrelated Show", "name_cn": "完全无关的番剧", "date": "2024-10-01", "eps": 12 }
                        ]
                    }))
                }
            }
        }),
    );
    let (base, server) = spawn_mock_server(app).await;

    let picked = search_anime_with_hints_cached_with_base(
        &db,
        &http,
        &base,
        "乱马½ (2024)",
        "らんま½",
        Some(2024),
        false,
    )
    .await
    .expect("search");
    assert_eq!(picked, Some(2024));
    // Strong match on original title short-circuits without querying the fallback Chinese keyword.
    assert_eq!(
        *seen_keywords.lock().expect("lock"),
        vec!["らんま1/2".to_string()]
    );

    // Unrelated low-similarity candidates must be rejected rather than picked blindly.
    let rejected = search_anime_with_hints_cached_with_base(
        &db,
        &http,
        &base,
        "某个冷门新番",
        "",
        Some(2024),
        false,
    )
    .await
    .expect("reject unrelated");
    assert_eq!(rejected, None);

    server.abort();
}

#[tokio::test]
async fn resolve_bangumi_season_subjects_follows_sequel_chain_and_skips_ova() {
    let (_dir, db) = open_temp_db();
    let http = reqwest::Client::new();

    let app = Router::new()
        .route(
            "/v0/subjects/:id/relations",
            get(|Path(id): Path<i64>| async move {
                match id {
                    100 => Json(json!([
                        { "id": 150, "type": 2, "relation": "续集", "name": "Test OVA", "name_cn": "测试 OVA" },
                        { "id": 200, "type": 2, "relation": "续集", "name": "Test Season 2", "name_cn": "测试 第二季" }
                    ])),
                    200 => Json(json!([
                        { "id": 300, "type": 2, "relation": "续集", "name": "SPY Season 3", "name_cn": "间谍 第三季" }
                    ])),
                    _ => Json(json!([])),
                }
            }),
        )
        .route(
            "/v0/subjects/:id",
            get(|Path(id): Path<i64>| async move {
                match id {
                    200 => (
                        StatusCode::OK,
                        Json(json!({ "name": "Test Season 2", "date": "2025-04-01", "eps": 12 })),
                    ),
                    300 => (
                        StatusCode::OK,
                        Json(json!({ "name": "SPY Season 3", "date": "2026-01-01", "eps": 12 })),
                    ),
                    _ => (StatusCode::NOT_FOUND, Json(json!({}))),
                }
            }),
        )
        .route(
            "/v0/episodes",
            get(|Query(q): Query<HashMap<String, String>>| async move {
                let sid = q.get("subject_id").map(String::as_str).unwrap_or("");
                Json(json!({
                    "data": [
                        { "ep": 1, "sort": 1, "name": format!("S-{} E1", sid), "airdate": "2025-04-01" }
                    ]
                }))
            }),
        );
    let (base, server) = spawn_mock_server(app).await;

    let root = BangumiSubjectDetail {
        id: 100,
        name: "Test Season 1".to_string(),
        total_episodes: 12,
        ..Default::default()
    };
    let map =
        resolve_bangumi_season_subjects_cached_with_base(&db, &http, &base, root, 4, false).await;
    assert_eq!(map.keys().copied().collect::<Vec<_>>(), vec![1, 2, 3]);
    assert_eq!(map[&2].id, 200);
    assert_eq!(map[&3].id, 300);

    server.abort();
}

#[tokio::test]
async fn fetch_subject_prefers_main_eps_over_total_episodes_with_op_ed() {
    let (_dir, db) = open_temp_db();
    let http = reqwest::Client::new();

    let app = Router::new()
        .route(
            "/v0/subjects/:id",
            get(|Path(id): Path<i64>| async move {
                match id {
                    537738 => (
                        StatusCode::OK,
                        Json(json!({
                            "name": "とある暗部の少女共棲",
                            "name_cn": "某暗部的少女共栖",
                            "date": "2026-10-09",
                            "eps": 11,
                            "total_episodes": 13
                        })),
                    ),
                    537739 => (
                        StatusCode::OK,
                        Json(json!({
                            "name": "Long Running",
                            "name_cn": "长篇连载",
                            "date": "2026-01-01",
                            "eps": 0,
                            "total_episodes": 15
                        })),
                    ),
                    _ => (StatusCode::NOT_FOUND, Json(json!({}))),
                }
            }),
        )
        .route(
            "/v0/episodes",
            get(|Query(q): Query<HashMap<String, String>>| async move {
                let sid = q.get("subject_id").map(String::as_str).unwrap_or("");
                let count = if sid == "537738" { 11 } else { 12 };
                let data: Vec<Value> = (1..=count)
                    .map(|ep| {
                        json!({
                            "ep": ep,
                            "sort": ep,
                            "name": format!("Ep {}", ep),
                            "airdate": "2026-10-09"
                        })
                    })
                    .collect();
                Json(json!({ "total": count, "data": data }))
            }),
        );
    let (base, server) = spawn_mock_server(app).await;

    let item = fetch_subject_and_episodes_cached_with_base(&db, &http, &base, 537738, false)
        .await
        .expect("fetch 537738")
        .expect("some 537738");
    assert_eq!(item.total_episodes, 11);
    assert_eq!(item.episodes.len(), 11);

    let long_running =
        fetch_subject_and_episodes_cached_with_base(&db, &http, &base, 537739, false)
            .await
            .expect("fetch 537739")
            .expect("some 537739");
    assert_eq!(long_running.total_episodes, 12);
    assert_eq!(long_running.episodes.len(), 12);

    server.abort();
}

#[tokio::test]
async fn bangumi_hardening_rejects_oversized_payloads_unsafe_posters_and_symbol_queries() {
    use super::client::BGM_MAX_RESPONSE_BYTES;
    use super::search::normalize_search_keyword;

    assert_eq!(
        normalize_search_keyword("葬送的芙莉莲 [2023]"),
        "葬送的芙莉莲"
    );
    assert_eq!(normalize_search_keyword("(2024)"), "(2024)");
    assert_eq!(normalize_search_keyword("[2024]"), "[2024]");

    let (_dir, db) = open_temp_db();
    let http = reqwest::Client::new();
    let hits = Arc::new(AtomicUsize::new(0));
    let hits_srv = Arc::clone(&hits);

    let app = Router::new()
        .route(
            "/v0/search/subjects",
            post(move || {
                let hits = Arc::clone(&hits_srv);
                async move {
                    hits.fetch_add(1, Ordering::SeqCst);
                    format!(
                        "{{\"data\":[{{\"id\":1,\"name\":\"{}\"}}]}}",
                        "x".repeat(BGM_MAX_RESPONSE_BYTES + 1024)
                    )
                }
            }),
        )
        .route(
            "/v0/subjects/:id",
            get(|Path(id): Path<i64>| async move {
                if id == 700 {
                    Json(json!({
                        "name": "CredPoster",
                        "images": { "large": "https://user:secret@lain.bgm.tv/pic.jpg" }
                    }))
                } else {
                    Json(json!({
                        "name": "CtrlPoster",
                        "images": { "large": "https://lain.bgm.tv/pic.jpg\r\nX-Inject: 1" }
                    }))
                }
            }),
        )
        .route(
            "/v0/episodes",
            get(|| async { Json(json!({ "data": [] })) }),
        );
    let (base, server) = spawn_mock_server(app).await;

    // Pure punctuation query must short-circuit without hitting upstream.
    assert_eq!(
        search_anime_cached_with_base(&db, &http, &base, "！？：【】", None, false)
            .await
            .expect("ok"),
        None
    );
    assert_eq!(hits.load(Ordering::SeqCst), 0);

    // Oversized search response (> BGM_MAX_RESPONSE_BYTES) must degrade cleanly to None.
    assert_eq!(
        search_anime_cached_with_base(&db, &http, &base, "OversizedAnime", None, false)
            .await
            .expect("ok"),
        None
    );
    assert_eq!(hits.load(Ordering::SeqCst), 1);

    // Embedded credentials and control chars in Bangumi poster URLs must be stripped.
    let d700 = fetch_subject_and_episodes_cached_with_base(&db, &http, &base, 700, false)
        .await
        .expect("ok")
        .expect("detail 700");
    assert!(d700.poster_url.is_empty());

    let d701 = fetch_subject_and_episodes_cached_with_base(&db, &http, &base, 701, false)
        .await
        .expect("ok")
        .expect("detail 701");
    assert!(d701.poster_url.is_empty());

    server.abort();
}
