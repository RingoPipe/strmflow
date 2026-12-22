use super::*;
use crate::api::config::redact_config;
use crate::api::test_support::*;
use crate::api::*;
use axum::body::Body;
use axum::http::{header, Request, StatusCode};
use parking_lot::Mutex;
use serde_json::json;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

async fn send_emby_webhook_request(
    state: ApiState,
    uri: &str,
    payload: serde_json::Value,
) -> StatusCode {
    let mut app = build_router(state);
    let req = Request::builder()
        .method("POST")
        .uri(uri)
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(payload.to_string()))
        .expect("build webhook request");
    let resp = tower::Service::call(&mut app, req)
        .await
        .expect("webhook router call");
    resp.status()
}

#[test]
fn test_constant_time_eq_and_verify_emby_webhook_secret() {
    assert!(constant_time_eq(b"secret-123", b"secret-123"));
    assert!(!constant_time_eq(b"secret-123", b"secret-124"));
    assert!(!constant_time_eq(b"secret-123", b"secret-12"));
    assert!(!constant_time_eq(b"", b"secret"));

    assert!(verify_emby_webhook_secret("my-secret", "my-secret"));
    assert!(!verify_emby_webhook_secret("my-secret", ""));
    assert!(!verify_emby_webhook_secret("my-secret", "wrong-secret"));
    assert!(!verify_emby_webhook_secret("", "my-secret"));
    assert!(!verify_emby_webhook_secret("   ", "my-secret"));
    assert!(!verify_emby_webhook_secret("", ""));
}

#[test]
fn test_emby_delete_exclude_dirs_normalization_and_case_rules() {
    assert!(is_emby_delete_excluded_with_case(
        "C:/Media/Keep/movie.strm",
        r"C:\Media\Keep\",
        true
    ));
    assert!(is_emby_delete_excluded_with_case(
        "C:/Media/Keep/movie.strm",
        r"c:\media\keep",
        true
    ));
    assert!(is_emby_delete_excluded_with_case(
        r"\\?\C:\Media\Keep\movie.strm",
        r"C:\Media\Keep；D:\Other",
        true
    ));
    assert!(is_emby_delete_excluded_with_case(
        r"  \\?\C:\Media\Keep\movie.strm  ",
        r"D:\Other; \\?\C:\Media\Keep ",
        true
    ));
    assert!(is_emby_delete_excluded_with_case(
        "/Media/Keep/movie.strm",
        r"\Keep\",
        false
    ));
    assert!(!is_emby_delete_excluded_with_case(
        "/Media/Keep/movie.strm",
        "/keep",
        false
    ));
    assert!(!is_emby_delete_excluded_with_case(
        "C:/Media/Movies/movie.strm",
        r"C:\Media\Keep; ;",
        true
    ));
}

#[test]
fn test_collect_canonical_strm_roots_and_confinement() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let default_root = tmp.path().join("default_strm");
    let task_root = tmp.path().join("task_strm");
    let missing_root = tmp.path().join("does_not_exist");
    let outside_dir = tmp.path().join("outside");
    std::fs::create_dir_all(default_root.join("Movie")).unwrap();
    std::fs::create_dir_all(task_root.join("Anime")).unwrap();
    std::fs::create_dir_all(&outside_dir).unwrap();

    let in_default = default_root.join("Movie").join("film.strm");
    let in_task = task_root.join("Anime").join("ep1.strm");
    let non_strm = default_root.join("Movie").join("film.nfo");
    let outside_strm = outside_dir.join("secret.strm");
    std::fs::write(&in_default, "http://example.com/1").unwrap();
    std::fs::write(&in_task, "http://example.com/2").unwrap();
    std::fs::write(&non_strm, "<movie/>").unwrap();
    std::fs::write(&outside_strm, "http://example.com/outside").unwrap();

    let mut cfg = AppConfig::default();
    cfg.strm_defaults.default_strm_output_root = default_root.to_string_lossy().to_string();

    let task = sample_sync_task("t1", &task_root.to_string_lossy());
    let missing_task = sample_sync_task("t2", &missing_root.to_string_lossy());

    let roots = collect_canonical_strm_roots(&cfg, &[task, missing_task]);
    assert_eq!(roots.len(), 2);
    for root in &roots {
        assert!(!root.to_string_lossy().starts_with(r"\\?\"));
        assert!(!root.to_string_lossy().starts_with("//?/"));
    }

    let (matched_default, canon_default) =
        resolve_confined_strm_path(&in_default, &roots).expect("in-default should be allowed");
    assert_eq!(
        matched_default,
        crate::path_utils::canonicalize_clean(&default_root).unwrap()
    );
    assert_eq!(
        canon_default,
        crate::path_utils::canonicalize_clean(&in_default).unwrap()
    );
    assert!(!matched_default.to_string_lossy().starts_with(r"\\?\"));
    assert!(!canon_default.to_string_lossy().starts_with(r"\\?\"));

    let (matched_task, canon_task) =
        resolve_confined_strm_path(&in_task, &roots).expect("in-task should be allowed");
    assert_eq!(
        matched_task,
        crate::path_utils::canonicalize_clean(&task_root).unwrap()
    );
    assert_eq!(
        canon_task,
        crate::path_utils::canonicalize_clean(&in_task).unwrap()
    );
    assert!(!matched_task.to_string_lossy().starts_with(r"\\?\"));
    assert!(!canon_task.to_string_lossy().starts_with(r"\\?\"));

    assert!(resolve_confined_strm_path(&non_strm, &roots).is_none());
    assert!(resolve_confined_strm_path(&outside_strm, &roots).is_none());

    let traversal_path = default_root
        .join("Movie")
        .join("..")
        .join("..")
        .join("outside")
        .join("secret.strm");
    assert!(resolve_confined_strm_path(&traversal_path, &roots).is_none());

    #[cfg(unix)]
    {
        let symlink_escape = default_root.join("Movie").join("escape.strm");
        std::os::unix::fs::symlink(&outside_strm, &symlink_escape).unwrap();
        assert!(resolve_confined_strm_path(&symlink_escape, &roots).is_none());

        let symlink_inside = default_root.join("Movie").join("alias.strm");
        std::os::unix::fs::symlink(&in_default, &symlink_inside).unwrap();
        assert!(resolve_confined_strm_path(&symlink_inside, &roots).is_none());
    }
}

#[tokio::test]
async fn test_emby_webhook_secret_enforcement() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let mut cfg = AppConfig::default();
    cfg.emby_webhook.callback_secret = "super-secret-token".into();
    cfg.emby_webhook.push_library_new_to_notify = false;
    let state = build_test_api_state(tmp.path(), &cfg);

    let payload = json!({
        "Event": "library.new",
        "Item": { "Name": "Test", "Path": "/Media/test.strm" }
    });

    // Missing token query param must fail closed with 403
    assert_eq!(
        send_emby_webhook_request(state.clone(), "/api/webhook/emby", payload.clone()).await,
        StatusCode::FORBIDDEN
    );

    // Empty token query param must fail closed with 403
    assert_eq!(
        send_emby_webhook_request(state.clone(), "/api/webhook/emby?token=", payload.clone()).await,
        StatusCode::FORBIDDEN
    );

    // Incorrect token must fail closed with 403
    assert_eq!(
        send_emby_webhook_request(
            state.clone(),
            "/api/webhook/emby?token=wrong-token",
            payload.clone()
        )
        .await,
        StatusCode::FORBIDDEN
    );

    // Valid token succeeds with 200
    assert_eq!(
        send_emby_webhook_request(
            state.clone(),
            "/api/webhook/emby?token=super-secret-token",
            payload.clone()
        )
        .await,
        StatusCode::OK
    );

    // Empty configured callback_secret must also fail closed with 403
    cfg.emby_webhook.callback_secret = "   ".into();
    state
        .coord
        .db
        .save_config(&cfg)
        .await
        .expect("save empty secret");
    assert_eq!(
        send_emby_webhook_request(state, "/api/webhook/emby?token=super-secret-token", payload)
            .await,
        StatusCode::FORBIDDEN
    );
}

#[tokio::test]
async fn test_emby_webhook_delete_path_confinement() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let strm_root = tmp.path().join("strm_root");
    let show_dir = strm_root.join("ShowA");
    let outside_dir = tmp.path().join("outside");
    std::fs::create_dir_all(&show_dir).unwrap();
    std::fs::create_dir_all(&outside_dir).unwrap();

    let in_root_strm = show_dir.join("ep01.strm");
    let in_root_nfo = show_dir.join("ep01.nfo");
    let outside_strm = outside_dir.join("keep.strm");
    std::fs::write(&in_root_strm, "http://example.com/ep01").unwrap();
    std::fs::write(&in_root_nfo, "<episodedetails/>").unwrap();
    std::fs::write(&outside_strm, "http://example.com/outside").unwrap();

    let mut cfg = AppConfig::default();
    cfg.emby_webhook.callback_secret = "delete-secret".into();
    cfg.emby_webhook.sync_delete_enabled = true;
    cfg.strm_defaults.default_strm_output_root = strm_root.to_string_lossy().to_string();
    let state = build_test_api_state(tmp.path(), &cfg);

    // Out-of-root path must NOT be deleted
    let out_payload = json!({
        "Event": "library.deleted",
        "Item": { "Name": "Outside", "Path": outside_strm.to_string_lossy() }
    });
    assert_eq!(
        send_emby_webhook_request(
            state.clone(),
            "/api/webhook/emby?token=delete-secret",
            out_payload
        )
        .await,
        StatusCode::OK
    );
    assert!(
        outside_strm.exists(),
        "out-of-root .strm must not be deleted"
    );

    // Traversal path escaping root must NOT be deleted
    let traversal_str = format!(
        "{}/ShowA/../../outside/keep.strm",
        strm_root.to_string_lossy()
    );
    let traversal_payload = json!({
        "Event": "library.deleted",
        "Item": { "Name": "Traversal", "Path": traversal_str }
    });
    assert_eq!(
        send_emby_webhook_request(
            state.clone(),
            "/api/webhook/emby?token=delete-secret",
            traversal_payload
        )
        .await,
        StatusCode::OK
    );
    assert!(
        outside_strm.exists(),
        "traversal target outside root must not be deleted"
    );

    // Symlink inside root pointing outside root must NOT be deleted (neither symlink nor target)
    #[cfg(unix)]
    {
        let symlink_escape = show_dir.join("escape.strm");
        std::os::unix::fs::symlink(&outside_strm, &symlink_escape).unwrap();
        let symlink_payload = json!({
            "Event": "library.deleted",
            "Item": { "Name": "SymlinkEscape", "Path": symlink_escape.to_string_lossy() }
        });
        assert_eq!(
            send_emby_webhook_request(
                state.clone(),
                "/api/webhook/emby?token=delete-secret",
                symlink_payload
            )
            .await,
            StatusCode::OK
        );
        assert!(outside_strm.exists(), "symlink target must not be deleted");
        assert!(
            std::fs::symlink_metadata(&symlink_escape).is_ok(),
            "symlink itself must not be deleted"
        );
        let _ = std::fs::remove_file(&symlink_escape);
    }

    // In-root .strm file IS deleted along with its paired metadata
    let in_root_payload = json!({
        "Event": "library.deleted",
        "Item": { "Name": "Ep01", "Path": in_root_strm.to_string_lossy() }
    });
    assert_eq!(
        send_emby_webhook_request(
            state.clone(),
            "/api/webhook/emby?token=delete-secret",
            in_root_payload
        )
        .await,
        StatusCode::OK
    );
    assert!(!in_root_strm.exists(), "in-root .strm should be deleted");
    assert!(
        !in_root_nfo.exists(),
        "paired orphan metadata inside root should be cleaned up"
    );
    assert!(strm_root.exists(), "STRM root directory must remain intact");

    // Saved SyncTask strm_output_dir is also recognized as an allowed root
    let task_strm_root = tmp.path().join("task_strm_root");
    let task_movie_dir = task_strm_root.join("MovieB");
    std::fs::create_dir_all(&task_movie_dir).unwrap();
    let task_strm = task_movie_dir.join("movie.strm");
    let task_nfo = task_movie_dir.join("movie.nfo");
    std::fs::write(&task_strm, "http://example.com/movie").unwrap();
    std::fs::write(&task_nfo, "<movie/>").unwrap();

    let saved_task = sample_sync_task("task-delete-root", &task_strm_root.to_string_lossy());
    state
        .coord
        .db
        .upsert_task(&saved_task)
        .await
        .expect("upsert sync task");

    let task_payload = json!({
        "Event": "library.deleted",
        "Item": { "Name": "MovieB", "Path": task_strm.to_string_lossy() }
    });
    assert_eq!(
        send_emby_webhook_request(state, "/api/webhook/emby?token=delete-secret", task_payload)
            .await,
        StatusCode::OK
    );
    assert!(!task_strm.exists(), "task-root .strm should be deleted");
    assert!(
        !task_nfo.exists(),
        "paired orphan metadata in task root should be cleaned up"
    );
    assert!(
        task_strm_root.exists(),
        "task STRM root directory must remain intact"
    );
}

#[tokio::test]
async fn test_api_outbound_test_endpoints_block_ssrf_and_sanitize_errors() {
    use axum::body::to_bytes;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let hits = Arc::new(AtomicUsize::new(0));
    let hits_clone = hits.clone();

    let server = tokio::spawn(async move {
        loop {
            if let Ok((mut sock, _)) = listener.accept().await {
                hits_clone.fetch_add(1, Ordering::SeqCst);
                let mut buf = [0u8; 2048];
                let _ = sock.read(&mut buf).await;
                let body = "API_UPSTREAM_LEAK_SECRET_5555";
                let resp = format!(
                    "HTTP/1.1 500 Internal Server Error\r\nContent-Length: {}\r\n\r\n{}",
                    body.len(),
                    body
                );
                let _ = sock.write_all(resp.as_bytes()).await;
            }
        }
    });

    let tmp = tempfile::tempdir().expect("tempdir");
    let mut cfg = AppConfig::default();
    cfg.auth.enabled = true;
    let api_token = cfg.auth.api_token.clone();
    let state = build_test_api_state(tmp.path(), &cfg);

    async fn post_json(
        state: ApiState,
        token: &str,
        uri: &str,
        payload: serde_json::Value,
    ) -> (StatusCode, String) {
        let mut app = build_router(state);
        let req = Request::builder()
            .method("POST")
            .uri(uri)
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::AUTHORIZATION, format!("Bearer {}", token))
            .body(Body::from(payload.to_string()))
            .unwrap();
        let resp = tower::Service::call(&mut app, req).await.unwrap();
        let status = resp.status();
        let bytes = to_bytes(resp.into_body(), 1024 * 64).await.unwrap();
        (status, String::from_utf8_lossy(&bytes).to_string())
    }

    let loopback_url = format!("http://127.0.0.1:{}", addr.port());
    let metadata_url = "http://169.254.169.254";
    let gcp_metadata_url = "http://metadata.google.internal";

    // 1. Default self-hosted mode unconditionally rejects cloud metadata before connecting
    for host in [metadata_url, gcp_metadata_url] {
        let (st, _) = post_json(
            state.clone(),
            &api_token,
            "/api/test/rclone",
            json!({
                "id": "rc1",
                "name": "rc1",
                "enabled": true,
                "host": host,
                "endpoint": "/vfs/refresh",
                "username": "",
                "password": "",
                "timeout_seconds": 5,
                "wait_sync": false,
                "regex_mappings": [],
                "mappings": []
            }),
        )
        .await;
        assert_eq!(st, StatusCode::BAD_REQUEST);

        for mp_uri in ["/api/moviepilot/test", "/api/moviepilot/sync-templates"] {
            let (st, _) = post_json(
                state.clone(),
                &api_token,
                mp_uri,
                json!({
                    "enabled": true,
                    "host": host,
                    "api_key": "",
                    "timeout_seconds": 5
                }),
            )
            .await;
            assert_eq!(
                st,
                StatusCode::BAD_REQUEST,
                "{} must reject metadata host {}",
                mp_uri,
                host
            );
        }
    }
    assert_eq!(
        hits.load(Ordering::SeqCst),
        0,
        "cloud metadata SSRF checks must fail before dialing upstream"
    );

    // 2. Default self-hosted mode allows loopback Rclone and sanitizes upstream 500 error body
    let (st, body) = post_json(
        state.clone(),
        &api_token,
        "/api/test/rclone",
        json!({
            "id": "rc1",
            "name": "rc1",
            "enabled": true,
            "host": loopback_url,
            "endpoint": "/vfs/refresh",
            "username": "",
            "password": "",
            "timeout_seconds": 5,
            "wait_sync": false,
            "regex_mappings": [],
            "mappings": []
        }),
    )
    .await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
    assert_eq!(hits.load(Ordering::SeqCst), 1);
    assert!(body.contains("500"));
    assert!(!body.contains("API_UPSTREAM_LEAK_SECRET_5555"));

    for (mp_uri, suffix) in [
        ("/api/moviepilot/test", "/mp-test-default"),
        ("/api/moviepilot/sync-templates", "/mp-sync-default"),
    ] {
        let before_hits = hits.load(Ordering::SeqCst);
        let (st, body) = post_json(
            state.clone(),
            &api_token,
            mp_uri,
            json!({
                "enabled": true,
                "host": format!("{}{}", loopback_url, suffix),
                "api_key": "",
                "timeout_seconds": 5
            }),
        )
        .await;
        assert_eq!(st, StatusCode::BAD_REQUEST);
        assert!(
            hits.load(Ordering::SeqCst) > before_hits,
            "{} must reach loopback listener in default mode",
            mp_uri
        );
        assert!(body.contains("500"));
        assert!(
            !body.contains("API_UPSTREAM_LEAK_SECRET_5555"),
            "{} must sanitize upstream 500 response body: {}",
            mp_uri,
            body
        );
    }

    let hits_before_strict = hits.load(Ordering::SeqCst);

    // 3. Enabling opt-in strict mode via PUT /api/config blocks loopback with zero new hits
    let mut strict_cfg = cfg.clone();
    strict_cfg.server.block_private_outbound = true;
    let mut app = build_router(state.clone());
    let put_strict = Request::builder()
        .method("PUT")
        .uri("/api/config")
        .header(header::CONTENT_TYPE, "application/json")
        .header(header::AUTHORIZATION, format!("Bearer {}", api_token))
        .body(Body::from(serde_json::to_string(&strict_cfg).unwrap()))
        .unwrap();
    let put_strict_resp = tower::Service::call(&mut app, put_strict).await.unwrap();
    assert_eq!(put_strict_resp.status(), StatusCode::OK);

    let (st, _) = post_json(
        state.clone(),
        &api_token,
        "/api/test/outbound-webhook",
        json!({
            "hook": {
                "id": "h1",
                "name": "h1",
                "enabled": true,
                "url": format!("{}/hook", loopback_url),
                "format": "native_json",
                "custom_body_template": "",
                "secret": "",
                "headers": {},
                "path_mappings": [],
                "regex_mappings": [],
                "notify_unmatched": true,
                "timeout_seconds": 5
            },
            "test_path": "/Movies/test.strm",
            "action": "create"
        }),
    )
    .await;
    assert_eq!(st, StatusCode::BAD_REQUEST);

    let mut notify_cfg = AppConfig::default();
    notify_cfg.custom_notify.url = format!("{}/notify", loopback_url);
    notify_cfg.custom_notify.method = "POST".into();
    let (st, _) = post_json(
        state.clone(),
        &api_token,
        "/api/test/notify",
        json!({
            "channel": "custom",
            "config": notify_cfg
        }),
    )
    .await;
    assert_eq!(st, StatusCode::BAD_REQUEST);

    for mp_uri in ["/api/moviepilot/test", "/api/moviepilot/sync-templates"] {
        let (st, _) = post_json(
            state.clone(),
            &api_token,
            mp_uri,
            json!({
                "enabled": true,
                "host": loopback_url,
                "api_key": "",
                "timeout_seconds": 5
            }),
        )
        .await;
        assert_eq!(
            st,
            StatusCode::BAD_REQUEST,
            "{} must block loopback in strict mode",
            mp_uri
        );
    }

    assert_eq!(
        hits.load(Ordering::SeqCst),
        hits_before_strict,
        "local listener must receive zero new connections when strict mode blocks loopback"
    );

    // 4. Adding 127.0.0.1 to outbound_allowlist in strict mode re-enables loopback
    let mut allowed_cfg = strict_cfg;
    allowed_cfg.server.outbound_allowlist = vec!["127.0.0.1".to_string()];
    let mut app = build_router(state.clone());
    let put_req = Request::builder()
        .method("PUT")
        .uri("/api/config")
        .header(header::CONTENT_TYPE, "application/json")
        .header(header::AUTHORIZATION, format!("Bearer {}", api_token))
        .body(Body::from(serde_json::to_string(&allowed_cfg).unwrap()))
        .unwrap();
    let put_resp = tower::Service::call(&mut app, put_req).await.unwrap();
    assert_eq!(put_resp.status(), StatusCode::OK);

    let hits_before_allowlist = hits.load(Ordering::SeqCst);
    let (st, body) = post_json(
        state.clone(),
        &api_token,
        "/api/test/rclone",
        json!({
            "id": "rc1",
            "name": "rc1",
            "enabled": true,
            "host": loopback_url,
            "endpoint": "/vfs/refresh",
            "username": "",
            "password": "",
            "timeout_seconds": 5,
            "wait_sync": false,
            "regex_mappings": [],
            "mappings": []
        }),
    )
    .await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
    assert!(hits.load(Ordering::SeqCst) > hits_before_allowlist);
    assert!(body.contains("500"));
    assert!(!body.contains("API_UPSTREAM_LEAK_SECRET_5555"));

    for (mp_uri, suffix) in [
        ("/api/moviepilot/test", "/mp-test-allowlist"),
        ("/api/moviepilot/sync-templates", "/mp-sync-allowlist"),
    ] {
        let before_hits = hits.load(Ordering::SeqCst);
        let (st, body) = post_json(
            state.clone(),
            &api_token,
            mp_uri,
            json!({
                "enabled": true,
                "host": format!("{}{}", loopback_url, suffix),
                "api_key": "",
                "timeout_seconds": 5
            }),
        )
        .await;
        assert_eq!(st, StatusCode::BAD_REQUEST);
        assert!(hits.load(Ordering::SeqCst) > before_hits);
        assert!(body.contains("500"));
        assert!(
            !body.contains("API_UPSTREAM_LEAK_SECRET_5555"),
            "{} must sanitize upstream 500 body when allowlisted: {}",
            mp_uri,
            body
        );
    }

    server.abort();
}

#[tokio::test]
async fn test_sync_all_semaphore_bounds_concurrent_fanout() {
    use std::sync::atomic::{AtomicUsize, Ordering};

    let sem = Arc::new(tokio::sync::Semaphore::new(
        SYNC_ALL_INCREMENTAL_CONCURRENCY,
    ));
    let in_flight = Arc::new(AtomicUsize::new(0));
    let max_seen = Arc::new(AtomicUsize::new(0));

    let mut handles = Vec::new();
    for _ in 0..32 {
        let permit = Arc::clone(&sem).acquire_owned().await.unwrap();
        let in_flight = Arc::clone(&in_flight);
        let max_seen = Arc::clone(&max_seen);
        handles.push(tokio::spawn(async move {
            let _permit = permit;
            let cur = in_flight.fetch_add(1, Ordering::SeqCst) + 1;
            max_seen.fetch_max(cur, Ordering::SeqCst);
            tokio::time::sleep(Duration::from_millis(10)).await;
            in_flight.fetch_sub(1, Ordering::SeqCst);
        }));
    }
    for h in handles {
        h.await.unwrap();
    }
    assert!(
        max_seen.load(Ordering::SeqCst) <= SYNC_ALL_INCREMENTAL_CONCURRENCY,
        "concurrent fan-out must not exceed SYNC_ALL_INCREMENTAL_CONCURRENCY"
    );
    assert_eq!(in_flight.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn test_http_webhooks_fail_closed_on_config_error_and_secret_mismatch() {
    use tower::ServiceExt;

    let (_tmp, db, app) = build_test_app();
    let valid_cfg = db.load_config().unwrap();

    // Corrupt config: both webhooks must fail closed with 503
    db.corrupt_kv_for_test("config", "{broken-json").unwrap();

    let emby_503 = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/webhook/emby?token=any")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    r#"{"Event":"library.deleted","Item":{"Name":"X","Path":"/tmp/a.strm"}}"#,
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(emby_503.status(), StatusCode::SERVICE_UNAVAILABLE);

    let gd_503 = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/gd-webhook")
                .header("X-Goog-Channel-Token", "any")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(gd_503.status(), StatusCode::SERVICE_UNAVAILABLE);

    // Restore valid config: GD webhook enforces secret with 403 and returns 204 for unknown channel
    db.save_config(&valid_cfg).await.unwrap();

    let gd_403 = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/gd-webhook")
                .header("X-Goog-Channel-Token", "wrong-secret")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(gd_403.status(), StatusCode::FORBIDDEN);

    // Missing or whitespace-only channel token must fail closed with 403
    for bad_token in [None, Some(""), Some("   ")] {
        let mut req = Request::builder()
            .method("POST")
            .uri("/gd-webhook")
            .header("X-Goog-Channel-Id", "chan-1")
            .header("X-Goog-Resource-State", "sync");
        if let Some(tok) = bad_token {
            req = req.header("X-Goog-Channel-Token", tok);
        }
        let resp = app
            .clone()
            .oneshot(req.body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::FORBIDDEN);
    }

    // Empty or whitespace-only configured gd_webhook_secret must fail closed with 403
    for empty_secret in ["", "   "] {
        let mut empty_cfg = valid_cfg.clone();
        empty_cfg.server.gd_webhook_secret = empty_secret.to_string();
        db.save_config(&empty_cfg).await.unwrap();

        for token_header in [None, Some(""), Some("   "), Some("any-token")] {
            let mut req = Request::builder()
                .method("POST")
                .uri("/gd-webhook")
                .header("X-Goog-Channel-Id", "chan-1")
                .header("X-Goog-Resource-State", "sync");
            if let Some(tok) = token_header {
                req = req.header("X-Goog-Channel-Token", tok);
            }
            let resp = app
                .clone()
                .oneshot(req.body(Body::empty()).unwrap())
                .await
                .unwrap();
            assert_eq!(resp.status(), StatusCode::FORBIDDEN);
        }
    }

    // Restore valid config: matching secret still succeeds with 204 for unknown channel
    db.save_config(&valid_cfg).await.unwrap();

    let gd_204 = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/gd-webhook")
                .header("X-Goog-Channel-Token", &valid_cfg.server.gd_webhook_secret)
                .header("X-Goog-Channel-Id", "unknown-channel")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(gd_204.status(), StatusCode::NO_CONTENT);
}

#[tokio::test]
async fn test_http_outbound_test_endpoints_reject_invalid_schemes_and_metadata_ips() {
    use tower::ServiceExt;

    let (_tmp, db, app) = build_test_app();
    let token = db.load_config().unwrap().auth.api_token;

    let bad_urls = [
        "file:///etc/passwd",
        "ftp://127.0.0.1:21/test",
        "http://169.254.169.254/latest/meta-data/",
        "http://metadata.google.internal/computeMetadata/v1/",
    ];

    for bad_url in bad_urls {
        let cases: Vec<(&str, serde_json::Value)> = vec![
            (
                "/api/emby/test",
                json!({
                    "id": "e1",
                    "name": "Emby",
                    "enabled": true,
                    "host": bad_url,
                    "public_host": "",
                    "api_key": "emby-key",
                    "path_mappings": [],
                    "refresh_mode": "partial",
                    "wait_after_rclone_seconds": 1
                }),
            ),
            (
                "/api/test/rclone",
                json!({
                    "id": "rc1",
                    "name": "Rclone",
                    "enabled": true,
                    "host": bad_url,
                    "endpoint": "/vfs/refresh",
                    "username": "",
                    "password": "",
                    "timeout_seconds": 5,
                    "wait_sync": false,
                    "regex_mappings": [],
                    "mappings": []
                }),
            ),
            (
                "/api/test/alist",
                json!({
                    "id": "al1",
                    "name": "Alist",
                    "enabled": true,
                    "host": bad_url,
                    "token": "tok",
                    "regex_mappings": [],
                    "mappings": []
                }),
            ),
            (
                "/api/test/mount-check",
                json!({
                    "id": "mc1",
                    "name": "MountCheck",
                    "enabled": true,
                    "sign_file": "",
                    "sign_file_url": bad_url
                }),
            ),
            (
                "/api/test/notify",
                json!({
                    "channel": "custom",
                    "config": {
                        "custom_notify": {
                            "enabled": true,
                            "name": "Custom",
                            "method": "POST",
                            "url": bad_url,
                            "headers": {},
                            "body_template": "{}"
                        }
                    }
                }),
            ),
            (
                "/api/test/outbound-webhook",
                json!({
                    "hook": {
                        "id": "wh1",
                        "name": "Hook",
                        "enabled": true,
                        "url": bad_url,
                        "timeout_seconds": 60,
                        "secret": "",
                        "format": "native_json",
                        "headers": {}
                    },
                    "test_path": "/Movies/test.strm",
                    "action": "create"
                }),
            ),
            (
                "/api/telegram/template/test",
                json!({
                    "event": "realtime_strm",
                    "scenario": "single",
                    "mode": "html",
                    "telegram": {
                        "enabled": true,
                        "bot_token": "tok",
                        "chat_id": "-100123",
                        "api_base_url": bad_url
                    }
                }),
            ),
        ];

        for (uri, payload) in cases {
            let resp = app
                .clone()
                .oneshot(
                    Request::builder()
                        .method("POST")
                        .uri(uri)
                        .header(header::CONTENT_TYPE, "application/json")
                        .header(header::AUTHORIZATION, format!("Bearer {}", token))
                        .body(Body::from(payload.to_string()))
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(
                resp.status(),
                StatusCode::BAD_REQUEST,
                "POST {} must reject {} with 400",
                uri,
                bad_url
            );
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn test_emby_delete_webhook_respects_blocking_fs_semaphore_and_confinement() {
    use tower::ServiceExt;
    let tmp = tempfile::TempDir::new().unwrap();
    let strm_root = tmp.path().join("strm_root");
    let outside_dir = tmp.path().join("outside");
    std::fs::create_dir_all(&strm_root).unwrap();
    std::fs::create_dir_all(&outside_dir).unwrap();

    let confined_strm = strm_root.join("Movie.strm");
    let outside_strm = outside_dir.join("Secret.strm");
    std::fs::write(&confined_strm, "/mnt/media/Movie.mkv").unwrap();
    std::fs::write(&outside_strm, "/mnt/media/Secret.mkv").unwrap();

    let mut cfg = AppConfig::default();
    cfg.emby_webhook.callback_secret = "sem_secret".into();
    cfg.emby_webhook.sync_delete_enabled = true;
    cfg.emby_servers.push(EmbyServerConfig {
        id: "emby1".into(),
        name: "Emby".into(),
        enabled: true,
        host: "http://127.0.0.1:8096".into(),
        public_host: String::new(),
        api_key: String::new(),
        time_delay: 1,
        refresh_on_strm: true,
        refresh_on_metadata: true,
        refresh_on_wash: true,
        sync_subtitles_via_strm_assistant: false,
        path_mappings: vec![PathRule {
            from_prefix: strm_root.to_string_lossy().to_string(),
            to_prefix: "/emby_strm".into(),
        }],
    });

    let mut state = build_test_api_state(tmp.path(), &cfg);
    let task = sample_sync_task("t_emby_sem", &strm_root.to_string_lossy());
    state.coord.db.upsert_task(&task).await.unwrap();
    let bounded_sem = Arc::new(tokio::sync::Semaphore::new(1));
    state.blocking_fs_semaphore = Arc::clone(&bounded_sem);

    // Hold the sole semaphore permit so the webhook must wait before running blocking FS ops.
    let held_permit = bounded_sem.clone().acquire_owned().await.unwrap();
    let app = build_router(state);

    let confined_payload = json!({
        "Event": "library.deleted",
        "Item": {
            "Name": "Movie",
            "Path": "/emby_strm/Movie.strm"
        }
    });
    let app_req = app.clone();
    let mut handle = tokio::spawn(async move {
        app_req
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/webhook/emby?token=sem_secret")
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(confined_payload.to_string()))
                    .unwrap(),
            )
            .await
            .unwrap()
    });

    assert!(
        tokio::time::timeout(Duration::from_millis(80), &mut handle)
            .await
            .is_err(),
        "Emby delete webhook must wait when blocking_fs_semaphore is exhausted"
    );
    assert!(confined_strm.exists());

    drop(held_permit);
    let resp = tokio::time::timeout(Duration::from_secs(2), handle)
        .await
        .expect("Emby delete webhook must complete once permit is released")
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    assert!(!confined_strm.exists());

    // Confinement check: outside STRM must remain untouched.
    let outside_payload = json!({
        "Event": "library.deleted",
        "Item": {
            "Name": "Secret",
            "Path": outside_strm.to_string_lossy().to_string()
        }
    });
    let resp2 = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/webhook/emby?token=sem_secret")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(outside_payload.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp2.status(), StatusCode::OK);
    assert!(
        outside_strm.exists(),
        "Emby delete webhook must preserve STRM root confinement"
    );
}

#[tokio::test]
async fn test_action_rclone_full_refresh_runs_targets_in_parallel_and_preserves_order() {
    let tmp = tempfile::TempDir::new().unwrap();
    let mut cfg = AppConfig::default();
    let mut handles = Vec::new();
    let barrier = Arc::new(tokio::sync::Barrier::new(3));

    for idx in 0..3 {
        let barrier_c = barrier.clone();
        let app = Router::new().route(
            "/vfs/refresh",
            post(move || {
                let b = barrier_c.clone();
                async move {
                    b.wait().await;
                    StatusCode::OK
                }
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        handles.push(tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        }));
        cfg.rclone_targets.push(RcloneTarget {
            id: format!("api-rc-{}", idx),
            name: format!("ApiRC-{}", idx),
            enabled: true,
            host: format!("http://{}", addr),
            endpoint: "/vfs/refresh".into(),
            username: String::new(),
            password: String::new(),
            clear_password: false,
            timeout_seconds: 15,
            wait_sync: true,
            regex_mappings: vec![],
            mappings: vec![],
        });
    }

    let state = build_test_api_state(tmp.path(), &cfg);
    let Json(body) = tokio::time::timeout(
        Duration::from_secs(5),
        action_rclone_full_refresh(State(state)),
    )
    .await
    .expect("action_rclone_full_refresh must run all 3 targets concurrently")
    .unwrap();

    for h in handles {
        h.abort();
    }

    let results = body["results"].as_array().unwrap();
    assert_eq!(results.len(), 3);
    for (idx, item) in results.iter().enumerate() {
        let s = item.as_str().unwrap();
        assert!(
            s.contains(&format!("Rclone [ApiRC-{}]", idx)),
            "expected ordered result at idx {}, got: {}",
            idx,
            s
        );
    }
}

#[tokio::test]
async fn test_http_mount_check_confines_sign_file_to_allowed_roots() {
    use axum::body::Body;
    use axum::http::Request;
    use tower::ServiceExt;

    let tmp = tempfile::tempdir().unwrap();
    let data_dir = tmp.path().join("data");
    let allowed_dir = tmp.path().join("allowed");
    let rclone_dir = tmp.path().join("rclone");
    let outside_dir = tmp.path().join("outside");
    std::fs::create_dir_all(&data_dir).unwrap();
    std::fs::create_dir_all(&allowed_dir).unwrap();
    std::fs::create_dir_all(&rclone_dir).unwrap();
    std::fs::create_dir_all(&outside_dir).unwrap();

    let outside_existing = outside_dir.join("secret.txt");
    let outside_missing = outside_dir.join("does_not_exist.txt");
    let inside_existing = allowed_dir.join(".mount_ok");
    let inside_missing = allowed_dir.join(".mount_missing");
    let rclone_existing = rclone_dir.join(".mount_ok");
    let rclone_missing = rclone_dir.join(".mount_missing");
    std::fs::write(&outside_existing, b"secret").unwrap();
    std::fs::write(&inside_existing, b"ok").unwrap();
    std::fs::write(&rclone_existing, b"ok").unwrap();

    let mut cfg = AppConfig::default();
    cfg.auth.enabled = false;
    // Intentionally only configure allowed_dir in file_manager_roots, NOT rclone_dir
    cfg.file_manager_roots = vec![FileManagerRoot {
        id: "r1".into(),
        name: "Allowed".into(),
        path: allowed_dir.to_string_lossy().to_string(),
    }];

    let mut state = build_test_api_state(&data_dir, &cfg);
    state.allowed_local_roots = vec![allowed_dir.clone(), rclone_dir.clone()];
    state.coord.allowed_local_roots = vec![allowed_dir.clone(), rclone_dir.clone()];
    let app = build_router(state);

    let post_mount_check = |app: Router, sign_file: String| async move {
        let body = serde_json::to_vec(&CloudStatusRule {
            id: "m1".into(),
            name: "probe".into(),
            enabled: true,
            sign_file,
            sign_file_url: String::new(),
        })
        .unwrap();
        let resp = app
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/test/mount-check")
                    .header("content-type", "application/json")
                    .body(Body::from(body))
                    .unwrap(),
            )
            .await
            .unwrap();
        let status = resp.status();
        let bytes = axum::body::to_bytes(resp.into_body(), 1024 * 64)
            .await
            .unwrap();
        (status, String::from_utf8_lossy(&bytes).to_string())
    };

    // 1. Existing and missing files outside allowed roots uniformly return 403
    let (st_out_exist, _) =
        post_mount_check(app.clone(), outside_existing.to_string_lossy().to_string()).await;
    assert_eq!(st_out_exist, StatusCode::FORBIDDEN);

    let (st_out_miss, _) =
        post_mount_check(app.clone(), outside_missing.to_string_lossy().to_string()).await;
    assert_eq!(st_out_miss, StatusCode::FORBIDDEN);

    // 2. Existing and missing paths inside --data-dir uniformly return 403
    let (st_data_db, _) = post_mount_check(
        app.clone(),
        data_dir.join("strmflow.db").to_string_lossy().to_string(),
    )
    .await;
    assert_eq!(st_data_db, StatusCode::FORBIDDEN);

    let (st_data_miss, _) = post_mount_check(
        app.clone(),
        data_dir.join("missing.db").to_string_lossy().to_string(),
    )
    .await;
    assert_eq!(st_data_miss, StatusCode::FORBIDDEN);

    // 3. `..` traversal returns 403
    let (st_trav, _) = post_mount_check(
        app.clone(),
        format!("{}/../outside/secret.txt", allowed_dir.to_string_lossy()),
    )
    .await;
    assert_eq!(st_trav, StatusCode::FORBIDDEN);

    // 4. Protected system path and escaping/dangling symlinks (with and without trailing `/`) return 403
    #[cfg(unix)]
    {
        let (st_sys, _) = post_mount_check(app.clone(), "/etc/passwd".to_string()).await;
        assert_eq!(st_sys, StatusCode::FORBIDDEN);

        let escape_existing = allowed_dir.join("escape_existing");
        let escape_data = allowed_dir.join("escape_data");
        let escape_missing = allowed_dir.join("escape_missing");
        std::os::unix::fs::symlink(&outside_existing, &escape_existing).unwrap();
        std::os::unix::fs::symlink(data_dir.join("strmflow.db"), &escape_data).unwrap();
        std::os::unix::fs::symlink(&outside_missing, &escape_missing).unwrap();

        for bad_link in [
            escape_existing.to_string_lossy().to_string(),
            format!("{}/", escape_existing.to_string_lossy()),
            format!("{}/", escape_data.to_string_lossy()),
            escape_missing.to_string_lossy().to_string(),
            format!("{}/", escape_missing.to_string_lossy()),
        ] {
            let (st_esc, body) = post_mount_check(app.clone(), bad_link.clone()).await;
            assert_eq!(
                st_esc,
                StatusCode::FORBIDDEN,
                "expected 403 for '{}', got {} ({})",
                bad_link,
                st_esc,
                body
            );
        }
    }

    // 5. Valid existing sign file inside allowed root or operator STRMFLOW_ALLOWED_LOCAL_ROOTS (even if not in file_manager_roots) returns 200
    for ok_path in [&inside_existing, &rclone_existing] {
        let (st_ok, body_ok) =
            post_mount_check(app.clone(), ok_path.to_string_lossy().to_string()).await;
        assert_eq!(st_ok, StatusCode::OK, "body: {}", body_ok);
        assert!(body_ok.contains("本地标志文件正常"));
    }

    // 6. Valid missing sign file inside allowed root / operator allowlist preserves 400 dropped-mount behavior
    for missing_path in [&inside_missing, &rclone_missing] {
        let (st_dropped, body_dropped) =
            post_mount_check(app.clone(), missing_path.to_string_lossy().to_string()).await;
        assert_eq!(
            st_dropped,
            StatusCode::BAD_REQUEST,
            "body: {}",
            body_dropped
        );
        assert!(body_dropped.contains("不存在"));
    }
}

#[tokio::test]
async fn test_http_mount_check_unrestricted_self_hosted_policy() {
    use axum::body::Body;
    use axum::http::Request;
    use tower::ServiceExt;

    let tmp = tempfile::tempdir().unwrap();
    let data_dir = tmp.path().join("data");
    let rclone_dir = tmp.path().join("rclone");
    std::fs::create_dir_all(&data_dir).unwrap();
    std::fs::create_dir_all(&rclone_dir).unwrap();

    let rclone_ok = rclone_dir.join(".mount_ok");
    let rclone_missing = rclone_dir.join(".mount_missing");
    std::fs::write(&rclone_ok, b"ok").unwrap();

    let mut cfg = AppConfig::default();
    cfg.auth.enabled = false;
    // No file_manager_roots and no STRMFLOW_ALLOWED_LOCAL_ROOTS (default self-hosted Docker)
    let state = build_test_api_state(&data_dir, &cfg);
    let app = build_router(state);

    let post_mount_check = |app: Router, sign_file: String| async move {
        let body = serde_json::to_vec(&CloudStatusRule {
            id: "m1".into(),
            name: "probe".into(),
            enabled: true,
            sign_file,
            sign_file_url: String::new(),
        })
        .unwrap();
        let resp = app
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/test/mount-check")
                    .header("content-type", "application/json")
                    .body(Body::from(body))
                    .unwrap(),
            )
            .await
            .unwrap();
        resp.status()
    };

    // Non-system, non-data-dir paths work out of the box when STRMFLOW_ALLOWED_LOCAL_ROOTS is unset
    assert_eq!(
        post_mount_check(app.clone(), rclone_ok.to_string_lossy().to_string()).await,
        StatusCode::OK
    );
    assert_eq!(
        post_mount_check(app.clone(), rclone_missing.to_string_lossy().to_string()).await,
        StatusCode::BAD_REQUEST
    );

    // --data-dir and protected system paths are still blocked with 403
    assert_eq!(
        post_mount_check(
            app.clone(),
            data_dir.join("strmflow.db").to_string_lossy().to_string()
        )
        .await,
        StatusCode::FORBIDDEN
    );
    #[cfg(unix)]
    {
        assert_eq!(
            post_mount_check(app.clone(), "/etc/passwd".to_string()).await,
            StatusCode::FORBIDDEN
        );
        let link_to_db = rclone_dir.join("db_link");
        std::os::unix::fs::symlink(data_dir.join("strmflow.db"), &link_to_db).unwrap();
        assert_eq!(
            post_mount_check(app.clone(), format!("{}/", link_to_db.to_string_lossy())).await,
            StatusCode::FORBIDDEN
        );
    }
}

#[tokio::test]
async fn test_integration_test_handlers_bind_secrets_to_target_origin() {
    use axum::extract::Request as AxumRequest;
    use base64::Engine;
    use tower::ServiceExt;

    #[derive(Clone, Debug)]
    struct CapturedReq {
        uri: String,
        headers: Vec<(String, String)>,
    }

    async fn spawn_mock_target() -> (String, Arc<Mutex<Vec<CapturedReq>>>) {
        let captured: Arc<Mutex<Vec<CapturedReq>>> = Arc::new(Mutex::new(Vec::new()));
        let cap_clone = Arc::clone(&captured);
        let app = axum::Router::new().fallback(move |req: AxumRequest| {
            let cap = Arc::clone(&cap_clone);
            async move {
                let uri = req.uri().to_string();
                let headers: Vec<(String, String)> = req
                    .headers()
                    .iter()
                    .map(|(k, v)| {
                        (
                            k.as_str().to_ascii_lowercase(),
                            v.to_str().unwrap_or("").to_string(),
                        )
                    })
                    .collect();
                cap.lock().push(CapturedReq {
                    uri: uri.clone(),
                    headers,
                });
                if uri.starts_with("/System/Info") {
                    Json(json!({ "ServerName": "MockEmby", "Version": "4.8.0" }))
                } else if uri.starts_with("/Library/VirtualFolders") {
                    Json(json!([]))
                } else if uri.starts_with("/api/v1/system/env") {
                    Json(json!({
                        "success": true,
                        "data": {
                            "MOVIE_RENAME_FORMAT": "{{title}} ({{year}}){{fileExt}}",
                            "TV_RENAME_FORMAT": "{{title}}/Season {{season}}/{{title}} {{season_episode}}{{fileExt}}"
                        }
                    }))
                } else if uri.starts_with("/cgi-bin/gettoken") {
                    Json(json!({ "errcode": 0, "access_token": "mock-at", "expires_in": 7200 }))
                } else if uri.starts_with("/cgi-bin/message/send")
                    || uri.starts_with("/cgi-bin/webhook/send")
                {
                    Json(json!({ "errcode": 0, "errmsg": "ok" }))
                } else if uri.ends_with("/sendMessage") || uri.ends_with("/sendRichMessage") {
                    Json(json!({ "ok": true }))
                } else {
                    Json(json!({ "code": 200, "message": "ok", "data": { "username": "admin" } }))
                }
            }
        });
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        (format!("http://{}", addr), captured)
    }

    let (stored_origin, stored_reqs) = spawn_mock_target().await;
    let (other_origin, other_reqs) = spawn_mock_target().await;

    let tmp = tempfile::TempDir::new().unwrap();
    let mut cfg = AppConfig::default();
    cfg.auth.enabled = false;
    cfg.server.outbound_allowlist = vec!["127.0.0.1".to_string()];
    cfg.telegram.enabled = true;
    cfg.telegram.api_base_url = stored_origin.clone();
    cfg.telegram.bot_token = "INERT_TG_TOKEN_WIRE".into();
    cfg.telegram.chat_id = "-100123".into();
    cfg.telegram.tmdb_api_key = "INERT_TMDB_KEY_WIRE".into();
    cfg.wechat.mode = "webhook_bot".into();
    cfg.wechat.corpid = "corp-1".into();
    cfg.wechat.agentid = "1000001".into();
    cfg.wechat.proxy_url = stored_origin.clone();
    cfg.wechat.appsecret = "INERT_WECHAT_APPSECRET_WIRE".into();
    cfg.wechat.bot_webhook_key = "INERT_WECHAT_BOT_KEY_WIRE".into();
    cfg.custom_notify.url = format!("{}/notify", stored_origin);
    cfg.custom_notify.method = "POST".into();
    cfg.custom_notify.headers.insert(
        "Authorization".into(),
        "Bearer INERT_CUSTOM_AUTH_WIRE".into(),
    );
    cfg.moviepilot.enabled = true;
    cfg.moviepilot.host = stored_origin.clone();
    cfg.moviepilot.api_key = "INERT_MOVIEPILOT_KEY_WIRE".into();
    cfg.moviepilot.timeout_seconds = 5;
    cfg.emby_servers.push(EmbyServerConfig {
        id: "emby-wire".into(),
        name: "Emby Wire".into(),
        enabled: true,
        host: stored_origin.clone(),
        public_host: String::new(),
        api_key: "INERT_EMBY_KEY_WIRE".into(),
        time_delay: 1,
        refresh_on_strm: true,
        refresh_on_metadata: true,
        refresh_on_wash: true,
        sync_subtitles_via_strm_assistant: false,
        path_mappings: vec![],
    });
    cfg.rclone_targets.push(RcloneTarget {
        id: "rc-wire".into(),
        name: "Rclone Wire".into(),
        enabled: true,
        host: stored_origin.clone(),
        endpoint: "/vfs/refresh".into(),
        username: "rcuser".into(),
        password: "INERT_RCLONE_PASS_WIRE".into(),
        clear_password: false,
        timeout_seconds: 10,
        wait_sync: false,
        mappings: vec![],
        regex_mappings: vec![],
    });
    cfg.alist_targets.push(AlistTarget {
        id: "al-wire".into(),
        name: "Alist Wire".into(),
        enabled: true,
        host: stored_origin.clone(),
        token: "INERT_ALIST_TOKEN_WIRE".into(),
        timeout_seconds: 10,
        mappings: vec![],
        regex_mappings: vec![],
    });
    let mut wh_headers = HashMap::new();
    wh_headers.insert("X-Webhook-Token".into(), "INERT_WH_HDR_WIRE".into());
    cfg.outbound_webhooks.push(OutboundWebhookConfig {
        id: "wh-wire".into(),
        name: "Hook Wire".into(),
        enabled: true,
        url: format!("{}/hook", stored_origin),
        timeout_seconds: 10,
        secret: "INERT_WH_SECRET_WIRE".into(),
        clear_secret: false,
        format: WebhookFormat::NativeJson,
        notify_unmatched: true,
        expand_folder_delete: false,
        headers: wh_headers,
        custom_body_template: String::new(),
        path_mappings: vec![],
        regex_mappings: vec![],
    });

    let state = build_test_api_state(tmp.path(), &cfg);
    let app = build_router(state);

    let post = |uri: &str, payload: serde_json::Value| {
        let app = app.clone();
        let uri = uri.to_string();
        async move {
            let req = Request::builder()
                .method("POST")
                .uri(&uri)
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(serde_json::to_vec(&payload).unwrap()))
                .unwrap();
            app.oneshot(req).await.unwrap()
        }
    };

    let red = redact_config(cfg.clone());
    let expected_rclone_basic = format!(
        "Basic {}",
        base64::engine::general_purpose::STANDARD.encode("rcuser:INERT_RCLONE_PASS_WIRE")
    );

    // --- A. Matching origin: all five handlers preserve and transmit stored secrets ---
    let r = post(
        "/api/emby/test",
        serde_json::to_value(&red.emby_servers[0]).unwrap(),
    )
    .await;
    assert_eq!(r.status(), StatusCode::OK);

    let r = post(
        "/api/test/rclone",
        serde_json::to_value(&red.rclone_targets[0]).unwrap(),
    )
    .await;
    assert_eq!(r.status(), StatusCode::OK);

    let r = post(
        "/api/test/alist",
        serde_json::to_value(&red.alist_targets[0]).unwrap(),
    )
    .await;
    assert_eq!(r.status(), StatusCode::OK);

    let r = post(
        "/api/test/notify",
        json!({ "channel": "wechat", "config": red }),
    )
    .await;
    assert_eq!(r.status(), StatusCode::OK);

    let mut red_wechat_app = red.clone();
    red_wechat_app.wechat.mode = "app".into();
    let r = post(
        "/api/test/notify",
        json!({ "channel": "wechat", "config": red_wechat_app }),
    )
    .await;
    assert_eq!(r.status(), StatusCode::OK);

    let r = post(
        "/api/test/notify",
        json!({ "channel": "custom", "config": red }),
    )
    .await;
    assert_eq!(r.status(), StatusCode::OK);

    let r = post(
        "/api/test/outbound-webhook",
        json!({
            "hook": red.outbound_webhooks[0],
            "test_path": "/Movies/a.strm",
            "action": "create"
        }),
    )
    .await;
    assert_eq!(r.status(), StatusCode::OK);

    let mut same_origin_mp = red.moviepilot.clone();
    same_origin_mp.host = format!("{}/", stored_origin);
    for mp_uri in ["/api/moviepilot/test", "/api/moviepilot/sync-templates"] {
        let r = post(mp_uri, serde_json::to_value(&same_origin_mp).unwrap()).await;
        assert_eq!(r.status(), StatusCode::OK);
    }

    let r = post(
        "/api/telegram/template/test",
        json!({
            "event": "realtime_strm",
            "scenario": "single",
            "mode": "html",
            "telegram": red.telegram
        }),
    )
    .await;
    assert_eq!(r.status(), StatusCode::OK);

    let mut clear_tmdb_tg = red.telegram.clone();
    clear_tmdb_tg.clear_tmdb_api_key = true;
    clear_tmdb_tg.tmdb_api_key = "TEMP_TMDB_SHOULD_CLEAR".into();
    let r = post(
        "/api/telegram/template/test",
        json!({
            "event": "sync_task",
            "scenario": "single",
            "mode": "html",
            "telegram": clear_tmdb_tg
        }),
    )
    .await;
    assert_eq!(r.status(), StatusCode::OK);

    {
        let captured = stored_reqs.lock();
        assert!(
            captured
                .iter()
                .any(|c| c.uri.contains("INERT_TG_TOKEN_WIRE")),
            "same-origin Telegram Studio test must restore and send stored bot_token"
        );
        assert!(
            !captured
                .iter()
                .any(|c| c.uri.contains("INERT_TMDB_KEY_WIRE")
                    || c.uri.contains("TEMP_TMDB_SHOULD_CLEAR")),
            "Telegram Studio test must never leak tmdb_api_key in Telegram request URI"
        );
        assert!(
            captured
                .iter()
                .any(|c| c.uri.contains("INERT_EMBY_KEY_WIRE")),
            "same-origin Emby test must include stored api_key"
        );
        assert!(
            captured.iter().any(|c| c
                .headers
                .iter()
                .any(|(k, v)| k == "authorization" && v == &expected_rclone_basic)),
            "same-origin Rclone test must include stored basic_auth password"
        );
        assert!(
            captured
                .iter()
                .any(|c| c.uri.starts_with("/api/public/settings")),
            "same-origin Alist test must reach /api/public/settings"
        );
        assert!(
            captured
                .iter()
                .any(|c| c.uri.contains("INERT_WECHAT_BOT_KEY_WIRE")),
            "same-origin WeChat bot test must include stored bot_webhook_key"
        );
        assert!(
            captured
                .iter()
                .any(|c| c.uri.contains("INERT_WECHAT_APPSECRET_WIRE")),
            "same-origin WeChat app test must include stored appsecret"
        );
        assert!(
            captured.iter().any(|c| c
                .headers
                .iter()
                .any(|(k, v)| k == "authorization" && v == "Bearer INERT_CUSTOM_AUTH_WIRE")),
            "same-origin Custom notify test must include stored Authorization header"
        );
        assert!(
            captured.iter().any(|c| c
                .headers
                .iter()
                .any(|(k, v)| k == "x-webhook-token" && v == "INERT_WH_HDR_WIRE")
                && c.headers.iter().any(|(k, _)| k == "x-strmflow-signature")),
            "same-origin Outbound webhook test must include stored header and HMAC signature"
        );
        let mp_same_origin_reqs: Vec<&CapturedReq> = captured
            .iter()
            .filter(|c| c.uri.starts_with("/api/v1/system/env"))
            .collect();
        assert_eq!(
            mp_same_origin_reqs.len(),
            2,
            "both MoviePilot test and sync-templates must hit /api/v1/system/env"
        );
        for req in mp_same_origin_reqs {
            assert!(
                req.headers
                    .iter()
                    .any(|(k, v)| k == "x-api-key" && v == "INERT_MOVIEPILOT_KEY_WIRE"),
                "same-origin MoviePilot request must include stored X-API-KEY: {:?}",
                req
            );
        }
    }

    // Explicit clear_api_key must suppress X-API-KEY even on a matching origin
    let stored_count_before_clear = stored_reqs.lock().len();
    let mut cleared_mp = red.moviepilot.clone();
    cleared_mp.clear_api_key = true;
    for mp_uri in ["/api/moviepilot/test", "/api/moviepilot/sync-templates"] {
        let r = post(mp_uri, serde_json::to_value(&cleared_mp).unwrap()).await;
        assert_eq!(r.status(), StatusCode::OK);
    }
    {
        let captured = stored_reqs.lock();
        let clear_reqs = &captured[stored_count_before_clear..];
        assert_eq!(clear_reqs.len(), 2);
        for req in clear_reqs {
            assert!(req.uri.starts_with("/api/v1/system/env"));
            assert!(
                !req.headers.iter().any(|(k, _)| k == "x-api-key"),
                "clear_api_key=true must omit X-API-KEY on matching origin: {:?}",
                req
            );
        }
    }

    // --- B. Different origin: none of the five handlers may send stored secrets to other_origin ---
    let mut other_emby = red.emby_servers[0].clone();
    other_emby.host = other_origin.clone();
    let _ = post("/api/emby/test", serde_json::to_value(&other_emby).unwrap()).await;

    let mut other_rclone = red.rclone_targets[0].clone();
    other_rclone.host = other_origin.clone();
    let _ = post(
        "/api/test/rclone",
        serde_json::to_value(&other_rclone).unwrap(),
    )
    .await;

    let mut other_alist = red.alist_targets[0].clone();
    other_alist.host = other_origin.clone();
    let _ = post(
        "/api/test/alist",
        serde_json::to_value(&other_alist).unwrap(),
    )
    .await;

    let mut other_notify_cfg = red.clone();
    other_notify_cfg.wechat.proxy_url = other_origin.clone();
    other_notify_cfg.custom_notify.url = format!("{}/notify", other_origin);
    let _ = post(
        "/api/test/notify",
        json!({ "channel": "wechat", "config": other_notify_cfg }),
    )
    .await;

    let mut other_wechat_app = other_notify_cfg.clone();
    other_wechat_app.wechat.mode = "app".into();
    let _ = post(
        "/api/test/notify",
        json!({ "channel": "wechat", "config": other_wechat_app }),
    )
    .await;

    let _ = post(
        "/api/test/notify",
        json!({ "channel": "custom", "config": other_notify_cfg }),
    )
    .await;

    let mut other_hook = red.outbound_webhooks[0].clone();
    other_hook.url = format!("{}/hook", other_origin);
    let _ = post(
        "/api/test/outbound-webhook",
        json!({
            "hook": other_hook,
            "test_path": "/Movies/a.strm",
            "action": "create"
        }),
    )
    .await;

    let mut other_mp = red.moviepilot.clone();
    other_mp.host = other_origin.clone();
    for mp_uri in ["/api/moviepilot/test", "/api/moviepilot/sync-templates"] {
        let r = post(mp_uri, serde_json::to_value(&other_mp).unwrap()).await;
        assert_eq!(r.status(), StatusCode::OK);
    }

    let mut other_tg = red.telegram.clone();
    other_tg.api_base_url = other_origin.clone();
    let _ = post(
        "/api/telegram/template/test",
        json!({
            "event": "realtime_strm",
            "scenario": "single",
            "mode": "html",
            "telegram": other_tg
        }),
    )
    .await;

    let leaked = other_reqs.lock();
    assert_eq!(
        leaked
            .iter()
            .filter(|req| req.uri.starts_with("/api/v1/system/env"))
            .count(),
        2,
        "mismatched-origin MoviePilot requests must reach other_origin without stored key"
    );
    for req in leaked.iter() {
        for secret in [
            "INERT_EMBY_KEY_WIRE",
            "INERT_RCLONE_PASS_WIRE",
            expected_rclone_basic.as_str(),
            "INERT_ALIST_TOKEN_WIRE",
            "INERT_WECHAT_BOT_KEY_WIRE",
            "INERT_WECHAT_APPSECRET_WIRE",
            "INERT_CUSTOM_AUTH_WIRE",
            "INERT_WH_HDR_WIRE",
            "INERT_WH_SECRET_WIRE",
            "INERT_MOVIEPILOT_KEY_WIRE",
            "INERT_TG_TOKEN_WIRE",
            "INERT_TMDB_KEY_WIRE",
        ] {
            assert!(
                !req.uri.contains(secret),
                "mismatched-origin request URI leaked secret {}: {:?}",
                secret,
                req
            );
            assert!(
                !req.headers.iter().any(|(_, v)| v.contains(secret)),
                "mismatched-origin request header leaked secret {}: {:?}",
                secret,
                req
            );
        }
        assert!(
            !req.headers.iter().any(|(k, _)| k == "x-strmflow-signature"),
            "mismatched-origin webhook must not sign with stored secret: {:?}",
            req
        );
        if req.uri.starts_with("/api/v1/system/env") {
            assert!(
                !req.headers.iter().any(|(k, _)| k == "x-api-key"),
                "mismatched-origin MoviePilot request must omit X-API-KEY: {:?}",
                req
            );
        }
    }
}

#[tokio::test]
async fn test_moviepilot_routes_enforce_auth_and_hydrate_api_key() {
    use axum::body::to_bytes;
    use axum::extract::Request as AxumRequest;
    use tower::ServiceExt;

    let captured_keys: Arc<Mutex<Vec<Option<String>>>> = Arc::new(Mutex::new(Vec::new()));
    let cap_clone = Arc::clone(&captured_keys);
    let mock_app = axum::Router::new().route(
        "/api/v1/system/env",
        axum::routing::get(move |req: AxumRequest| {
            let cap = Arc::clone(&cap_clone);
            async move {
                let key = req
                    .headers()
                    .get("x-api-key")
                    .and_then(|v| v.to_str().ok())
                    .map(str::to_string);
                cap.lock().push(key);
                Json(json!({
                    "success": true,
                    "data": {
                        "MOVIE_RENAME_FORMAT": "{{title}} ({{year}})/{{title}} {{videoFormat}}{{fileExt}}",
                        "TV_RENAME_FORMAT": "{{title}}/Season {{season}}/{{title}} {{season_episode}}{{fileExt}}"
                    }
                }))
            }
        }),
    );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let mock_origin = format!("http://{}", addr);
    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, mock_app).await;
    });

    let tmp = tempfile::TempDir::new().unwrap();
    let mut cfg = AppConfig::default();
    cfg.auth.enabled = true;
    let api_token = cfg.auth.api_token.clone();
    cfg.server.outbound_allowlist = vec!["127.0.0.1".to_string()];
    cfg.moviepilot.enabled = true;
    cfg.moviepilot.host = mock_origin.clone();
    cfg.moviepilot.api_key = "STORED_MOVIEPILOT_KEY".into();
    cfg.moviepilot.timeout_seconds = 5;

    let state = build_test_api_state(tmp.path(), &cfg);
    let app = build_router(state);

    let send_post = |uri: &str, token: Option<&str>, payload: serde_json::Value| {
        let app = app.clone();
        let uri = uri.to_string();
        let token = token.map(str::to_string);
        async move {
            let mut builder = Request::builder()
                .method("POST")
                .uri(&uri)
                .header(header::CONTENT_TYPE, "application/json");
            if let Some(tok) = token {
                builder = builder.header(header::AUTHORIZATION, format!("Bearer {}", tok));
            }
            let req = builder
                .body(Body::from(serde_json::to_vec(&payload).unwrap()))
                .unwrap();
            let resp = app.oneshot(req).await.unwrap();
            let status = resp.status();
            let bytes = to_bytes(resp.into_body(), 64 * 1024).await.unwrap();
            let body: serde_json::Value = serde_json::from_slice(&bytes).unwrap_or(json!({}));
            (status, body)
        }
    };

    // Unauthenticated requests to all MoviePilot routes must be rejected with 401
    let mp_payload = json!({
        "enabled": true,
        "host": mock_origin,
        "api_key": "",
        "timeout_seconds": 5
    });
    for (uri, payload) in [
        ("/api/moviepilot/test", mp_payload.clone()),
        ("/api/moviepilot/sync-templates", mp_payload.clone()),
        (
            "/api/moviepilot/test-parse",
            json!({
                "sample": "Dune (2021)/Dune 2160p.mkv",
                "media_kind": "movie"
            }),
        ),
    ] {
        let (status, _) = send_post(uri, None, payload).await;
        assert_eq!(
            status,
            StatusCode::UNAUTHORIZED,
            "unauthenticated POST {} must return 401",
            uri
        );
    }
    assert!(
        captured_keys.lock().is_empty(),
        "unauthenticated requests must not reach upstream MoviePilot"
    );

    // Authenticated test and sync-templates hydrate stored key and return parsed rename formats
    for uri in ["/api/moviepilot/test", "/api/moviepilot/sync-templates"] {
        let (status, body) = send_post(uri, Some(&api_token), mp_payload.clone()).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body.get("connected").and_then(|v| v.as_bool()), Some(true));
        assert_eq!(
            body.get("movie_rename_format").and_then(|v| v.as_str()),
            Some("{{title}} ({{year}})/{{title}} {{videoFormat}}{{fileExt}}")
        );
        assert_eq!(
            body.get("tv_rename_format").and_then(|v| v.as_str()),
            Some("{{title}}/Season {{season}}/{{title}} {{season_episode}}{{fileExt}}")
        );
    }

    // Whitespace-only api_key falls back to the stored key on matching origin
    let (status, _) = send_post(
        "/api/moviepilot/test",
        Some(&api_token),
        json!({
            "enabled": true,
            "host": format!("{}/", mock_origin),
            "api_key": "   \t  ",
            "timeout_seconds": 5
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    // Explicit inline api_key overrides the stored key
    let (status, _) = send_post(
        "/api/moviepilot/sync-templates",
        Some(&api_token),
        json!({
            "enabled": true,
            "host": mock_origin,
            "api_key": "INLINE_OVERRIDE_KEY",
            "timeout_seconds": 5
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    // clear_api_key=true overrides both stored and inline keys
    let (status, _) = send_post(
        "/api/moviepilot/test",
        Some(&api_token),
        json!({
            "enabled": true,
            "host": mock_origin,
            "api_key": "INLINE_IGNORED_KEY",
            "clear_api_key": true,
            "timeout_seconds": 5
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let (status, _) = send_post(
        "/api/moviepilot/sync-templates",
        Some(&api_token),
        json!({
            "enabled": true,
            "host": mock_origin,
            "api_key": "",
            "clear_api_key": true,
            "timeout_seconds": 5
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    assert_eq!(
        *captured_keys.lock(),
        vec![
            Some("STORED_MOVIEPILOT_KEY".to_string()),
            Some("STORED_MOVIEPILOT_KEY".to_string()),
            Some("STORED_MOVIEPILOT_KEY".to_string()),
            Some("INLINE_OVERRIDE_KEY".to_string()),
            None,
            None,
        ]
    );

    // Authenticated test-parse succeeds with parsed specs and rejects blank input
    let (status, body) = send_post(
        "/api/moviepilot/test-parse",
        Some(&api_token),
        json!({
            "sample": "Dune (2021)/Dune 2160p REMUX.mkv",
            "media_kind": "movie",
            "movie_rename_format": "{{title}} ({{year}})/{{title}} {{videoFormat}} {{resourceType}}{{fileExt}}"
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        body.pointer("/specs/resolution").and_then(|v| v.as_str()),
        Some("2160p")
    );

    let (status, _) = send_post(
        "/api/moviepilot/test-parse",
        Some(&api_token),
        json!({
            "sample": "   "
        }),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    server.abort();
}

#[tokio::test]
async fn test_notification_titles_emit_plain_text_without_emojis() {
    use tower::ServiceExt;

    let captured: Arc<Mutex<Vec<serde_json::Value>>> = Arc::new(Mutex::new(Vec::new()));
    let cap_clone = Arc::clone(&captured);
    let mock_app = axum::Router::new().route(
        "/notify",
        axum::routing::post(move |Json(payload): Json<serde_json::Value>| {
            let cap = Arc::clone(&cap_clone);
            async move {
                cap.lock().push(payload);
                StatusCode::OK
            }
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(listener, mock_app).await;
    });

    let tmp = tempfile::TempDir::new().unwrap();
    let mut cfg = AppConfig::default();
    cfg.auth.enabled = false;
    cfg.server.outbound_allowlist = vec!["127.0.0.1".to_string()];
    cfg.emby_webhook.callback_secret = "notify-title-secret".into();
    cfg.emby_webhook.push_library_new_to_notify = true;
    cfg.custom_notify.enabled = true;
    cfg.custom_notify.url = format!("http://{}/notify", addr);
    cfg.custom_notify.method = "POST".into();
    cfg.custom_notify.body_template = r#"{"title":"{{title}}","content":"{{content}}"}"#.into();

    let state = build_test_api_state(tmp.path(), &cfg);

    // 1. Emby library.new notification title must be plain text without emojis
    let status = send_emby_webhook_request(
        state.clone(),
        "/api/webhook/emby?token=notify-title-secret",
        json!({
            "Event": "library.new",
            "Item": { "Name": "Frieren E01", "Path": "/Media/Frieren/E01.strm" }
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    // 2. Test message notify title must be plain text without emojis
    let app = build_router(state);
    let resp = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/test/notify")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    serde_json::to_vec(&json!({
                        "channel": "custom",
                        "config": cfg
                    }))
                    .unwrap(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);

    let payloads = captured.lock();
    assert_eq!(payloads.len(), 2);

    let emby_title = payloads[0]["title"].as_str().unwrap_or_default();
    assert_eq!(emby_title, "Emby 新媒体入库通知");
    assert!(!emby_title.contains('✨'));

    let test_title = payloads[1]["title"].as_str().unwrap_or_default();
    assert_eq!(test_title, "StrmFlow 通知管道连通性测试");
    assert!(!test_title.contains('🔔'));
}

#[tokio::test]
async fn test_action_sync_all_incremental_rejects_during_shutdown_and_drains_in_flight() {
    use tower::ServiceExt;

    let tmp = tempfile::TempDir::new().unwrap();
    let mut cfg = AppConfig::default();
    cfg.auth.enabled = false;
    let mut state = build_test_api_state(tmp.path(), &cfg);
    let (shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
    state.shutdown_rx = shutdown_rx.clone();
    state.coord = state.coord.with_shutdown_rx(shutdown_rx);

    // Seed two drives with start_page_token so action_sync_all_incremental has work to spawn.
    for id in ["drv-sd-1", "drv-sd-2"] {
        state
            .coord
            .db
            .upsert_drive(&DriveRecord {
                drive_id: id.into(),
                account_id: String::new(),
                watch_account_id: String::new(),
                pool_id: String::new(),
                pull_concurrency_mode: "auto".into(),
                pull_concurrency: 0,
                pull_stream_cap: 0,
                pull_calibrated_at: None,
                drive_name: format!("Drive {}", id),
                remark: String::new(),
                is_team_drive: true,
                start_page_token: "tok-1".into(),
                watch_channel_id: String::new(),
                watch_resource_id: String::new(),
                watch_expiration: None,
                total_nodes: 0,
                last_full_sync_at: None,
                last_inc_sync_at: None,
            })
            .await
            .unwrap();
    }

    // Hold all sync_all_semaphore permits so the first call spawns a tracked in-flight task
    // waiting on a permit, then trigger shutdown and verify it drains cleanly without starting syncs.
    let held_permits = Arc::clone(&state.sync_all_semaphore)
        .acquire_many_owned(SYNC_ALL_INCREMENTAL_CONCURRENCY as u32)
        .await
        .unwrap();

    let app = build_router(state.clone());
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/actions/sync-all-incremental")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);

    // Broadcast shutdown while the spawned task is waiting on permits.
    shutdown_tx.send(true).unwrap();

    // New requests after shutdown must be rejected with HTTP 503.
    let resp_503 = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/actions/sync-all-incremental")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp_503.status(), StatusCode::SERVICE_UNAVAILABLE);

    // The in-flight tracked task should exit promptly via shutdown_rx even while permits are held.
    assert!(
        state
            .coord
            .drain_background_tasks(Duration::from_secs(2))
            .await,
        "in-flight action_sync_all_incremental task should drain cleanly on shutdown"
    );
    drop(held_permits);
    assert!(
        !state.coord.has_active_work(),
        "no incremental sync jobs should have been started after shutdown"
    );
}

#[tokio::test]
async fn test_emby_webhook_multipart_enriches_library_metadata_and_poster() {
    use axum::routing::get;
    use tower::ServiceExt;

    let captured_custom = Arc::new(Mutex::new(Vec::<serde_json::Value>::new()));
    let custom_cap = Arc::clone(&captured_custom);

    let mock_app = axum::Router::new()
        .route(
            "/emby/Library/SelectableMediaFolders",
            get(|| async {
                Json(json!([{
                    "Name": "新番连载",
                    "SubFolders": [{ "Path": "/mnt2/strm/pilipili/动漫" }]
                }]))
            }),
        )
        .route(
            "/emby/Items",
            get(|| async {
                Json(json!({
                    "Items": [{
                        "Id": "series-42",
                        "Overview": "系列总剧情简介",
                        "CommunityRating": 8.6,
                        "ProviderIds": { "Tmdb": "261343", "Imdb": "tt35769369" }
                    }]
                }))
            }),
        )
        .route(
            "/emby/Items/series-42/Images/Primary",
            get(|| async {
                (
                    [(header::CONTENT_TYPE, "image/jpeg")],
                    vec![0xFFu8, 0xD8, 0xFF, 0xD9],
                )
            }),
        )
        .route(
            "/notify",
            axum::routing::post(move |Json(payload): Json<serde_json::Value>| {
                let cap = Arc::clone(&custom_cap);
                async move {
                    cap.lock().push(payload);
                    StatusCode::OK
                }
            }),
        );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let mock_handle = tokio::spawn(async move {
        let _ = axum::serve(listener, mock_app).await;
    });

    let tmp = tempfile::TempDir::new().unwrap();
    let mut cfg = AppConfig::default();
    cfg.auth.enabled = false;
    cfg.server.outbound_allowlist = vec!["127.0.0.1".to_string()];
    cfg.emby_webhook.callback_secret = "mp-secret".into();
    cfg.emby_webhook.push_library_new_to_notify = true;
    cfg.emby_servers.push(EmbyServerConfig {
        id: "emby-1".into(),
        name: "Genshin".into(),
        host: format!("http://{}", addr),
        public_host: String::new(),
        api_key: "test-key".into(),
        enabled: true,
        time_delay: 0,
        refresh_on_strm: true,
        refresh_on_metadata: false,
        refresh_on_wash: true,
        sync_subtitles_via_strm_assistant: false,
        path_mappings: Vec::new(),
    });
    cfg.custom_notify.enabled = true;
    cfg.custom_notify.url = format!("http://{}/notify", addr);
    cfg.custom_notify.method = "POST".into();
    cfg.custom_notify.body_template = r#"{"title":"{{title}}","content":"{{content}}"}"#.into();

    let state = build_test_api_state(tmp.path(), &cfg);
    let app = build_router(state.clone());

    let data_json = serde_json::to_string(&json!({
        "Event": "library.new",
        "Item": {
            "Id": "ep-99",
            "SeriesId": "series-42",
            "Type": "Episode",
            "Name": "第9话",
            "SeriesName": "弹珠汽水瓶里的千岁同学",
            "ParentIndexNumber": 1,
            "IndexNumber": 9,
            "Path": "/mnt2/strm/pilipili/动漫/千岁同学/Season 1/S01E09.strm"
        }
    }))
    .unwrap();
    let boundary = "----EmbyMultipartBoundary";
    let body = format!(
        "--{b}\r\nContent-Disposition: form-data; name=\"data\"\r\nContent-Type: application/json\r\n\r\n{json}\r\n--{b}--\r\n",
        b = boundary,
        json = data_json
    );

    let resp = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/webhook/emby?token=mp-secret")
                .header(
                    header::CONTENT_TYPE,
                    format!("multipart/form-data; boundary={}", boundary),
                )
                .body(Body::from(body))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);

    {
        let payloads = captured_custom.lock();
        assert_eq!(payloads.len(), 1);
        assert_eq!(payloads[0]["title"], "Emby 新媒体入库通知");
        let content = payloads[0]["content"].as_str().unwrap_or_default();
        assert!(content.contains("弹珠汽水瓶里的千岁同学 S01 E09"));
        assert!(content.contains("评分：8.6/10"));
        assert!(content.contains("媒体库：新番连载"));
        assert!(content.contains("TMDB ID：261343"));
        assert!(content.contains("IMDB ID：tt35769369"));
        assert!(content.contains("系列总剧情简介"));
    }

    state.coord.shutdown_log_writer().await;
    mock_handle.abort();
}

#[tokio::test]
async fn test_emby_force_refresh_rejects_unmatched_http_url_without_calling_emby() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use tower::ServiceExt;

    let tmp = tempfile::TempDir::new().unwrap();
    let emby_hits = Arc::new(AtomicUsize::new(0));
    let hits_clone = Arc::clone(&emby_hits);

    let mock_emby = Router::new().fallback(move || {
        let hits = Arc::clone(&hits_clone);
        async move {
            hits.fetch_add(1, Ordering::SeqCst);
            StatusCode::OK
        }
    });
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let mock_handle = tokio::spawn(async move {
        let _ = axum::serve(listener, mock_emby).await;
    });

    let mut cfg = AppConfig::default();
    cfg.emby_servers.push(EmbyServerConfig {
        id: "emby-primary".into(),
        name: "Primary".into(),
        enabled: true,
        host: format!("http://{}", addr),
        public_host: String::new(),
        api_key: "test-key".into(),
        time_delay: 1,
        refresh_on_strm: true,
        refresh_on_metadata: true,
        refresh_on_wash: true,
        sync_subtitles_via_strm_assistant: false,
        path_mappings: vec![],
    });

    let state = build_test_api_state(tmp.path(), &cfg);
    let token = state.coord.db.load_config().unwrap().auth.api_token;
    let app = build_router(state.clone());

    let resp = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/emby/force-refresh")
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::AUTHORIZATION, format!("Bearer {}", token))
                .body(Body::from(
                    json!({
                        "target_path": "https://unmatched.example.com/d/Movies/ep1.mkv"
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();

    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
    let body_bytes = to_bytes(resp.into_body(), 1024 * 1024).await.unwrap();
    let body_json: serde_json::Value = serde_json::from_slice(&body_bytes).unwrap();
    let err_msg = body_json["error"].as_str().unwrap_or_default();
    assert!(
        err_msg.contains("unmatched.example.com"),
        "expected clear validation error mentioning unmatched URL, got: {}",
        err_msg
    );
    assert_eq!(
        emby_hits.load(Ordering::SeqCst),
        0,
        "unmatched HTTP URL must make zero calls to Emby"
    );

    state.coord.shutdown_log_writer().await;
    mock_handle.abort();
}

#[tokio::test]
async fn test_emby_force_refresh_partial_failure_returns_counts_and_warn_log() {
    use axum::routing::{get, post};
    use tower::ServiceExt;

    let tmp = tempfile::TempDir::new().unwrap();
    let ok_emby = Router::new()
        .route(
            "/emby/Items",
            get(|| async { Json(json!({ "Items": [{ "Id": "ep-ok" }] })) }),
        )
        .route(
            "/emby/Items/:id/Refresh",
            post(|| async { StatusCode::NO_CONTENT }),
        );
    let ok_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let ok_addr = ok_listener.local_addr().unwrap();
    let ok_handle = tokio::spawn(async move {
        let _ = axum::serve(ok_listener, ok_emby).await;
    });

    let bad_emby = Router::new().route(
        "/emby/Items",
        get(|| async { StatusCode::INTERNAL_SERVER_ERROR }),
    );
    let bad_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let bad_addr = bad_listener.local_addr().unwrap();
    let bad_handle = tokio::spawn(async move {
        let _ = axum::serve(bad_listener, bad_emby).await;
    });

    let mut cfg = AppConfig::default();
    cfg.emby_servers.push(EmbyServerConfig {
        id: "emby-ok".into(),
        name: "Primary".into(),
        enabled: true,
        host: format!("http://{}", ok_addr),
        public_host: String::new(),
        api_key: "test-key".into(),
        time_delay: 0,
        refresh_on_strm: true,
        refresh_on_metadata: true,
        refresh_on_wash: true,
        sync_subtitles_via_strm_assistant: false,
        path_mappings: vec![],
    });
    cfg.emby_servers.push(EmbyServerConfig {
        id: "emby-bad".into(),
        name: "Secondary".into(),
        enabled: true,
        host: format!("http://{}", bad_addr),
        public_host: String::new(),
        api_key: "test-key".into(),
        time_delay: 0,
        refresh_on_strm: true,
        refresh_on_metadata: true,
        refresh_on_wash: true,
        sync_subtitles_via_strm_assistant: false,
        path_mappings: vec![],
    });

    let state = build_test_api_state(tmp.path(), &cfg);
    let mut log_rx = state.coord.log_tx.subscribe();
    let token = state.coord.db.load_config().unwrap().auth.api_token;
    let app = build_router(state.clone());

    let resp = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/emby/force-refresh")
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::AUTHORIZATION, format!("Bearer {}", token))
                .body(Body::from(
                    json!({
                        "target_path": "/strm/Movies/Demo.strm",
                        "replace_all_metadata": false,
                        "replace_all_images": true
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();

    assert_eq!(resp.status(), StatusCode::OK);
    let body_bytes = to_bytes(resp.into_body(), 1024 * 1024).await.unwrap();
    let body_json: serde_json::Value = serde_json::from_slice(&body_bytes).unwrap();
    assert_eq!(body_json["failed_count"], 1);
    assert_eq!(body_json["partial_failure"], true);
    let results = body_json["results"].as_array().unwrap();
    assert_eq!(results.len(), 2);
    assert!(results[0].as_str().unwrap().contains("Emby [Primary]"));
    assert!(results[1]
        .as_str()
        .unwrap()
        .contains("Emby [Secondary] 刷新失败"));

    let mut emitted = Vec::new();
    while let Ok(entry) = log_rx.try_recv() {
        if entry.scope == "EmbyForceRefresh" {
            emitted.push((entry.level, entry.message));
        }
    }
    assert!(
        emitted
            .iter()
            .any(|(lvl, msg)| lvl == "SUCCESS" && msg.contains("Emby [Primary]")),
        "expected SUCCESS log for Primary, got: {:?}",
        emitted
    );
    assert!(
        emitted
            .iter()
            .any(|(lvl, msg)| lvl == "WARN" && msg.contains("Emby [Secondary] 刷新失败")),
        "expected WARN log for Secondary, got: {:?}",
        emitted
    );

    state.coord.shutdown_log_writer().await;
    ok_handle.abort();
    bad_handle.abort();
}

#[tokio::test]
async fn test_emby_delete_webhook_supports_secondary_server_trailing_slash_and_confinement() {
    let tmp = tempfile::TempDir::new().unwrap();
    let strm_root_primary = tmp.path().join("strm_primary");
    let strm_root_secondary = tmp.path().join("strm_secondary");
    let sibling_dir = tmp.path().join("strm_secondary2");
    std::fs::create_dir_all(strm_root_primary.join("ShowA")).unwrap();
    std::fs::create_dir_all(strm_root_secondary.join("Anime")).unwrap();
    std::fs::create_dir_all(sibling_dir.join("Anime")).unwrap();

    let sec_ep1 = strm_root_secondary.join("Anime").join("ep1.strm");
    let sec_ep2 = strm_root_secondary.join("Anime").join("ep2.strm");
    let sibling_ep = sibling_dir.join("Anime").join("keep.strm");
    std::fs::write(&sec_ep1, "http://example.com/ep1.mkv").unwrap();
    std::fs::write(&sec_ep2, "http://example.com/ep2.mkv").unwrap();
    std::fs::write(&sibling_ep, "http://example.com/keep.mkv").unwrap();

    let mut cfg = AppConfig::default();
    cfg.emby_webhook.callback_secret = "multi-secret".into();
    cfg.emby_webhook.sync_delete_enabled = true;
    cfg.emby_servers = vec![
        EmbyServerConfig {
            id: "emby-1".into(),
            name: "PrimaryEmby".into(),
            enabled: true,
            host: "http://127.0.0.1:8096".into(),
            public_host: String::new(),
            api_key: String::new(),
            time_delay: 1,
            refresh_on_strm: true,
            refresh_on_metadata: true,
            refresh_on_wash: true,
            sync_subtitles_via_strm_assistant: false,
            path_mappings: vec![PathRule {
                from_prefix: format!("{}/", strm_root_primary.to_string_lossy()),
                to_prefix: "/media/primary/".into(),
            }],
        },
        EmbyServerConfig {
            id: "emby-2".into(),
            name: "SecondaryEmby".into(),
            enabled: true,
            host: "http://127.0.0.1:8097".into(),
            public_host: String::new(),
            api_key: String::new(),
            time_delay: 1,
            refresh_on_strm: true,
            refresh_on_metadata: true,
            refresh_on_wash: true,
            sync_subtitles_via_strm_assistant: false,
            path_mappings: vec![PathRule {
                from_prefix: format!("{}/", strm_root_secondary.to_string_lossy()),
                to_prefix: "/media/secondary/".into(),
            }],
        },
    ];

    let state = build_test_api_state(tmp.path(), &cfg);
    let task_primary = sample_sync_task("t_pri", &strm_root_primary.to_string_lossy());
    let task_secondary = sample_sync_task("t_sec", &strm_root_secondary.to_string_lossy());
    state.coord.db.upsert_task(&task_primary).await.unwrap();
    state.coord.db.upsert_task(&task_secondary).await.unwrap();

    // Secondary server matched via payload Server.Name with trailing-slash mapping.
    let status1 = send_emby_webhook_request(
        state.clone(),
        "/api/webhook/emby?token=multi-secret",
        json!({
            "Event": "library.deleted",
            "Server": { "Id": "remote-emby-2", "Name": "SecondaryEmby" },
            "Item": { "Name": "Ep1", "Path": "/media/secondary/Anime/ep1.strm" }
        }),
    )
    .await;
    assert_eq!(status1, StatusCode::OK);
    assert!(
        !sec_ep1.exists(),
        "secondary server confined .strm must be deleted via payload server match"
    );

    // Secondary server matched via optional server_id query parameter.
    let status2 = send_emby_webhook_request(
        state.clone(),
        "/api/webhook/emby?token=multi-secret&server_id=emby-2",
        json!({
            "Event": "library.deleted",
            "Item": { "Name": "Ep2", "Path": "/media/secondary/Anime/ep2.strm" }
        }),
    )
    .await;
    assert_eq!(status2, StatusCode::OK);
    assert!(
        !sec_ep2.exists(),
        "secondary server confined .strm must be deleted via server_id query parameter"
    );

    // Sibling prefix must never rewrite into strm_root_secondary and remains untouched.
    let status3 = send_emby_webhook_request(
        state.clone(),
        "/api/webhook/emby?token=multi-secret&server_id=emby-2",
        json!({
            "Event": "library.deleted",
            "Item": { "Name": "Keep", "Path": "/media/secondary2/Anime/keep.strm" }
        }),
    )
    .await;
    assert_eq!(status3, StatusCode::OK);
    assert!(
        sibling_ep.exists(),
        "sibling directory .strm outside configured roots must remain untouched"
    );

    state.coord.shutdown_log_writer().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn test_emby_delete_webhook_guards_locks_subtitles_and_circuit_breaker() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let default_root = tmp.path().join("default_root");
    let task_base = tmp.path().join("task_base");
    let mapping_override = tmp.path().join("mapped_anime");
    std::fs::create_dir_all(default_root.join("Movie")).unwrap();
    std::fs::create_dir_all(&task_base).unwrap();
    std::fs::create_dir_all(mapping_override.join("Show")).unwrap();

    let default_strm = default_root.join("Movie").join("Film.strm");
    let default_nfo = default_root.join("Movie").join("Film.nfo");
    let default_srt = default_root.join("Movie").join("Film.zh.srt");
    std::fs::write(&default_strm, "/mnt/Movie/Film.mkv").unwrap();
    std::fs::write(&default_nfo, "<movie/>").unwrap();
    std::fs::write(&default_srt, "1\n00:00:01,000 --> 00:00:02,000\nhi\n").unwrap();

    let ep1_strm = mapping_override.join("Show").join("Ep01.strm");
    let ep1_nfo = mapping_override.join("Show").join("Ep01.nfo");
    let ep1_srt = mapping_override.join("Show").join("Ep01.zh.srt");
    let ep2_strm = mapping_override.join("Show").join("Ep02.strm");
    let ep3_strm = mapping_override.join("Show").join("Ep03.strm");
    let ep4_strm = mapping_override.join("Show").join("Ep04.strm");
    std::fs::write(&ep1_strm, "/mnt/Show/Ep01.mkv").unwrap();
    std::fs::write(&ep1_nfo, "<episodedetails/>").unwrap();
    std::fs::write(&ep1_srt, "1\n00:00:01,000 --> 00:00:02,000\nsub\n").unwrap();
    std::fs::write(&ep2_strm, "/mnt/Show/Ep02.mkv").unwrap();
    std::fs::write(&ep3_strm, "/mnt/Show/Ep03.mkv").unwrap();
    std::fs::write(&ep4_strm, "/mnt/Show/Ep04.mkv").unwrap();

    let mut cfg = AppConfig::default();
    cfg.logging.log_save_enabled = false;
    cfg.strm_defaults.default_strm_output_root = default_root.to_string_lossy().to_string();
    cfg.emby_webhook.callback_secret = "guard-secret".into();
    cfg.emby_webhook.sync_delete_enabled = true;
    cfg.emby_servers.push(EmbyServerConfig {
        id: "emby-guard".into(),
        name: "GuardEmby".into(),
        enabled: true,
        host: "http://127.0.0.1:8096".into(),
        public_host: String::new(),
        api_key: String::new(),
        time_delay: 1,
        refresh_on_strm: true,
        refresh_on_metadata: true,
        refresh_on_wash: true,
        sync_subtitles_via_strm_assistant: false,
        path_mappings: vec![
            PathRule {
                from_prefix: default_root.to_string_lossy().to_string(),
                to_prefix: "/emby_default".into(),
            },
            PathRule {
                from_prefix: mapping_override.to_string_lossy().to_string(),
                to_prefix: "/emby_mapped".into(),
            },
        ],
    });

    let mut state = build_test_api_state(tmp.path(), &cfg);
    state.blocking_fs_semaphore = Arc::new(tokio::sync::Semaphore::new(1));
    let mut task = sample_sync_task("t_emby_guard", &task_base.to_string_lossy());
    task.folder_mappings = vec![TaskFolderMapping {
        cloud_path: "/Drive/Anime".into(),
        cloud_folder_id: "fid_anime".into(),
        strm_sub_dir: mapping_override.to_string_lossy().to_string(),
        local_mount_path: String::new(),
    }];
    task.enable_paired_orphan_gc = true;
    task.protect_subtitles_on_delete = true;
    task.clean_empty_folders = false;
    task.circuit_breaker_enabled = true;
    task.max_delete_count = 2;
    task.max_delete_ratio = 0.9;
    state.coord.db.upsert_task(&task).await.unwrap();

    // Global default root match must protect subtitles by default.
    let status_default = send_emby_webhook_request(
        state.clone(),
        "/api/webhook/emby?token=guard-secret",
        json!({
            "Event": "library.deleted",
            "Item": { "Name": "Film", "Path": "/emby_default/Movie/Film.strm" }
        }),
    )
    .await;
    assert_eq!(status_default, StatusCode::OK);
    assert!(!default_strm.exists());
    assert!(!default_nfo.exists(), "paired .nfo should be GC'd");
    assert!(
        default_srt.exists(),
        "global default root delete must protect subtitles by default"
    );

    // Hold strm_dir_locks on the mapped folder root and verify library.deleted waits.
    let held_guard = state
        .coord
        .lock_for_strm_dirs_cancellable(std::slice::from_ref(&mapping_override), None)
        .await
        .unwrap();
    let state_bg = state.clone();
    let mut ep1_handle = tokio::spawn(async move {
        send_emby_webhook_request(
            state_bg,
            "/api/webhook/emby?token=guard-secret",
            json!({
                "Event": "library.deleted",
                "Item": { "Name": "Ep01", "Path": "/emby_mapped/Show/Ep01.strm" }
            }),
        )
        .await
    });
    assert!(
        tokio::time::timeout(Duration::from_millis(80), &mut ep1_handle)
            .await
            .is_err(),
        "Emby delete webhook must wait while strm_dir_locks is held"
    );
    assert!(ep1_strm.exists());
    // While waiting on strm_dir_locks, the webhook must NOT hold blocking_fs_semaphore.
    let free_permit = state.blocking_fs_semaphore.try_acquire();
    assert!(
        free_permit.is_ok(),
        "Emby delete webhook must release blocking_fs_semaphore before awaiting strm_dir_locks"
    );
    drop(free_permit);

    drop(held_guard);
    let status1 = tokio::time::timeout(Duration::from_secs(2), ep1_handle)
        .await
        .expect("Emby delete webhook must complete once strm_dir_locks is released")
        .unwrap();
    assert_eq!(status1, StatusCode::OK);
    assert!(!ep1_strm.exists());
    assert!(!ep1_nfo.exists());
    assert!(
        ep1_srt.exists(),
        "matched task with protect_subtitles_on_delete=true must preserve paired subtitle"
    );

    // Second delete is still within max_delete_count = 2.
    let status2 = send_emby_webhook_request(
        state.clone(),
        "/api/webhook/emby?token=guard-secret",
        json!({
            "Event": "library.deleted",
            "Item": { "Name": "Ep02", "Path": "/emby_mapped/Show/Ep02.strm" }
        }),
    )
    .await;
    assert_eq!(status2, StatusCode::OK);
    assert!(!ep2_strm.exists());

    // Third delete in the sliding window exceeds max_delete_count = 2 and must trip breaker.
    let status3 = send_emby_webhook_request(
        state.clone(),
        "/api/webhook/emby?token=guard-secret",
        json!({
            "Event": "library.deleted",
            "Item": { "Name": "Ep03", "Path": "/emby_mapped/Show/Ep03.strm" }
        }),
    )
    .await;
    assert_eq!(status3, StatusCode::OK);
    assert!(
        ep3_strm.exists(),
        "third Emby delete exceeding task max_delete_count must be halted by circuit breaker"
    );

    let pending_after_ep3 = state.coord.db.list_pending_approvals().await.unwrap();
    assert_eq!(pending_after_ep3.len(), 1);
    let emby_batch_id = pending_after_ep3[0].id.clone();

    // Seed an unrelated sync DeleteCircuitBreaker batch for the same task; Emby coalescing must not overwrite it.
    let sync_batch = PendingApprovalBatch {
        id: "sync-batch-keep".into(),
        kind: ApprovalBatchKind::DeleteCircuitBreaker,
        task_id: task.id.clone(),
        task_name: task.name.clone(),
        created_at: chrono::Utc::now(),
        reason: "全量同步触发防炸库熔断".into(),
        breaker_meta: None,
        delete_strm_paths: vec!["/other/sync_item.strm".into()],
        delete_folder_paths: Vec::new(),
        delete_meta_paths: Vec::new(),
        oversized_meta_items: Vec::new(),
    };
    state
        .coord
        .db
        .save_pending_approval(&sync_batch)
        .await
        .unwrap();

    // Fourth delete and a duplicate third delete must coalesce into the existing open Emby batch.
    for (name, path) in [
        ("Ep04", "/emby_mapped/Show/Ep04.strm"),
        ("Ep03", "/emby_mapped/Show/Ep03.strm"),
    ] {
        let status = send_emby_webhook_request(
            state.clone(),
            "/api/webhook/emby?token=guard-secret",
            json!({
                "Event": "library.deleted",
                "Item": { "Name": name, "Path": path }
            }),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
    }
    assert!(
        ep4_strm.exists(),
        "fourth Emby delete while circuit breaker is tripped must also be halted"
    );

    let pending = state.coord.db.list_pending_approvals().await.unwrap();
    assert_eq!(
        pending.len(),
        2,
        "bulk Emby deletes must coalesce into one open Emby batch while keeping sync batch intact"
    );
    let emby_batch = pending
        .iter()
        .find(|b| b.id == emby_batch_id)
        .expect("coalesced Emby batch must keep its original ID");
    assert_eq!(emby_batch.task_id, task.id);
    assert_eq!(
        emby_batch.delete_strm_paths,
        vec![
            crate::path_utils::canonicalize_clean(&ep3_strm)
                .unwrap()
                .to_string_lossy()
                .to_string(),
            crate::path_utils::canonicalize_clean(&ep4_strm)
                .unwrap()
                .to_string_lossy()
                .to_string(),
        ]
    );
    assert!(
        pending.iter().any(|b| b.id == "sync-batch-keep"),
        "non-Emby circuit-breaker batch for the same task must remain separate"
    );
    let has_delete_guard_warn = state
        .coord
        .log_ring
        .lock()
        .iter()
        .any(|l| l.level == "WARN" && l.scope == "DeleteGuard");
    assert!(
        has_delete_guard_warn,
        "circuit breaker trip on Emby webhook must emit a DeleteGuard WARN log"
    );

    state.coord.shutdown_log_writer().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn test_emby_delete_webhook_fails_closed_on_sqlite_timeout_and_shutdown_faults() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let strm_root = tmp.path().join("strm_faults");
    std::fs::create_dir_all(strm_root.join("Movie")).unwrap();

    let target_strm = strm_root.join("Movie").join("FaultCase.strm");
    std::fs::write(&target_strm, "/mnt/Movie/FaultCase.mkv").unwrap();

    let mut cfg = AppConfig::default();
    cfg.logging.log_save_enabled = false;
    cfg.strm_defaults.default_strm_output_root = strm_root.to_string_lossy().to_string();
    cfg.emby_webhook.callback_secret = "fault-secret".into();
    cfg.emby_webhook.sync_delete_enabled = true;
    cfg.emby_servers.push(EmbyServerConfig {
        id: "emby-fault".into(),
        name: "FaultEmby".into(),
        enabled: true,
        host: "http://127.0.0.1:8096".into(),
        public_host: String::new(),
        api_key: String::new(),
        time_delay: 1,
        refresh_on_strm: true,
        refresh_on_metadata: true,
        refresh_on_wash: true,
        sync_subtitles_via_strm_assistant: false,
        path_mappings: vec![PathRule {
            from_prefix: strm_root.to_string_lossy().to_string(),
            to_prefix: "/emby_fault".into(),
        }],
    });

    let (shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
    let mut state = build_test_api_state(tmp.path(), &cfg);
    let sem = Arc::new(tokio::sync::Semaphore::new(1));
    state.blocking_fs_semaphore = Arc::clone(&sem);
    state.coord = state
        .coord
        .with_blocking_fs_semaphore(Arc::clone(&sem))
        .with_blocking_fs_timeouts(Duration::from_millis(60), Duration::from_millis(120))
        .with_shutdown_rx(shutdown_rx);

    let task = sample_sync_task("t_emby_fault", &strm_root.to_string_lossy());
    state.coord.db.upsert_task(&task).await.unwrap();

    // Genuine missing file preserves HTTP 200.
    let status_missing = send_emby_webhook_request(
        state.clone(),
        "/api/webhook/emby?token=fault-secret",
        json!({
            "Event": "library.deleted",
            "Item": { "Name": "Missing", "Path": "/emby_fault/Movie/DoesNotExist.strm" }
        }),
    )
    .await;
    assert_eq!(status_missing, StatusCode::OK);

    // Holding strm_dir_locks beyond the interactive timeout returns HTTP 503.
    let held_lock = state
        .coord
        .lock_for_strm_dirs_cancellable(std::slice::from_ref(&strm_root), None)
        .await
        .unwrap();
    let status_lock_timeout = send_emby_webhook_request(
        state.clone(),
        "/api/webhook/emby?token=fault-secret",
        json!({
            "Event": "library.deleted",
            "Item": { "Name": "FaultCase", "Path": "/emby_fault/Movie/FaultCase.strm" }
        }),
    )
    .await;
    assert_eq!(status_lock_timeout, StatusCode::SERVICE_UNAVAILABLE);
    assert!(target_strm.exists());
    drop(held_lock);

    // Saturating blocking_fs_semaphore beyond the timeout returns HTTP 503.
    let held_permit = Arc::clone(&sem).acquire_owned().await.unwrap();
    let status_sem_timeout = send_emby_webhook_request(
        state.clone(),
        "/api/webhook/emby?token=fault-secret",
        json!({
            "Event": "library.deleted",
            "Item": { "Name": "FaultCase", "Path": "/emby_fault/Movie/FaultCase.strm" }
        }),
    )
    .await;
    assert_eq!(status_sem_timeout, StatusCode::SERVICE_UNAVAILABLE);
    assert!(target_strm.exists());
    drop(held_permit);

    // Dropping sync_tasks forces a SQLite error in list_tasks and must return HTTP 503.
    {
        let raw_conn = rusqlite::Connection::open(tmp.path().join("test.db")).unwrap();
        raw_conn.execute_batch("DROP TABLE sync_tasks;").unwrap();
    }
    let status_db_err = send_emby_webhook_request(
        state.clone(),
        "/api/webhook/emby?token=fault-secret",
        json!({
            "Event": "library.deleted",
            "Item": { "Name": "FaultCase", "Path": "/emby_fault/Movie/FaultCase.strm" }
        }),
    )
    .await;
    assert_eq!(status_db_err, StatusCode::SERVICE_UNAVAILABLE);
    assert!(
        target_strm.exists(),
        "SQLite list_tasks error must fail closed without falling back to default_strm_output_root"
    );
    let has_db_err_log = state
        .coord
        .log_ring
        .lock()
        .iter()
        .any(|l| l.level == "ERROR" && l.scope == "EmbyDeleteSync");
    assert!(
        has_db_err_log,
        "SQLite error on Emby delete webhook must emit an ERROR EmbyDeleteSync log"
    );

    // Signaling shutdown cancels the webhook and returns HTTP 503.
    shutdown_tx.send(true).unwrap();
    let status_shutdown = send_emby_webhook_request(
        state.clone(),
        "/api/webhook/emby?token=fault-secret",
        json!({
            "Event": "library.deleted",
            "Item": { "Name": "FaultCase", "Path": "/emby_fault/Movie/FaultCase.strm" }
        }),
    )
    .await;
    assert_eq!(status_shutdown, StatusCode::SERVICE_UNAVAILABLE);
    assert!(target_strm.exists());

    state.coord.shutdown_log_writer().await;
}

#[cfg(unix)]
#[tokio::test]
async fn test_emby_delete_webhook_returns_500_on_non_notfound_filesystem_io_error() {
    use std::os::unix::fs::PermissionsExt;

    struct RestoreMode {
        path: PathBuf,
    }
    impl Drop for RestoreMode {
        fn drop(&mut self) {
            let _ = std::fs::set_permissions(&self.path, std::fs::Permissions::from_mode(0o755));
        }
    }

    let tmp = tempfile::tempdir().expect("tempdir");
    let strm_root = tmp.path().join("strm_io_fault");
    let movie_dir = strm_root.join("Movie");
    std::fs::create_dir_all(&movie_dir).unwrap();
    let target_strm = movie_dir.join("Protected.strm");
    std::fs::write(&target_strm, "/mnt/Movie/Protected.mkv").unwrap();

    let mut cfg = AppConfig::default();
    cfg.logging.log_save_enabled = false;
    cfg.emby_webhook.callback_secret = "io-secret".into();
    cfg.emby_webhook.sync_delete_enabled = true;
    cfg.emby_servers.push(EmbyServerConfig {
        id: "emby-io".into(),
        name: "IoEmby".into(),
        enabled: true,
        host: "http://127.0.0.1:8096".into(),
        public_host: String::new(),
        api_key: String::new(),
        time_delay: 1,
        refresh_on_strm: true,
        refresh_on_metadata: true,
        refresh_on_wash: true,
        sync_subtitles_via_strm_assistant: false,
        path_mappings: vec![PathRule {
            from_prefix: strm_root.to_string_lossy().to_string(),
            to_prefix: "/emby_io".into(),
        }],
    });

    let state = build_test_api_state(tmp.path(), &cfg);
    let task = sample_sync_task("t_emby_io", &strm_root.to_string_lossy());
    state.coord.db.upsert_task(&task).await.unwrap();

    std::fs::set_permissions(&movie_dir, std::fs::Permissions::from_mode(0o555)).unwrap();
    let _restore = RestoreMode {
        path: movie_dir.clone(),
    };

    let status = send_emby_webhook_request(
        state.clone(),
        "/api/webhook/emby?token=io-secret",
        json!({
            "Event": "library.deleted",
            "Item": { "Name": "Protected", "Path": "/emby_io/Movie/Protected.strm" }
        }),
    )
    .await;
    assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
    assert!(target_strm.exists());
    let has_io_err_log = state.coord.log_ring.lock().iter().any(|l| {
        l.level == "ERROR" && l.scope == "EmbyDeleteSync" && l.message.contains("文件系统 I/O 错误")
    });
    assert!(
        has_io_err_log,
        "non-NotFound filesystem I/O error must emit an ERROR EmbyDeleteSync log"
    );

    state.coord.shutdown_log_writer().await;
}

#[tokio::test]
async fn test_emby_debounced_season_drop_defers_enrichment_and_runs_single_pass_on_flush() {
    use std::sync::atomic::{AtomicUsize, Ordering};

    let tmp = tempfile::TempDir::new().unwrap();
    let emby_items_hits = Arc::new(AtomicUsize::new(0));
    let emby_folders_hits = Arc::new(AtomicUsize::new(0));
    let mp_hits = Arc::new(AtomicUsize::new(0));
    let captured_custom = Arc::new(parking_lot::Mutex::new(Vec::<serde_json::Value>::new()));
    let (delivered_tx, mut delivered_rx) = tokio::sync::watch::channel(false);

    let items_srv = Arc::clone(&emby_items_hits);
    let folders_srv = Arc::clone(&emby_folders_hits);
    let mp_srv = Arc::clone(&mp_hits);
    let custom_srv = Arc::clone(&captured_custom);
    let done_tx = delivered_tx.clone();

    let mock_router = axum::Router::new()
        .route(
            "/emby/Items",
            axum::routing::get(move || {
                let hits = Arc::clone(&items_srv);
                async move {
                    hits.fetch_add(1, Ordering::SeqCst);
                    Json(json!({
                        "Items": [
                            {
                                "Id": "series-season-drop",
                                "Type": "Series",
                                "Name": "Frieren",
                                "Overview": "Enriched series overview",
                                "CommunityRating": 9.2,
                                "ProductionYear": 2023,
                                "ProviderIds": { "Tmdb": "209867" }
                            }
                        ]
                    }))
                }
            }),
        )
        .route(
            "/emby/Library/SelectableMediaFolders",
            axum::routing::get(move || {
                let hits = Arc::clone(&folders_srv);
                async move {
                    hits.fetch_add(1, Ordering::SeqCst);
                    Json(json!([
                        {
                            "Name": "AnimeLibrary",
                            "SubFolders": [{ "Path": "/media/anime" }]
                        }
                    ]))
                }
            }),
        )
        .route(
            "/api/v1/media/recognize",
            axum::routing::get(move || {
                let hits = Arc::clone(&mp_srv);
                async move {
                    hits.fetch_add(1, Ordering::SeqCst);
                    Json(json!({
                        "meta_info": { "resource_pix": "1080p" },
                        "media_info": { "tmdb_id": 209867 }
                    }))
                }
            }),
        )
        .route(
            "/notify",
            axum::routing::post(move |Json(body): Json<serde_json::Value>| {
                let cap = Arc::clone(&custom_srv);
                let tx = done_tx.clone();
                async move {
                    cap.lock().push(body);
                    let _ = tx.send(true);
                    StatusCode::OK
                }
            }),
        );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let mock_handle = tokio::spawn(async move {
        let _ = axum::serve(listener, mock_router).await;
    });

    let mut cfg = AppConfig::default();
    cfg.emby_webhook.callback_secret = "debounce-secret".into();
    cfg.emby_webhook.push_library_new_to_notify = true;
    cfg.telegram.enabled = true;
    cfg.telegram.notify_emby_event = true;
    cfg.telegram.emby_aggregate_window_secs = 1;
    cfg.emby_servers.push(EmbyServerConfig {
        id: "emby-debounce".into(),
        name: "MockEmby".into(),
        enabled: true,
        host: format!("http://{}", addr),
        public_host: String::new(),
        api_key: "emby-key".into(),
        time_delay: 1,
        refresh_on_strm: true,
        refresh_on_metadata: true,
        refresh_on_wash: true,
        sync_subtitles_via_strm_assistant: false,
        path_mappings: vec![],
    });
    cfg.moviepilot.enabled = true;
    cfg.moviepilot.host = format!("http://{}", addr);
    cfg.moviepilot.enable_recognize_fallback = true;
    cfg.custom_notify.enabled = true;
    cfg.custom_notify.name = "MockNotify".into();
    cfg.custom_notify.url = format!("http://{}/notify", addr);
    cfg.custom_notify.method = "POST".into();
    cfg.custom_notify.body_template = r#"{"title":"{{title}}","content":"{{content}}"}"#.into();

    let state = build_test_api_state(tmp.path(), &cfg);

    for (ep, path, provider_ids) in [
        (1u32, "/media/anime/Frieren/Season 1/S01E01.strm", json!({})),
        (
            2u32,
            "/media/anime/Frieren/Season 1/S01E02.strm",
            json!({ "Imdb": "tt22248376" }),
        ),
        (3u32, "/media/anime/Frieren/Season 1/S01E03.strm", json!({})),
    ] {
        let status = send_emby_webhook_request(
            state.clone(),
            "/api/webhook/emby?token=debounce-secret",
            json!({
                "Event": "library.new",
                "Item": {
                    "Id": format!("ep-{}", ep),
                    "SeriesId": "series-season-drop",
                    "Type": "Episode",
                    "Name": format!("Episode {}", ep),
                    "SeriesName": "Frieren",
                    "ParentIndexNumber": 1,
                    "IndexNumber": ep,
                    "Path": path,
                    "ProviderIds": provider_ids
                }
            }),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
    }

    assert_eq!(
        emby_items_hits.load(Ordering::SeqCst),
        0,
        "debounced webhooks must return HTTP 200 without inline Emby item enrichment"
    );
    assert_eq!(
        emby_folders_hits.load(Ordering::SeqCst),
        0,
        "debounced webhooks must return HTTP 200 without inline Emby library lookup"
    );
    assert_eq!(
        mp_hits.load(Ordering::SeqCst),
        0,
        "debounced webhooks must return HTTP 200 without inline MoviePilot calls"
    );

    tokio::time::timeout(Duration::from_secs(5), delivered_rx.wait_for(|&done| done))
        .await
        .expect("debounced season batch should flush and deliver notification")
        .unwrap();

    assert_eq!(
        emby_items_hits.load(Ordering::SeqCst),
        1,
        "flushed season batch must run Emby item enrichment once"
    );
    assert_eq!(
        emby_folders_hits.load(Ordering::SeqCst),
        1,
        "flushed season batch must run Emby library lookup once"
    );
    assert!(
        mp_hits.load(Ordering::SeqCst) <= 1,
        "flushed season batch must run MoviePilot recognize at most once"
    );

    let payloads = captured_custom.lock().clone();
    assert_eq!(payloads.len(), 1);
    let content = payloads[0]["content"].as_str().unwrap_or_default();
    assert!(
        content.contains("S01 E01-E03"),
        "expected merged episode range S01 E01-E03, got: {}",
        content
    );
    assert!(
        content.contains("9.2/10"),
        "expected enriched rating, got: {}",
        content
    );
    assert!(
        content.contains("AnimeLibrary"),
        "expected enriched library name, got: {}",
        content
    );
    assert!(
        content.contains("Enriched series overview"),
        "expected enriched overview, got: {}",
        content
    );
    assert!(
        content.contains("tt22248376"),
        "expected episode 2 fallback imdb_id to be preserved via merge_emby_cards, got: {}",
        content
    );

    assert!(
        state
            .coord
            .dispatcher
            .shutdown_drain(Duration::from_secs(2))
            .await
    );
    state.coord.shutdown_log_writer().await;
    mock_handle.abort();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn test_emby_library_new_multi_server_routing_and_unknown_server_guard() {
    use std::sync::atomic::{AtomicUsize, Ordering};

    let tmp = tempfile::tempdir().expect("tempdir");

    let primary_items_hits = Arc::new(AtomicUsize::new(0));
    let primary_folders_hits = Arc::new(AtomicUsize::new(0));
    let primary_ancestors_hits = Arc::new(AtomicUsize::new(0));
    let primary_images_hits = Arc::new(AtomicUsize::new(0));

    let p_items = Arc::clone(&primary_items_hits);
    let p_folders = Arc::clone(&primary_folders_hits);
    let p_ancestors = Arc::clone(&primary_ancestors_hits);
    let p_images = Arc::clone(&primary_images_hits);

    let primary_router = Router::new()
        .route(
            "/emby/Items",
            axum::routing::get(move || {
                let hits = Arc::clone(&p_items);
                async move {
                    hits.fetch_add(1, Ordering::SeqCst);
                    Json(json!({
                        "Items": [{
                            "Id": "item-1",
                            "Type": "Movie",
                            "Name": "PrimaryWrongMovie",
                            "Overview": "Primary overview should not be used",
                            "CommunityRating": 5.0
                        }]
                    }))
                }
            }),
        )
        .route(
            "/emby/Library/SelectableMediaFolders",
            axum::routing::get(move || {
                let hits = Arc::clone(&p_folders);
                async move {
                    hits.fetch_add(1, Ordering::SeqCst);
                    Json(json!([{ "Name": "PrimaryLibrary", "SubFolders": [{ "Path": "/media/primary" }] }]))
                }
            }),
        )
        .route(
            "/emby/Items/:id/Ancestors",
            axum::routing::get(move || {
                let hits = Arc::clone(&p_ancestors);
                async move {
                    hits.fetch_add(1, Ordering::SeqCst);
                    Json(json!([{ "Type": "CollectionFolder", "Name": "PrimaryAncestorLib" }]))
                }
            }),
        )
        .route(
            "/emby/Items/:id/Images/Backdrop/0",
            axum::routing::get(move || {
                let hits = Arc::clone(&p_images);
                async move {
                    hits.fetch_add(1, Ordering::SeqCst);
                    (
                        [(axum::http::header::CONTENT_TYPE, "image/jpeg")],
                        b"PRIMARY_COVER".to_vec(),
                    )
                }
            }),
        );

    let secondary_items_hits = Arc::new(AtomicUsize::new(0));
    let secondary_folders_hits = Arc::new(AtomicUsize::new(0));
    let secondary_ancestors_hits = Arc::new(AtomicUsize::new(0));
    let secondary_images_hits = Arc::new(AtomicUsize::new(0));

    let s_items = Arc::clone(&secondary_items_hits);
    let s_folders = Arc::clone(&secondary_folders_hits);
    let s_ancestors = Arc::clone(&secondary_ancestors_hits);
    let s_images = Arc::clone(&secondary_images_hits);

    let secondary_router = Router::new()
        .route(
            "/emby/Items",
            axum::routing::get(move || {
                let hits = Arc::clone(&s_items);
                async move {
                    hits.fetch_add(1, Ordering::SeqCst);
                    Json(json!({
                        "Items": [{
                            "Id": "sec-movie-1",
                            "Type": "Movie",
                            "Name": "SecondaryFilm",
                            "Overview": "Secondary enriched overview",
                            "CommunityRating": 8.9,
                            "ProductionYear": 2025
                        }]
                    }))
                }
            }),
        )
        .route(
            "/emby/Library/SelectableMediaFolders",
            axum::routing::get(move || {
                let hits = Arc::clone(&s_folders);
                async move {
                    hits.fetch_add(1, Ordering::SeqCst);
                    Json(json!([]))
                }
            }),
        )
        .route(
            "/emby/Items/:id/Ancestors",
            axum::routing::get(move || {
                let hits = Arc::clone(&s_ancestors);
                async move {
                    hits.fetch_add(1, Ordering::SeqCst);
                    Json(json!([{ "Type": "CollectionFolder", "Name": "SecondaryCinema" }]))
                }
            }),
        )
        .route(
            "/emby/Items/:id/Images/Backdrop/0",
            axum::routing::get(move || {
                let hits = Arc::clone(&s_images);
                async move {
                    hits.fetch_add(1, Ordering::SeqCst);
                    (
                        [(axum::http::header::CONTENT_TYPE, "image/jpeg")],
                        b"SECONDARY_COVER".to_vec(),
                    )
                }
            }),
        );

    let captured_custom = Arc::new(parking_lot::Mutex::new(Vec::<serde_json::Value>::new()));
    let custom_srv = Arc::clone(&captured_custom);
    let notify_router = Router::new().route(
        "/notify",
        axum::routing::post(move |Json(body): Json<serde_json::Value>| {
            let cap = Arc::clone(&custom_srv);
            async move {
                cap.lock().push(body);
                StatusCode::OK
            }
        }),
    );

    let primary_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let primary_addr = primary_listener.local_addr().unwrap();
    let primary_handle = tokio::spawn(async move {
        let _ = axum::serve(primary_listener, primary_router).await;
    });

    let secondary_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let secondary_addr = secondary_listener.local_addr().unwrap();
    let secondary_handle = tokio::spawn(async move {
        let _ = axum::serve(secondary_listener, secondary_router).await;
    });

    let notify_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let notify_addr = notify_listener.local_addr().unwrap();
    let notify_handle = tokio::spawn(async move {
        let _ = axum::serve(notify_listener, notify_router).await;
    });

    let mut cfg = AppConfig::default();
    cfg.logging.log_save_enabled = false;
    cfg.emby_webhook.callback_secret = "multi-new-secret".into();
    cfg.emby_webhook.push_library_new_to_notify = true;
    cfg.telegram.emby_aggregate_window_secs = 0;
    cfg.emby_servers = vec![
        EmbyServerConfig {
            id: "emby-1".into(),
            name: "PrimaryEmby".into(),
            enabled: true,
            host: format!("http://{}", primary_addr),
            public_host: "https://primary.emby.test".into(),
            api_key: "primary-key".into(),
            time_delay: 1,
            refresh_on_strm: true,
            refresh_on_metadata: true,
            refresh_on_wash: true,
            sync_subtitles_via_strm_assistant: false,
            path_mappings: vec![PathRule {
                from_prefix: "/strm/primary/".into(),
                to_prefix: "/media/primary/".into(),
            }],
        },
        EmbyServerConfig {
            id: "emby-2".into(),
            name: "SecondaryEmby".into(),
            enabled: true,
            host: format!("http://{}", secondary_addr),
            public_host: "https://secondary.emby.test".into(),
            api_key: "secondary-key".into(),
            time_delay: 1,
            refresh_on_strm: true,
            refresh_on_metadata: true,
            refresh_on_wash: true,
            sync_subtitles_via_strm_assistant: false,
            path_mappings: vec![PathRule {
                from_prefix: "/strm/secondary/".into(),
                to_prefix: "/media/secondary/".into(),
            }],
        },
    ];
    cfg.custom_notify.enabled = true;
    cfg.custom_notify.name = "MultiNotify".into();
    cfg.custom_notify.url = format!("http://{}/notify", notify_addr);
    cfg.custom_notify.method = "POST".into();
    cfg.custom_notify.body_template = r#"{"title":"{{title}}","content":"{{content}}"}"#.into();

    let state = build_test_api_state(tmp.path(), &cfg);

    // Explicit query server_id routes /emby/Items, library lookup, ancestors, cover proxy, and public_host to secondary.
    let status_qid = send_emby_webhook_request(
        state.clone(),
        "/api/webhook/emby?token=multi-new-secret&server_id=emby-2",
        json!({
            "Event": "library.new",
            "Item": {
                "Id": "sec-movie-1",
                "Type": "Movie",
                "Name": "SecondaryFilm",
                "Path": "/unmapped/SecondaryFilm.strm"
            }
        }),
    )
    .await;
    assert_eq!(status_qid, StatusCode::OK);

    // Payload Server.Name without server_id routes enrichment to secondary.
    let status_name = send_emby_webhook_request(
        state.clone(),
        "/api/webhook/emby?token=multi-new-secret",
        json!({
            "Event": "library.new",
            "Server": { "Id": "remote-emby-uuid", "Name": "SecondaryEmby" },
            "Item": {
                "Id": "sec-movie-2",
                "Type": "Movie",
                "Name": "SecondaryByName",
                "Path": "/unmapped/SecondaryByName.strm"
            }
        }),
    )
    .await;
    assert_eq!(status_name, StatusCode::OK);

    // Longest-prefix path_mappings fallback without server_id or payload server metadata routes to secondary.
    let status_path = send_emby_webhook_request(
        state.clone(),
        "/api/webhook/emby?token=multi-new-secret",
        json!({
            "Event": "library.new",
            "Item": {
                "Id": "sec-movie-3",
                "Type": "Movie",
                "Name": "SecondaryByPath",
                "Path": "/media/secondary/Movies/SecondaryByPath.strm"
            }
        }),
    )
    .await;
    assert_eq!(status_path, StatusCode::OK);

    // Explicit unknown server_id must never query the primary Emby server or emit primary public_host.
    let status_unknown = send_emby_webhook_request(
        state.clone(),
        "/api/webhook/emby?token=multi-new-secret&server_id=unknown-node",
        json!({
            "Event": "library.new",
            "Item": {
                "Id": "foreign-item-99",
                "Type": "Movie",
                "Name": "ForeignFilm",
                "Path": "/media/primary/ForeignFilm.strm"
            }
        }),
    )
    .await;
    assert_eq!(status_unknown, StatusCode::OK);

    assert_eq!(
        primary_items_hits.load(Ordering::SeqCst),
        0,
        "primary Emby /emby/Items must never be queried for secondary or unknown server_id requests"
    );
    assert_eq!(
        primary_folders_hits.load(Ordering::SeqCst),
        0,
        "primary Emby library folders must never be queried"
    );
    assert_eq!(
        primary_ancestors_hits.load(Ordering::SeqCst),
        0,
        "primary Emby ancestors must never be queried"
    );
    assert_eq!(
        primary_images_hits.load(Ordering::SeqCst),
        0,
        "primary Emby cover images must never be queried"
    );

    assert_eq!(secondary_items_hits.load(Ordering::SeqCst), 3);
    assert!(secondary_folders_hits.load(Ordering::SeqCst) >= 1);
    assert_eq!(secondary_ancestors_hits.load(Ordering::SeqCst), 3);
    assert_eq!(secondary_images_hits.load(Ordering::SeqCst), 3);

    let payloads = captured_custom.lock().clone();
    assert_eq!(payloads.len(), 4);
    for (idx, payload) in payloads.iter().take(3).enumerate() {
        let content = payload["content"].as_str().unwrap_or_default();
        assert!(
            content.contains("https://secondary.emby.test"),
            "notification {} must contain secondary public_host, got: {}",
            idx,
            content
        );
        assert!(
            content.contains("SecondaryCinema"),
            "notification {} must contain secondary library name, got: {}",
            idx,
            content
        );
        assert!(
            content.contains("Secondary enriched overview"),
            "notification {} must contain secondary overview, got: {}",
            idx,
            content
        );
    }

    let unknown_content = payloads[3]["content"].as_str().unwrap_or_default();
    assert!(
        !unknown_content.contains("https://primary.emby.test"),
        "unknown server_id notification must not emit primary public_host, got: {}",
        unknown_content
    );
    assert!(
        !unknown_content.contains("Primary overview"),
        "unknown server_id notification must not include primary metadata, got: {}",
        unknown_content
    );

    state.coord.shutdown_log_writer().await;
    primary_handle.abort();
    secondary_handle.abort();
    notify_handle.abort();
}

#[tokio::test]
async fn test_emby_library_deleted_ignores_unknown_disabled_and_mismatched_explicit_server_id() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let strm_root_primary = tmp.path().join("strm_primary");
    let strm_root_secondary = tmp.path().join("strm_secondary");
    std::fs::create_dir_all(strm_root_primary.join("Anime")).unwrap();
    std::fs::create_dir_all(strm_root_secondary.join("Movies")).unwrap();

    let primary_mapped_strm = strm_root_primary.join("Anime").join("mapped.strm");
    let primary_direct_strm = strm_root_primary.join("Anime").join("direct.strm");
    std::fs::write(&primary_mapped_strm, "/mnt/primary/Anime/mapped.mkv").unwrap();
    std::fs::write(&primary_direct_strm, "/mnt/primary/Anime/direct.mkv").unwrap();

    let mut cfg = AppConfig::default();
    cfg.emby_webhook.callback_secret = "delete-guard-secret".into();
    cfg.emby_webhook.sync_delete_enabled = true;
    cfg.emby_servers = vec![
        EmbyServerConfig {
            id: "emby-primary".into(),
            name: "PrimaryEmby".into(),
            enabled: true,
            host: "http://127.0.0.1:8096".into(),
            public_host: String::new(),
            api_key: String::new(),
            time_delay: 1,
            refresh_on_strm: true,
            refresh_on_metadata: true,
            refresh_on_wash: true,
            sync_subtitles_via_strm_assistant: false,
            path_mappings: vec![PathRule {
                from_prefix: format!("{}/", strm_root_primary.to_string_lossy()),
                to_prefix: "/media/primary/".into(),
            }],
        },
        EmbyServerConfig {
            id: "emby-secondary".into(),
            name: "SecondaryEmby".into(),
            enabled: true,
            host: "http://127.0.0.1:8097".into(),
            public_host: String::new(),
            api_key: String::new(),
            time_delay: 1,
            refresh_on_strm: true,
            refresh_on_metadata: true,
            refresh_on_wash: true,
            sync_subtitles_via_strm_assistant: false,
            path_mappings: vec![PathRule {
                from_prefix: format!("{}/", strm_root_secondary.to_string_lossy()),
                to_prefix: "/media/secondary/".into(),
            }],
        },
        EmbyServerConfig {
            id: "emby-disabled".into(),
            name: "DisabledEmby".into(),
            enabled: false,
            host: "http://127.0.0.1:8098".into(),
            public_host: String::new(),
            api_key: String::new(),
            time_delay: 1,
            refresh_on_strm: true,
            refresh_on_metadata: true,
            refresh_on_wash: true,
            sync_subtitles_via_strm_assistant: false,
            path_mappings: vec![PathRule {
                from_prefix: format!("{}/", strm_root_primary.to_string_lossy()),
                to_prefix: "/media/primary/".into(),
            }],
        },
    ];

    let state = build_test_api_state(tmp.path(), &cfg);
    let task_primary = sample_sync_task("t_pri_guard", &strm_root_primary.to_string_lossy());
    let task_secondary = sample_sync_task("t_sec_guard", &strm_root_secondary.to_string_lossy());
    state.coord.db.upsert_task(&task_primary).await.unwrap();
    state.coord.db.upsert_task(&task_secondary).await.unwrap();

    let direct_path_str = primary_direct_strm.to_string_lossy().replace('\\', "/");

    for (server_id, item_path, label) in [
        (
            "unknown-node",
            "/media/primary/Anime/mapped.strm",
            "unknown server_id with mapped path",
        ),
        (
            "unknown-node",
            direct_path_str.as_str(),
            "unknown server_id with direct STRM-root path",
        ),
        (
            "emby-disabled",
            "/media/primary/Anime/mapped.strm",
            "disabled server_id with mapped path",
        ),
        (
            "emby-disabled",
            direct_path_str.as_str(),
            "disabled server_id with direct STRM-root path",
        ),
        (
            "emby-secondary",
            "/media/primary/Anime/mapped.strm",
            "explicit enabled secondary server_id with primary-only mapped path",
        ),
    ] {
        let uri = format!(
            "/api/webhook/emby?token=delete-guard-secret&server_id={}",
            server_id
        );
        let status = send_emby_webhook_request(
            state.clone(),
            &uri,
            json!({
                "Event": "library.deleted",
                "Item": { "Name": "GuardedItem", "Path": item_path }
            }),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "failed case: {}", label);
        assert!(
            primary_mapped_strm.exists(),
            "primary mapped .strm must not be deleted for {}",
            label
        );
        assert!(
            primary_direct_strm.exists(),
            "primary direct .strm must not be deleted for {}",
            label
        );
    }

    let warn_logs: Vec<String> = state
        .coord
        .log_ring
        .lock()
        .iter()
        .filter(|l| l.level == "WARN" && l.scope == "EmbyDeleteSync")
        .map(|l| l.message.clone())
        .collect();
    assert!(
        warn_logs.iter().any(|m| m.contains("unknown-node")),
        "expected EmbyDeleteSync WARN log for unknown-node, got: {:?}",
        warn_logs
    );
    assert!(
        warn_logs.iter().any(|m| m.contains("emby-disabled")),
        "expected EmbyDeleteSync WARN log for emby-disabled, got: {:?}",
        warn_logs
    );

    state.coord.shutdown_log_writer().await;
}

#[tokio::test]
async fn test_telegram_studio_validate_transpile_and_test_routes() {
    use axum::routing::post as axum_post;
    use tower::ServiceExt;

    let sent_payloads = Arc::new(Mutex::new(Vec::<serde_json::Value>::new()));
    let tg_mock = axum::Router::new().route(
        "/botSTUDIO_HTTP_TOK/sendMessage",
        axum_post({
            let out = Arc::clone(&sent_payloads);
            move |Json(body): Json<serde_json::Value>| async move {
                out.lock().push(body);
                Json(json!({ "ok": true }))
            }
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let tg_addr = listener.local_addr().unwrap();
    let srv_handle = tokio::spawn(async move {
        let _ = axum::serve(listener, tg_mock).await;
    });

    let tmp = tempfile::TempDir::new().unwrap();
    let mut cfg = AppConfig::default();
    cfg.auth.enabled = false;
    cfg.server.outbound_allowlist = vec!["127.0.0.1".to_string()];
    cfg.telegram.enabled = true;
    cfg.telegram.api_base_url = format!("http://{}", tg_addr);
    cfg.telegram.bot_token = "STUDIO_HTTP_TOK".into();
    cfg.telegram.chat_id = "-100900".into();
    cfg.telegram.tmdb_api_key = "STORED_TMDB_KEY".into();

    let state = build_test_api_state(tmp.path(), &cfg);
    let db = state.coord.db.clone();
    let app = build_router(state.clone());

    let post_json = |uri: &str, payload: serde_json::Value| {
        let app = app.clone();
        let uri = uri.to_string();
        async move {
            let resp = app
                .oneshot(
                    Request::builder()
                        .method("POST")
                        .uri(&uri)
                        .header(header::CONTENT_TYPE, "application/json")
                        .body(Body::from(serde_json::to_vec(&payload).unwrap()))
                        .unwrap(),
                )
                .await
                .unwrap();
            let status = resp.status();
            let bytes = axum::body::to_bytes(resp.into_body(), 2 * 1024 * 1024)
                .await
                .unwrap();
            let body: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
            (status, body)
        }
    };

    // Validate valid draft
    let (status, valid_res) = post_json(
        "/api/telegram/template/validate",
        json!({
            "event": "realtime_strm",
            "preset": "compact",
            "standard_template": "<b>{{task_name}}</b>\n{{details_html}}",
            "rich_html": "<p><b>{{task_name}}</b></p>"
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(valid_res["valid"], true);
    assert!(valid_res["standard_errors"].as_array().unwrap().is_empty());
    assert!(valid_res["rich_errors"].as_array().unwrap().is_empty());
    assert!(!valid_res["previews"].as_array().unwrap().is_empty());

    // Validate invalid draft
    let (status, invalid_res) = post_json(
        "/api/telegram/template/validate",
        json!({
            "event": "realtime_strm",
            "preset": "compact",
            "standard_template": "<script>alert(1)</script>{{#if task_name}}unclosed",
            "rich_html": "<iframe src=\"https://evil.example\"></iframe>{{#if task_name}}"
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(invalid_res["valid"], false);
    assert!(!invalid_res["standard_errors"]
        .as_array()
        .unwrap()
        .is_empty());
    assert!(!invalid_res["rich_errors"].as_array().unwrap().is_empty());

    // Transpile standard template to rich HTML and empty fallback
    let (status, transpile_res) = post_json(
        "/api/telegram/template/transpile",
        json!({
            "event": "realtime_strm",
            "standard_template": "<b>实时同步 · {{task_name}}</b>\n{{details_html}}\n<i>{{timestamp_html}}</i>"
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let rich_html = transpile_res["rich_html"].as_str().unwrap_or_default();
    assert!(rich_html.contains("<p><b>实时同步 · {{task_name}}</b></p>"));
    assert!(rich_html.contains("{{changes_diff_html}}"));
    assert!(rich_html.contains("<footer>"));

    let (status, empty_transpile) = post_json(
        "/api/telegram/template/transpile",
        json!({
            "event": "emby_event",
            "standard_template": ""
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(!empty_transpile["rich_html"]
        .as_str()
        .unwrap_or_default()
        .trim()
        .is_empty());

    // Live Studio test dispatch with stored bot_token + tmdb_api_key handling
    let red = redact_config(cfg.clone());
    let (status, test_res) = post_json(
        "/api/telegram/template/test",
        json!({
            "event": "realtime_strm",
            "scenario": "single",
            "mode": "html",
            "telegram": red.telegram
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(test_res["message"]
        .as_str()
        .unwrap_or_default()
        .contains("单目录"));
    assert_eq!(sent_payloads.lock().len(), 1);
    assert_eq!(sent_payloads.lock()[0]["chat_id"], "-100900");
    assert_eq!(sent_payloads.lock()[0]["parse_mode"], "HTML");

    // clear_tmdb_api_key must not mutate persisted config in DB
    let mut cleared_tg = red.telegram.clone();
    cleared_tg.clear_tmdb_api_key = true;
    let (status, _) = post_json(
        "/api/telegram/template/test",
        json!({
            "event": "sync_task",
            "scenario": "single",
            "mode": "plain",
            "telegram": cleared_tg
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(sent_payloads.lock().len(), 2);
    assert!(sent_payloads.lock()[1].get("parse_mode").is_none());
    assert_eq!(
        db.load_config().unwrap().telegram.tmdb_api_key,
        "STORED_TMDB_KEY"
    );

    srv_handle.abort();
    state.coord.shutdown_log_writer().await;
}
