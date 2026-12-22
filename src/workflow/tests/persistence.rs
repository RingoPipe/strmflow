use super::super::{dispatch_internal_event, execute_workflow, tick_cron_workflows};
use super::*;
use crate::db::Database;
use crate::engine::SyncCoordinator;
use crate::gdrive::GoogleDriveHub;
use crate::integrations::IntegrationDispatcher;
use crate::models::WorkflowDefinition;
use chrono::Utc;
use serde_json::json;
use std::collections::HashMap;
use std::time::Duration;

#[tokio::test]
async fn test_finalize_run_record_logs_sqlite_write_failure_and_downgrades_success() {
    let tmp = tempfile::TempDir::new().unwrap();
    let db_path = tmp.path().join("finalize_write_fail.db");
    let db = Database::open(&db_path).unwrap();
    let coord = SyncCoordinator::new(
        db.clone(),
        GoogleDriveHub::new("", 4.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );

    let wf = WorkflowDefinition {
        id: "wf_sqlite_fail".into(),
        name: "FinalizeWriteFail".into(),
        description: String::new(),
        enabled: true,
        webhook_token: String::new(),
        nodes: vec![
            mk_node("trig", "trigger_manual", "Manual", json!({})),
            mk_node("ok", "delay", "QuickDelay", json!({"seconds": 0})),
        ],
        edges: vec![mk_edge("e1", "trig", "out", "ok")],
        created_at: Utc::now(),
        updated_at: Utc::now(),
        last_run_at: None,
        last_status: String::new(),
    };
    db.upsert_workflow(&wf).await.unwrap();

    // Inject a deterministic SQLite write failure on workflow_runs inserts.
    let raw_conn = rusqlite::Connection::open(&db_path).unwrap();
    raw_conn
        .execute_batch(
            "CREATE TRIGGER fail_workflow_runs_insert
             BEFORE INSERT ON workflow_runs
             BEGIN
                 SELECT RAISE(ABORT, 'injected sqlite write failure');
             END;",
        )
        .unwrap();
    drop(raw_conn);

    coord.clear_buffered_logs();
    let rec = execute_workflow(&coord, &wf, "Manual", vec!["trig".into()], json!({}))
        .await
        .unwrap();
    assert_eq!(rec.status, "success");

    let logs = coord.get_buffered_logs();
    let persist_err_log = logs.iter().find(|ev| {
        ev.level == "ERROR"
            && ev.scope == "Workflow"
            && ev.message.contains(&wf.name)
            && ev.message.contains(&rec.id)
            && ev.message.contains("injected sqlite write failure")
    });
    assert!(
        persist_err_log.is_some(),
        "expected ERROR log naming workflow, run_id, and SQLite error; got: {:?}",
        logs
    );
    assert!(
        !logs
            .iter()
            .any(|ev| ev.level == "SUCCESS" && ev.message.contains(&wf.name)),
        "must not emit SUCCESS completion log when persistence failed; got: {:?}",
        logs
    );
    assert!(
        logs.iter().any(|ev| {
            ev.level == "WARN"
                && ev.scope == "Workflow"
                && ev.message.contains(&wf.name)
                && ev.message.contains("执行结束")
        }),
        "expected downgraded WARN completion log; got: {:?}",
        logs
    );

    coord.shutdown_log_writer().await;
}

#[tokio::test]
async fn test_dispatchers_silence_duplicate_skips_and_log_invalid_dag() {
    let tmp = tempfile::TempDir::new().unwrap();
    let db = Database::open(&tmp.path().join("dispatch_dag_faults.db")).unwrap();
    let (_shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
    let coord = SyncCoordinator::new(
        db.clone(),
        GoogleDriveHub::new("", 4.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    )
    .with_shutdown_rx(shutdown_rx.clone());

    let valid_wf = WorkflowDefinition {
        id: "wf_dup_skip".into(),
        name: "DuplicateSkipWF".into(),
        description: String::new(),
        enabled: true,
        webhook_token: String::new(),
        nodes: vec![
            mk_node(
                "ev",
                "trigger_event",
                "Event",
                json!({ "event_type": "task_completed" }),
            ),
            mk_node("cr", "trigger_cron", "Cron", json!({ "cron": "* * * * *" })),
        ],
        edges: vec![],
        created_at: Utc::now(),
        updated_at: Utc::now(),
        last_run_at: None,
        last_status: String::new(),
    };
    db.upsert_workflow(&valid_wf).await.unwrap();

    // Reserve the workflow run lock so both dispatchers encounter an expected duplicate-run skip.
    let run_guard = coord
        .try_reserve_workflow_run(&valid_wf.id)
        .expect("workflow run guard should be available");
    coord.clear_buffered_logs();

    dispatch_internal_event(
        coord.clone(),
        "task_completed",
        None,
        None,
        json!({ "source": "dup_test" }),
    );
    assert!(coord.drain_background_tasks(Duration::from_secs(2)).await);

    let mut fired_minutes = HashMap::new();
    let mut cron_tasks = tokio::task::JoinSet::new();
    tick_cron_workflows(&coord, &mut fired_minutes, &shutdown_rx, &mut cron_tasks).await;
    while cron_tasks.join_next().await.is_some() {}

    let dup_logs = coord.get_buffered_logs();
    assert!(
        !dup_logs.iter().any(|ev| ev.level == "ERROR"),
        "duplicate-run skips must remain quiet; got: {:?}",
        dup_logs
    );
    drop(run_guard);

    // Replace with a cyclic DAG so both dispatchers encounter an unexpected validation failure.
    db.delete_workflow(&valid_wf.id).await.unwrap();
    let cyclic_wf = WorkflowDefinition {
        id: "wf_cyclic_dispatch".into(),
        name: "CyclicDispatchWF".into(),
        description: String::new(),
        enabled: true,
        webhook_token: String::new(),
        nodes: vec![
            mk_node(
                "ev",
                "trigger_event",
                "Event",
                json!({ "event_type": "task_completed" }),
            ),
            mk_node("cr", "trigger_cron", "Cron", json!({ "cron": "* * * * *" })),
        ],
        edges: vec![
            mk_edge("e1", "ev", "out", "cr"),
            mk_edge("e2", "cr", "out", "ev"),
        ],
        created_at: Utc::now(),
        updated_at: Utc::now(),
        last_run_at: None,
        last_status: String::new(),
    };
    db.upsert_workflow(&cyclic_wf).await.unwrap();

    coord.clear_buffered_logs();
    dispatch_internal_event(coord.clone(), "task_completed", None, None, json!({}));
    assert!(coord.drain_background_tasks(Duration::from_secs(2)).await);
    let event_dag_logs = coord.get_buffered_logs();
    assert!(
        event_dag_logs.iter().any(|ev| {
            ev.level == "ERROR"
                && ev.scope == "Workflow"
                && ev.message.contains("CyclicDispatchWF")
                && ev.message.contains("循环连线")
        }),
        "expected event dispatcher ERROR log for cyclic DAG; got: {:?}",
        event_dag_logs
    );

    coord.clear_buffered_logs();
    fired_minutes.clear();
    tick_cron_workflows(&coord, &mut fired_minutes, &shutdown_rx, &mut cron_tasks).await;
    while cron_tasks.join_next().await.is_some() {}
    let cron_dag_logs = coord.get_buffered_logs();
    assert!(
        cron_dag_logs.iter().any(|ev| {
            ev.level == "ERROR"
                && ev.scope == "Workflow"
                && ev.message.contains("CyclicDispatchWF")
                && ev.message.contains("循环连线")
        }),
        "expected cron dispatcher ERROR log for cyclic DAG; got: {:?}",
        cron_dag_logs
    );

    coord.shutdown_log_writer().await;
}

#[tokio::test]
async fn test_dispatchers_log_sqlite_read_failures() {
    let tmp = tempfile::TempDir::new().unwrap();
    let db_path = tmp.path().join("dispatch_db_read_fault.db");
    let db = Database::open(&db_path).unwrap();
    let (_shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
    let coord = SyncCoordinator::new(
        db.clone(),
        GoogleDriveHub::new("", 4.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    )
    .with_shutdown_rx(shutdown_rx.clone());

    // Drop the workflows table to inject a SQLite read failure into list_workflows().
    let raw_conn = rusqlite::Connection::open(&db_path).unwrap();
    raw_conn.execute_batch("DROP TABLE workflows;").unwrap();
    drop(raw_conn);

    coord.clear_buffered_logs();
    dispatch_internal_event(coord.clone(), "task_completed", None, None, json!({}));
    assert!(coord.drain_background_tasks(Duration::from_secs(2)).await);
    let event_db_logs = coord.get_buffered_logs();
    assert!(
        event_db_logs.iter().any(|ev| {
            ev.level == "ERROR"
                && ev.scope == "Workflow"
                && ev.message.contains("加载工作流列表失败")
        }),
        "expected event dispatcher ERROR log for SQLite read failure; got: {:?}",
        event_db_logs
    );

    coord.clear_buffered_logs();
    let mut fired_minutes = HashMap::new();
    let mut cron_tasks = tokio::task::JoinSet::new();
    tick_cron_workflows(&coord, &mut fired_minutes, &shutdown_rx, &mut cron_tasks).await;
    while cron_tasks.join_next().await.is_some() {}
    let cron_db_logs = coord.get_buffered_logs();
    assert!(
        cron_db_logs.iter().any(|ev| {
            ev.level == "ERROR"
                && ev.scope == "Workflow"
                && ev.message.contains("定时调度加载工作流列表失败")
        }),
        "expected cron dispatcher ERROR log for SQLite read failure; got: {:?}",
        cron_db_logs
    );

    coord.shutdown_log_writer().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn test_workflow_checkpointing_and_startup_recovery_preserves_node_runs() {
    let tmp = tempfile::TempDir::new().unwrap();
    let db = Database::open(&tmp.path().join("wf_crash_recovery.db")).unwrap();
    let coord = SyncCoordinator::new(
        db.clone(),
        GoogleDriveHub::new("", 4.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );

    let wf = WorkflowDefinition {
        id: "wf_crash_recovery".into(),
        name: "Crash Recovery WF".into(),
        description: String::new(),
        enabled: true,
        webhook_token: String::new(),
        nodes: vec![
            mk_node("trig", "trigger_manual", "Manual", json!({})),
            mk_node("slow", "delay", "LongDelay", json!({"seconds": 60})),
        ],
        edges: vec![mk_edge("e1", "trig", "out", "slow")],
        created_at: Utc::now(),
        updated_at: Utc::now(),
        last_run_at: None,
        last_status: String::new(),
    };
    db.upsert_workflow(&wf).await.unwrap();

    let coord_run = coord.clone();
    let wf_run = wf.clone();
    let handle = tokio::spawn(async move {
        execute_workflow(
            &coord_run,
            &wf_run,
            "Manual",
            vec!["trig".into()],
            json!({}),
        )
        .await
    });

    // Wait until the trigger node finishes and is checkpointed to SQLite while the delay node is still running.
    let checkpointed = tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            let runs = db.list_workflow_runs(&wf.id, 5).await.unwrap();
            if let Some(run) = runs.first() {
                if run.status == "running"
                    && run
                        .node_runs
                        .iter()
                        .any(|nr| nr.node_id == "trig" && nr.status == "success")
                {
                    return run.clone();
                }
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("expected running checkpoint with completed trigger node before crash");

    // Simulate an abrupt process kill by aborting the executor task.
    handle.abort();
    let _ = handle.await;

    let before_recovery = db.list_workflow_runs(&wf.id, 5).await.unwrap();
    assert_eq!(before_recovery.len(), 1);
    assert_eq!(before_recovery[0].id, checkpointed.id);
    assert_eq!(before_recovery[0].status, "running");
    assert!(before_recovery[0]
        .node_runs
        .iter()
        .any(|nr| nr.node_id == "trig" && nr.status == "success"));

    let report = db.recover_interrupted_workflow_runs().await.unwrap();
    assert_eq!(report.interrupted_runs, 1);
    assert_eq!(report.updated_workflows, 1);

    let after_recovery = db.list_workflow_runs(&wf.id, 5).await.unwrap();
    assert_eq!(after_recovery.len(), 1);
    assert_eq!(after_recovery[0].id, checkpointed.id);
    assert_eq!(after_recovery[0].status, "interrupted");
    assert!(after_recovery[0]
        .node_runs
        .iter()
        .any(|nr| nr.node_id == "trig" && nr.status == "success"));

    let saved_wf = db.get_workflow(&wf.id).await.unwrap().unwrap();
    assert!(saved_wf.last_run_at.is_some());
    assert!(
        saved_wf.last_status.starts_with("interrupted:"),
        "expected interrupted parent last_status, got: {}",
        saved_wf.last_status
    );

    // Repeating startup recovery must be idempotent.
    let second_report = db.recover_interrupted_workflow_runs().await.unwrap();
    assert_eq!(second_report.interrupted_runs, 0);
    assert_eq!(second_report.updated_workflows, 0);

    coord.shutdown_log_writer().await;
}

#[tokio::test]
async fn test_finalize_workflow_run_rolls_back_atomically_on_workflow_update_failure() {
    let tmp = tempfile::TempDir::new().unwrap();
    let db_path = tmp.path().join("finalize_atomic_rollback.db");
    let db = Database::open(&db_path).unwrap();
    let coord = SyncCoordinator::new(
        db.clone(),
        GoogleDriveHub::new("", 4.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );

    let wf = WorkflowDefinition {
        id: "wf_atomic_rollback".into(),
        name: "AtomicRollbackWF".into(),
        description: String::new(),
        enabled: true,
        webhook_token: String::new(),
        nodes: vec![
            mk_node("trig", "trigger_manual", "Manual", json!({})),
            mk_node("ok", "delay", "QuickDelay", json!({"seconds": 0})),
        ],
        edges: vec![mk_edge("e1", "trig", "out", "ok")],
        created_at: Utc::now(),
        updated_at: Utc::now(),
        last_run_at: None,
        last_status: String::new(),
    };
    db.upsert_workflow(&wf).await.unwrap();

    // Fail the parent workflow UPDATE inside finalize_workflow_run while allowing workflow_runs writes.
    let raw_conn = rusqlite::Connection::open(&db_path).unwrap();
    raw_conn
        .execute_batch(
            "CREATE TRIGGER fail_workflows_update
             BEFORE UPDATE ON workflows
             BEGIN
                 SELECT RAISE(ABORT, 'injected workflows update failure');
             END;",
        )
        .unwrap();
    drop(raw_conn);

    coord.clear_buffered_logs();
    let rec = execute_workflow(&coord, &wf, "Manual", vec!["trig".into()], json!({}))
        .await
        .unwrap();
    assert_eq!(rec.status, "success");

    let logs = coord.get_buffered_logs();
    assert!(
        logs.iter().any(|ev| {
            ev.level == "ERROR"
                && ev.scope == "Workflow"
                && ev.message.contains(&rec.id)
                && ev.message.contains("injected workflows update failure")
        }),
        "expected ERROR log on atomic finalization rollback; got: {:?}",
        logs
    );

    // Because finalize_workflow_run ran in one immediate transaction, the run row must remain at its prior checkpointed status rather than committing success without updating workflows.
    let runs = db.list_workflow_runs(&wf.id, 5).await.unwrap();
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0].status, "running");

    coord.shutdown_log_writer().await;
}
