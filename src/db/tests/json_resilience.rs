use super::super::Database;
use crate::models::*;
use chrono::Utc;
use parking_lot::Mutex;
use rusqlite::params;
use std::collections::HashSet;
use std::io;
use std::sync::Arc;
use tempfile::TempDir;
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::EnvFilter;

#[derive(Clone, Default)]
struct CaptureBuf(Arc<Mutex<Vec<u8>>>);

impl io::Write for CaptureBuf {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0.lock().extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl<'a> tracing_subscriber::fmt::MakeWriter<'a> for CaptureBuf {
    type Writer = CaptureBuf;

    fn make_writer(&'a self) -> Self::Writer {
        self.clone()
    }
}

fn parse_table_counter(scrape: &str, table: &str) -> u64 {
    let prefix = format!(
        "strmflow_db_json_deserialize_errors_total{{table=\"{}\"}} ",
        table
    );
    for line in scrape.lines() {
        if let Some(rest) = line.strip_prefix(&prefix) {
            if let Ok(val) = rest.trim().parse::<f64>() {
                return val as u64;
            }
        }
    }
    0
}

fn sample_account(id: &str) -> GoogleAccount {
    GoogleAccount {
        id: id.into(),
        name: format!("Account {}", id),
        email: format!("{}@example.com", id),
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
    }
}

fn sample_task(id: &str, enabled: bool) -> SyncTask {
    SyncTask {
        id: id.into(),
        name: format!("Task {}", id),
        enabled,
        drive_id: "drv-1".into(),
        cloud_monitor_path: "/Media".into(),
        cloud_monitor_folder_id: "drv-1".into(),
        strm_output_dir: "/tmp/strm".into(),
        ..Default::default()
    }
}

fn sample_approval(id: &str) -> PendingApprovalBatch {
    PendingApprovalBatch {
        id: id.into(),
        task_id: "task-valid".into(),
        task_name: "Task valid".into(),
        created_at: Utc::now(),
        reason: "delete guard".into(),
        delete_strm_paths: vec!["/tmp/a.strm".into()],
        delete_folder_paths: vec![],
        ..Default::default()
    }
}

#[test]
fn test_corrupt_json_rows_across_all_seven_tables_log_warn_and_increment_metrics() {
    let handle = crate::metrics::install_prometheus_recorder().unwrap();
    let tmp = TempDir::new().unwrap();
    let db = Database::open(&tmp.path().join("corrupt_seven_tables.db")).unwrap();
    let bdb = db.blocking();

    bdb.upsert_task(&sample_task("task-ok", true)).unwrap();
    bdb.save_pending_approval(&sample_approval("appr-ok"))
        .unwrap();
    bdb.append_history(&SyncExecutionStats {
        task_id: "task-ok".into(),
        task_name: "Task ok".into(),
        mode: "incremental".into(),
        ..Default::default()
    })
    .unwrap();
    bdb.upsert_account(&sample_account("acc-ok")).unwrap();
    bdb.upsert_pool(&AccountPool {
        id: "pool-ok".into(),
        name: "Pool OK".into(),
        description: String::new(),
        account_ids: vec!["acc-ok".into()],
        strategy: PoolScheduleStrategy::LeastInflight,
        max_concurrency: 4,
        cooldown_base_secs: 15,
        created_at: Utc::now(),
    })
    .unwrap();
    bdb.upsert_workflow(&WorkflowDefinition {
        id: "wf-ok".into(),
        name: "WF OK".into(),
        description: String::new(),
        enabled: true,
        webhook_token: String::new(),
        nodes: vec![],
        edges: vec![],
        created_at: Utc::now(),
        updated_at: Utc::now(),
        last_run_at: None,
        last_status: String::new(),
    })
    .unwrap();
    bdb.append_workflow_run(&WorkflowRunRecord {
        id: "wfrun-ok".into(),
        workflow_id: "wf-ok".into(),
        workflow_name: "WF OK".into(),
        trigger_source: "manual".into(),
        status: "success".into(),
        started_at: Utc::now(),
        duration_ms: 10,
        node_runs: vec![],
        summary: "ok".into(),
    })
    .unwrap();

    // Insert one corrupt row into each of the seven JSON-backed tables, including
    // synthetic secret tokens in gd_accounts to confirm warning logs never leak them.
    let secret_refresh = "secret-refresh-token-do-not-leak";
    let secret_key = "-----BEGIN PRIVATE KEY-----DO_NOT_LEAK-----END PRIVATE KEY-----";
    let corrupt_account_json = format!(
        r#"{{"id":"acc-bad","refresh_token":"{}","sa_private_key":"{}","created_at":not_json"#,
        secret_refresh, secret_key
    );
    {
        let conn = bdb.lock_writer();
        conn.execute(
            "INSERT INTO sync_tasks (id, json) VALUES (?1, ?2)",
            params!["task-bad", "{corrupt-task"],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO pending_approvals (id, json) VALUES (?1, ?2)",
            params!["appr-bad", "{corrupt-approval"],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO sync_history (created_at, task_id, json) VALUES (?1, ?2, ?3)",
            params![Utc::now().to_rfc3339(), "task-ok", "{corrupt-history"],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO gd_accounts (id, json) VALUES (?1, ?2)",
            params!["acc-bad", corrupt_account_json],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO gd_account_pools (id, json) VALUES (?1, ?2)",
            params!["pool-bad", "{corrupt-pool"],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO workflows (id, json) VALUES (?1, ?2)",
            params!["wf-bad", "{corrupt-workflow"],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO workflow_runs (id, workflow_id, created_at, json) VALUES (?1, ?2, ?3, ?4)",
            params![
                "wfrun-bad",
                "wf-ok",
                Utc::now().to_rfc3339(),
                "{corrupt-wfrun"
            ],
        )
        .unwrap();
    }

    let tables = [
        "sync_tasks",
        "pending_approvals",
        "sync_history",
        "gd_accounts",
        "gd_account_pools",
        "workflows",
        "workflow_runs",
    ];
    let before_scrape = handle.render();
    let before_counts: Vec<u64> = tables
        .iter()
        .map(|t| parse_table_counter(&before_scrape, t))
        .collect();

    let buf = CaptureBuf::default();
    let subscriber = tracing_subscriber::registry()
        .with(EnvFilter::new("warn"))
        .with(
            tracing_subscriber::fmt::layer()
                .json()
                .with_writer(buf.clone()),
        );
    let _guard = tracing::subscriber::set_default(subscriber);

    assert_eq!(bdb.list_tasks().unwrap().len(), 1);
    assert_eq!(bdb.list_pending_approvals().unwrap().len(), 1);
    assert_eq!(bdb.list_history(10).unwrap().len(), 1);
    assert_eq!(bdb.list_accounts().unwrap().len(), 1);
    assert_eq!(bdb.list_pools().unwrap().len(), 1);
    assert_eq!(bdb.list_workflows().unwrap().len(), 1);
    assert_eq!(bdb.list_workflow_runs("wf-ok", 10).unwrap().len(), 1);

    let after_scrape = handle.render();
    for (idx, table) in tables.iter().enumerate() {
        let after = parse_table_counter(&after_scrape, table);
        assert!(
            after > before_counts[idx],
            "expected strmflow_db_json_deserialize_errors_total{{table=\"{}\"}} to increment (before={}, after={})",
            table,
            before_counts[idx],
            after
        );
    }

    let raw_logs = String::from_utf8(buf.0.lock().clone()).unwrap();
    assert!(
        !raw_logs.contains(secret_refresh),
        "warning logs must never leak refresh_token"
    );
    assert!(
        !raw_logs.contains(secret_key),
        "warning logs must never leak sa_private_key"
    );

    let entries: Vec<serde_json::Value> = raw_logs
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| serde_json::from_str(l).expect("valid JSON log line"))
        .collect();
    for table in tables {
        let matched = entries.iter().any(|e| {
            e["level"] == "WARN"
                && e["fields"]["table"] == table
                && e["fields"]["row_id"]
                    .as_str()
                    .is_some_and(|s| !s.is_empty())
                && e["fields"]["error"].as_str().is_some_and(|s| !s.is_empty())
        });
        assert!(
            matched,
            "expected structured WARN log for table '{}', got logs:\n{}",
            table, raw_logs
        );
    }
}

#[test]
fn test_take_pending_approval_rejects_corrupt_json_without_deleting_row() {
    let handle = crate::metrics::install_prometheus_recorder().unwrap();
    let tmp = TempDir::new().unwrap();
    let db = Database::open(&tmp.path().join("safe_take_approval.db")).unwrap();
    let bdb = db.blocking();

    bdb.save_pending_approval(&sample_approval("appr-valid"))
        .unwrap();
    {
        let conn = bdb.lock_writer();
        conn.execute(
            "INSERT INTO pending_approvals (id, json) VALUES (?1, ?2)",
            params!["appr-corrupt", "{not-valid-approval-json"],
        )
        .unwrap();
    }

    let before = parse_table_counter(&handle.render(), "pending_approvals");
    let err = bdb
        .take_pending_approval("appr-corrupt")
        .expect_err("corrupt pending approval must return an error instead of deleting");
    assert!(
        err.to_string().contains("appr-corrupt"),
        "error should reference row id: {}",
        err
    );
    let after = parse_table_counter(&handle.render(), "pending_approvals");
    assert!(after > before, "metric should increment on corrupt take");

    // Corrupt row must remain untouched in SQLite so no data is destroyed.
    let still_exists: i64 = {
        let conn = bdb.lock_writer();
        conn.query_row(
            "SELECT COUNT(*) FROM pending_approvals WHERE id = ?1",
            params!["appr-corrupt"],
            |r| r.get(0),
        )
        .unwrap()
    };
    assert_eq!(
        still_exists, 1,
        "corrupt row must remain in pending_approvals"
    );

    // Valid row can still be taken and removed normally.
    let taken = bdb
        .take_pending_approval("appr-valid")
        .unwrap()
        .expect("valid approval should be returned");
    assert_eq!(taken.id, "appr-valid");
    assert!(bdb.take_pending_approval("appr-valid").unwrap().is_none());
}

#[test]
fn test_cleanup_delete_accounts_tx_preserves_unparsed_account_pool_links() {
    let tmp = TempDir::new().unwrap();
    let db = Database::open(&tmp.path().join("safe_cleanup_accounts.db")).unwrap();
    let bdb = db.blocking();

    bdb.upsert_account(&sample_account("acc-good")).unwrap();
    bdb.upsert_account(&sample_account("acc-delete")).unwrap();
    {
        let conn = bdb.lock_writer();
        conn.execute(
            "INSERT INTO gd_accounts (id, json) VALUES (?1, ?2)",
            params!["acc-corrupt", "{not-valid-account-json"],
        )
        .unwrap();
    }
    bdb.upsert_pool(&AccountPool {
        id: "pool-1".into(),
        name: "Pool 1".into(),
        description: String::new(),
        account_ids: vec![
            "acc-good".into(),
            "acc-corrupt".into(),
            "acc-delete".into(),
            "acc-truly-dangling".into(),
        ],
        strategy: PoolScheduleStrategy::LeastInflight,
        max_concurrency: 4,
        cooldown_base_secs: 15,
        created_at: Utc::now(),
    })
    .unwrap();

    let targets: HashSet<String> = ["acc-delete".to_string()].into_iter().collect();
    let outcome = bdb
        .cleanup_delete_accounts_tx(&targets, true, true, "pool-1")
        .unwrap();

    assert_eq!(outcome.deleted_accounts, vec!["acc-delete".to_string()]);
    assert_eq!(
        outcome.dangling_pruned, 1,
        "only acc-truly-dangling should be pruned"
    );
    assert!(outcome.skipped_bound.is_empty());

    let pool = bdb.get_pool("pool-1").unwrap().expect("pool should exist");
    assert_eq!(
        pool.account_ids,
        vec!["acc-good".to_string(), "acc-corrupt".to_string()],
        "unparsed account ID must remain linked in gd_account_pools"
    );
}

#[test]
fn test_get_overview_counts_uses_sql_aggregates_without_deserializing_corrupt_rows() {
    let tmp = TempDir::new().unwrap();
    let db = Database::open(&tmp.path().join("overview_unparsed.db")).unwrap();
    let bdb = db.blocking();

    bdb.upsert_account(&sample_account("acc-1")).unwrap();
    bdb.upsert_account(&sample_account("acc-2")).unwrap();
    bdb.upsert_task(&sample_task("task-1", true)).unwrap();
    bdb.upsert_task(&sample_task("task-2", false)).unwrap();
    bdb.save_pending_approval(&sample_approval("appr-1"))
        .unwrap();

    {
        let conn = bdb.lock_writer();
        conn.execute(
            "INSERT INTO gd_accounts (id, json) VALUES (?1, ?2)",
            params!["acc-corrupt", "{bad-account"],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO sync_tasks (id, json) VALUES (?1, ?2)",
            params!["task-corrupt", "{bad-task"],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO pending_approvals (id, json) VALUES (?1, ?2)",
            params!["appr-corrupt", "{bad-approval"],
        )
        .unwrap();
    }

    let buf = CaptureBuf::default();
    let subscriber = tracing_subscriber::registry()
        .with(EnvFilter::new("warn"))
        .with(
            tracing_subscriber::fmt::layer()
                .json()
                .with_writer(buf.clone()),
        );
    let _guard = tracing::subscriber::set_default(subscriber);

    let counts = bdb.get_overview_counts().unwrap();
    let logs = String::from_utf8(buf.0.lock().clone()).unwrap();

    assert_eq!(counts.total_accounts, 3);
    assert_eq!(counts.total_tasks, 3);
    assert_eq!(counts.enabled_tasks, 1);
    assert_eq!(counts.pending_approvals, 2);
    assert!(
        logs.trim().is_empty(),
        "get_overview_counts must use SQLite aggregates without deserializing rows or spamming WARN logs: {logs}"
    );
}

#[test]
fn test_point_lookups_handle_malformed_wrong_type_and_oversized_json_without_leaking_secrets() {
    let handle = crate::metrics::install_prometheus_recorder().unwrap();
    let (_tmp, bdb) = super::open_blocking_test_db("point_lookup_json_resilience.db");

    let oversized_pad = "x".repeat(512 * 1024);
    let oversized_secret = "oversized-secret-token-never-log";
    let oversized_malformed_account = format!(
        r#"{{"id":"acc-huge-bad","refresh_token":"{}","padding":"{}""#,
        oversized_secret, oversized_pad
    );
    let oversized_valid_task = SyncTask {
        name: format!("HugeTask-{}", oversized_pad),
        ..sample_task("task-huge-ok", true)
    };
    bdb.upsert_task(&oversized_valid_task).unwrap();

    {
        let conn = bdb.lock_writer();
        // Wrong JSON root types and truncated/oversized JSON across point-lookup tables.
        conn.execute(
            "INSERT INTO sync_tasks (id, json) VALUES (?1, ?2)",
            params!["task-wrong-type", r#"{"id":12345,"enabled":"not-a-bool"}"#],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO gd_accounts (id, json) VALUES (?1, ?2)",
            params!["acc-huge-bad", oversized_malformed_account],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO gd_account_pools (id, json) VALUES (?1, ?2)",
            params!["pool-null", "null"],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO workflows (id, json) VALUES (?1, ?2)",
            params![
                "wf-wrong-type",
                r#"{"id":"wf-wrong-type","nodes":"not-an-array"}"#
            ],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO pending_approvals (id, json) VALUES (?1, ?2)",
            params!["appr-truncated", r#"{"id":"appr-truncated""#],
        )
        .unwrap();
    }

    let before_scrape = handle.render();
    let task_before = parse_table_counter(&before_scrape, "sync_tasks");
    let acc_before = parse_table_counter(&before_scrape, "gd_accounts");
    let pool_before = parse_table_counter(&before_scrape, "gd_account_pools");
    let wf_before = parse_table_counter(&before_scrape, "workflows");
    let appr_before = parse_table_counter(&before_scrape, "pending_approvals");

    let buf = CaptureBuf::default();
    let subscriber = tracing_subscriber::registry()
        .with(EnvFilter::new("warn"))
        .with(
            tracing_subscriber::fmt::layer()
                .json()
                .with_writer(buf.clone()),
        );
    let _guard = tracing::subscriber::set_default(subscriber);

    // Point lookups return Ok(None) on malformed/wrong-type/oversized bad JSON.
    assert!(bdb.get_task("task-wrong-type").unwrap().is_none());
    assert!(bdb.get_account("acc-huge-bad").unwrap().is_none());
    assert!(bdb.get_pool("pool-null").unwrap().is_none());
    assert!(bdb.get_workflow("wf-wrong-type").unwrap().is_none());
    assert!(bdb
        .get_pending_approval("appr-truncated")
        .unwrap()
        .is_none());

    // Valid oversized JSON row still round-trips cleanly alongside corrupt siblings.
    let loaded_huge = bdb
        .get_task("task-huge-ok")
        .unwrap()
        .expect("valid oversized task JSON must deserialize cleanly");
    assert_eq!(loaded_huge.name.len(), oversized_valid_task.name.len());

    // Strict write path (update_task_run_status) must reject corrupt task without overwriting it.
    let update_err = bdb
        .update_task_run_status("task-wrong-type", Some(Utc::now()), "ok")
        .expect_err("update_task_run_status must reject corrupt task JSON strictly");
    assert!(update_err.to_string().contains("task-wrong-type"));
    let raw_after: String = bdb
        .read_conn()
        .unwrap()
        .query_row(
            "SELECT json FROM sync_tasks WHERE id = 'task-wrong-type'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(raw_after, r#"{"id":12345,"enabled":"not-a-bool"}"#);

    let after_scrape = handle.render();
    assert!(parse_table_counter(&after_scrape, "sync_tasks") > task_before);
    assert!(parse_table_counter(&after_scrape, "gd_accounts") > acc_before);
    assert!(parse_table_counter(&after_scrape, "gd_account_pools") > pool_before);
    assert!(parse_table_counter(&after_scrape, "workflows") > wf_before);
    assert!(parse_table_counter(&after_scrape, "pending_approvals") > appr_before);

    let raw_logs = String::from_utf8(buf.0.lock().clone()).unwrap();
    assert!(
        !raw_logs.contains(oversized_secret),
        "point-lookup warning logs must never leak account secrets"
    );
    assert!(
        raw_logs.len() < 64 * 1024,
        "warning logs must not dump oversized raw JSON payloads (log len = {})",
        raw_logs.len()
    );
}
