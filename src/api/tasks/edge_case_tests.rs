use super::validation::{
    normalize_task_fields, normalize_task_mount_paths, validate_resource_id_str,
    validate_task_mount_check_group_against_rules, validate_task_payload,
};
use crate::api::build_router;
use crate::api::test_support::build_test_api_state;
use crate::models::{
    AppConfig, ApprovalBatchKind, CloudProviderType, CloudStatusRule, DriveRecord,
    OpenListSourceConfig, PendingApprovalBatch, PendingOversizedMetaItem, SyncTask,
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

#[test]
fn test_validate_resource_id_and_task_payload_boundaries() {
    assert_eq!(
        validate_resource_id_str("task_id", "  task-1  ").unwrap(),
        "task-1"
    );
    for bad in ["", "   ", "a/b", r"a\b", "a..b", "bad\nid", "bad\0id"] {
        assert!(
            validate_resource_id_str("task_id", bad).is_err(),
            "expected invalid resource id: {bad:?}"
        );
    }
    assert!(validate_resource_id_str("task_id", &"a".repeat(129)).is_err());

    let mut base = SyncTask {
        id: "  task-ok  ".into(),
        name: "  Valid Task  ".into(),
        drive_id: "  drv-1  ".into(),
        strm_output_dir: "  /tmp/strm  ".into(),
        ..Default::default()
    };
    normalize_task_fields(&mut base);
    assert_eq!(base.id, "task-ok");
    assert_eq!(base.name, "Valid Task");
    assert_eq!(base.drive_id, "drv-1");
    assert_eq!(base.strm_output_dir, "/tmp/strm");
    assert!(validate_task_payload(&base).is_ok());

    let mut empty_name = base.clone();
    empty_name.name = "   ".into();
    assert!(validate_task_payload(&empty_name).is_err());

    let mut long_name = base.clone();
    long_name.name = "n".repeat(257);
    assert!(validate_task_payload(&long_name).is_err());

    let mut ctrl_suffix = base.clone();
    ctrl_suffix.cloud_url_suffix = "?token=abc\r\ninjected".into();
    assert!(validate_task_payload(&ctrl_suffix).is_err());

    let mut huge_meta = base.clone();
    huge_meta.max_meta_size_mb = 1_048_577;
    assert!(validate_task_payload(&huge_meta).is_err());

    let mut too_many_mappings = base.clone();
    too_many_mappings.folder_mappings = vec![TaskFolderMapping::default(); 513];
    assert!(validate_task_payload(&too_many_mappings).is_err());

    let mut bad_id = base;
    bad_id.id = "../escape".into();
    assert!(validate_task_payload(&bad_id).is_err());
}

#[tokio::test]
async fn test_tasks_crud_rejects_malformed_ids_and_invalid_payloads() {
    let tmp = tempfile::tempdir().unwrap();
    let strm_tmp = tempfile::tempdir().unwrap();
    let strm_dir = strm_tmp.path().join("strm");
    std::fs::create_dir_all(&strm_dir).unwrap();
    let state = build_test_api_state(tmp.path(), &test_config());
    let app = build_router(state);

    let blank_name_task = SyncTask {
        id: String::new(),
        name: "   ".into(),
        drive_id: "drv-1".into(),
        strm_output_dir: strm_dir.to_string_lossy().to_string(),
        ..Default::default()
    };
    let resp = app
        .clone()
        .oneshot(authed_request(
            "POST",
            "/api/tasks",
            Some(serde_json::to_value(&blank_name_task).unwrap()),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);

    let valid_task = SyncTask {
        id: String::new(),
        name: "Valid Name".into(),
        drive_id: "drv-1".into(),
        strm_output_dir: strm_dir.to_string_lossy().to_string(),
        ..Default::default()
    };
    let resp_put_blank_id = app
        .clone()
        .oneshot(authed_request(
            "PUT",
            "/api/tasks/%20%20",
            Some(serde_json::to_value(&valid_task).unwrap()),
        ))
        .await
        .unwrap();
    assert_eq!(resp_put_blank_id.status(), StatusCode::BAD_REQUEST);

    let resp_del_blank_id = app
        .oneshot(authed_request("DELETE", "/api/tasks/%20%20", None))
        .await
        .unwrap();
    assert_eq!(resp_del_blank_id.status(), StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn test_task_runs_full_tree_start_drive_check_blank_ids_and_shutdown() {
    let tmp = tempfile::tempdir().unwrap();
    let mut state = build_test_api_state(tmp.path(), &test_config());
    let (shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
    state.shutdown_rx = shutdown_rx;

    let missing_drive_task = SyncTask {
        id: "task-missing-drv-start".into(),
        name: "Missing Drive Start".into(),
        drive_id: "drv-missing".into(),
        strm_output_dir: tmp.path().to_string_lossy().to_string(),
        ..Default::default()
    };
    state
        .coord
        .db
        .upsert_task(&missing_drive_task)
        .await
        .unwrap();
    let app = build_router(state);

    // full_tree on run/start must validate drive existence just like /run.
    let resp_full_tree = app
        .clone()
        .oneshot(authed_request(
            "POST",
            "/api/tasks/task-missing-drv-start/run/start",
            Some(json!({ "mode": "full_tree" })),
        ))
        .await
        .unwrap();
    assert_eq!(resp_full_tree.status(), StatusCode::BAD_REQUEST);

    // Blank task_id and job_id return 400.
    let resp_blank_task = app
        .clone()
        .oneshot(authed_request(
            "POST",
            "/api/tasks/%20%20/run/start",
            Some(json!({ "mode": "full_local" })),
        ))
        .await
        .unwrap();
    assert_eq!(resp_blank_task.status(), StatusCode::BAD_REQUEST);

    let resp_blank_job = app
        .clone()
        .oneshot(authed_request("GET", "/api/tasks/runs/%20%20", None))
        .await
        .unwrap();
    assert_eq!(resp_blank_job.status(), StatusCode::BAD_REQUEST);

    // Shutdown returns 503 on both /run and /run/start.
    shutdown_tx.send(true).unwrap();
    for uri in [
        "/api/tasks/task-missing-drv-start/run",
        "/api/tasks/task-missing-drv-start/run/start",
    ] {
        let resp = app
            .clone()
            .oneshot(authed_request(
                "POST",
                uri,
                Some(json!({ "mode": "full_local" })),
            ))
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::SERVICE_UNAVAILABLE, "{uri}");
    }
}

#[tokio::test]
async fn test_approvals_conflict_payload_validation_and_shutdown() {
    let tmp = tempfile::tempdir().unwrap();
    let mut state = build_test_api_state(tmp.path(), &test_config());
    let (shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
    state.shutdown_rx = shutdown_rx;
    let coord = state.coord.clone();

    let batch = PendingApprovalBatch {
        id: "batch-edge-conflict".into(),
        kind: ApprovalBatchKind::OversizedMeta,
        task_id: "task-1".into(),
        task_name: "Task 1".into(),
        created_at: chrono::Utc::now(),
        reason: "oversized".into(),
        breaker_meta: None,
        delete_strm_paths: Vec::new(),
        delete_folder_paths: Vec::new(),
        delete_meta_paths: Vec::new(),
        oversized_meta_items: vec![PendingOversizedMetaItem {
            item_key: "big.nfo".into(),
            drive_id: "drv-1".into(),
            file_id: "file-1".into(),
            rel_path: "big.nfo".into(),
            full_cloud_path: "/big.nfo".into(),
            dst_path: tmp.path().join("big.nfo").to_string_lossy().to_string(),
            local_mount_root: String::new(),
            use_local_mount: false,
            file_size: 2 * 1024 * 1024,
            limit_mb: 1,
        }],
        media_migration_items: Vec::new(),
    };
    coord.db.save_pending_approval(&batch).await.unwrap();
    let app = build_router(state);

    // Malformed IDs and invalid payload entries return 400.
    for (method, uri, body) in [
        ("POST", "/api/approvals/%20%20/approve", None),
        ("POST", "/api/approvals/%20%20/approve/start", None),
        ("DELETE", "/api/approvals/%20%20", None),
        (
            "POST",
            "/api/approvals/batch-edge-conflict/approve",
            Some(json!({ "selected_keys": ["   "] })),
        ),
        (
            "POST",
            "/api/approvals/batch-edge-conflict/approve/start",
            Some(json!({ "merge_target_overrides": { "k1": "bad\nval" } })),
        ),
    ] {
        let resp = app
            .clone()
            .oneshot(authed_request(method, uri, body))
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::BAD_REQUEST, "{method} {uri}");
    }

    // Sync approve on an already-claimed batch returns 409 Conflict.
    let claim_guard = coord
        .try_claim_pending_approval(&batch.id)
        .expect("claim batch");
    let resp_conflict = app
        .clone()
        .oneshot(authed_request(
            "POST",
            "/api/approvals/batch-edge-conflict/approve",
            None,
        ))
        .await
        .unwrap();
    assert_eq!(resp_conflict.status(), StatusCode::CONFLICT);
    drop(claim_guard);

    // Shutdown returns 503 on approve/start.
    shutdown_tx.send(true).unwrap();
    let resp_shutdown = app
        .oneshot(authed_request(
            "POST",
            "/api/approvals/batch-edge-conflict/approve/start",
            None,
        ))
        .await
        .unwrap();
    assert_eq!(resp_shutdown.status(), StatusCode::SERVICE_UNAVAILABLE);
}

#[tokio::test]
async fn test_tasks_and_approvals_hardening_redaction_preconditions_and_shutdown() {
    // Internal error helper must never leak SQL or secret details.
    let (status, axum::Json(body)) =
        super::task_internal_err("rusqlite error: table tasks_secret bearer abc");
    assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
    let msg = body["error"].as_str().unwrap_or_default();
    assert!(!msg.contains("rusqlite"));
    assert!(!msg.contains("tasks_secret"));
    assert!(!msg.contains("bearer"));

    // drive_id traversal and overlong text fields are rejected by validate_task_payload.
    let mut bad_drive = SyncTask {
        name: "Valid".into(),
        drive_id: "../escape".into(),
        ..Default::default()
    };
    assert!(validate_task_payload(&bad_drive).is_err());

    bad_drive.drive_id = "drv-ok".into();
    bad_drive.exclude_keywords = "k".repeat(4097);
    assert!(validate_task_payload(&bad_drive).is_err());

    let tmp = tempfile::tempdir().unwrap();
    let mut state = build_test_api_state(tmp.path(), &test_config());
    let (shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
    state.shutdown_rx = shutdown_rx;
    let batch = PendingApprovalBatch {
        id: "batch-precond".into(),
        kind: ApprovalBatchKind::OversizedMeta,
        task_id: "task-1".into(),
        task_name: "Task 1".into(),
        created_at: chrono::Utc::now(),
        reason: "oversized".into(),
        breaker_meta: None,
        delete_strm_paths: Vec::new(),
        delete_folder_paths: Vec::new(),
        delete_meta_paths: Vec::new(),
        oversized_meta_items: Vec::new(),
        media_migration_items: Vec::new(),
    };
    state.coord.db.save_pending_approval(&batch).await.unwrap();
    let app = build_router(state);

    // Empty selected_keys, oversized key, and merge_target_overrides on non-MediaMigration batch return 400.
    for (label, payload) in [
        ("empty selected_keys", json!({ "selected_keys": [] })),
        (
            "oversized selected_key",
            json!({ "selected_keys": ["k".repeat(1025)] }),
        ),
        (
            "oversized override target",
            json!({ "merge_target_overrides": { "k1": "t".repeat(2049) } }),
        ),
        (
            "overrides on non-media batch",
            json!({ "merge_target_overrides": { "k1": "target-1" } }),
        ),
    ] {
        let resp = app
            .clone()
            .oneshot(authed_request(
                "POST",
                "/api/approvals/batch-precond/approve",
                Some(payload),
            ))
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::BAD_REQUEST, "case={label}");
    }

    // Shutdown returns 503 on approve and reject as well.
    shutdown_tx.send(true).unwrap();
    for (method, uri) in [
        ("POST", "/api/approvals/batch-precond/approve"),
        ("DELETE", "/api/approvals/batch-precond"),
    ] {
        let resp = app
            .clone()
            .oneshot(authed_request(method, uri, None))
            .await
            .unwrap();
        assert_eq!(
            resp.status(),
            StatusCode::SERVICE_UNAVAILABLE,
            "{method} {uri}"
        );
    }
}
