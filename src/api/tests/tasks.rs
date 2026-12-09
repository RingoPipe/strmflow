use crate::api::test_support::*;
use crate::models::*;
use axum::body::Body;
use axum::http::{header, Request, StatusCode};

#[tokio::test]
async fn test_http_task_create_and_update_validation() {
    use tower::ServiceExt;

    let (_tmp, db, app) = build_test_app();
    let token = db.load_config().unwrap().auth.api_token;
    let strm_tmp = tempfile::TempDir::new().unwrap();
    let strm_dir = strm_tmp.path().join("strm_out");
    std::fs::create_dir_all(&strm_dir).unwrap();
    let base_task = sample_valid_sync_task(&strm_dir);

    type TaskMutator = fn(&mut SyncTask);
    let invalid_cases: Vec<(&str, TaskMutator)> = vec![
        ("negative max_delete_ratio", |t| t.max_delete_ratio = -0.1),
        ("max_delete_ratio > 1.0", |t| t.max_delete_ratio = 1.5),
        ("num_threads > 512", |t| t.num_threads = 513),
        ("meta_download_cap > 512", |t| t.meta_download_cap = 513),
        ("empty strm_output_dir", |t| t.strm_output_dir.clear()),
        ("traversal in strm_output_dir", |t| {
            t.strm_output_dir = "/tmp/strm/../escape".into()
        }),
        ("traversal in local_mount_root", |t| {
            t.local_mount_root = "/mnt/../escape".into()
        }),
        ("traversal in folder_mappings.strm_sub_dir", |t| {
            t.folder_mappings[0].strm_sub_dir = "../escape".into()
        }),
        ("control chars in cloud_base_url", |t| {
            t.cloud_base_url = "smb://nas.local/media\r\ninjected".into()
        }),
    ];

    for (label, mutate) in invalid_cases {
        let mut candidate = base_task.clone();
        mutate(&mut candidate);
        let body = serde_json::to_string(&candidate).unwrap();

        let create_resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/tasks")
                    .header(header::CONTENT_TYPE, "application/json")
                    .header(header::AUTHORIZATION, format!("Bearer {}", token))
                    .body(Body::from(body.clone()))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(
            create_resp.status(),
            StatusCode::BAD_REQUEST,
            "POST /api/tasks must reject {} with 400",
            label
        );

        let update_resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("PUT")
                    .uri("/api/tasks/task-valid-1")
                    .header(header::CONTENT_TYPE, "application/json")
                    .header(header::AUTHORIZATION, format!("Bearer {}", token))
                    .body(Body::from(body))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(
            update_resp.status(),
            StatusCode::BAD_REQUEST,
            "PUT /api/tasks/:id must reject {} with 400",
            label
        );
    }

    // Absolute strm_sub_dir override pointing to a protected system directory is rejected by root confinement (403)
    let mut protected_override = base_task.clone();
    protected_override.folder_mappings[0].strm_sub_dir = "/etc".into();
    let protected_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/tasks")
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::AUTHORIZATION, format!("Bearer {}", token))
                .body(Body::from(
                    serde_json::to_string(&protected_override).unwrap(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(protected_resp.status(), StatusCode::FORBIDDEN);

    // Valid create and update succeed with 200 (including multi-SA 320 caps, custom schemes, and absolute strm_sub_dir override)
    let create_ok = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/tasks")
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::AUTHORIZATION, format!("Bearer {}", token))
                .body(Body::from(serde_json::to_string(&base_task).unwrap()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(create_ok.status(), StatusCode::OK);

    let override_dir = strm_tmp.path().join("strm_4k");
    let mut updated = base_task;
    updated.name = "Movies Sync Updated".into();
    updated.num_threads = 320;
    updated.meta_download_cap = 320;
    updated.cloud_link_type = CloudLinkType::Custom;
    updated.cloud_base_url = "smb://nas.local/media".into();
    updated.folder_mappings[0].strm_sub_dir = override_dir.to_string_lossy().to_string();
    let update_ok = app
        .clone()
        .oneshot(
            Request::builder()
                .method("PUT")
                .uri("/api/tasks/task-valid-1")
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::AUTHORIZATION, format!("Bearer {}", token))
                .body(Body::from(serde_json::to_string(&updated).unwrap()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(update_ok.status(), StatusCode::OK);

    let list_resp = app
        .oneshot(
            Request::builder()
                .uri("/api/tasks")
                .header(header::AUTHORIZATION, format!("Bearer {}", token))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(list_resp.status(), StatusCode::OK);
    let tasks = read_json_body(list_resp).await;
    assert_eq!(tasks[0]["name"], "Movies Sync Updated");
}
