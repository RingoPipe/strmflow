use super::super::{dispatch_internal_event, execute_workflow};
use super::*;
use crate::db::Database;
use crate::engine::SyncCoordinator;
use crate::gdrive::GoogleDriveHub;
use crate::integrations::IntegrationDispatcher;
use crate::models::{WorkflowDefinition, WorkflowErrorPolicy};
use chrono::Utc;
use serde_json::json;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::net::TcpListener;
use uuid::Uuid;

#[tokio::test]
async fn test_panicked_join_set_node_recorded_as_failed_and_propagates_policy() {
    let tmp_dir =
        std::env::temp_dir().join(format!("strmflow_wf_panic_{}", Uuid::new_v4().simple()));
    std::fs::create_dir_all(&tmp_dir).unwrap();
    let db = Database::open(&tmp_dir.join("test.db")).unwrap();
    let gdrive = GoogleDriveHub::new("", 4.0).unwrap();
    let dispatcher = IntegrationDispatcher::new().unwrap();
    let coord = SyncCoordinator::new(db.clone(), gdrive, dispatcher);

    // Panicked node with WorkflowErrorPolicy::Stop -> failed node, downstream skipped, partial run.
    let wf_stop = WorkflowDefinition {
        id: "wf_panic_stop".into(),
        name: "Panic Stop".into(),
        description: String::new(),
        enabled: true,
        webhook_token: String::new(),
        nodes: vec![
            mk_node("trig", "trigger_manual", "Manual", json!({})),
            mk_node(
                "boom",
                "test_panic",
                "Boom Node",
                json!({"message": "kaboom stop"}),
            ),
            mk_node("after", "delay", "After", json!({"seconds": 0})),
        ],
        edges: vec![
            mk_edge("e1", "trig", "out", "boom"),
            mk_edge("e2", "boom", "out", "after"),
        ],
        created_at: Utc::now(),
        updated_at: Utc::now(),
        last_run_at: None,
        last_status: String::new(),
    };
    db.upsert_workflow(&wf_stop).await.unwrap();

    let rec_stop = execute_workflow(&coord, &wf_stop, "Manual", vec!["trig".into()], json!({}))
        .await
        .unwrap();
    assert_eq!(
        rec_stop.status, "partial",
        "panicked node must NOT produce false success"
    );
    let boom_run = rec_stop
        .node_runs
        .iter()
        .find(|r| r.node_id == "boom")
        .expect("panicked node must have a WorkflowNodeRun record");
    assert_eq!(boom_run.status, "failed");
    assert!(
        boom_run.error.as_deref().unwrap_or("").contains("panic"),
        "expected panic error message, got {:?}",
        boom_run.error
    );
    assert_eq!(
        rec_stop
            .node_runs
            .iter()
            .find(|r| r.node_id == "after")
            .map(|r| r.status.as_str()),
        Some("skipped")
    );

    // Panicked node with WorkflowErrorPolicy::Continue -> failed node, downstream still runs.
    let mut boom_continue = mk_node(
        "boom",
        "test_panic",
        "Boom Continue",
        json!({"message": "kaboom continue"}),
    );
    boom_continue.on_error = WorkflowErrorPolicy::Continue;
    let wf_cont = WorkflowDefinition {
        id: "wf_panic_cont".into(),
        name: "Panic Continue".into(),
        description: String::new(),
        enabled: true,
        webhook_token: String::new(),
        nodes: vec![
            mk_node("trig", "trigger_manual", "Manual", json!({})),
            boom_continue,
            mk_node("after", "delay", "After", json!({"seconds": 0})),
        ],
        edges: vec![
            mk_edge("e1", "trig", "out", "boom"),
            mk_edge("e2", "boom", "out", "after"),
        ],
        created_at: Utc::now(),
        updated_at: Utc::now(),
        last_run_at: None,
        last_status: String::new(),
    };
    db.upsert_workflow(&wf_cont).await.unwrap();

    let rec_cont = execute_workflow(&coord, &wf_cont, "Manual", vec!["trig".into()], json!({}))
        .await
        .unwrap();
    assert_eq!(rec_cont.status, "partial");
    assert_eq!(
        rec_cont
            .node_runs
            .iter()
            .find(|r| r.node_id == "boom")
            .map(|r| r.status.as_str()),
        Some("failed")
    );
    assert_eq!(
        rec_cont
            .node_runs
            .iter()
            .find(|r| r.node_id == "after")
            .map(|r| r.status.as_str()),
        Some("success")
    );

    // Single panicked entry node -> overall workflow status is "failed".
    let wf_only = WorkflowDefinition {
        id: "wf_panic_only".into(),
        name: "Panic Only".into(),
        description: String::new(),
        enabled: true,
        webhook_token: String::new(),
        nodes: vec![mk_node(
            "boom",
            "test_panic",
            "Only Boom",
            json!({"message": "kaboom only"}),
        )],
        edges: vec![],
        created_at: Utc::now(),
        updated_at: Utc::now(),
        last_run_at: None,
        last_status: String::new(),
    };
    db.upsert_workflow(&wf_only).await.unwrap();

    let rec_only = execute_workflow(&coord, &wf_only, "Manual", vec!["boom".into()], json!({}))
        .await
        .unwrap();
    assert_eq!(rec_only.status, "failed");

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[tokio::test]
async fn test_dispatch_internal_event_gates_on_shutdown_and_drains_in_flight() {
    let tmp = tempfile::TempDir::new().unwrap();
    let db = Database::open(&tmp.path().join("event_shutdown.db")).unwrap();
    let (shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
    let coord = SyncCoordinator::new(
        db.clone(),
        GoogleDriveHub::new("", 4.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    )
    .with_shutdown_rx(shutdown_rx);

    let wf = WorkflowDefinition {
        id: "wf_event_shutdown".into(),
        name: "Event Shutdown Test".into(),
        description: String::new(),
        enabled: true,
        webhook_token: String::new(),
        nodes: vec![
            mk_node(
                "trig",
                "trigger_event",
                "Event",
                json!({ "event_type": "task_completed" }),
            ),
            mk_node("delay", "delay", "Delay", json!({ "seconds": 0.15 })),
        ],
        edges: vec![mk_edge("e1", "trig", "out", "delay")],
        created_at: Utc::now(),
        updated_at: Utc::now(),
        last_run_at: None,
        last_status: String::new(),
    };
    db.upsert_workflow(&wf).await.unwrap();

    // Dispatch an internal event before shutdown and let it enter execution.
    dispatch_internal_event(
        coord.clone(),
        "task_completed",
        None,
        Some("t1".into()),
        json!({}),
    );
    tokio::time::timeout(Duration::from_secs(2), async {
        loop {
            if coord
                .list_active_jobs()
                .iter()
                .any(|j| j.kind == "workflow" && j.target_id == "wf_event_shutdown")
            {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("pre-shutdown internal event workflow should start");

    // Broadcast shutdown and drain the in-flight tracked task.
    shutdown_tx.send(true).unwrap();
    assert!(
        coord.drain_background_tasks(Duration::from_secs(2)).await,
        "in-flight internal event workflow should drain cleanly"
    );
    let runs_after_first = db
        .list_workflow_runs("wf_event_shutdown", 10)
        .await
        .unwrap();
    assert_eq!(runs_after_first.len(), 1);

    // Dispatching after shutdown must not spawn any new workflow runs.
    dispatch_internal_event(
        coord.clone(),
        "task_completed",
        None,
        Some("t1".into()),
        json!({}),
    );
    assert!(coord.drain_background_tasks(Duration::from_secs(1)).await);
    let runs_after_shutdown = db
        .list_workflow_runs("wf_event_shutdown", 10)
        .await
        .unwrap();
    assert_eq!(
        runs_after_shutdown.len(),
        1,
        "dispatch_internal_event must not spawn workflows after shutdown"
    );
}

#[tokio::test]
async fn test_workflow_sync_mount_drop_respects_stop_policy() {
    use crate::models::{DriveRecord, SyncTask};

    let (tmp_dir, db, coord) = make_test_coord("wf_sync_stop");
    let mount_dir = tmp_dir.join("mount");
    let strm_dir = tmp_dir.join("strm");
    std::fs::create_dir_all(&mount_dir).unwrap();
    std::fs::create_dir_all(&strm_dir).unwrap();

    let drive = DriveRecord {
        drive_id: "drv_wf_stop".into(),
        account_id: "acc_unused".into(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        drive_name: "WfStopDrive".into(),
        remark: String::new(),
        is_team_drive: true,
        start_page_token: "tok_1".into(),
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        total_nodes: 0,
        last_full_sync_at: None,
        last_inc_sync_at: None,
        provider_type: Default::default(),
        provider_config_json: "{}".to_string(),
    };
    db.upsert_drive(&drive).await.unwrap();

    let task: SyncTask = serde_json::from_value(json!({
        "id": "task_wf_stop",
        "name": "StopMountTask",
        "enabled": true,
        "drive_id": "drv_wf_stop",
        "cloud_monitor_path": "/",
        "cloud_monitor_folder_id": "",
        "local_mount_root": mount_dir.to_string_lossy(),
        "strm_output_dir": strm_dir.to_string_lossy(),
        "strm_mode": "local",
        "cloud_link_type": "custom",
        "meta_download_source": "local_mount",
        "conflict_policy": "keep_local",
        "local_only_policy": "keep_local",
        "mount_check_group_id": "missing_rule_stop",
        "last_run_at": null,
        "last_status": ""
    }))
    .unwrap();
    db.upsert_task(&task).await.unwrap();

    let mut sync_node = mk_node(
        "inc",
        "drive_incremental",
        "Drive Sync",
        json!({"drive_id": "drv_wf_stop", "dry_run": false}),
    );
    sync_node.on_error = WorkflowErrorPolicy::Stop;

    let wf = WorkflowDefinition {
        id: "wf_sync_stop_policy".into(),
        name: "SyncStopPolicy".into(),
        description: String::new(),
        enabled: true,
        webhook_token: String::new(),
        nodes: vec![
            mk_node("trig", "trigger_manual", "Manual", json!({})),
            sync_node,
            mk_node("downstream", "delay", "Downstream", json!({"seconds": 0})),
        ],
        edges: vec![
            mk_edge("e1", "trig", "out", "inc"),
            mk_edge("e2", "inc", "out", "downstream"),
        ],
        created_at: Utc::now(),
        updated_at: Utc::now(),
        last_run_at: None,
        last_status: String::new(),
    };
    db.upsert_workflow(&wf).await.unwrap();

    let rec = execute_workflow(&coord, &wf, "Manual", vec!["trig".into()], json!({}))
        .await
        .unwrap();

    assert!(
        rec.status == "partial" || rec.status == "failed",
        "expected partial or failed run status, got {}",
        rec.status
    );
    let inc_run = rec.node_runs.iter().find(|r| r.node_id == "inc").unwrap();
    assert_eq!(inc_run.status, "failed");
    assert!(inc_run
        .error
        .as_deref()
        .unwrap_or("")
        .contains("掉盘检测规则"));
    let ds_run = rec
        .node_runs
        .iter()
        .find(|r| r.node_id == "downstream")
        .unwrap();
    assert_eq!(ds_run.status, "skipped");

    coord.shutdown_log_writer().await;
    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[tokio::test]
async fn test_workflow_sync_failure_respects_continue_policy_and_prev_errors_empty() {
    use crate::models::SyncTask;

    let (tmp_dir, db, coord) = make_test_coord("wf_sync_continue");
    let media_dir = std::env::temp_dir().join(format!(
        "strmflow_wf_sync_cont_media_{}",
        Uuid::new_v4().simple()
    ));
    let mount_dir = media_dir.join("mount");
    let strm_dir = media_dir.join("strm");
    std::fs::create_dir_all(&mount_dir).unwrap();
    std::fs::create_dir_all(&strm_dir).unwrap();
    std::fs::write(strm_dir.join("stale1.strm"), "/mount/stale1.mkv").unwrap();
    std::fs::write(strm_dir.join("stale2.strm"), "/mount/stale2.mkv").unwrap();

    let task: SyncTask = serde_json::from_value(json!({
        "id": "task_wf_cont",
        "name": "ContinueCircuitTask",
        "enabled": true,
        "drive_id": "",
        "cloud_monitor_path": "/",
        "cloud_monitor_folder_id": "",
        "local_mount_root": mount_dir.to_string_lossy(),
        "strm_output_dir": strm_dir.to_string_lossy(),
        "strm_mode": "local",
        "cloud_link_type": "custom",
        "meta_download_source": "local_mount",
        "conflict_policy": "keep_local",
        "local_only_policy": "keep_local",
        "circuit_breaker_enabled": true,
        "max_delete_count": 1,
        "max_delete_ratio": 0.5,
        "last_run_at": null,
        "last_status": ""
    }))
    .unwrap();
    db.upsert_task(&task).await.unwrap();

    let mut sync_node = mk_node(
        "sync",
        "task_sync",
        "Full Local Sync",
        json!({"task_id": "task_wf_cont", "mode": "full_local", "dry_run": false}),
    );
    sync_node.on_error = WorkflowErrorPolicy::Continue;

    let wf = WorkflowDefinition {
        id: "wf_sync_continue_policy".into(),
        name: "SyncContinuePolicy".into(),
        description: String::new(),
        enabled: true,
        webhook_token: String::new(),
        nodes: vec![
            mk_node("trig", "trigger_manual", "Manual", json!({})),
            sync_node,
            mk_node(
                "cond",
                "condition",
                "Check Prev Ok",
                json!({"rule": "prev_errors_empty"}),
            ),
            mk_node("on_ok", "delay", "On Ok", json!({"seconds": 0})),
            mk_node("on_err", "delay", "On Err", json!({"seconds": 0})),
        ],
        edges: vec![
            mk_edge("e1", "trig", "out", "sync"),
            mk_edge("e2", "sync", "out", "cond"),
            mk_edge("e3", "cond", "true", "on_ok"),
            mk_edge("e4", "cond", "false", "on_err"),
        ],
        created_at: Utc::now(),
        updated_at: Utc::now(),
        last_run_at: None,
        last_status: String::new(),
    };
    db.upsert_workflow(&wf).await.unwrap();

    let rec = execute_workflow(&coord, &wf, "Manual", vec!["trig".into()], json!({}))
        .await
        .unwrap();

    assert_eq!(rec.status, "partial");
    let sync_run = rec.node_runs.iter().find(|r| r.node_id == "sync").unwrap();
    assert_eq!(sync_run.status, "failed");
    assert!(sync_run
        .error
        .as_deref()
        .unwrap_or("")
        .contains("触发删除熔断保护"));

    let cond_run = rec.node_runs.iter().find(|r| r.node_id == "cond").unwrap();
    assert_eq!(cond_run.status, "success");
    assert_eq!(cond_run.branch_taken.as_deref(), Some("false"));

    let on_ok_run = rec.node_runs.iter().find(|r| r.node_id == "on_ok").unwrap();
    assert_eq!(on_ok_run.status, "skipped");
    let on_err_run = rec
        .node_runs
        .iter()
        .find(|r| r.node_id == "on_err")
        .unwrap();
    assert_eq!(on_err_run.status, "success");

    coord.shutdown_log_writer().await;
    let _ = std::fs::remove_dir_all(&media_dir);
    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[tokio::test]
async fn test_dag_rclone_refresh_failure_respects_stop_and_continue_policies() {
    use axum::{http::StatusCode, routing::post, Router};

    let downstream_hits = Arc::new(AtomicUsize::new(0));
    let app = Router::new()
        .route(
            "/vfs/refresh",
            post(|| async { (StatusCode::INTERNAL_SERVER_ERROR, "rclone failed") }),
        )
        .route(
            "/downstream",
            post({
                let hits = downstream_hits.clone();
                move || async move {
                    hits.fetch_add(1, Ordering::SeqCst);
                    StatusCode::OK
                }
            }),
        );
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let tmp_dir = std::env::temp_dir().join(format!(
        "strmflow_wf_rclone_dag_{}",
        Uuid::new_v4().simple()
    ));
    std::fs::create_dir_all(&tmp_dir).unwrap();
    let db = Database::open(&tmp_dir.join("test.db")).unwrap();
    let coord = SyncCoordinator::new(
        db.clone(),
        GoogleDriveHub::new("", 4.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );

    let mut app_cfg = db.load_config().unwrap();
    app_cfg.rclone_targets.push(crate::models::RcloneTarget {
        id: "rc_dag".into(),
        name: "DagRC".into(),
        enabled: true,
        host: format!("http://{}", addr),
        endpoint: "/vfs/refresh".into(),
        username: String::new(),
        password: String::new(),
        clear_password: false,
        timeout_seconds: 10,
        wait_sync: true,
        mappings: vec![],
        regex_mappings: vec![],
    });
    db.save_config(&app_cfg).await.unwrap();

    let downstream_url = format!("http://{}/downstream", addr);
    let build_wf = |id: &str, policy: WorkflowErrorPolicy| {
        let mut rc_node = mk_node("rc", "rclone_refresh", "Refresh Rclone", json!({}));
        rc_node.on_error = policy;
        WorkflowDefinition {
            id: id.into(),
            name: id.into(),
            description: String::new(),
            enabled: true,
            webhook_token: String::new(),
            nodes: vec![
                mk_node("trig", "trigger_manual", "Manual", json!({})),
                rc_node,
                mk_node(
                    "down",
                    "http_request",
                    "Downstream",
                    json!({"url": downstream_url, "method": "POST"}),
                ),
            ],
            edges: vec![
                mk_edge("e1", "trig", "out", "rc"),
                mk_edge("e2", "rc", "out", "down"),
            ],
            created_at: Utc::now(),
            updated_at: Utc::now(),
            last_run_at: None,
            last_status: String::new(),
        }
    };

    let wf_stop = build_wf("wf_rc_stop", WorkflowErrorPolicy::Stop);
    db.upsert_workflow(&wf_stop).await.unwrap();
    let rec_stop = execute_workflow(&coord, &wf_stop, "Manual", vec!["trig".into()], json!({}))
        .await
        .unwrap();
    assert_eq!(rec_stop.status, "partial");
    let rc_stop = rec_stop
        .node_runs
        .iter()
        .find(|r| r.node_id == "rc")
        .unwrap();
    assert_eq!(rc_stop.status, "failed");
    assert!(rc_stop.error.as_deref().unwrap_or("").contains("DagRC"));
    let down_stop = rec_stop
        .node_runs
        .iter()
        .find(|r| r.node_id == "down")
        .unwrap();
    assert_eq!(down_stop.status, "skipped");
    assert_eq!(downstream_hits.load(Ordering::SeqCst), 0);

    let wf_cont = build_wf("wf_rc_continue", WorkflowErrorPolicy::Continue);
    db.upsert_workflow(&wf_cont).await.unwrap();
    let rec_cont = execute_workflow(&coord, &wf_cont, "Manual", vec!["trig".into()], json!({}))
        .await
        .unwrap();
    assert_eq!(rec_cont.status, "partial");
    let down_cont = rec_cont
        .node_runs
        .iter()
        .find(|r| r.node_id == "down")
        .unwrap();
    assert_eq!(down_cont.status, "success");
    assert_eq!(downstream_hits.load(Ordering::SeqCst), 1);

    let wf_only_rc = WorkflowDefinition {
        id: "wf_rc_only".into(),
        name: "Only RC".into(),
        description: String::new(),
        enabled: true,
        webhook_token: String::new(),
        nodes: vec![mk_node("rc", "rclone_refresh", "Refresh Rclone", json!({}))],
        edges: vec![],
        created_at: Utc::now(),
        updated_at: Utc::now(),
        last_run_at: None,
        last_status: String::new(),
    };
    db.upsert_workflow(&wf_only_rc).await.unwrap();
    let rec_failed = execute_workflow(&coord, &wf_only_rc, "Manual", vec!["rc".into()], json!({}))
        .await
        .unwrap();
    assert_eq!(rec_failed.status, "failed");

    server.abort();
    coord.shutdown_log_writer().await;
    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[tokio::test]
async fn test_dag_notify_message_failure_respects_stop_and_continue_policies() {
    use axum::{http::StatusCode, routing::post, Router};

    let downstream_hits = Arc::new(AtomicUsize::new(0));
    let app = Router::new()
        .route(
            "/notify-fail",
            post(|| async { (StatusCode::INTERNAL_SERVER_ERROR, "notify failed") }),
        )
        .route(
            "/downstream",
            post({
                let hits = downstream_hits.clone();
                move || async move {
                    hits.fetch_add(1, Ordering::SeqCst);
                    StatusCode::OK
                }
            }),
        );
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let tmp_dir = std::env::temp_dir().join(format!(
        "strmflow_wf_notify_dag_{}",
        Uuid::new_v4().simple()
    ));
    std::fs::create_dir_all(&tmp_dir).unwrap();
    let db = Database::open(&tmp_dir.join("test.db")).unwrap();
    let coord = SyncCoordinator::new(
        db.clone(),
        GoogleDriveHub::new("", 4.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );

    let mut app_cfg = db.load_config().unwrap();
    app_cfg.custom_notify.enabled = true;
    app_cfg.custom_notify.url = format!("http://{}/notify-fail", addr);
    db.save_config(&app_cfg).await.unwrap();

    let downstream_url = format!("http://{}/downstream", addr);
    let build_wf = |id: &str, policy: WorkflowErrorPolicy| {
        let mut nt_node = mk_node(
            "nt",
            "notify_message",
            "Notify",
            json!({"title": "WF Alert", "body": "Done"}),
        );
        nt_node.on_error = policy;
        WorkflowDefinition {
            id: id.into(),
            name: id.into(),
            description: String::new(),
            enabled: true,
            webhook_token: String::new(),
            nodes: vec![
                mk_node("trig", "trigger_manual", "Manual", json!({})),
                nt_node,
                mk_node(
                    "down",
                    "http_request",
                    "Downstream",
                    json!({"url": downstream_url, "method": "POST"}),
                ),
            ],
            edges: vec![
                mk_edge("e1", "trig", "out", "nt"),
                mk_edge("e2", "nt", "out", "down"),
            ],
            created_at: Utc::now(),
            updated_at: Utc::now(),
            last_run_at: None,
            last_status: String::new(),
        }
    };

    let wf_stop = build_wf("wf_nt_stop", WorkflowErrorPolicy::Stop);
    db.upsert_workflow(&wf_stop).await.unwrap();
    let rec_stop = execute_workflow(&coord, &wf_stop, "Manual", vec!["trig".into()], json!({}))
        .await
        .unwrap();
    assert_eq!(rec_stop.status, "partial");
    let nt_stop = rec_stop
        .node_runs
        .iter()
        .find(|r| r.node_id == "nt")
        .unwrap();
    assert_eq!(nt_stop.status, "failed");
    assert!(nt_stop
        .error
        .as_deref()
        .unwrap_or("")
        .contains("自定义通知发送失败"));
    let down_stop = rec_stop
        .node_runs
        .iter()
        .find(|r| r.node_id == "down")
        .unwrap();
    assert_eq!(down_stop.status, "skipped");
    assert_eq!(downstream_hits.load(Ordering::SeqCst), 0);

    let wf_cont = build_wf("wf_nt_continue", WorkflowErrorPolicy::Continue);
    db.upsert_workflow(&wf_cont).await.unwrap();
    let rec_cont = execute_workflow(&coord, &wf_cont, "Manual", vec!["trig".into()], json!({}))
        .await
        .unwrap();
    assert_eq!(rec_cont.status, "partial");
    let down_cont = rec_cont
        .node_runs
        .iter()
        .find(|r| r.node_id == "down")
        .unwrap();
    assert_eq!(down_cont.status, "success");
    assert_eq!(downstream_hits.load(Ordering::SeqCst), 1);

    let wf_only_nt = WorkflowDefinition {
        id: "wf_nt_only".into(),
        name: "Only Notify".into(),
        description: String::new(),
        enabled: true,
        webhook_token: String::new(),
        nodes: vec![mk_node(
            "nt",
            "notify_message",
            "Notify",
            json!({"title": "WF Alert", "body": "Done"}),
        )],
        edges: vec![],
        created_at: Utc::now(),
        updated_at: Utc::now(),
        last_run_at: None,
        last_status: String::new(),
    };
    db.upsert_workflow(&wf_only_nt).await.unwrap();
    let rec_failed = execute_workflow(&coord, &wf_only_nt, "Manual", vec!["nt".into()], json!({}))
        .await
        .unwrap();
    assert_eq!(rec_failed.status, "failed");

    server.abort();
    coord.shutdown_log_writer().await;
    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn test_workflow_concurrent_shutdown_drain_cancels_long_delay() {
    let tmp = tempfile::TempDir::new().unwrap();
    let db = Database::open(&tmp.path().join("shutdown_drain_race.db")).unwrap();
    let (shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
    let coord = SyncCoordinator::new(
        db.clone(),
        GoogleDriveHub::new("", 4.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    )
    .with_shutdown_rx(shutdown_rx);

    let wf = WorkflowDefinition {
        id: "wf_shutdown_long_delay".into(),
        name: "ShutdownLongDelay".into(),
        description: String::new(),
        enabled: true,
        webhook_token: String::new(),
        nodes: vec![
            mk_node("trig", "trigger_manual", "Manual", json!({})),
            mk_node("wait", "delay", "HourDelay", json!({"seconds": 3600})),
            mk_node("after", "delay", "AfterDelay", json!({"seconds": 0})),
        ],
        edges: vec![
            mk_edge("e1", "trig", "out", "wait"),
            mk_edge("e2", "wait", "out", "after"),
        ],
        created_at: Utc::now(),
        updated_at: Utc::now(),
        last_run_at: None,
        last_status: String::new(),
    };
    db.upsert_workflow(&wf).await.unwrap();

    // Race workflow startup directly against shutdown broadcast and drain.
    let barrier = Arc::new(tokio::sync::Barrier::new(2));
    let coord_run = coord.clone();
    let wf_run = wf.clone();
    let barrier_run = Arc::clone(&barrier);
    let wf_handle = tokio::spawn(async move {
        barrier_run.wait().await;
        execute_workflow(
            &coord_run,
            &wf_run,
            "Manual",
            vec!["trig".into()],
            json!({}),
        )
        .await
    });

    barrier.wait().await;
    let t_shutdown = Instant::now();
    shutdown_tx.send(true).unwrap();
    let drained = coord.shutdown_drain(Duration::from_secs(5)).await;
    let wf_res = tokio::time::timeout(Duration::from_secs(5), wf_handle)
        .await
        .expect("workflow racing with shutdown_drain must finish within 5 seconds")
        .unwrap();

    assert!(drained, "shutdown_drain must complete within 5 seconds");
    assert!(t_shutdown.elapsed() < Duration::from_secs(5));
    match wf_res {
        Ok(rec) => assert_eq!(rec.status, "cancelled"),
        Err(err) => assert!(
            err.to_string().contains("服务正在关闭"),
            "unexpected error during shutdown race: {}",
            err
        ),
    }
    assert!(!coord.has_active_work());
    assert!(coord.try_mark_workflow_running(&wf.id));
    coord.unmark_workflow_running(&wf.id);

    // Starting a workflow after shutdown must be rejected atomically without registering a job.
    let post_shutdown_err = execute_workflow(&coord, &wf, "Manual", vec!["trig".into()], json!({}))
        .await
        .expect_err("workflow must be rejected after shutdown");
    assert!(post_shutdown_err.to_string().contains("服务正在关闭"));
    assert!(!coord.has_active_work());

    coord.shutdown_log_writer().await;
}
