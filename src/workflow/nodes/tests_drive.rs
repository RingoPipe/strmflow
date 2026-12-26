use super::super::template::UpstreamContext;
use super::execute_single_node;
use crate::db::Database;
use crate::engine::{JobControl, SyncCoordinator};
use crate::gdrive::GoogleDriveHub;
use crate::integrations::IntegrationDispatcher;
use crate::models::{SyncTask, WorkflowErrorPolicy, WorkflowNode};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::Arc;
use uuid::Uuid;

fn make_test_coord(prefix: &str) -> (PathBuf, SyncCoordinator) {
    let tmp_dir = std::env::temp_dir().join(format!(
        "strmflow_wf_{}_{}",
        prefix,
        Uuid::new_v4().simple()
    ));
    let data_dir = tmp_dir.join("data");
    std::fs::create_dir_all(&data_dir).unwrap();
    let db = Database::open(&data_dir.join("test.db")).unwrap();
    let gdrive = GoogleDriveHub::new("", 10.0).unwrap();
    let dispatcher = IntegrationDispatcher::new().unwrap();
    let coord = SyncCoordinator::new(db, gdrive, dispatcher);
    (tmp_dir, coord)
}

fn make_test_node(id: &str, kind: &str, config: Value) -> WorkflowNode {
    WorkflowNode {
        id: id.into(),
        kind: kind.into(),
        label: id.into(),
        x: 0.0,
        y: 0.0,
        config,
        on_error: WorkflowErrorPolicy::Stop,
    }
}

#[tokio::test]
async fn test_action_drive_nodes_validation_and_error_propagation() {
    let (tmp_dir, coord) = make_test_coord("drive_nodes");
    let ctx = UpstreamContext::default();

    for kind in ["drive_pull_tree", "drive_incremental", "drive_dedupe"] {
        let empty_node = make_test_node("n_empty", kind, json!({}));
        let res = execute_single_node(
            coord.clone(),
            "WF".into(),
            "Manual".into(),
            empty_node,
            ctx.clone(),
            Arc::new(JobControl::new()),
        )
        .await;
        assert_eq!(res.run.status, "failed");
        assert!(res
            .run
            .error
            .as_deref()
            .unwrap_or("")
            .contains("请先选择目标网盘"));

        let missing_cfg = if kind == "drive_dedupe" {
            json!({
                "drive_id": "missing_drive",
                "size_mismatch_policy": "smart_by_type",
                "dry_run": true
            })
        } else {
            json!({"drive_id": "missing_drive", "dry_run": true})
        };
        let missing_node = make_test_node("n_missing", kind, missing_cfg);
        let res2 = execute_single_node(
            coord.clone(),
            "WF".into(),
            "Manual".into(),
            missing_node,
            ctx.clone(),
            Arc::new(JobControl::new()),
        )
        .await;
        assert_eq!(res2.run.status, "failed");
        assert!(res2
            .run
            .error
            .as_deref()
            .unwrap_or("")
            .contains("missing_drive"));
    }

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[tokio::test]
async fn test_action_task_sync_validation_and_local_sync() {
    let (tmp_dir, coord) = make_test_coord("task_sync");
    let ctx = UpstreamContext::default();

    let r1 = execute_single_node(
        coord.clone(),
        "WF".into(),
        "Manual".into(),
        make_test_node("t1", "task_sync", json!({})),
        ctx.clone(),
        Arc::new(JobControl::new()),
    )
    .await;
    assert_eq!(r1.run.status, "failed");
    assert!(r1
        .run
        .error
        .as_deref()
        .unwrap_or("")
        .contains("请先选择同步任务"));

    let r2 = execute_single_node(
        coord.clone(),
        "WF".into(),
        "Manual".into(),
        make_test_node(
            "t2",
            "task_sync",
            json!({"task_id": "nope", "mode": "incremental_api"}),
        ),
        ctx.clone(),
        Arc::new(JobControl::new()),
    )
    .await;
    assert_eq!(r2.run.status, "failed");
    assert!(r2.run.error.as_deref().unwrap_or("").contains("不存在"));

    let mount_dir = tmp_dir.join("mount");
    let strm_dir = tmp_dir.join("strm");
    std::fs::create_dir_all(&mount_dir).unwrap();
    std::fs::create_dir_all(&strm_dir).unwrap();
    std::fs::write(mount_dir.join("movie.mkv"), b"fake video data").unwrap();

    let task: SyncTask = serde_json::from_value(json!({
        "id": "local_task_1",
        "name": "Local Movies",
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
        "last_run_at": null,
        "last_status": ""
    }))
    .unwrap();
    coord.db.upsert_task(&task).await.unwrap();

    let r3 = execute_single_node(
        coord.clone(),
        "WF".into(),
        "Manual".into(),
        make_test_node(
            "t3",
            "task_sync",
            json!({"task_id": "local_task_1", "mode": "incremental_api"}),
        ),
        ctx.clone(),
        Arc::new(JobControl::new()),
    )
    .await;
    assert_eq!(r3.run.status, "failed");
    assert!(r3.run.error.as_deref().unwrap_or("").contains("未绑定网盘"));

    let r4 = execute_single_node(
        coord.clone(),
        "WF".into(),
        "Manual".into(),
        make_test_node(
            "t4",
            "task_sync",
            json!({"task_id": "local_task_1", "mode": "full_local", "dry_run": true}),
        ),
        ctx,
        Arc::new(JobControl::new()),
    )
    .await;
    assert_eq!(r4.run.status, "success", "error: {:?}", r4.run.error);
    assert!(r4.run.summary.contains("扫本地"));
    assert!(r4.run.summary.contains("[演练]"));
    assert_eq!(r4.run.strm_created, 1);

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[tokio::test]
async fn test_unknown_node_kind_returns_error() {
    let (tmp_dir, coord) = make_test_coord("unknown_kind");
    let res = execute_single_node(
        coord,
        "WF".into(),
        "Manual".into(),
        make_test_node("u1", "nonexistent_kind", json!({})),
        UpstreamContext::default(),
        Arc::new(JobControl::new()),
    )
    .await;
    assert_eq!(res.run.status, "failed");
    assert!(res
        .run
        .error
        .as_deref()
        .unwrap_or("")
        .contains("不支持的工作流节点类型 'nonexistent_kind'"));
    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[tokio::test]
async fn test_drive_incremental_node_timeout_exits_cooperatively() {
    use crate::models::{DriveRecord, GoogleAccount, GoogleAuthType};
    use axum::{
        routing::{get, post},
        Json, Router,
    };
    use chrono::Utc;
    use std::time::{Duration, Instant};

    let (tmp_dir, coord) = make_test_coord("drive_inc_timeout");
    let acc = GoogleAccount {
        id: "acc_wf_to".into(),
        name: "WfTimeoutAcc".into(),
        email: "wfto@test.local".into(),
        auth_type: GoogleAuthType::OAuth,
        client_id: "cid".into(),
        client_secret: "csec".into(),
        refresh_token: "rt".into(),
        sa_private_key: String::new(),
        sa_project_id: String::new(),
        sa_token_uri: String::new(),
        oauth_scopes: String::new(),
        qps_limit: None,
        enabled: true,
        read_only_lock: false,
        created_at: Utc::now(),
    };
    coord.db.upsert_account(&acc).await.unwrap();

    let drive_id = "drv_wf_timeout";
    let drive = DriveRecord {
        drive_id: drive_id.into(),
        account_id: acc.id.clone(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        drive_name: "WfTimeoutDrive".into(),
        remark: String::new(),
        is_team_drive: true,
        start_page_token: "tok_wf_1".into(),
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        total_nodes: 0,
        last_full_sync_at: None,
        last_inc_sync_at: None,
        provider_type: Default::default(),
        provider_config_json: "{}".to_string(),
    };
    coord.db.upsert_drive(&drive).await.unwrap();

    let app = Router::new()
        .route(
            "/token",
            post(|| async {
                Json(serde_json::json!({
                    "access_token": "mock_wf_token",
                    "expires_in": 3600,
                    "token_type": "Bearer"
                }))
            }),
        )
        .route(
            "/changes",
            get(|| async {
                tokio::time::sleep(Duration::from_secs(10)).await;
                Json(serde_json::json!({
                    "newStartPageToken": "tok_wf_2",
                    "changes": []
                }))
            }),
        );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let base_url = format!("http://{}", addr);
    let srv = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    coord
        .gdrive
        .set_test_token_uri_override(format!("{}/token", base_url));
    coord.gdrive.set_test_drive_api_base(base_url);

    let node = make_test_node(
        "n_inc_timeout",
        "drive_incremental",
        json!({
            "drive_id": drive_id,
            "timeout_secs": 0.15
        }),
    );
    let started = Instant::now();
    let res = execute_single_node(
        coord.clone(),
        "WF".into(),
        "Manual".into(),
        node,
        UpstreamContext::default(),
        Arc::new(JobControl::new()),
    )
    .await;
    let elapsed = started.elapsed();

    assert_eq!(res.run.status, "failed");
    assert!(
        res.run.error.as_deref().unwrap_or("").contains("执行超时"),
        "expected timeout error, got: {:?}",
        res.run.error
    );
    assert!(
        elapsed < Duration::from_secs(2),
        "drive_incremental node should exit cooperatively on timeout, took {:?}",
        elapsed
    );
    assert!(
        coord.list_active_jobs().is_empty(),
        "drive_inc active job guard must be cleaned up after cooperative timeout"
    );
    let drv_after = coord.db.get_drive(drive_id).await.unwrap().unwrap();
    assert_eq!(drv_after.start_page_token, "tok_wf_1");

    srv.abort();
    coord.shutdown_log_writer().await;
    let _ = std::fs::remove_dir_all(&tmp_dir);
}

fn make_test_drive(drive_id: &str, account_id: &str) -> crate::models::DriveRecord {
    crate::models::DriveRecord {
        drive_id: drive_id.into(),
        account_id: account_id.into(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        drive_name: format!("Drive-{}", drive_id),
        remark: String::new(),
        is_team_drive: true,
        start_page_token: "tok_init".into(),
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        total_nodes: 0,
        last_full_sync_at: None,
        last_inc_sync_at: None,
        provider_type: Default::default(),
        provider_config_json: "{}".to_string(),
    }
}

fn make_drive_bound_task(
    id: &str,
    name: &str,
    drive_id: &str,
    mount_dir: &std::path::Path,
    strm_dir: &std::path::Path,
    mount_check_group_id: &str,
) -> SyncTask {
    serde_json::from_value(json!({
        "id": id,
        "name": name,
        "enabled": true,
        "drive_id": drive_id,
        "cloud_monitor_path": "/",
        "cloud_monitor_folder_id": "",
        "local_mount_root": mount_dir.to_string_lossy(),
        "strm_output_dir": strm_dir.to_string_lossy(),
        "strm_mode": "local",
        "cloud_link_type": "custom",
        "meta_download_source": "local_mount",
        "conflict_policy": "keep_local",
        "local_only_policy": "keep_local",
        "mount_check_group_id": mount_check_group_id,
        "last_run_at": null,
        "last_status": ""
    }))
    .unwrap()
}

#[tokio::test]
async fn test_drive_incremental_fails_on_mount_drop() {
    let (tmp_dir, coord) = make_test_coord("drive_inc_mount_drop");
    let mount_dir = tmp_dir.join("mount");
    let strm_dir = tmp_dir.join("strm");
    std::fs::create_dir_all(&mount_dir).unwrap();
    std::fs::create_dir_all(&strm_dir).unwrap();

    let drive_id = "drv_mount_drop";
    coord
        .db
        .upsert_drive(&make_test_drive(drive_id, "acc_unused"))
        .await
        .unwrap();
    let task = make_drive_bound_task(
        "task_mount_drop",
        "Movies",
        drive_id,
        &mount_dir,
        &strm_dir,
        "missing_mount_rule",
    );
    coord.db.upsert_task(&task).await.unwrap();

    let node = make_test_node(
        "n_inc_mount",
        "drive_incremental",
        json!({"drive_id": drive_id, "dry_run": false}),
    );
    let res = execute_single_node(
        coord.clone(),
        "WF".into(),
        "Manual".into(),
        node,
        UpstreamContext::default(),
        Arc::new(JobControl::new()),
    )
    .await;

    assert_eq!(res.run.status, "failed");
    let err = res.run.error.as_deref().unwrap_or("");
    assert!(
        err.contains("网盘增量同步完成")
            && err.contains("错误 1 条")
            && err.contains("掉盘检测规则"),
        "unexpected mount drop error: {}",
        err
    );

    coord.shutdown_log_writer().await;
    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[tokio::test]
async fn test_task_sync_incremental_fails_on_sibling_mount_drop() {
    let (tmp_dir, coord) = make_test_coord("task_inc_sibling_mount_drop");
    let mount_a = tmp_dir.join("mount_a");
    let strm_a = tmp_dir.join("strm_a");
    let mount_b = tmp_dir.join("mount_b");
    let strm_b = tmp_dir.join("strm_b");
    std::fs::create_dir_all(&mount_a).unwrap();
    std::fs::create_dir_all(&strm_a).unwrap();
    std::fs::create_dir_all(&mount_b).unwrap();
    std::fs::create_dir_all(&strm_b).unwrap();

    let drive_id = "drv_sibling_mount";
    coord
        .db
        .upsert_drive(&make_test_drive(drive_id, "acc_unused"))
        .await
        .unwrap();
    let task_a = make_drive_bound_task("task_a", "HealthyTask", drive_id, &mount_a, &strm_a, "");
    let task_b = make_drive_bound_task(
        "task_b",
        "BrokenSibling",
        drive_id,
        &mount_b,
        &strm_b,
        "missing_sibling_rule",
    );
    coord.db.upsert_task(&task_a).await.unwrap();
    coord.db.upsert_task(&task_b).await.unwrap();

    let node = make_test_node(
        "n_task_inc",
        "task_sync",
        json!({"task_id": "task_a", "mode": "incremental_api", "dry_run": false}),
    );
    let res = execute_single_node(
        coord.clone(),
        "WF".into(),
        "Manual".into(),
        node,
        UpstreamContext::default(),
        Arc::new(JobControl::new()),
    )
    .await;

    assert_eq!(res.run.status, "failed");
    let err = res.run.error.as_deref().unwrap_or("");
    assert!(
        err.contains("HealthyTask")
            && err.contains("错误 1 条")
            && err.contains("BrokenSibling")
            && err.contains("掉盘检测规则"),
        "expected sibling mount drop error, got: {}",
        err
    );

    coord.shutdown_log_writer().await;
    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[tokio::test]
async fn test_task_sync_full_fails_on_sync_errors() {
    use crate::models::{CloudNode, GoogleAccount, GoogleAuthType};
    use chrono::Utc;

    let (tmp_dir, coord) = make_test_coord("task_full_errors");
    let mount_dir = tmp_dir.join("mount");
    let strm_dir = tmp_dir.join("strm");
    std::fs::create_dir_all(&mount_dir).unwrap();
    std::fs::create_dir_all(&strm_dir).unwrap();

    let acc = GoogleAccount {
        id: "acc_full_err".into(),
        name: "FullErrAcc".into(),
        email: "fullerr@test.local".into(),
        auth_type: GoogleAuthType::OAuth,
        client_id: "cid".into(),
        client_secret: "csec".into(),
        refresh_token: "rt".into(),
        sa_private_key: String::new(),
        sa_project_id: String::new(),
        sa_token_uri: String::new(),
        oauth_scopes: String::new(),
        qps_limit: None,
        enabled: true,
        read_only_lock: true,
        created_at: Utc::now(),
    };
    coord.db.upsert_account(&acc).await.unwrap();

    let drive_id = "drv_full_err";
    let drive = make_test_drive(drive_id, &acc.id);
    coord.db.upsert_drive(&drive).await.unwrap();
    coord
        .db
        .replace_drive_tree(
            &drive,
            &[CloudNode {
                id: "folder_movies".into(),
                drive_id: drive_id.into(),
                parent_id: drive_id.into(),
                name: "Movies".into(),
                mime_type: "application/vnd.google-apps.folder".into(),
                is_dir: true,
                size: 0,
                md5_checksum: String::new(),
                modified_time: 10,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
                trashed: false,
            }],
        )
        .await
        .unwrap();

    std::fs::write(strm_dir.join("movie.nfo"), b"<movie/>").unwrap();

    let mut task = make_drive_bound_task(
        "task_full_err",
        "ReadOnlyUploadTask",
        drive_id,
        &mount_dir,
        &strm_dir,
        "",
    );
    task.cloud_monitor_path = format!("/{}/Movies", drive.drive_name);
    task.cloud_monitor_folder_id = "folder_movies".into();
    task.local_only_policy = crate::models::MetaLocalOnlyPolicy::UploadToCloud;
    task.upload_meta_whitelist = "nfo".into();
    coord.db.upsert_task(&task).await.unwrap();

    let node = make_test_node(
        "n_task_full_err",
        "task_sync",
        json!({"task_id": "task_full_err", "mode": "full_tree", "dry_run": false}),
    );
    let res = execute_single_node(
        coord.clone(),
        "WF".into(),
        "Manual".into(),
        node,
        UpstreamContext::default(),
        Arc::new(JobControl::new()),
    )
    .await;

    assert_eq!(res.run.status, "failed");
    let err = res.run.error.as_deref().unwrap_or("");
    assert!(
        err.contains("ReadOnlyUploadTask") && err.contains("树同步") && err.contains("错误 1 条"),
        "expected full sync error summary, got: {}",
        err
    );

    coord.shutdown_log_writer().await;
    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[tokio::test]
async fn test_task_sync_full_fails_on_circuit_breaker() {
    let (tmp_dir, coord) = make_test_coord("task_full_cb");
    let mount_dir = tmp_dir.join("mount");
    let strm_dir = tmp_dir.join("strm");
    std::fs::create_dir_all(&mount_dir).unwrap();
    std::fs::create_dir_all(&strm_dir).unwrap();
    std::fs::write(strm_dir.join("old1.strm"), "/mount/old1.mkv").unwrap();
    std::fs::write(strm_dir.join("old2.strm"), "/mount/old2.mkv").unwrap();

    let task: SyncTask = serde_json::from_value(json!({
        "id": "task_cb_1",
        "name": "CircuitBreakerTask",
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
    coord.db.upsert_task(&task).await.unwrap();

    let node = make_test_node(
        "n_task_cb",
        "task_sync",
        json!({"task_id": "task_cb_1", "mode": "full_local", "dry_run": false}),
    );
    let res = execute_single_node(
        coord.clone(),
        "WF".into(),
        "Manual".into(),
        node,
        UpstreamContext::default(),
        Arc::new(JobControl::new()),
    )
    .await;

    assert_eq!(res.run.status, "failed");
    let err = res.run.error.as_deref().unwrap_or("");
    assert!(
        err.contains("CircuitBreakerTask")
            && err.contains("扫本地")
            && err.contains("触发删除熔断保护"),
        "expected circuit breaker error summary, got: {}",
        err
    );
    assert!(strm_dir.join("old1.strm").exists());
    assert!(strm_dir.join("old2.strm").exists());

    coord.shutdown_log_writer().await;
    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[test]
fn test_parse_dedupe_options_defaults_and_explicit_overrides() {
    use super::drive::parse_dedupe_options;
    use crate::models::SizeMismatchPolicy;

    let defaults = parse_dedupe_options(&json!({}));
    assert!(defaults.dry_run);
    assert_eq!(defaults.path_prefix, "");
    assert!(defaults.merge_duplicate_dirs);
    assert!(defaults.dedupe_identical_files);
    assert_eq!(
        defaults.size_mismatch_policy,
        SizeMismatchPolicy::KeepLargest
    );
    assert!(defaults.clean_zero_byte_files);
    assert!(defaults.clean_empty_dirs);
    assert_eq!(defaults.write_pool_id, "");
    assert_eq!(defaults.concurrency, 0);
    assert!(!defaults.allow_over_cap);

    let custom = parse_dedupe_options(&json!({
        "dry_run": false,
        "path_prefix": "/Movies/4K",
        "merge_duplicate_dirs": false,
        "dedupe_identical_files": false,
        "size_mismatch_policy": "smart_by_type",
        "clean_zero_byte_files": false,
        "clean_empty_dirs": false,
        "write_pool_id": "pool_write_1",
        "concurrency": 6,
        "allow_over_cap": true
    }));
    assert!(!custom.dry_run);
    assert_eq!(custom.path_prefix, "/Movies/4K");
    assert!(!custom.merge_duplicate_dirs);
    assert!(!custom.dedupe_identical_files);
    assert_eq!(custom.size_mismatch_policy, SizeMismatchPolicy::SmartByType);
    assert!(!custom.clean_zero_byte_files);
    assert!(!custom.clean_empty_dirs);
    assert_eq!(custom.write_pool_id, "pool_write_1");
    assert_eq!(custom.concurrency, 6);
    assert!(custom.allow_over_cap);
}

#[test]
fn test_parse_dedupe_options_all_size_mismatch_policies_and_fallback() {
    use super::drive::parse_dedupe_options;
    use crate::models::SizeMismatchPolicy;

    let cases = [
        ("keep_largest", SizeMismatchPolicy::KeepLargest),
        ("keep_newest_valid", SizeMismatchPolicy::KeepNewestValid),
        ("smart_by_type", SizeMismatchPolicy::SmartByType),
        ("rename_keep_all", SizeMismatchPolicy::RenameKeepAll),
        ("skip", SizeMismatchPolicy::Skip),
        ("unknown_policy", SizeMismatchPolicy::KeepLargest),
        ("", SizeMismatchPolicy::KeepLargest),
    ];

    for (raw, expected) in cases {
        let opts = parse_dedupe_options(&json!({ "size_mismatch_policy": raw }));
        assert_eq!(
            opts.size_mismatch_policy, expected,
            "unexpected policy mapping for raw={:?}",
            raw
        );
    }

    let non_string = parse_dedupe_options(&json!({
        "size_mismatch_policy": 42,
        "dry_run": "not_a_bool",
        "concurrency": -1,
        "allow_over_cap": 1
    }));
    assert_eq!(
        non_string.size_mismatch_policy,
        SizeMismatchPolicy::KeepLargest
    );
    assert!(non_string.dry_run);
    assert_eq!(non_string.concurrency, 0);
    assert!(!non_string.allow_over_cap);
}
