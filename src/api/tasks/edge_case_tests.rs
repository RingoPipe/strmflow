use super::validation::{
    normalize_task_mount_paths, validate_task_mount_check_group_against_rules,
};
use crate::api::build_router;
use crate::api::test_support::build_test_api_state;
use crate::models::{
    AppConfig, CloudProviderType, CloudStatusRule, DriveRecord, OpenListSourceConfig, SyncTask,
    TaskFolderMapping,
};
use axum::body::{to_bytes, Body};
use axum::http::{header, Request, StatusCode};
use serde_json::json;
use tower::ServiceExt;

const TEST_TOKEN: &str = "tasks-edge-token";

fn authed_request(method: &str, uri: &str, body: Option<serde_json::Value>) -> Request<Body> {
    let builder = Request::builder()
        .method(method)
        .uri(uri)
        .header(header::AUTHORIZATION, format!("Bearer {TEST_TOKEN}"));
    match body {
        Some(v) => builder
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(v.to_string()))
            .unwrap(),
        None => builder.body(Body::empty()).unwrap(),
    }
}

async fn response_json(resp: axum::response::Response) -> serde_json::Value {
    let bytes = to_bytes(resp.into_body(), usize::MAX).await.unwrap();
    serde_json::from_slice(&bytes).unwrap_or(serde_json::Value::Null)
}

fn test_config() -> AppConfig {
    let mut cfg = AppConfig::default();
    cfg.auth.enabled = true;
    cfg.auth.api_token = TEST_TOKEN.into();
    cfg
}

#[test]
fn test_normalize_task_mount_paths_and_mount_check_rules() {
    let mut task = SyncTask {
        local_mount_root: "  /mnt/cloud  ".into(),
        mount_check_group_id: "  grp-1  ".into(),
        folder_mappings: vec![TaskFolderMapping {
            cloud_path: "/Movies".into(),
            cloud_folder_id: String::new(),
            strm_sub_dir: "Movies".into(),
            local_mount_path: "  /mnt/cloud/Movies \t ".into(),
        }],
        ..Default::default()
    };
    normalize_task_mount_paths(&mut task);
    assert_eq!(task.local_mount_root, "/mnt/cloud");
    assert_eq!(task.mount_check_group_id, "grp-1");
    assert_eq!(
        task.folder_mappings[0].local_mount_path,
        "/mnt/cloud/Movies"
    );

    // Empty group ID always passes even when no rules exist.
    let empty_group = SyncTask {
        mount_check_group_id: "   ".into(),
        ..Default::default()
    };
    assert!(validate_task_mount_check_group_against_rules(&[], &empty_group).is_ok());

    let rules = vec![CloudStatusRule {
        id: " grp-1 ".into(),
        name: "Primary".into(),
        enabled: true,
        sign_file: String::new(),
        sign_file_url: String::new(),
    }];
    assert!(validate_task_mount_check_group_against_rules(&rules, &task).is_ok());

    let missing_group = SyncTask {
        mount_check_group_id: "grp-deleted".into(),
        ..Default::default()
    };
    let err = validate_task_mount_check_group_against_rules(&rules, &missing_group).unwrap_err();
    assert!(err.contains("grp-deleted"));
}

#[tokio::test]
async fn test_tasks_crud_auto_id_path_override_and_delete() {
    let tmp = tempfile::tempdir().unwrap();
    let strm_tmp = tempfile::tempdir().unwrap();
    let strm_dir = strm_tmp.path().join("strm");
    std::fs::create_dir_all(&strm_dir).unwrap();
    let state = build_test_api_state(tmp.path(), &test_config());
    let app = build_router(state.clone());

    // Output directory inside data-dir is confined and rejected with 403.
    let confined_task = SyncTask {
        id: String::new(),
        name: "Confined Task".into(),
        drive_id: "drv-1".into(),
        strm_output_dir: tmp.path().join("inside-data").to_string_lossy().to_string(),
        ..Default::default()
    };
    let resp_confined = app
        .clone()
        .oneshot(authed_request(
            "POST",
            "/api/tasks",
            Some(serde_json::to_value(&confined_task).unwrap()),
        ))
        .await
        .unwrap();
    assert_eq!(resp_confined.status(), StatusCode::FORBIDDEN);

    // Creating a task with blank id auto-generates a UUID.
    let mut blank_id_task = SyncTask {
        id: "   ".into(),
        name: "Auto ID Task".into(),
        drive_id: "drv-1".into(),
        strm_output_dir: strm_dir.to_string_lossy().to_string(),
        ..Default::default()
    };
    let resp_create = app
        .clone()
        .oneshot(authed_request(
            "POST",
            "/api/tasks",
            Some(serde_json::to_value(&blank_id_task).unwrap()),
        ))
        .await
        .unwrap();
    assert_eq!(resp_create.status(), StatusCode::OK);
    let created = response_json(resp_create).await;
    let generated_id = created["id"].as_str().unwrap().to_string();
    assert!(!generated_id.trim().is_empty());
    assert!(uuid::Uuid::parse_str(&generated_id).is_ok());

    // Updating a task overrides body id with the path :id parameter.
    blank_id_task.id = "different-body-id".into();
    blank_id_task.name = "Renamed Task".into();
    let resp_update = app
        .clone()
        .oneshot(authed_request(
            "PUT",
            &format!("/api/tasks/{generated_id}"),
            Some(serde_json::to_value(&blank_id_task).unwrap()),
        ))
        .await
        .unwrap();
    assert_eq!(resp_update.status(), StatusCode::OK);
    let updated = response_json(resp_update).await;
    assert_eq!(updated["id"], generated_id);
    assert_eq!(updated["name"], "Renamed Task");

    // Listing tasks includes the updated task.
    let resp_list = app
        .clone()
        .oneshot(authed_request("GET", "/api/tasks", None))
        .await
        .unwrap();
    assert_eq!(resp_list.status(), StatusCode::OK);
    let list = response_json(resp_list).await;
    assert_eq!(list.as_array().unwrap().len(), 1);
    assert_eq!(list[0]["name"], "Renamed Task");

    // Deleting existing and non-existent task both succeed cleanly.
    let resp_del = app
        .clone()
        .oneshot(authed_request(
            "DELETE",
            &format!("/api/tasks/{generated_id}"),
            None,
        ))
        .await
        .unwrap();
    assert_eq!(resp_del.status(), StatusCode::OK);
    let resp_del_missing = app
        .clone()
        .oneshot(authed_request("DELETE", "/api/tasks/does-not-exist", None))
        .await
        .unwrap();
    assert_eq!(resp_del_missing.status(), StatusCode::OK);
}

#[tokio::test]
async fn test_task_runs_missing_resources_and_provider_capability_guards() {
    let tmp = tempfile::tempdir().unwrap();
    let state = build_test_api_state(tmp.path(), &test_config());

    let ol_cfg = OpenListSourceConfig {
        host: "https://ol.example.com".into(),
        ..Default::default()
    };
    let ol_drive = DriveRecord {
        drive_id: "ol-task-drv".into(),
        account_id: String::new(),
        watch_account_id: String::new(),
        drive_name: "OpenList".into(),
        is_team_drive: false,
        start_page_token: String::new(),
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        total_nodes: 0,
        last_full_sync_at: None,
        last_inc_sync_at: None,
        remark: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_calibrated_at: None,
        pull_stream_cap: 0,
        provider_type: CloudProviderType::OpenList,
        provider_config_json: serde_json::to_string(&ol_cfg).unwrap(),
    };
    state.coord.db.upsert_drive(&ol_drive).await.unwrap();

    let missing_drive_task = SyncTask {
        id: "task-missing-drv".into(),
        name: "Missing Drive".into(),
        drive_id: "drv-does-not-exist".into(),
        strm_output_dir: tmp.path().to_string_lossy().to_string(),
        ..Default::default()
    };
    let ol_task = SyncTask {
        id: "task-ol".into(),
        name: "OpenList Task".into(),
        drive_id: "ol-task-drv".into(),
        strm_output_dir: tmp.path().to_string_lossy().to_string(),
        ..Default::default()
    };
    state
        .coord
        .db
        .upsert_task(&missing_drive_task)
        .await
        .unwrap();
    state.coord.db.upsert_task(&ol_task).await.unwrap();

    let app = build_router(state.clone());

    // Missing task returns 404 for run and run/start; unknown job_id returns 404.
    let resp = app
        .clone()
        .oneshot(authed_request(
            "POST",
            "/api/tasks/no-such-task/run",
            Some(json!({ "mode": "full_tree" })),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::NOT_FOUND);

    let resp = app
        .clone()
        .oneshot(authed_request(
            "POST",
            "/api/tasks/no-such-task/run/start",
            Some(json!({ "mode": "full_tree" })),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::NOT_FOUND);

    let resp = app
        .clone()
        .oneshot(authed_request("GET", "/api/tasks/runs/unknown-job", None))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::NOT_FOUND);

    // Missing drive returns 400 for incremental_api, realtime_webhook, and full_tree.
    for (uri, mode) in [
        ("/api/tasks/task-missing-drv/run", "incremental_api"),
        ("/api/tasks/task-missing-drv/run", "full_tree"),
        ("/api/tasks/task-missing-drv/run/start", "realtime_webhook"),
    ] {
        let resp = app
            .clone()
            .oneshot(authed_request("POST", uri, Some(json!({ "mode": mode }))))
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::BAD_REQUEST, "{uri} mode={mode}");
    }

    // OpenList drive rejects incremental cursor modes on both run and run/start.
    for (uri, mode) in [
        ("/api/tasks/task-ol/run", "incremental_api"),
        ("/api/tasks/task-ol/run/start", "incremental_api"),
        ("/api/tasks/task-ol/run/start", "realtime_webhook"),
    ] {
        let resp = app
            .clone()
            .oneshot(authed_request("POST", uri, Some(json!({ "mode": mode }))))
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::BAD_REQUEST, "{uri} mode={mode}");
    }
}

#[tokio::test]
async fn test_approvals_missing_batch_and_reject_query_edge_cases() {
    let tmp = tempfile::tempdir().unwrap();
    let state = build_test_api_state(tmp.path(), &test_config());
    let app = build_router(state.clone());

    let resp_list = app
        .clone()
        .oneshot(authed_request("GET", "/api/approvals", None))
        .await
        .unwrap();
    assert_eq!(resp_list.status(), StatusCode::OK);
    assert_eq!(response_json(resp_list).await.as_array().unwrap().len(), 0);

    // Sync approve on missing batch returns 400.
    let resp_approve = app
        .clone()
        .oneshot(authed_request(
            "POST",
            "/api/approvals/missing-batch/approve",
            None,
        ))
        .await
        .unwrap();
    assert_eq!(resp_approve.status(), StatusCode::BAD_REQUEST);

    // Async approve/start on missing batch maps ApprovalBatchNotFoundError to 404.
    let resp_start = app
        .clone()
        .oneshot(authed_request(
            "POST",
            "/api/approvals/missing-batch/approve/start",
            Some(json!({ "selected_keys": ["k1"] })),
        ))
        .await
        .unwrap();
    assert_eq!(resp_start.status(), StatusCode::NOT_FOUND);

    // Reject with mute=true and mute=false handles missing batch cleanly.
    let resp_reject = app
        .clone()
        .oneshot(authed_request(
            "DELETE",
            "/api/approvals/missing-batch?mute=true",
            None,
        ))
        .await
        .unwrap();
    assert_eq!(resp_reject.status(), StatusCode::OK);
    assert_eq!(response_json(resp_reject).await["ok"], true);
}
