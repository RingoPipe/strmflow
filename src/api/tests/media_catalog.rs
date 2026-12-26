use crate::api::test_support::*;
use crate::models::hash_password;
use axum::body::Body;
use axum::http::{header, Request, StatusCode};
use serde_json::json;
use tower::ServiceExt;

#[tokio::test]
async fn test_http_media_catalog_auth_csrf_and_validation_boundaries() {
    let (_tmp, db, app) = build_test_app();
    let mut cfg = db.load_config().unwrap();
    cfg.auth.enabled = true;
    cfg.auth.password = hash_password("MediaCatPass-001!");
    cfg.auth.api_token = "media-cat-token-001".to_string();
    db.save_config(&cfg).await.unwrap();

    let login_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/auth/login")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    r#"{"username":"admin","password":"MediaCatPass-001!"}"#,
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(login_resp.status(), StatusCode::OK);
    let cookie_pair = login_resp
        .headers()
        .get(header::SET_COOKIE)
        .and_then(|v| v.to_str().ok())
        .unwrap()
        .split(';')
        .next()
        .unwrap()
        .to_string();

    for uri in [
        "/api/media-catalog/entries?task_id=task-1",
        "/api/media-catalog/entry/task-1/folder-1",
        "/api/media-catalog/poster?title=Unknown",
        "/api/media-catalog/rules",
    ] {
        let unauth = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("GET")
                    .uri(uri)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(
            unauth.status(),
            StatusCode::UNAUTHORIZED,
            "GET {} must reject unauthenticated requests",
            uri
        );
    }

    let mutation_cases: [(&str, &str, serde_json::Value); 6] = [
        (
            "PUT",
            "/api/media-catalog/override",
            json!({ "task_id": "   ", "folder_id": "folder-1" }),
        ),
        (
            "POST",
            "/api/media-catalog/migrate",
            json!({ "src_task_id": "   ", "dst_task_id": "dst-1", "items": [] }),
        ),
        (
            "POST",
            "/api/media-catalog/merge-versions",
            json!({ "task_id": "   ", "target_release_group": "GroupA", "file_ids": [] }),
        ),
        (
            "POST",
            "/api/media-catalog/rules",
            json!({ "name": "   ", "src_task_id": "src-1", "dst_task_id": "dst-1" }),
        ),
        (
            "PUT",
            "/api/media-catalog/rules/rule-1",
            json!({ "name": "   ", "src_task_id": "src-1", "dst_task_id": "dst-1" }),
        ),
        (
            "POST",
            "/api/media-catalog/rules/rule-missing/run",
            json!({ "dry_run": true }),
        ),
    ];

    for (method, uri, payload) in mutation_cases {
        let body_str = payload.to_string();
        let unauth = app
            .clone()
            .oneshot(
                Request::builder()
                    .method(method)
                    .uri(uri)
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(body_str.clone()))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(
            unauth.status(),
            StatusCode::UNAUTHORIZED,
            "{} {} must reject unauthenticated requests",
            method,
            uri
        );

        let csrf_fail = app
            .clone()
            .oneshot(
                Request::builder()
                    .method(method)
                    .uri(uri)
                    .header(header::HOST, "127.0.0.1:8686")
                    .header(header::ORIGIN, "https://evil.example")
                    .header(header::COOKIE, &cookie_pair)
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(body_str.clone()))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(
            csrf_fail.status(),
            StatusCode::FORBIDDEN,
            "{} {} must enforce CSRF on cookie-authenticated mutations",
            method,
            uri
        );

        let authed = app
            .clone()
            .oneshot(
                Request::builder()
                    .method(method)
                    .uri(uri)
                    .header(header::AUTHORIZATION, "Bearer media-cat-token-001")
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(body_str))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(
            authed.status(),
            StatusCode::BAD_REQUEST,
            "{} {} invalid input should return 400",
            method,
            uri
        );
    }

    let empty_entries = app
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri("/api/media-catalog/entries?task_id=%20%20")
                .header(header::AUTHORIZATION, "Bearer media-cat-token-001")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(empty_entries.status(), StatusCode::BAD_REQUEST);

    let missing_entry = app
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri("/api/media-catalog/entry/no-such-task/no-such-folder")
                .header(header::AUTHORIZATION, "Bearer media-cat-token-001")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(missing_entry.status(), StatusCode::BAD_REQUEST);

    let empty_migrate_items = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/media-catalog/migrate")
                .header(header::AUTHORIZATION, "Bearer media-cat-token-001")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({
                        "src_task_id": "src-1",
                        "dst_task_id": "dst-1",
                        "items": []
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(empty_migrate_items.status(), StatusCode::BAD_REQUEST);

    let empty_merge_files = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/media-catalog/merge-versions")
                .header(header::AUTHORIZATION, "Bearer media-cat-token-001")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({
                        "task_id": "task-1",
                        "target_release_group": "GroupA",
                        "file_ids": []
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(empty_merge_files.status(), StatusCode::BAD_REQUEST);

    let missing_poster = app
        .oneshot(
            Request::builder()
                .method("GET")
                .uri("/api/media-catalog/poster?task_id=no-such-task&rel_path=Show")
                .header(header::AUTHORIZATION, "Bearer media-cat-token-001")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(missing_poster.status(), StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn test_http_media_catalog_rules_crud_and_validation() {
    let (_tmp, db, app) = build_test_app();
    let mut cfg = db.load_config().unwrap();
    cfg.auth.enabled = false;
    db.save_config(&cfg).await.unwrap();

    let invalid_rules = [
        json!({ "name": "   ", "src_task_id": "src-1", "dst_task_id": "dst-1" }),
        json!({ "name": "Rule A", "src_task_id": "", "dst_task_id": "dst-1" }),
        json!({ "name": "Rule B", "src_task_id": "src-1", "dst_task_id": "  " }),
        json!({
            "name": "Same Task Without Subpath",
            "src_task_id": " task-1 ",
            "dst_task_id": "task-1",
            "dst_subpath": "   "
        }),
        json!({
            "name": "Bad Cron",
            "src_task_id": "src-1",
            "dst_task_id": "dst-1",
            "cron_expr": "not-a-cron"
        }),
    ];

    for payload in invalid_rules {
        let resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/media-catalog/rules")
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(payload.to_string()))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(
            resp.status(),
            StatusCode::BAD_REQUEST,
            "invalid rule payload should be rejected: {}",
            payload
        );
    }

    let create_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/media-catalog/rules")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({
                        "id": "   ",
                        "name": "  Anime Archive  ",
                        "src_task_id": " task-1 ",
                        "dst_task_id": " task-1 ",
                        "dst_subpath": "  Archived  ",
                        "cron_expr": "  0 3 * * *  "
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(create_resp.status(), StatusCode::OK);
    let created = read_json_body(create_resp).await;
    let rule_id = created["id"].as_str().unwrap().to_string();
    assert!(!rule_id.trim().is_empty(), "blank id should auto-generate");
    assert_eq!(created["name"], "Anime Archive");
    assert_eq!(created["src_task_id"], "task-1");
    assert_eq!(created["dst_task_id"], "task-1");
    assert_eq!(created["dst_subpath"], "Archived");
    assert_eq!(created["cron_expr"], "0 3 * * *");

    let list_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri("/api/media-catalog/rules")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(list_resp.status(), StatusCode::OK);
    let listed = read_json_body(list_resp).await;
    assert_eq!(listed.as_array().unwrap().len(), 1);
    assert_eq!(listed[0]["id"], rule_id);

    let update_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("PUT")
                .uri(format!("/api/media-catalog/rules/{}", rule_id))
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({
                        "id": "ignored-body-id",
                        "name": "  Updated Rule  ",
                        "src_task_id": " src-2 ",
                        "dst_task_id": " dst-2 ",
                        "dst_subpath": "  Sub  ",
                        "cron_expr": " 30 4 * * * "
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(update_resp.status(), StatusCode::OK);
    let updated = read_json_body(update_resp).await;
    assert_eq!(updated["id"], rule_id);
    assert_eq!(updated["name"], "Updated Rule");
    assert_eq!(updated["src_task_id"], "src-2");
    assert_eq!(updated["dst_task_id"], "dst-2");
    assert_eq!(updated["dst_subpath"], "Sub");
    assert_eq!(updated["cron_expr"], "30 4 * * *");

    let del_missing = app
        .clone()
        .oneshot(
            Request::builder()
                .method("DELETE")
                .uri("/api/media-catalog/rules/does-not-exist")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(del_missing.status(), StatusCode::NOT_FOUND);

    let del_ok = app
        .clone()
        .oneshot(
            Request::builder()
                .method("DELETE")
                .uri(format!("/api/media-catalog/rules/{}", rule_id))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(del_ok.status(), StatusCode::OK);
    let del_body = read_json_body(del_ok).await;
    assert_eq!(del_body["deleted"], true);
    assert_eq!(del_body["id"], rule_id);

    let list_after = app
        .oneshot(
            Request::builder()
                .method("GET")
                .uri("/api/media-catalog/rules")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(list_after.status(), StatusCode::OK);
    assert_eq!(
        read_json_body(list_after).await.as_array().unwrap().len(),
        0
    );
}
