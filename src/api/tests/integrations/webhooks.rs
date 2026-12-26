use super::super::*;
use super::*;
use crate::api::test_support::*;
use axum::body::Body;
use axum::http::{header, Request, StatusCode};
use serde_json::json;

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
async fn test_regex_preview_and_emby_webhook_payload_boundaries() {
    use tower::ServiceExt;

    let (_tmp, db, app) = build_test_app();
    let mut cfg = db.load_config().unwrap();
    cfg.auth.enabled = false;
    cfg.emby_webhook.callback_secret = "emby-boundary-secret".to_string();
    db.save_config(&cfg).await.unwrap();

    let invalid_regex_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/test/regex-preview")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({
                        "sample_path": "/media/Movies/Test.mkv",
                        "rules": [{ "regex": "[unclosed", "replacement": "/out" }]
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(invalid_regex_resp.status(), StatusCode::BAD_REQUEST);

    let valid_regex_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/test/regex-preview")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({
                        "sample_path": "/media/Movies/Test.mkv",
                        "rules": [{ "regex": "^/media/", "replacement": "/library/" }]
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(valid_regex_resp.status(), StatusCode::OK);
    let preview_body = read_json_body(valid_regex_resp).await;
    assert_eq!(preview_body["output_path"], "/library/Movies/Test.mkv");
    assert_eq!(preview_body["matched"], true);

    let bad_json = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/webhook/emby?token=emby-boundary-secret")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from("{not-valid-json"))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(bad_json.status(), StatusCode::BAD_REQUEST);

    let oversized_json = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/webhook/emby?token=emby-boundary-secret")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(vec![b' '; 2 * 1024 * 1024 + 64]))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(oversized_json.status(), StatusCode::PAYLOAD_TOO_LARGE);

    let boundary = "----StrmFlowBoundary123";
    let missing_payload_multipart = format!(
        "--{b}\r\nContent-Disposition: form-data; name=\"other\"\r\n\r\nhello\r\n--{b}--\r\n",
        b = boundary
    );
    let mp_missing = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/webhook/emby?token=emby-boundary-secret")
                .header(
                    header::CONTENT_TYPE,
                    format!("MULTIPART/FORM-DATA; boundary={}", boundary),
                )
                .body(Body::from(missing_payload_multipart))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(mp_missing.status(), StatusCode::BAD_REQUEST);

    let valid_payload_multipart = format!(
        "--{b}\r\nContent-Disposition: form-data; name=\"payload\"\r\nContent-Type: application/json\r\n\r\n{{\"Event\":\"system.ping\"}}\r\n--{b}--\r\n",
        b = boundary
    );
    let mp_ok = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/webhook/emby?token=emby-boundary-secret")
                .header(
                    header::CONTENT_TYPE,
                    format!("MULTIPART/FORM-DATA; boundary={}", boundary),
                )
                .body(Body::from(valid_payload_multipart))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(mp_ok.status(), StatusCode::OK);
}
