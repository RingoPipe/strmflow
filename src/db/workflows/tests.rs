use super::WorkflowRecoveryReport;
use crate::db::Database;
use crate::models::{WorkflowDefinition, WorkflowNodeRun, WorkflowRunRecord};
use chrono::{DateTime, Duration, Utc};
use rusqlite::params;
use tempfile::TempDir;

fn sample_workflow(id: &str, name: &str) -> WorkflowDefinition {
    let now = Utc::now();
    WorkflowDefinition {
        id: id.to_string(),
        name: name.to_string(),
        description: String::new(),
        enabled: true,
        webhook_token: String::new(),
        nodes: Vec::new(),
        edges: Vec::new(),
        created_at: now,
        updated_at: now,
        last_run_at: None,
        last_status: String::new(),
    }
}

fn sample_run(
    id: &str,
    workflow_id: &str,
    status: &str,
    started_at: DateTime<Utc>,
) -> WorkflowRunRecord {
    WorkflowRunRecord {
        id: id.to_string(),
        workflow_id: workflow_id.to_string(),
        workflow_name: format!("WF {}", workflow_id),
        trigger_source: "manual".to_string(),
        status: status.to_string(),
        started_at,
        duration_ms: 42,
        node_runs: Vec::new(),
        summary: String::new(),
    }
}

fn sample_node_run(node_id: &str, status: &str) -> WorkflowNodeRun {
    WorkflowNodeRun {
        node_id: node_id.to_string(),
        label: node_id.to_string(),
        kind: "sync".to_string(),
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
fn test_workflow_crud_cascade_delete_and_malformed_json_resilience() {
    let tmp = TempDir::new().unwrap();
    let db = Database::open(&tmp.path().join("wf_crud.db")).unwrap();
    let bdb = db.blocking();

    let wf1 = sample_workflow("wf-1", "First");
    let wf2 = sample_workflow("wf-2", "Second");
    bdb.upsert_workflow(&wf1).unwrap();
    bdb.upsert_workflow(&wf2).unwrap();

    // Inject malformed workflow and run rows to verify read paths skip corrupt rows.
    {
        let conn = bdb.lock_writer();
        conn.execute(
            "INSERT INTO workflows (id, json) VALUES (?1, ?2)",
            params!["wf-bad", "{not-valid-json"],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO workflow_runs (id, workflow_id, created_at, json) VALUES (?1, ?2, ?3, ?4)",
            params!["run-bad", "wf-1", Utc::now().to_rfc3339(), "{corrupt"],
        )
        .unwrap();
    }

    let listed = bdb.list_workflows().unwrap();
    let ids: Vec<&str> = listed.iter().map(|w| w.id.as_str()).collect();
    assert_eq!(ids, vec!["wf-1", "wf-2"]);
    assert_eq!(bdb.get_workflow("wf-1").unwrap().unwrap().name, "First");
    assert!(bdb.get_workflow("wf-bad").unwrap().is_none());
    assert!(bdb.get_workflow("wf-missing").unwrap().is_none());

    let t0 = Utc::now();
    bdb.append_workflow_run(&sample_run("run-1", "wf-1", "success", t0))
        .unwrap();
    bdb.append_workflow_run(&sample_run("run-2", "wf-2", "success", t0))
        .unwrap();

    let wf1_runs = bdb.list_workflow_runs("wf-1", 10).unwrap();
    assert_eq!(wf1_runs.len(), 1);
    assert_eq!(wf1_runs[0].id, "run-1");
    assert!(bdb.list_workflow_runs("wf-1", 0).unwrap().is_empty());

    // Deleting wf-1 removes its runs while leaving wf-2 and its runs intact.
    bdb.delete_workflow("wf-1").unwrap();
    assert!(bdb.get_workflow("wf-1").unwrap().is_none());
    assert!(bdb.list_workflow_runs("wf-1", 10).unwrap().is_empty());
    assert!(bdb.get_workflow("wf-2").unwrap().is_some());
    assert_eq!(bdb.list_workflow_runs("wf-2", 10).unwrap().len(), 1);

    // Deleting a single run removes only that run and is idempotent on missing IDs.
    bdb.delete_workflow_run("run-2").unwrap();
    bdb.delete_workflow_run("run-nonexistent").unwrap();
    assert!(bdb.list_workflow_runs("wf-2", 10).unwrap().is_empty());
}

#[test]
fn test_workflow_checkpoint_finalize_atomic_update_and_retention_cap() {
    let tmp = TempDir::new().unwrap();
    let db = Database::open(&tmp.path().join("wf_lifecycle.db")).unwrap();
    let bdb = db.blocking();

    let base = DateTime::parse_from_rfc3339("2026-06-01T00:00:00Z")
        .unwrap()
        .with_timezone(&Utc);

    // Checkpointing against a missing parent workflow must return false without inserting.
    let orphan = sample_run("run-orphan", "wf-missing", "running", base);
    assert!(!bdb.checkpoint_workflow_run(&orphan, false).unwrap());
    assert!(bdb.list_workflow_runs("wf-missing", 10).unwrap().is_empty());

    // Finalizing against a missing parent cleans up any pre-existing orphan run and returns false.
    bdb.append_workflow_run(&orphan).unwrap();
    assert_eq!(bdb.list_workflow_runs("wf-missing", 10).unwrap().len(), 1);
    assert!(!bdb.finalize_workflow_run(&orphan, base, "failed").unwrap());
    assert!(bdb.list_workflow_runs("wf-missing", 10).unwrap().is_empty());

    // Atomic update returns None for missing workflow and Err for corrupt JSON.
    assert!(bdb
        .update_workflow_atomic("wf-missing", |w| w)
        .unwrap()
        .is_none());
    {
        let conn = bdb.lock_writer();
        conn.execute(
            "INSERT INTO workflows (id, json) VALUES (?1, ?2)",
            params!["wf-corrupt", "{bad-json"],
        )
        .unwrap();
    }
    assert!(bdb.update_workflow_atomic("wf-corrupt", |w| w).is_err());
    assert!(bdb
        .finalize_workflow_run(
            &sample_run("run-corrupt", "wf-corrupt", "success", base),
            base,
            "success",
        )
        .is_err());

    // Seed valid workflow and verify atomic update + 300-row retention cap.
    bdb.upsert_workflow(&sample_workflow("wf-cap", "Cap Workflow"))
        .unwrap();
    let updated = bdb
        .update_workflow_atomic("wf-cap", |mut wf| {
            wf.name = "Renamed Workflow".to_string();
            wf.enabled = false;
            wf
        })
        .unwrap()
        .expect("workflow should exist");
    assert_eq!(updated.name, "Renamed Workflow");
    assert!(!updated.enabled);

    // Insert 305 runs with prune_history = false to confirm unpruned accumulation.
    for i in 0..305 {
        let run = sample_run(
            &format!("run-{:03}", i),
            "wf-cap",
            "success",
            base + Duration::seconds(i),
        );
        assert!(bdb.checkpoint_workflow_run(&run, false).unwrap());
    }
    assert_eq!(bdb.list_workflow_runs("wf-cap", 400).unwrap().len(), 305);

    // Checkpointing with prune_history = true enforces the 300-row cap, keeping newest.
    let run_305 = sample_run(
        "run-305",
        "wf-cap",
        "running",
        base + Duration::seconds(305),
    );
    assert!(bdb.checkpoint_workflow_run(&run_305, true).unwrap());
    let kept = bdb.list_workflow_runs("wf-cap", 400).unwrap();
    assert_eq!(kept.len(), 300);
    assert_eq!(kept[0].id, "run-305");
    assert_eq!(kept[299].id, "run-006");

    // Finalizing atomically updates run record and workflow status/timestamp.
    let finished_at = base + Duration::seconds(400);
    let mut final_run = run_305;
    final_run.status = "success".to_string();
    assert!(bdb
        .finalize_workflow_run(&final_run, finished_at, "success: ok")
        .unwrap());
    let wf_after = bdb.get_workflow("wf-cap").unwrap().unwrap();
    assert_eq!(wf_after.last_run_at, Some(finished_at));
    assert_eq!(wf_after.last_status, "success: ok");
}

#[test]
fn test_count_recent_failed_workflows_filters_status_window_and_clamps_hours() {
    let tmp = TempDir::new().unwrap();
    let db = Database::open(&tmp.path().join("wf_failed_counts.db")).unwrap();
    let bdb = db.blocking();

    let now = Utc::now();
    bdb.append_workflow_run(&sample_run(
        "r-failed-recent",
        "wf-1",
        "failed",
        now - Duration::minutes(20),
    ))
    .unwrap();
    bdb.append_workflow_run(&sample_run(
        "r-partial-recent",
        "wf-1",
        "partial",
        now - Duration::minutes(40),
    ))
    .unwrap();
    bdb.append_workflow_run(&sample_run(
        "r-success-recent",
        "wf-1",
        "success",
        now - Duration::minutes(10),
    ))
    .unwrap();
    bdb.append_workflow_run(&sample_run(
        "r-failed-2h",
        "wf-1",
        "failed",
        now - Duration::hours(2),
    ))
    .unwrap();
    {
        let conn = bdb.lock_writer();
        conn.execute(
            "INSERT INTO workflow_runs (id, workflow_id, created_at, json) VALUES (?1, ?2, ?3, ?4)",
            params!["r-malformed", "wf-1", now.to_rfc3339(), "{bad-json"],
        )
        .unwrap();
    }

    // hours <= 0 is clamped to 1 hour, capturing only the two recent failed/partial runs.
    assert_eq!(bdb.count_recent_failed_workflows(0).unwrap(), 2);
    assert_eq!(bdb.count_recent_failed_workflows(-5).unwrap(), 2);
    // Expanding the window to 4 hours includes the 2h-old failed run as well.
    assert_eq!(bdb.count_recent_failed_workflows(4).unwrap(), 3);
}

#[test]
fn test_recover_interrupted_workflow_runs_handles_latest_stale_orphan_and_corrupt() {
    let tmp = TempDir::new().unwrap();
    let db = Database::open(&tmp.path().join("wf_recovery.db")).unwrap();
    let bdb = db.blocking();

    let base = DateTime::parse_from_rfc3339("2026-06-10T10:00:00Z")
        .unwrap()
        .with_timezone(&Utc);

    // wf-latest has an interrupted run as its newest run and an older last_run_at.
    let mut wf_latest = sample_workflow("wf-latest", "Latest");
    wf_latest.last_run_at = Some(base - Duration::minutes(5));
    bdb.upsert_workflow(&wf_latest).unwrap();

    let mut running_latest = sample_run("run-latest", "wf-latest", "running", base);
    running_latest.node_runs = vec![
        sample_node_run("n1", "success"),
        sample_node_run("n2", "failed"),
        sample_node_run("n3", "skipped"),
    ];
    bdb.append_workflow_run(&running_latest).unwrap();

    // wf-newer-ts already has a newer last_run_at than the interrupted run.
    let mut wf_newer_ts = sample_workflow("wf-newer-ts", "NewerTS");
    let future_ts = base + Duration::hours(1);
    wf_newer_ts.last_run_at = Some(future_ts);
    bdb.upsert_workflow(&wf_newer_ts).unwrap();
    bdb.append_workflow_run(&sample_run("run-newer-ts", "wf-newer-ts", "running", base))
        .unwrap();

    // wf-superseded has an older running run followed by a newer completed run.
    let mut wf_superseded = sample_workflow("wf-superseded", "Superseded");
    wf_superseded.last_status = "success".to_string();
    bdb.upsert_workflow(&wf_superseded).unwrap();
    bdb.append_workflow_run(&sample_run(
        "run-old-running",
        "wf-superseded",
        "running",
        base,
    ))
    .unwrap();
    bdb.append_workflow_run(&sample_run(
        "run-newer-done",
        "wf-superseded",
        "success",
        base + Duration::minutes(1),
    ))
    .unwrap();

    // Orphan running run (parent workflow deleted) + corrupt workflow JSON + corrupt run JSON.
    bdb.append_workflow_run(&sample_run("run-orphan", "wf-deleted", "running", base))
        .unwrap();
    {
        let conn = bdb.lock_writer();
        conn.execute(
            "INSERT INTO workflows (id, json) VALUES (?1, ?2)",
            params!["wf-corrupt", "{bad-wf"],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO workflow_runs (id, workflow_id, created_at, json) VALUES (?1, ?2, ?3, ?4)",
            params![
                "run-bad-json",
                "wf-latest",
                (base - Duration::seconds(10)).to_rfc3339(),
                "{bad-run"
            ],
        )
        .unwrap();
    }
    bdb.append_workflow_run(&sample_run("run-corrupt-wf", "wf-corrupt", "running", base))
        .unwrap();

    let report = bdb.recover_interrupted_workflow_runs().unwrap();
    assert_eq!(
        report,
        WorkflowRecoveryReport {
            interrupted_runs: 5,
            updated_workflows: 2,
        }
    );

    let recovered_latest = bdb.list_workflow_runs("wf-latest", 10).unwrap();
    assert_eq!(recovered_latest.len(), 1);
    assert_eq!(recovered_latest[0].status, "interrupted");
    assert!(recovered_latest[0]
        .summary
        .contains("成功 1 / 失败 1 / 跳过 1"));

    let wf_latest_after = bdb.get_workflow("wf-latest").unwrap().unwrap();
    assert_eq!(wf_latest_after.last_run_at, Some(base));
    assert!(wf_latest_after.last_status.starts_with("interrupted: "));

    // Newer last_run_at must not regress.
    let wf_newer_after = bdb.get_workflow("wf-newer-ts").unwrap().unwrap();
    assert_eq!(wf_newer_after.last_run_at, Some(future_ts));
    assert!(wf_newer_after.last_status.starts_with("interrupted: "));

    // Superseded workflow keeps its newer success status untouched.
    let wf_sup_after = bdb.get_workflow("wf-superseded").unwrap().unwrap();
    assert_eq!(wf_sup_after.last_status, "success");

    // Re-running recovery is idempotent once no running rows remain.
    assert_eq!(
        bdb.recover_interrupted_workflow_runs().unwrap(),
        WorkflowRecoveryReport::default()
    );
}

#[tokio::test]
async fn test_workflow_async_api_roundtrip() {
    let tmp = TempDir::new().unwrap();
    let db = Database::open(&tmp.path().join("wf_async.db")).unwrap();

    let wf = sample_workflow("wf-async", "Async WF");
    db.upsert_workflow(&wf).await.unwrap();
    assert_eq!(db.list_workflows().await.unwrap().len(), 1);
    assert_eq!(
        db.get_workflow("wf-async").await.unwrap().unwrap().name,
        "Async WF"
    );

    let now = Utc::now();
    let run = sample_run("run-async", "wf-async", "running", now);
    assert!(db.checkpoint_workflow_run(&run, true).await.unwrap());
    assert_eq!(db.list_workflow_runs("wf-async", 5).await.unwrap().len(), 1);

    let recovered = db.recover_interrupted_workflow_runs().await.unwrap();
    assert_eq!(recovered.interrupted_runs, 1);
    assert_eq!(recovered.updated_workflows, 1);

    let renamed = db
        .update_workflow_atomic("wf-async", |mut w| {
            w.name = "Async Renamed".to_string();
            w
        })
        .await
        .unwrap()
        .unwrap();
    assert_eq!(renamed.name, "Async Renamed");

    let mut done_run = run;
    done_run.status = "success".to_string();
    assert!(db
        .finalize_workflow_run(&done_run, now, "success")
        .await
        .unwrap());
    db.delete_workflow_run("run-async").await.unwrap();
    assert!(db
        .list_workflow_runs("wf-async", 5)
        .await
        .unwrap()
        .is_empty());

    db.delete_workflow("wf-async").await.unwrap();
    assert!(db.get_workflow("wf-async").await.unwrap().is_none());
}

#[test]
fn test_workflow_limit_bounds_tie_breaking_hours_clamping_and_mismatched_recovery() {
    let tmp = TempDir::new().unwrap();
    let db = Database::open(&tmp.path().join("wf_bounds.db")).unwrap();
    let bdb = db.blocking();

    bdb.upsert_workflow(&sample_workflow("wf-tie", "Tie WF"))
        .unwrap();
    let same_ts = DateTime::parse_from_rfc3339("2026-06-15T12:00:00Z")
        .unwrap()
        .with_timezone(&Utc);
    bdb.append_workflow_run(&sample_run("run-first", "wf-tie", "failed", same_ts))
        .unwrap();
    bdb.append_workflow_run(&sample_run("run-second", "wf-tie", "failed", same_ts))
        .unwrap();

    // Equal timestamps break ties deterministically by rowid DESC, and usize::MAX does not wrap to -1.
    let runs = bdb.list_workflow_runs("wf-tie", usize::MAX).unwrap();
    assert_eq!(runs.len(), 2);
    assert_eq!(runs[0].id, "run-second");
    assert_eq!(runs[1].id, "run-first");

    // Extreme hours value clamps safely without overflowing chrono::Duration.
    assert!(bdb.count_recent_failed_workflows(i64::MAX).unwrap() <= 2);

    // Recovery updates the row by SQL primary key and normalizes mismatched JSON workflow_id.
    let mut mismatched = sample_run("wrong-json-id", "wrong-wf-id", "running", Utc::now());
    mismatched.node_runs = vec![sample_node_run("n1", "success")];
    {
        let conn = bdb.lock_writer();
        conn.execute(
            "INSERT INTO workflow_runs (id, workflow_id, created_at, json) VALUES (?1, ?2, ?3, ?4)",
            params![
                "sql-run-id",
                "wf-tie",
                Utc::now().to_rfc3339(),
                serde_json::to_string(&mismatched).unwrap()
            ],
        )
        .unwrap();
    }
    let report = bdb.recover_interrupted_workflow_runs().unwrap();
    assert_eq!(report.interrupted_runs, 1);
    assert_eq!(report.updated_workflows, 1);
    let latest = bdb.list_workflow_runs("wf-tie", 1).unwrap();
    assert_eq!(latest[0].id, "sql-run-id");
    assert_eq!(latest[0].workflow_id, "wf-tie");
    assert_eq!(latest[0].status, "interrupted");
}
