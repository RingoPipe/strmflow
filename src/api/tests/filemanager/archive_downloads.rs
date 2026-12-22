use super::super::*;
use crate::api::test_support::*;
use crate::api::*;
use crate::models::*;
use axum::body::Body;
use axum::http::{header, Request, StatusCode};
use serde_json::json;
use std::sync::Arc;

#[tokio::test]
async fn test_archive_token_store_prunes_expired_and_evicts_oldest() {
    let tmp = tempfile::tempdir().unwrap();
    let data_dir = tmp.path().join("data");
    let media_dir = tmp.path().join("media");
    std::fs::create_dir_all(&data_dir).unwrap();
    std::fs::create_dir_all(&media_dir).unwrap();
    let sample_file = media_dir.join("clip.txt");
    std::fs::write(&sample_file, b"payload").unwrap();

    let mut cfg = AppConfig::default();
    cfg.logging.log_save_enabled = false;
    cfg.file_manager_roots.push(FileManagerRoot {
        id: "r-token".into(),
        name: "Media".into(),
        path: media_dir.to_string_lossy().to_string(),
    });
    let mut state = build_test_api_state(&data_dir, &cfg);
    state.coord.allowed_local_roots = vec![media_dir.clone()];

    let plan = Arc::new(
        crate::filemanager::prepare_archive_plan(
            &state.coord,
            &crate::filemanager::FmDownloadArchiveReq {
                medium: "local".into(),
                drive_id: String::new(),
                item_ids: vec![sample_file.to_string_lossy().to_string()],
                format: "zip".into(),
                archive_name: Some("pack".into()),
            },
        )
        .await
        .expect("prepare plan"),
    );

    let store = ArchiveTokenStore::new(Duration::from_secs(10), 2);
    let t0 = Instant::now();
    store.insert_at("tok-1".into(), Arc::clone(&plan), t0);
    store.insert_at("tok-2".into(), Arc::clone(&plan), t0);
    assert_eq!(store.len(), 2);

    // Inserting at capacity with identical Instant deterministically evicts tok-1 via seq.
    store.insert_at("tok-3".into(), Arc::clone(&plan), t0);
    assert_eq!(store.len(), 2);
    assert!(store.get_at("tok-1", t0).is_none());
    assert!(store.get_at("tok-2", t0).is_some());
    assert!(store.get_at("tok-3", t0).is_some());

    // After TTL elapses, expired entries are pruned before capacity eviction.
    let t_expired = t0 + Duration::from_secs(11);
    assert!(store.get_at("tok-2", t_expired).is_none());
    assert_eq!(store.len(), 0);

    // Capacity 0 clamps to 1 so inserts remain bounded and functional.
    let clamped = ArchiveTokenStore::new(Duration::from_secs(10), 0);
    clamped.insert_at("a".into(), Arc::clone(&plan), t0);
    clamped.insert_at("b".into(), Arc::clone(&plan), t0);
    assert_eq!(clamped.len(), 1);
    assert!(clamped.get_at("a", t0).is_none());
    assert!(clamped.get_at("b", t0).is_some());
}

#[test]
fn test_fm_err_maps_timeout_unavailable_and_access_denied() {
    let (code_denied, body_denied) = fm_err(format!(
        "{}越界路径",
        crate::filemanager::ACCESS_DENIED_PREFIX
    ));
    assert_eq!(code_denied, StatusCode::FORBIDDEN);
    assert!(body_denied
        .0
        .get("error")
        .and_then(|v| v.as_str())
        .is_some_and(crate::filemanager::is_access_denied_error));

    let (code_timeout, body_timeout) = fm_err(format!(
        "{}本地目录浏览超时",
        crate::filemanager::BLOCKING_FS_TIMEOUT_PREFIX
    ));
    assert_eq!(code_timeout, StatusCode::GATEWAY_TIMEOUT);
    assert!(body_timeout
        .0
        .get("error")
        .and_then(|v| v.as_str())
        .is_some_and(crate::filemanager::is_blocking_fs_timeout_error));

    let (code_unavail, body_unavail) = fm_err(format!(
        "{}队列繁忙",
        crate::filemanager::BLOCKING_FS_UNAVAILABLE_PREFIX
    ));
    assert_eq!(code_unavail, StatusCode::SERVICE_UNAVAILABLE);
    assert!(body_unavail
        .0
        .get("error")
        .and_then(|v| v.as_str())
        .is_some_and(crate::filemanager::is_blocking_fs_unavailable_error));

    let (code_bad, _) = fm_err("普通参数错误");
    assert_eq!(code_bad, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn test_fm_routes_share_blocking_fs_semaphore_and_keep_sqlite_responsive() {
    use tower::ServiceExt;

    let tmp = tempfile::tempdir().unwrap();
    let data_dir = tmp.path().join("data");
    let media_dir = tmp.path().join("media");
    let outside_dir = tmp.path().join("outside");
    std::fs::create_dir_all(&data_dir).unwrap();
    std::fs::create_dir_all(&media_dir).unwrap();
    std::fs::create_dir_all(&outside_dir).unwrap();
    std::fs::write(media_dir.join("movie.mkv"), b"data").unwrap();

    let mut cfg = AppConfig::default();
    cfg.auth.enabled = false;
    cfg.logging.log_save_enabled = false;
    cfg.file_manager_roots.push(FileManagerRoot {
        id: "r-sem".into(),
        name: "Media".into(),
        path: media_dir.to_string_lossy().to_string(),
    });

    let bounded_sem = Arc::new(tokio::sync::Semaphore::new(1));
    let mut state = build_test_api_state(&data_dir, &cfg);
    state.allowed_local_roots = vec![media_dir.clone()];
    state.coord = state
        .coord
        .with_blocking_fs_timeouts(Duration::from_millis(80), Duration::from_millis(160));
    state.blocking_fs_semaphore = Arc::clone(&bounded_sem);
    let app = build_router(state);

    let media_q = url::form_urlencoded::byte_serialize(media_dir.to_string_lossy().as_bytes())
        .collect::<String>();
    let outside_q = url::form_urlencoded::byte_serialize(outside_dir.to_string_lossy().as_bytes())
        .collect::<String>();

    let held = Arc::clone(&bounded_sem).acquire_owned().await.unwrap();

    // Saturated blocking_fs_semaphore returns 503 while SQLite routes stay responsive.
    let list_sat = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!("/api/fm/list?medium=local&path={}", media_q))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(list_sat.status(), StatusCode::SERVICE_UNAVAILABLE);
    let sat_json = read_json_body(list_sat).await;
    assert!(sat_json["error"]
        .as_str()
        .is_some_and(crate::filemanager::is_blocking_fs_unavailable_error));

    let tasks_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/tasks")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(tasks_resp.status(), StatusCode::OK);

    drop(held);

    // Once the permit is released, file manager listing succeeds again.
    let list_ok = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!("/api/fm/list?medium=local&path={}", media_q))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(list_ok.status(), StatusCode::OK);

    // Confinement 403 Forbidden is preserved for both empty and non-empty search queries.
    let search_empty_denied = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!(
                    "/api/fm/search?medium=local&root_path={}&q=",
                    outside_q
                ))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(search_empty_denied.status(), StatusCode::FORBIDDEN);

    let search_kw_denied = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!(
                    "/api/fm/search?medium=local&root_path={}&q=movie",
                    outside_q
                ))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(search_kw_denied.status(), StatusCode::FORBIDDEN);

    // Closed semaphore returns 503 for fm_list_media and fm_add_root as well.
    bounded_sem.close();
    let media_closed = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/fm/media")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(media_closed.status(), StatusCode::SERVICE_UNAVAILABLE);

    let add_root_closed = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/fm/roots")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({ "name": "Closed", "path": media_dir.to_string_lossy() }).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(add_root_closed.status(), StatusCode::SERVICE_UNAVAILABLE);
}

#[tokio::test]
async fn test_archive_download_concurrency_429_and_release() {
    use tower::ServiceExt;

    let tmp = tempfile::tempdir().unwrap();
    let data_dir = tmp.path().join("data");
    let media_dir = tmp.path().join("media");
    std::fs::create_dir_all(&data_dir).unwrap();
    std::fs::create_dir_all(&media_dir).unwrap();

    // Use a 2 MiB payload so the producer fills the bounded channel and waits on backpressure.
    let payload: Vec<u8> = (0..(2 * 1024 * 1024))
        .map(|i| ((i * 73 + 19) % 251) as u8)
        .collect();
    let big_file = media_dir.join("large.bin");
    std::fs::write(&big_file, &payload).unwrap();

    let mut cfg = AppConfig::default();
    cfg.auth.enabled = false;
    cfg.logging.log_save_enabled = false;
    cfg.file_manager_roots.push(FileManagerRoot {
        id: "r-conc".into(),
        name: "Media".into(),
        path: media_dir.to_string_lossy().to_string(),
    });
    let mut state = build_test_api_state(&data_dir, &cfg);
    state.allowed_local_roots = vec![media_dir.clone()];
    let sem = Arc::new(tokio::sync::Semaphore::new(1));
    state.archive_download_semaphore = Arc::clone(&sem);
    let app = build_router(state);

    let prepare = |format: &str| {
        let app = app.clone();
        let path = big_file.to_string_lossy().to_string();
        let fmt = format.to_string();
        async move {
            let resp = app
                .oneshot(
                    Request::builder()
                        .method("POST")
                        .uri("/api/fm/download-archive/prepare")
                        .header("content-type", "application/json")
                        .body(Body::from(
                            json!({
                                "medium": "local",
                                "item_ids": [path],
                                "format": fmt,
                            })
                            .to_string(),
                        ))
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(resp.status(), StatusCode::OK);
            let body = read_json_body(resp).await;
            body["token"].as_str().unwrap().to_string()
        }
    };

    let tok1 = prepare("zip_store").await;
    let tok2 = prepare("zip").await;

    // Start the first stream without draining its body so it holds the single permit.
    let resp1 = app
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri(format!("/api/fm/download-archive/{}", tok1))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp1.status(), StatusCode::OK);
    assert_eq!(sem.available_permits(), 0);

    // HEAD probes do not require a stream permit and do not consume the token.
    let head_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("HEAD")
                .uri(format!("/api/fm/download-archive/{}", tok2))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(head_resp.status(), StatusCode::OK);

    // A second GET while saturated fails fast with 429 and Retry-After without consuming tok2.
    let limited = app
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri(format!("/api/fm/download-archive/{}", tok2))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(limited.status(), StatusCode::TOO_MANY_REQUESTS);
    let retry_after = limited
        .headers()
        .get(header::RETRY_AFTER)
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.parse::<u64>().ok())
        .expect("429 response must include numeric Retry-After header");
    assert!(retry_after >= 1);

    // Dropping the first response cancels its producer and releases the permit.
    drop(resp1);
    let permit_released = tokio::time::timeout(Duration::from_secs(5), async {
        let permit = Arc::clone(&sem).acquire_owned().await.unwrap();
        drop(permit);
    })
    .await;
    assert!(
        permit_released.is_ok(),
        "semaphore permit must be released promptly when active stream drops"
    );

    // Retrying tok2 succeeds because the 429 response did not consume it.
    let resp2 = app
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri(format!("/api/fm/download-archive/{}", tok2))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp2.status(), StatusCode::OK);
    let bytes2 = axum::body::to_bytes(resp2.into_body(), 4 * 1024 * 1024)
        .await
        .unwrap();
    assert!(!bytes2.is_empty());
}

#[tokio::test]
async fn test_archive_token_head_preservation_tar_reuse_and_non_range_single_use() {
    use tower::ServiceExt;

    let tmp = tempfile::tempdir().unwrap();
    let data_dir = tmp.path().join("data");
    let media_dir = tmp.path().join("media");
    std::fs::create_dir_all(&data_dir).unwrap();
    std::fs::create_dir_all(&media_dir).unwrap();

    let sample = media_dir.join("clip.txt");
    std::fs::write(&sample, b"hello-token-lifecycle-payload").unwrap();

    let mut cfg = AppConfig::default();
    cfg.auth.enabled = false;
    cfg.logging.log_save_enabled = false;
    cfg.file_manager_roots.push(FileManagerRoot {
        id: "r-tok".into(),
        name: "Media".into(),
        path: media_dir.to_string_lossy().to_string(),
    });
    let mut state = build_test_api_state(&data_dir, &cfg);
    state.allowed_local_roots = vec![media_dir.clone()];
    let app = build_router(state);

    let prepare = |format: &str| {
        let app = app.clone();
        let path = sample.to_string_lossy().to_string();
        let fmt = format.to_string();
        async move {
            let resp = app
                .oneshot(
                    Request::builder()
                        .method("POST")
                        .uri("/api/fm/download-archive/prepare")
                        .header("content-type", "application/json")
                        .body(Body::from(
                            json!({
                                "medium": "local",
                                "item_ids": [path],
                                "format": fmt,
                            })
                            .to_string(),
                        ))
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(resp.status(), StatusCode::OK);
            read_json_body(resp).await["token"]
                .as_str()
                .unwrap()
                .to_string()
        }
    };

    // Non-range formats allow repeated HEAD probes, succeed once on GET, then return 404.
    for fmt in ["zip", "zip_store", "tar_gz"] {
        let tok = prepare(fmt).await;
        for _ in 0..2 {
            let head = app
                .clone()
                .oneshot(
                    Request::builder()
                        .method("HEAD")
                        .uri(format!("/api/fm/download-archive/{}", tok))
                        .body(Body::empty())
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(
                head.status(),
                StatusCode::OK,
                "HEAD must succeed for {}",
                fmt
            );
        }

        let first_get = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("GET")
                    .uri(format!("/api/fm/download-archive/{}", tok))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(first_get.status(), StatusCode::OK, "first GET for {}", fmt);
        let body = axum::body::to_bytes(first_get.into_body(), 1024 * 1024)
            .await
            .unwrap();
        assert!(!body.is_empty());

        let second_get = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("GET")
                    .uri(format!("/api/fm/download-archive/{}", tok))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(
            second_get.status(),
            StatusCode::NOT_FOUND,
            "second GET must be rejected for single-use format {}",
            fmt
        );
    }

    // TAR tokens remain reusable across HEAD and multiple byte-range GET requests.
    let tar_tok = prepare("tar").await;
    let head = app
        .clone()
        .oneshot(
            Request::builder()
                .method("HEAD")
                .uri(format!("/api/fm/download-archive/{}", tar_tok))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(head.status(), StatusCode::OK);
    let total_len: usize = head
        .headers()
        .get(header::CONTENT_LENGTH)
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.parse().ok())
        .expect("TAR HEAD must return Content-Length");

    let part1 = app
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri(format!("/api/fm/download-archive/{}", tar_tok))
                .header(header::RANGE, "bytes=0-511")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(part1.status(), StatusCode::PARTIAL_CONTENT);
    let b1 = axum::body::to_bytes(part1.into_body(), 1024 * 1024)
        .await
        .unwrap();
    assert_eq!(b1.len(), 512);

    let part2 = app
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri(format!("/api/fm/download-archive/{}", tar_tok))
                .header(header::RANGE, format!("bytes=512-{}", total_len - 1))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(part2.status(), StatusCode::PARTIAL_CONTENT);
    let b2 = axum::body::to_bytes(part2.into_body(), 1024 * 1024)
        .await
        .unwrap();
    assert_eq!(b1.len() + b2.len(), total_len);
}

#[tokio::test]
async fn test_archive_download_shutdown_rejects_503_and_drains_active_producers() {
    use tower::ServiceExt;

    let tmp = tempfile::tempdir().unwrap();
    let data_dir = tmp.path().join("data");
    let media_dir = tmp.path().join("media");
    std::fs::create_dir_all(&data_dir).unwrap();
    std::fs::create_dir_all(&media_dir).unwrap();

    let payload: Vec<u8> = (0..(2 * 1024 * 1024))
        .map(|i| ((i * 53 + 11) % 251) as u8)
        .collect();
    let big_file = media_dir.join("shutdown_test.bin");
    std::fs::write(&big_file, &payload).unwrap();

    let mut cfg = AppConfig::default();
    cfg.auth.enabled = false;
    cfg.logging.log_save_enabled = false;
    cfg.file_manager_roots.push(FileManagerRoot {
        id: "r-sd".into(),
        name: "Media".into(),
        path: media_dir.to_string_lossy().to_string(),
    });
    let (shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
    let mut state = build_test_api_state(&data_dir, &cfg);
    state.coord = state.coord.with_shutdown_rx(shutdown_rx.clone());
    state.shutdown_rx = shutdown_rx;
    state.allowed_local_roots = vec![media_dir.clone()];
    let coord = state.coord.clone();
    let sem = Arc::clone(&state.archive_download_semaphore);
    let app = build_router(state);

    let prep = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/fm/download-archive/prepare")
                .header("content-type", "application/json")
                .body(Body::from(
                    json!({
                        "medium": "local",
                        "item_ids": [big_file.to_string_lossy()],
                        "format": "zip",
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(prep.status(), StatusCode::OK);
    let tok_active = read_json_body(prep).await["token"]
        .as_str()
        .unwrap()
        .to_string();

    let prep2 = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/fm/download-archive/prepare")
                .header("content-type", "application/json")
                .body(Body::from(
                    json!({
                        "medium": "local",
                        "item_ids": [big_file.to_string_lossy()],
                        "format": "tar",
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(prep2.status(), StatusCode::OK);
    let tok_after_shutdown = read_json_body(prep2).await["token"]
        .as_str()
        .unwrap()
        .to_string();

    // Hold the active response body without draining so the producer stays blocked on backpressure.
    let _active_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri(format!("/api/fm/download-archive/{}", tok_active))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(_active_resp.status(), StatusCode::OK);
    assert_eq!(sem.available_permits(), ARCHIVE_DOWNLOAD_CONCURRENCY - 1);

    // Broadcast shutdown and verify new archive downloads fail with 503.
    let _ = shutdown_tx.send(true);
    let rejected = app
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri(format!("/api/fm/download-archive/{}", tok_after_shutdown))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(rejected.status(), StatusCode::SERVICE_UNAVAILABLE);

    // Active producer must stop and drain even while the client has not dropped the response body.
    assert!(
        coord.drain_background_tasks(Duration::from_secs(5)).await,
        "archive producer background tasks must drain within timeout on shutdown"
    );
    assert_eq!(sem.available_permits(), ARCHIVE_DOWNLOAD_CONCURRENCY);
}
