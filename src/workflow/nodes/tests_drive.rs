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
