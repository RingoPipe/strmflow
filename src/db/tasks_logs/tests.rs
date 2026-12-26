use super::logs::utc_day_bounds;
use super::*;
use crate::db::Database;
use crate::models::*;
use chrono::{DateTime, Utc};
use rusqlite::params;
use tempfile::TempDir;

#[test]
fn test_daily_counters_utc_day_boundaries_and_explain_query_plan() {
    let tmp = TempDir::new().unwrap();
    let db = Database::open(&tmp.path().join("daily_bounds.db")).unwrap();
    let bdb = db.blocking();

    {
        let conn = bdb.lock_writer();
        let history_rows = [
            ("2026-06-14T23:59:59.999999999+00:00", "t1"),
            ("2026-06-14T23:59:59.999Z", "t1"),
            ("2026-06-15T00:00:00+00:00", "t1"),
            ("2026-06-15T00:00:00Z", "t1"),
            ("2026-06-15T00:00:00.000001+00:00", "t1"),
            ("2026-06-15T12:34:56.789Z", "t1"),
            ("2026-06-15T23:59:59.999999+00:00", "t1"),
            ("2026-06-16T00:00:00+00:00", "t1"),
            ("2026-06-16T00:00:00Z", "t1"),
            ("2026-06-16T00:00:00.000001+00:00", "t1"),
        ];
        for (ts, tid) in history_rows {
            conn.execute(
                "INSERT INTO sync_history (created_at, task_id, json) VALUES (?1, ?2, '{}')",
                params![ts, tid],
            )
            .unwrap();
        }

        let activity_rows = [
            ("2026-06-14T23:59:59.999999+00:00", "added"),
            ("2026-06-15T00:00:00+00:00", "added"),
            ("2026-06-15T00:00:00Z", "updated"),
            ("2026-06-15T00:00:00.000001+00:00", "deleted"),
            ("2026-06-15T23:59:59.999999Z", "folder_deleted"),
            ("2026-06-16T00:00:00+00:00", "added"),
            ("2026-06-16T00:00:00Z", "deleted"),
        ];
        for (ts, action) in activity_rows {
            conn.execute(
                "INSERT INTO media_activity (
                    created_at, task_id, task_name, action, media_title
                 ) VALUES (?1, 't1', 'Task', ?2, 'Show')",
                params![ts, action],
            )
            .unwrap();
        }
    }

    let target_now = DateTime::parse_from_rfc3339("2026-06-15T15:00:00Z")
        .unwrap()
        .with_timezone(&Utc);
    let (today_runs, total_runs) = bdb.count_completed_runs_at(target_now).unwrap();
    assert_eq!(
        today_runs, 5,
        "exact 5 sync_history rows fall on 2026-06-15 UTC"
    );
    assert_eq!(total_runs, 10);

    let (added, deleted) = bdb.count_today_media_activities_at(target_now).unwrap();
    assert_eq!(
        added, 2,
        "exact 2 added/updated media_activity rows fall on 2026-06-15 UTC"
    );
    assert_eq!(
        deleted, 2,
        "exact 2 deleted/folder_deleted media_activity rows fall on 2026-06-15 UTC"
    );

    // Verify EXPLAIN QUERY PLAN uses idx_sync_history_created and idx_media_activity_created
    let (day_start, next_day_start) = utc_day_bounds(target_now);
    let conn = bdb.read_conn().unwrap();

    let mut hist_stmt = conn
        .prepare(
            "EXPLAIN QUERY PLAN
             SELECT COUNT(*) FROM sync_history WHERE created_at >= ?1 AND created_at < ?2",
        )
        .unwrap();
    let hist_plan: Vec<String> = hist_stmt
        .query_map(params![&day_start, &next_day_start], |r| {
            r.get::<_, String>(3)
        })
        .unwrap()
        .map(|r| r.unwrap())
        .collect();
    let hist_plan_joined = hist_plan.join(" | ");
    assert!(
        hist_plan_joined.contains("idx_sync_history_created"),
        "count_completed_runs must use idx_sync_history_created; plan was: {}",
        hist_plan_joined
    );

    let mut act_stmt = conn
        .prepare(
            "EXPLAIN QUERY PLAN
             SELECT
                 COALESCE(SUM(CASE WHEN action IN ('added', 'updated') THEN 1 ELSE 0 END), 0),
                 COALESCE(SUM(CASE WHEN action IN ('deleted', 'folder_deleted') THEN 1 ELSE 0 END), 0)
             FROM media_activity
             WHERE created_at >= ?1 AND created_at < ?2",
        )
        .unwrap();
    let act_plan: Vec<String> = act_stmt
        .query_map(params![&day_start, &next_day_start], |r| {
            r.get::<_, String>(3)
        })
        .unwrap()
        .map(|r| r.unwrap())
        .collect();
    let act_plan_joined = act_plan.join(" | ");
    assert!(
        act_plan_joined.contains("idx_media_activity_created"),
        "count_today_media_activities must use idx_media_activity_created; plan was: {}",
        act_plan_joined
    );
}

#[test]
fn test_get_overview_counts_matches_full_list_queries_and_handles_edge_cases() {
    let tmp = TempDir::new().unwrap();
    let db = Database::open(&tmp.path().join("overview_counts.db")).unwrap();
    let bdb = db.blocking();

    // Empty tables must return zeros via COALESCE rather than NULL errors
    assert_eq!(
        bdb.get_overview_counts().unwrap(),
        OverviewCounts::default()
    );

    for idx in 0..3 {
        bdb.upsert_account(&GoogleAccount {
            id: format!("acc-{}", idx),
            name: format!("Account {}", idx),
            email: format!("acc{}@example.com", idx),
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
        })
        .unwrap();
    }

    let mut drv1 = DriveRecord {
        drive_id: "drv-1".into(),
        account_id: "acc-0".into(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        drive_name: "Movies".into(),
        remark: String::new(),
        is_team_drive: true,
        start_page_token: String::new(),
        watch_channel_id: "chan-1".into(),
        watch_resource_id: "res-1".into(),
        watch_expiration: None,
        total_nodes: 120,
        last_full_sync_at: None,
        last_inc_sync_at: None,
        provider_type: Default::default(),
        provider_config_json: "{}".to_string(),
    };
    bdb.upsert_drive(&drv1).unwrap();
    drv1.drive_id = "drv-2".into();
    drv1.drive_name = "Shows".into();
    drv1.watch_channel_id.clear();
    drv1.total_nodes = 85;
    bdb.upsert_drive(&drv1).unwrap();

    let make_task = |id: &str, enabled: bool| SyncTask {
        id: id.into(),
        name: format!("Task {}", id),
        enabled,
        drive_id: "drv-1".into(),
        cloud_monitor_path: "/Movies".into(),
        cloud_monitor_folder_id: "drv-1".into(),
        local_mount_root: String::new(),
        strm_output_dir: "/tmp/strm".into(),
        folder_mappings: vec![],
        mount_check_group_id: String::new(),
        realtime_webhook_enabled: false,
        poll_interval_seconds: 0,
        full_sync_interval_hours: 0,
        num_threads: 0,
        meta_download_cap: 0,
        meta_upload_streams: 0,
        meta_upload_cap: 0,
        strm_mode: StrmMode::Cloud,
        cloud_link_type: CloudLinkType::Custom,
        cloud_base_url: "https://example.com".into(),
        cloud_url_suffix: String::new(),
        strm_strip_prefix: String::new(),
        strm_exts: ".mkv".into(),
        min_video_size_mb: 0,
        exclude_keywords: String::new(),
        skip_bdmv_fragments: true,
        force_overwrite_strm: false,
        download_missing_meta: false,
        meta_download_source: MetaDownloadSource::DriveApi,
        meta_exts: ".nfo".into(),
        max_meta_size_mb: 100,
        oversized_meta_approval_enabled: true,
        conflict_policy: MetaConflictPolicy::KeepLocal,
        local_only_policy: MetaLocalOnlyPolicy::KeepLocal,
        upload_meta_whitelist: String::new(),
        enable_paired_orphan_gc: true,
        protect_subtitles_on_delete: false,
        clean_empty_folders: true,
        direct_folder_delete_fastpath: true,
        circuit_breaker_enabled: true,
        max_delete_count: 200,
        max_delete_ratio: 0.15,
        last_run_at: None,
        last_status: String::new(),
    };

    bdb.upsert_task(&make_task("task-enabled", true)).unwrap();
    bdb.upsert_task(&make_task("task-disabled", false)).unwrap();

    // Insert a legacy task JSON row omitting `enabled`, which defaults to true
    let mut legacy_val = serde_json::to_value(make_task("task-legacy-default", true)).unwrap();
    legacy_val.as_object_mut().unwrap().remove("enabled");
    {
        let conn = bdb.lock_writer();
        conn.execute(
            "INSERT INTO sync_tasks (id, json) VALUES (?1, ?2)",
            params!["task-legacy-default", legacy_val.to_string()],
        )
        .unwrap();
    }

    bdb.save_pending_approval(&PendingApprovalBatch {
        id: "appr-1".into(),
        kind: ApprovalBatchKind::DeleteCircuitBreaker,
        task_id: "task-enabled".into(),
        task_name: "Task task-enabled".into(),
        created_at: Utc::now(),
        reason: "delete threshold".into(),
        breaker_meta: None,
        delete_strm_paths: vec!["/tmp/a.strm".into()],
        delete_folder_paths: vec![],
        delete_meta_paths: vec![],
        oversized_meta_items: Vec::new(),
        media_migration_items: Vec::new(),
    })
    .unwrap();

    bdb.append_history(&SyncExecutionStats {
        task_id: "task-enabled".into(),
        task_name: "Task task-enabled".into(),
        mode: "incremental".into(),
        ..Default::default()
    })
    .unwrap();

    let counts = bdb.get_overview_counts().unwrap();
    let accounts = bdb.list_accounts().unwrap();
    let drives = bdb.list_drives().unwrap();
    let tasks = bdb.list_tasks().unwrap();
    let approvals = bdb.list_pending_approvals().unwrap();
    let (today_runs, total_runs) = bdb.count_completed_runs().unwrap();

    assert_eq!(counts.total_accounts, accounts.len());
    assert_eq!(counts.total_drives, drives.len());
    assert_eq!(
        counts.total_indexed_nodes,
        drives.iter().map(|d| d.total_nodes).sum::<i64>()
    );
    assert_eq!(
        counts.active_watches,
        drives
            .iter()
            .filter(|d| !d.watch_channel_id.is_empty())
            .count()
    );
    assert_eq!(counts.total_tasks, tasks.len());
    assert_eq!(
        counts.enabled_tasks,
        tasks.iter().filter(|t| t.enabled).count()
    );
    assert_eq!(counts.pending_approvals, approvals.len());
    assert_eq!(counts.today_completed_tasks, today_runs);
    assert_eq!(counts.history_completed_tasks, total_runs);

    // Malformed JSON in sync_tasks must not trigger a SQLite json_extract error
    {
        let conn = bdb.lock_writer();
        conn.execute(
            "INSERT INTO sync_tasks (id, json) VALUES (?1, ?2)",
            params!["task-malformed", "{not-valid-json"],
        )
        .unwrap();
    }
    let counts_with_malformed = bdb.get_overview_counts().unwrap();
    assert_eq!(counts_with_malformed.total_tasks, 4);
    assert_eq!(counts_with_malformed.enabled_tasks, 2);
}

#[test]
fn test_update_task_run_status_preserves_concurrent_edits_and_never_resurrects_deleted() {
    let tmp = TempDir::new().unwrap();
    let db = Database::open(&tmp.path().join("task_status.db")).unwrap();
    let bdb = db.blocking();

    let mut task = SyncTask {
        id: "task-scoped-1".into(),
        name: "Initial Name".into(),
        enabled: true,
        drive_id: "drv-1".into(),
        cloud_monitor_path: "/Movies".into(),
        cloud_monitor_folder_id: "drv-1".into(),
        local_mount_root: String::new(),
        strm_output_dir: "/tmp/strm".into(),
        folder_mappings: vec![],
        mount_check_group_id: String::new(),
        realtime_webhook_enabled: false,
        poll_interval_seconds: 300,
        full_sync_interval_hours: 24,
        num_threads: 4,
        meta_download_cap: 4,
        meta_upload_streams: 2,
        meta_upload_cap: 2,
        strm_mode: StrmMode::Cloud,
        cloud_link_type: CloudLinkType::Custom,
        cloud_base_url: "https://example.com".into(),
        cloud_url_suffix: String::new(),
        strm_strip_prefix: String::new(),
        strm_exts: ".mkv".into(),
        min_video_size_mb: 0,
        exclude_keywords: String::new(),
        skip_bdmv_fragments: true,
        force_overwrite_strm: false,
        download_missing_meta: false,
        meta_download_source: MetaDownloadSource::DriveApi,
        meta_exts: ".nfo".into(),
        max_meta_size_mb: 100,
        oversized_meta_approval_enabled: true,
        conflict_policy: MetaConflictPolicy::KeepLocal,
        local_only_policy: MetaLocalOnlyPolicy::KeepLocal,
        upload_meta_whitelist: String::new(),
        enable_paired_orphan_gc: true,
        protect_subtitles_on_delete: false,
        clean_empty_folders: true,
        direct_folder_delete_fastpath: true,
        circuit_breaker_enabled: true,
        max_delete_count: 200,
        max_delete_ratio: 0.15,
        last_run_at: None,
        last_status: String::new(),
    };
    bdb.upsert_task(&task).unwrap();

    // Simulate a concurrent user edit modifying task name and output directory
    task.name = "User Edited Name".into();
    task.strm_output_dir = "/tmp/strm-edited".into();
    bdb.upsert_task(&task).unwrap();

    let run_at = Utc::now();
    let updated = bdb
        .update_task_run_status("task-scoped-1", Some(run_at), "FullSync: +2 / -0 STRM")
        .unwrap();
    assert!(updated);

    let live = bdb.get_task("task-scoped-1").unwrap().unwrap();
    assert_eq!(live.name, "User Edited Name");
    assert_eq!(live.strm_output_dir, "/tmp/strm-edited");
    assert_eq!(live.last_run_at, Some(run_at));
    assert_eq!(live.last_status, "FullSync: +2 / -0 STRM");

    // Deleting the task before a sync commits must not resurrect it
    bdb.delete_task("task-scoped-1").unwrap();
    let updated_missing = bdb
        .update_task_run_status("task-scoped-1", Some(Utc::now()), "Incremental: +1 STRM")
        .unwrap();
    assert!(!updated_missing);
    assert!(bdb.get_task("task-scoped-1").unwrap().is_none());
}

#[test]
fn test_task_delete_events_ledger_prune_index_plan_and_delete_task_cleanup() {
    let tmp = TempDir::new().unwrap();
    let db = Database::open(&tmp.path().join("delete_ledger.db")).unwrap();
    let bdb = db.blocking();
    let window_secs = 15 * 60;
    let t0 = 1_700_000_000i64;

    bdb.record_task_delete_event_at("task-a", 0, t0, window_secs)
        .unwrap();
    assert_eq!(
        bdb.sum_recent_task_deletes_at("task-a", t0, window_secs)
            .unwrap(),
        0
    );

    bdb.record_task_delete_event_at("task-a", 6, t0, window_secs)
        .unwrap();
    bdb.record_task_delete_event_at("task-b", 4, t0, window_secs)
        .unwrap();
    let t1 = t0 + 600;
    bdb.record_task_delete_event_at("task-a", 5, t1, window_secs)
        .unwrap();
    assert_eq!(
        bdb.sum_recent_task_deletes_at("task-a", t1, window_secs)
            .unwrap(),
        11
    );
    assert_eq!(
        bdb.sum_recent_task_deletes_at("task-b", t1, window_secs)
            .unwrap(),
        4
    );

    // Verify EXPLAIN QUERY PLAN uses idx_task_delete_events_task_recorded
    {
        let conn = bdb.read_conn().unwrap();
        let mut stmt = conn
            .prepare(
                "EXPLAIN QUERY PLAN
                 SELECT COALESCE(SUM(net_deletes), 0)
                 FROM task_delete_events
                 WHERE task_id = ?1 AND recorded_at > ?2",
            )
            .unwrap();
        let plan: Vec<String> = stmt
            .query_map(params!["task-a", t1 - window_secs], |r| {
                r.get::<_, String>(3)
            })
            .unwrap()
            .map(|r| r.unwrap())
            .collect();
        let joined = plan.join(" | ");
        assert!(
            joined.contains("idx_task_delete_events_task_recorded"),
            "delete ledger sum must use idx_task_delete_events_task_recorded; plan: {}",
            joined
        );
    }

    // At t0 + window_secs, the t0 entry expires while t1 remains active
    let t2 = t0 + window_secs;
    assert_eq!(
        bdb.sum_recent_task_deletes_at("task-a", t2, window_secs)
            .unwrap(),
        5
    );
    assert_eq!(
        bdb.sum_recent_task_deletes_at("task-b", t2, window_secs)
            .unwrap(),
        0
    );

    // Deleting a task removes its task_delete_events rows
    bdb.delete_task("task-a").unwrap();
    assert_eq!(
        bdb.sum_recent_task_deletes_at("task-a", t2, window_secs)
            .unwrap(),
        0
    );
}

#[test]
fn test_count_pending_approvals_by_kind_and_legacy_rows() {
    let tmp = TempDir::new().unwrap();
    let db = Database::open(&tmp.path().join("approval_counts.db")).unwrap();
    let bdb = db.blocking();

    assert_eq!(
        count_pending_approvals_by_kind_on_conn(&bdb.read_conn().unwrap()),
        (0, 0)
    );

    let oversized = PendingApprovalBatch {
        id: "ov-1".into(),
        kind: ApprovalBatchKind::OversizedMeta,
        task_id: "t1".into(),
        task_name: "Task 1".into(),
        created_at: Utc::now(),
        reason: "oversized".into(),
        breaker_meta: None,
        delete_strm_paths: Vec::new(),
        delete_folder_paths: Vec::new(),
        delete_meta_paths: Vec::new(),
        oversized_meta_items: vec![PendingOversizedMetaItem {
            item_key: "big.nfo".into(),
            drive_id: "drv-1".into(),
            file_id: "f-1".into(),
            rel_path: "big.nfo".into(),
            full_cloud_path: "/big.nfo".into(),
            dst_path: "/tmp/big.nfo".into(),
            local_mount_root: String::new(),
            use_local_mount: false,
            file_size: 20 * 1024 * 1024,
            limit_mb: 10,
        }],
        media_migration_items: Vec::new(),
    };
    bdb.save_pending_approval(&oversized).unwrap();
    assert_eq!(
        count_pending_approvals_by_kind_on_conn(&bdb.read_conn().unwrap()),
        (0, 1)
    );
    assert_eq!(bdb.get_overview_counts().unwrap().pending_approvals, 1);

    let del = PendingApprovalBatch {
        id: "del-1".into(),
        kind: ApprovalBatchKind::DeleteCircuitBreaker,
        task_id: "t1".into(),
        task_name: "Task 1".into(),
        created_at: Utc::now(),
        reason: "delete stop".into(),
        breaker_meta: None,
        delete_strm_paths: vec!["/tmp/a.strm".into()],
        delete_folder_paths: Vec::new(),
        delete_meta_paths: Vec::new(),
        oversized_meta_items: Vec::new(),
        media_migration_items: Vec::new(),
    };
    bdb.save_pending_approval(&del).unwrap();
    assert_eq!(
        count_pending_approvals_by_kind_on_conn(&bdb.read_conn().unwrap()),
        (1, 1)
    );

    // Legacy row without `kind` must default to DeleteCircuitBreaker.
    {
        let conn = bdb.lock_writer();
        let legacy_json = serde_json::json!({
            "id": "legacy-1",
            "task_id": "t-legacy",
            "task_name": "Legacy",
            "created_at": Utc::now().to_rfc3339(),
            "reason": "legacy",
            "delete_strm_paths": ["/tmp/legacy.strm"]
        })
        .to_string();
        conn.execute(
            "INSERT INTO pending_approvals (id, json) VALUES (?1, ?2)",
            params!["legacy-1", legacy_json],
        )
        .unwrap();
    }
    assert_eq!(
        count_pending_approvals_by_kind_on_conn(&bdb.read_conn().unwrap()),
        (2, 1)
    );
    assert_eq!(bdb.get_overview_counts().unwrap().pending_approvals, 3);
}

#[test]
fn test_delete_task_atomically_removes_matching_pending_approvals_and_updates_count() {
    let tmp = TempDir::new().unwrap();
    let db = Database::open(&tmp.path().join("delete_task_approvals.db")).unwrap();
    let bdb = db.blocking();

    let make_task = |id: &str| SyncTask {
        id: id.into(),
        name: format!("Task {}", id),
        enabled: true,
        drive_id: "drv-1".into(),
        cloud_monitor_path: "/Movies".into(),
        cloud_monitor_folder_id: "root-1".into(),
        local_mount_root: String::new(),
        strm_output_dir: "/tmp/strm".into(),
        folder_mappings: vec![],
        mount_check_group_id: String::new(),
        realtime_webhook_enabled: false,
        poll_interval_seconds: 0,
        full_sync_interval_hours: 0,
        num_threads: 0,
        meta_download_cap: 0,
        meta_upload_streams: 0,
        meta_upload_cap: 0,
        strm_mode: StrmMode::Cloud,
        cloud_link_type: CloudLinkType::Custom,
        cloud_base_url: "https://example.com".into(),
        cloud_url_suffix: String::new(),
        strm_strip_prefix: String::new(),
        strm_exts: ".mkv".into(),
        min_video_size_mb: 0,
        exclude_keywords: String::new(),
        skip_bdmv_fragments: true,
        force_overwrite_strm: false,
        download_missing_meta: false,
        meta_download_source: MetaDownloadSource::DriveApi,
        meta_exts: ".nfo".into(),
        max_meta_size_mb: 100,
        oversized_meta_approval_enabled: true,
        conflict_policy: MetaConflictPolicy::KeepLocal,
        local_only_policy: MetaLocalOnlyPolicy::KeepLocal,
        upload_meta_whitelist: String::new(),
        enable_paired_orphan_gc: true,
        protect_subtitles_on_delete: false,
        clean_empty_folders: true,
        direct_folder_delete_fastpath: true,
        circuit_breaker_enabled: true,
        max_delete_count: 200,
        max_delete_ratio: 0.15,
        last_run_at: None,
        last_status: String::new(),
    };

    bdb.upsert_task(&make_task("task-del")).unwrap();
    bdb.upsert_task(&make_task("task-keep")).unwrap();

    bdb.save_pending_approval(&PendingApprovalBatch {
        id: "batch-del-1".into(),
        kind: ApprovalBatchKind::DeleteCircuitBreaker,
        task_id: "task-del".into(),
        task_name: "Task task-del".into(),
        created_at: Utc::now(),
        reason: "delete breaker".into(),
        breaker_meta: None,
        delete_strm_paths: vec!["/tmp/strm/a.strm".into()],
        delete_folder_paths: vec![],
        delete_meta_paths: vec![],
        oversized_meta_items: Vec::new(),
        media_migration_items: Vec::new(),
    })
    .unwrap();
    bdb.save_pending_approval(&PendingApprovalBatch {
        id: "batch-del-2".into(),
        kind: ApprovalBatchKind::OversizedMeta,
        task_id: "task-del".into(),
        task_name: "Task task-del".into(),
        created_at: Utc::now(),
        reason: "oversized meta".into(),
        breaker_meta: None,
        delete_strm_paths: vec![],
        delete_folder_paths: vec![],
        delete_meta_paths: vec![],
        oversized_meta_items: vec![PendingOversizedMetaItem {
            item_key: "f1".into(),
            drive_id: "drv-1".into(),
            file_id: "f1".into(),
            rel_path: "big.nfo".into(),
            full_cloud_path: "/Movies/big.nfo".into(),
            dst_path: "/tmp/strm/big.nfo".into(),
            local_mount_root: String::new(),
            use_local_mount: false,
            file_size: 200 * 1024 * 1024,
            limit_mb: 100,
        }],
        media_migration_items: Vec::new(),
    })
    .unwrap();
    bdb.save_pending_approval(&PendingApprovalBatch {
        id: "batch-keep-1".into(),
        kind: ApprovalBatchKind::DeleteCircuitBreaker,
        task_id: "task-keep".into(),
        task_name: "Task task-keep".into(),
        created_at: Utc::now(),
        reason: "other task".into(),
        breaker_meta: None,
        delete_strm_paths: vec!["/tmp/strm/b.strm".into()],
        delete_folder_paths: vec![],
        delete_meta_paths: vec![],
        oversized_meta_items: Vec::new(),
        media_migration_items: Vec::new(),
    })
    .unwrap();

    assert_eq!(bdb.get_overview_counts().unwrap().pending_approvals, 3);
    assert_eq!(bdb.list_pending_approvals().unwrap().len(), 3);

    bdb.delete_task("task-del").unwrap();

    assert!(bdb.get_task("task-del").unwrap().is_none());
    assert!(bdb.get_task("task-keep").unwrap().is_some());
    assert!(bdb.get_pending_approval("batch-del-1").unwrap().is_none());
    assert!(bdb.get_pending_approval("batch-del-2").unwrap().is_none());
    assert!(bdb.get_pending_approval("batch-keep-1").unwrap().is_some());
    assert_eq!(bdb.get_overview_counts().unwrap().pending_approvals, 1);
    let remaining = bdb.list_pending_approvals().unwrap();
    assert_eq!(remaining.len(), 1);
    assert_eq!(remaining[0].id, "batch-keep-1");
}

#[test]
fn test_save_or_merge_emby_pending_approval_reconciles_source_and_baseline() {
    let tmp = TempDir::new().unwrap();
    let db = Database::open(&tmp.path().join("emby_merge_meta.db")).unwrap();
    let bdb = db.blocking();

    let first_ratio = PendingApprovalBatch {
        id: "emby-ratio-1".into(),
        kind: ApprovalBatchKind::DeleteCircuitBreaker,
        task_id: "task-ratio".into(),
        task_name: "Movies".into(),
        created_at: Utc::now(),
        reason: format!("{}比例熔断", EMBY_DELETE_APPROVAL_REASON_PREFIX),
        breaker_meta: Some(CircuitBreakerMeta {
            rule: "ratio".into(),
            source: Some("emby_webhook".into()),
            current_net_deletes: 1,
            recent_net_deletes: 99,
            window_minutes: 15,
            threshold_count: 200,
            threshold_ratio: 0.15,
            total_existing_strms: 100,
        }),
        delete_strm_paths: vec!["/strm/a.strm".into()],
        delete_folder_paths: Vec::new(),
        delete_meta_paths: Vec::new(),
        oversized_meta_items: Vec::new(),
        media_migration_items: Vec::new(),
    };
    let saved_id = bdb
        .save_or_merge_emby_pending_approval(&first_ratio)
        .unwrap();
    assert_eq!(saved_id, "emby-ratio-1");

    let second_ratio = PendingApprovalBatch {
        id: "emby-ratio-2".into(),
        kind: ApprovalBatchKind::DeleteCircuitBreaker,
        task_id: "task-ratio".into(),
        task_name: "Movies".into(),
        created_at: Utc::now(),
        reason: format!("{}比例熔断", EMBY_DELETE_APPROVAL_REASON_PREFIX),
        breaker_meta: Some(CircuitBreakerMeta {
            rule: "ratio".into(),
            source: None,
            current_net_deletes: 1,
            recent_net_deletes: 99,
            window_minutes: 15,
            threshold_count: 200,
            threshold_ratio: 0.15,
            total_existing_strms: 99,
        }),
        delete_strm_paths: vec!["/strm/b.strm".into(), "/strm/c.strm".into()],
        delete_folder_paths: Vec::new(),
        delete_meta_paths: Vec::new(),
        oversized_meta_items: Vec::new(),
        media_migration_items: Vec::new(),
    };
    let merged_id = bdb
        .save_or_merge_emby_pending_approval(&second_ratio)
        .unwrap();
    assert_eq!(merged_id, "emby-ratio-1");

    let merged = bdb.get_pending_approval("emby-ratio-1").unwrap().unwrap();
    let meta = merged.breaker_meta.expect("merged breaker_meta");
    assert_eq!(meta.source.as_deref(), Some("emby_webhook"));
    assert_eq!(meta.current_net_deletes, 3);
    assert_eq!(meta.recent_net_deletes, 99);
    assert_eq!(meta.total_existing_strms, 102);
    assert!(
        meta.current_net_deletes + meta.recent_net_deletes <= meta.total_existing_strms,
        "merged ratio baseline must never produce >100% fractions"
    );

    let wipeout_first = PendingApprovalBatch {
        id: "emby-wipe-1".into(),
        kind: ApprovalBatchKind::DeleteCircuitBreaker,
        task_id: "task-wipe".into(),
        task_name: "Anime".into(),
        created_at: Utc::now(),
        reason: format!("{}清空保护", EMBY_DELETE_APPROVAL_REASON_PREFIX),
        breaker_meta: Some(CircuitBreakerMeta {
            rule: "wipeout".into(),
            source: Some("emby_webhook".into()),
            current_net_deletes: 1,
            recent_net_deletes: 20,
            window_minutes: 15,
            threshold_count: 200,
            threshold_ratio: 0.15,
            total_existing_strms: 21,
        }),
        delete_strm_paths: vec!["/strm/w1.strm".into()],
        delete_folder_paths: Vec::new(),
        delete_meta_paths: Vec::new(),
        oversized_meta_items: Vec::new(),
        media_migration_items: Vec::new(),
    };
    bdb.save_or_merge_emby_pending_approval(&wipeout_first)
        .unwrap();
    let wipeout_second = PendingApprovalBatch {
        id: "emby-wipe-2".into(),
        delete_strm_paths: vec!["/strm/w2.strm".into()],
        ..wipeout_first.clone()
    };
    bdb.save_or_merge_emby_pending_approval(&wipeout_second)
        .unwrap();
    let merged_wipe = bdb.get_pending_approval("emby-wipe-1").unwrap().unwrap();
    let wipe_meta = merged_wipe.breaker_meta.unwrap();
    assert_eq!(wipe_meta.source.as_deref(), Some("emby_webhook"));
    assert_eq!(wipe_meta.current_net_deletes, 2);
    assert_eq!(wipe_meta.total_existing_strms, 22);

    // Partial breaker_meta JSON missing `rule` must still load from SQLite.
    {
        let conn = bdb.lock_writer();
        let partial = serde_json::json!({
            "id": "partial-meta-row",
            "task_id": "t-partial",
            "task_name": "Partial",
            "created_at": Utc::now().to_rfc3339(),
            "reason": "legacy reason",
            "breaker_meta": {
                "current_net_deletes": 5
            },
            "delete_strm_paths": ["/strm/p.strm"]
        })
        .to_string();
        conn.execute(
            "INSERT INTO pending_approvals (id, json) VALUES (?1, ?2)",
            params!["partial-meta-row", partial],
        )
        .unwrap();
    }
    let loaded = bdb
        .get_pending_approval("partial-meta-row")
        .unwrap()
        .expect("partial breaker_meta row must deserialize");
    assert_eq!(loaded.breaker_meta.unwrap().rule, "");
}
