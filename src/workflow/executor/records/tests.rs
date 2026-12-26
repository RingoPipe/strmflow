use super::summary::compute_final_status_and_summary;
use super::{
    build_running_record, cancel_prepersisted_run_record, checkpoint_run_record,
    fail_prepersisted_run_record, finalize_run_record, FinalizeRunInput,
};
use crate::db::Database;
use crate::engine::SyncCoordinator;
use crate::gdrive::GoogleDriveHub;
use crate::integrations::IntegrationDispatcher;
use crate::models::{WorkflowDefinition, WorkflowNodeRun};
use chrono::Utc;

fn mk_workflow(id: &str, name: &str) -> WorkflowDefinition {
    WorkflowDefinition {
        id: id.to_string(),
        name: name.to_string(),
        description: String::new(),
        enabled: true,
        webhook_token: String::new(),
        nodes: Vec::new(),
        edges: Vec::new(),
        created_at: Utc::now(),
        updated_at: Utc::now(),
        last_run_at: None,
        last_status: String::new(),
    }
}

fn mk_node_run(id: &str, status: &str) -> WorkflowNodeRun {
    WorkflowNodeRun {
        node_id: id.to_string(),
        label: id.to_string(),
        kind: "delay".to_string(),
        status: status.to_string(),
        duration_ms: 10,
        summary: String::new(),
        error: None,
        branch_taken: None,
        strm_created: 0,
        strm_deleted: 0,
        changed_count: 0,
    }
}

#[test]
fn build_running_record_formats_empty_and_non_empty_progress() {
    let wf = mk_workflow("wf_1", "DemoWF");
    let now = Utc::now();

    let empty = build_running_record(&wf, "run_1", "Manual", now, 0, &[]);
    assert_eq!(empty.status, "running");
    assert_eq!(empty.summary, "工作流执行中");
    assert!(empty.node_runs.is_empty());

    let runs = vec![mk_node_run("n1", "success"), mk_node_run("n2", "skipped")];
    let with_nodes = build_running_record(&wf, "run_2", "Cron", now, 250, &runs);
    assert_eq!(with_nodes.summary, "工作流执行中（已完成 2 个节点）");
    assert_eq!(with_nodes.node_runs.len(), 2);
    assert_eq!(with_nodes.duration_ms, 250);
}

#[test]
fn compute_final_status_and_summary_covers_all_outcomes() {
    let (status, summary) = compute_final_status_and_summary(
        &[mk_node_run("a", "success"), mk_node_run("b", "skipped")],
        42,
        false,
    );
    assert_eq!(status, "success");
    assert_eq!(summary, "成功 1 / 失败 0 / 跳过 1（42ms）");

    let (status, summary) = compute_final_status_and_summary(
        &[mk_node_run("a", "success"), mk_node_run("b", "failed")],
        80,
        false,
    );
    assert_eq!(status, "partial");
    assert_eq!(summary, "成功 1 / 失败 1 / 跳过 0（80ms）");

    let (status, summary) =
        compute_final_status_and_summary(&[mk_node_run("a", "failed")], 15, false);
    assert_eq!(status, "failed");
    assert_eq!(summary, "成功 0 / 失败 1 / 跳过 0（15ms）");

    let (status, summary) = compute_final_status_and_summary(
        &[mk_node_run("a", "success"), mk_node_run("b", "cancelled")],
        100,
        false,
    );
    assert_eq!(status, "cancelled");
    assert_eq!(
        summary,
        "已取消（成功 1 / 失败 0 / 取消 1 / 跳过 0，100ms）"
    );

    let (status, summary) = compute_final_status_and_summary(&[], 0, true);
    assert_eq!(status, "cancelled");
    assert_eq!(summary, "已取消（成功 0 / 失败 0 / 取消 0 / 跳过 0，0ms）");

    let (status, summary) = compute_final_status_and_summary(&[], 7, false);
    assert_eq!(status, "success");
    assert_eq!(summary, "成功 0 / 失败 0 / 跳过 0（7ms）");

    let (status, summary) = compute_final_status_and_summary(
        &[
            mk_node_run("a", "failed"),
            mk_node_run("b", "cancelled"),
            mk_node_run("c", "skipped"),
        ],
        55,
        false,
    );
    assert_eq!(status, "cancelled");
    assert_eq!(summary, "已取消（成功 0 / 失败 1 / 取消 1 / 跳过 1，55ms）");
}

#[tokio::test]
async fn prepersisted_cancel_and_fail_records_persist_expected_status() {
    let tmp = tempfile::TempDir::new().unwrap();
    let db = Database::open(&tmp.path().join("records_test.db")).unwrap();
    let coord = SyncCoordinator::new(
        db.clone(),
        GoogleDriveHub::new("", 4.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );

    let wf = mk_workflow("wf_pre", "PrePersistedWF");
    db.upsert_workflow(&wf).await.unwrap();

    let started = Utc::now();
    let running = build_running_record(&wf, "run_cancel", "Manual", started, 0, &[]);
    checkpoint_run_record(&coord, &running, false).await;

    let cancelled =
        cancel_prepersisted_run_record(&coord, &wf, "run_cancel".into(), "Manual", started).await;
    assert_eq!(cancelled.status, "cancelled");
    assert!(cancelled.summary.starts_with("已取消"));

    let failed = fail_prepersisted_run_record(
        &coord,
        &wf,
        "run_fail".into(),
        "Webhook",
        started,
        "slot busy",
    )
    .await;
    assert_eq!(failed.status, "failed");
    assert_eq!(failed.summary, "后台启动失败：slot busy");

    // Finalizing a run whose parent workflow was deleted still returns the built record cleanly.
    let deleted_wf = mk_workflow("wf_missing", "DeletedWF");
    let rec = finalize_run_record(
        &coord,
        &deleted_wf,
        FinalizeRunInput {
            run_id: "run_orphan".into(),
            trigger_source: "Manual",
            started_at: started,
            duration_ms: 5,
            ordered_runs: vec![mk_node_run("n1", "success")],
            was_cancelled: false,
        },
    )
    .await;
    assert_eq!(rec.status, "success");

    coord.shutdown_log_writer().await;
}
