use chrono::{DateTime, Duration, Utc};
use rusqlite::Connection;
use serde_json::json;
use std::collections::HashSet;
use std::path::PathBuf;
use strmflow::db::{BlockingReadDb, Database, ServiceAccountImportItem};
use strmflow::models::{
    AccountDriveRole, AccountPool, ApprovalBatchKind, CloudLinkType, CloudNode, DriveRecord,
    GoogleAccount, GoogleAuthType, MediaActivityRecord, MetaConflictPolicy, MetaDownloadSource,
    MetaLocalOnlyPolicy, PendingApprovalBatch, PendingOversizedMetaItem, PoolScheduleStrategy,
    StrmMode, SyncExecutionStats, SyncTask, TaskFolderMapping, WorkflowDefinition, WorkflowEdge,
    WorkflowErrorPolicy, WorkflowNode, WorkflowNodeRun, WorkflowRunRecord,
};
use tempfile::TempDir;

fn open_temp_db(file_name: &str) -> (TempDir, PathBuf, Database) {
    let dir = TempDir::new().expect("create temp dir");
    let db_path = dir.path().join(file_name);
    let db = Database::open(&db_path).expect("open sqlite database");
    (dir, db_path, db)
}

fn make_account(id: &str, name: &str, auth_type: GoogleAuthType) -> GoogleAccount {
    GoogleAccount {
        id: id.to_string(),
        name: name.to_string(),
        email: format!("{id}@example.com"),
        auth_type,
        client_id: "cid".to_string(),
        client_secret: "csec".to_string(),
        refresh_token: "rtok".to_string(),
        sa_private_key: String::new(),
        sa_project_id: "proj-1".to_string(),
        sa_token_uri: "https://oauth2.googleapis.com/token".to_string(),
        qps_limit: Some(50.0),
        enabled: true,
        read_only_lock: true,
        oauth_scopes: String::new(),
        created_at: Utc::now(),
    }
}

fn make_drive(drive_id: &str, account_id: &str, drive_name: &str) -> DriveRecord {
    DriveRecord {
        drive_id: drive_id.to_string(),
        account_id: account_id.to_string(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "auto".to_string(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        drive_name: drive_name.to_string(),
        remark: String::new(),
        is_team_drive: true,
        start_page_token: "tok_init".to_string(),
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

fn make_task(id: &str, name: &str, drive_id: &str, strm_dir: &str) -> SyncTask {
    SyncTask {
        id: id.to_string(),
        name: name.to_string(),
        enabled: true,
        drive_id: drive_id.to_string(),
        cloud_monitor_path: "/Movies".to_string(),
        cloud_monitor_folder_id: "fld_movies".to_string(),
        local_mount_root: String::new(),
        strm_output_dir: strm_dir.to_string(),
        folder_mappings: Vec::new(),
        mount_check_group_id: String::new(),
        realtime_webhook_enabled: true,
        poll_interval_seconds: 300,
        full_sync_interval_hours: 24,
        num_threads: 2,
        meta_download_cap: 4,
        meta_upload_streams: 1,
        meta_upload_cap: 2,
        strm_mode: StrmMode::Cloud,
        cloud_link_type: CloudLinkType::Alist,
        cloud_base_url: "http://127.0.0.1:5244/d".to_string(),
        cloud_url_suffix: String::new(),
        strm_strip_prefix: String::new(),
        strm_exts: ".mkv,.mp4".to_string(),
        min_video_size_mb: 10,
        exclude_keywords: "sample".to_string(),
        skip_bdmv_fragments: true,
        force_overwrite_strm: false,
        download_missing_meta: true,
        meta_download_source: MetaDownloadSource::DriveApi,
        meta_exts: ".nfo,.srt".to_string(),
        max_meta_size_mb: 100,
        oversized_meta_approval_enabled: true,
        conflict_policy: MetaConflictPolicy::CloudOverwrite,
        local_only_policy: MetaLocalOnlyPolicy::KeepLocal,
        upload_meta_whitelist: ".nfo".to_string(),
        enable_paired_orphan_gc: true,
        protect_subtitles_on_delete: false,
        clean_empty_folders: true,
        direct_folder_delete_fastpath: true,
        circuit_breaker_enabled: true,
        max_delete_count: 100,
        max_delete_ratio: 0.2,
        last_run_at: None,
        last_status: "idle".to_string(),
    }
}

fn make_file_node(id: &str, drive_id: &str, parent_id: &str, name: &str, md5: &str) -> CloudNode {
    CloudNode {
        id: id.to_string(),
        drive_id: drive_id.to_string(),
        parent_id: parent_id.to_string(),
        name: name.to_string(),
        mime_type: "video/x-matroska".to_string(),
        is_dir: false,
        size: 1024,
        md5_checksum: md5.to_string(),
        modified_time: 1_700_000_000,
        shortcut_target_id: String::new(),
        shortcut_target_mime: String::new(),
        trashed: false,
    }
}

fn make_media_activity(
    created_at: &str,
    task_id: &str,
    action: &str,
    title: &str,
    file_name: &str,
) -> MediaActivityRecord {
    MediaActivityRecord {
        id: 0,
        created_at: created_at.to_string(),
        task_id: task_id.to_string(),
        task_name: format!("Task-{task_id}"),
        action: action.to_string(),
        media_title: title.to_string(),
        episode_label: "S01E01".to_string(),
        file_name: file_name.to_string(),
        rel_path: format!("{title}/Season 1/{file_name}"),
        file_size: 2048,
        meta_gc_count: 1,
        poster_url: None,
        emby_web_url: None,
        release_summary: None,
    }
}

fn make_workflow(id: &str, name: &str) -> WorkflowDefinition {
    let now = Utc::now();
    WorkflowDefinition {
        id: id.to_string(),
        name: name.to_string(),
        description: format!("Description for {name}"),
        enabled: true,
        webhook_token: format!("wh_{id}"),
        nodes: vec![
            WorkflowNode {
                id: "n_trigger".to_string(),
                kind: "trigger_manual".to_string(),
                label: "Manual".to_string(),
                x: 0.0,
                y: 0.0,
                config: json!({}),
                on_error: WorkflowErrorPolicy::Stop,
            },
            WorkflowNode {
                id: "n_sync".to_string(),
                kind: "task_sync".to_string(),
                label: "Sync".to_string(),
                x: 200.0,
                y: 0.0,
                config: json!({ "task_id": "t1" }),
                on_error: WorkflowErrorPolicy::Continue,
            },
        ],
        edges: vec![WorkflowEdge {
            id: "e_1".to_string(),
            source: "n_trigger".to_string(),
            source_port: "out".to_string(),
            target: "n_sync".to_string(),
        }],
        created_at: now,
        updated_at: now,
        last_run_at: None,
        last_status: String::new(),
    }
}

fn make_workflow_run(
    run_id: &str,
    workflow_id: &str,
    started_at: DateTime<Utc>,
    status: &str,
) -> WorkflowRunRecord {
    WorkflowRunRecord {
        id: run_id.to_string(),
        workflow_id: workflow_id.to_string(),
        workflow_name: format!("WF-{workflow_id}"),
        trigger_source: "manual".to_string(),
        status: status.to_string(),
        started_at,
        duration_ms: 42,
        node_runs: vec![WorkflowNodeRun {
            node_id: "n_sync".to_string(),
            label: "Sync".to_string(),
            kind: "task_sync".to_string(),
            status: status.to_string(),
            duration_ms: 40,
            summary: "ok".to_string(),
            error: None,
            branch_taken: Some("out".to_string()),
            strm_created: 2,
            strm_deleted: 1,
            changed_count: 3,
        }],
        summary: format!("run {run_id}"),
    }
}

#[tokio::test]
async fn test_schema_pragmas_wal_busy_timeout_and_legacy_table_migration() {
    let dir = TempDir::new().expect("create temp dir");
    let db_path = dir.path().join("legacy_migration.db");

    // Seed a pre-migration legacy database missing the 7 ALTER TABLE columns on gd_drives
    // and containing sync_history rows (one live, one dry_run) to exercise one-time backfill.
    {
        let raw = Connection::open(&db_path).expect("open raw legacy sqlite");
        raw.execute_batch(
            "CREATE TABLE gd_drives (
                drive_id TEXT PRIMARY KEY,
                account_id TEXT NOT NULL,
                drive_name TEXT NOT NULL,
                is_team_drive INTEGER NOT NULL DEFAULT 1,
                start_page_token TEXT NOT NULL DEFAULT '',
                watch_channel_id TEXT NOT NULL DEFAULT '',
                watch_resource_id TEXT NOT NULL DEFAULT '',
                watch_expiration INTEGER,
                total_nodes INTEGER NOT NULL DEFAULT 0,
                last_full_sync_at TEXT,
                last_inc_sync_at TEXT
            );
            INSERT INTO gd_drives (
                drive_id, account_id, drive_name, is_team_drive, start_page_token, total_nodes
            ) VALUES ('drv_legacy', 'acc_legacy', 'LegacyMedia', 1, 'tok_legacy', 42);

            CREATE TABLE sync_history (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                created_at TEXT NOT NULL,
                task_id TEXT NOT NULL,
                json TEXT NOT NULL
            );",
        )
        .expect("create legacy schema");

        let live_stats = SyncExecutionStats {
            task_id: "task_legacy".to_string(),
            task_name: "LegacyTask".to_string(),
            mode: "incremental".to_string(),
            dry_run: false,
            meta_deleted_or_gc: 3,
            sample_actions: vec![
                "[+STRM] Dune (2021)/Dune.2021.1080p.mkv".to_string(),
                "[-STRM] OldShow (2020)/Season 1/OldShow.S01E02.mkv".to_string(),
                "[-目录] RemovedFolder (-5)".to_string(),
                "[整目录删除] FastDeletedFolder".to_string(),
                "[同名保护] SparedShow/SparedShow.S01E01.mkv".to_string(),
                "[IGNORED] UnrelatedAction".to_string(),
            ],
            ..Default::default()
        };
        let dry_run_stats = SyncExecutionStats {
            task_id: "task_legacy".to_string(),
            task_name: "LegacyTask".to_string(),
            mode: "full".to_string(),
            dry_run: true,
            sample_actions: vec!["[+STRM] DryRunShouldNotBackfill.mkv".to_string()],
            ..Default::default()
        };

        raw.execute(
            "INSERT INTO sync_history (created_at, task_id, json) VALUES (?1, ?2, ?3)",
            rusqlite::params![
                "2026-06-10T10:00:00Z",
                &live_stats.task_id,
                serde_json::to_string(&live_stats).unwrap()
            ],
        )
        .expect("insert live sync_history");
        raw.execute(
            "INSERT INTO sync_history (created_at, task_id, json) VALUES (?1, ?2, ?3)",
            rusqlite::params![
                "2026-06-10T11:00:00Z",
                &dry_run_stats.task_id,
                serde_json::to_string(&dry_run_stats).unwrap()
            ],
        )
        .expect("insert dry_run sync_history");
    }

    let db = Database::open(&db_path).expect("open and migrate legacy db");
    db.health_check().await.expect("health_check after open");

    // Verify persistent WAL journal_mode via an independent SQLite connection.
    {
        let probe = Connection::open(&db_path).expect("open probe connection");
        let journal_mode: String = probe
            .query_row("PRAGMA journal_mode", [], |r| r.get(0))
            .expect("read journal_mode");
        assert_eq!(journal_mode.to_ascii_lowercase(), "wal");
    }

    // Verify busy_timeout (5000ms) allows Database writes to wait cleanly on a brief external
    // write lock instead of failing immediately with SQLITE_BUSY.
    {
        let db_path_lock = db_path.clone();
        let (tx_locked, rx_locked) = std::sync::mpsc::channel::<()>();
        let lock_holder = std::thread::spawn(move || {
            let ext = Connection::open(&db_path_lock).expect("open external writer");
            ext.execute_batch("BEGIN IMMEDIATE;").expect("acquire lock");
            tx_locked.send(()).expect("signal lock acquisition");
            std::thread::sleep(std::time::Duration::from_millis(120));
            ext.execute_batch("COMMIT;").expect("release lock");
        });
        rx_locked.recv().expect("wait for external lock holder");
        db.set_kv("busy_timeout_probe", "survived")
            .await
            .expect("writer should wait via busy_timeout rather than failing with SQLITE_BUSY");
        lock_holder
            .join()
            .expect("join external lock holder thread");
        assert_eq!(
            db.get_kv("busy_timeout_probe")
                .await
                .expect("read busy_timeout_probe")
                .as_deref(),
            Some("survived")
        );
    }

    // Verify migrated legacy gd_drives row has all newly added columns with expected defaults.
    let migrated_drv = db
        .get_drive("drv_legacy")
        .await
        .expect("get migrated drive")
        .expect("legacy drive must exist");
    assert_eq!(migrated_drv.drive_name, "LegacyMedia");
    assert_eq!(migrated_drv.start_page_token, "tok_legacy");
    assert_eq!(migrated_drv.total_nodes, 42);
    assert_eq!(migrated_drv.remark, "");
    assert_eq!(migrated_drv.pool_id, "");
    assert_eq!(migrated_drv.watch_account_id, "");
    assert_eq!(migrated_drv.pull_concurrency_mode, "auto");
    assert_eq!(migrated_drv.pull_concurrency, 0);
    assert_eq!(migrated_drv.pull_stream_cap, 0);
    assert!(migrated_drv.pull_calibrated_at.is_none());

    // Verify one-time media_activity backfill parsed all 5 supported action prefixes and skipped dry_run.
    let backfilled = db
        .list_media_activities(&["added", "deleted", "folder_deleted", "spared"], 50)
        .await
        .expect("list backfilled media activities");
    assert_eq!(backfilled.len(), 5);
    assert!(
        backfilled
            .iter()
            .all(|r| !r.rel_path.contains("DryRunShouldNotBackfill")),
        "dry_run sync_history rows must not be backfilled"
    );
    let deleted_rec = backfilled
        .iter()
        .find(|r| r.action == "deleted")
        .expect("deleted action backfilled");
    assert_eq!(deleted_rec.meta_gc_count, 3);
    let folder_del_paths: HashSet<&str> = backfilled
        .iter()
        .filter(|r| r.action == "folder_deleted")
        .map(|r| r.rel_path.as_str())
        .collect();
    assert_eq!(
        folder_del_paths,
        HashSet::from(["RemovedFolder", "FastDeletedFolder"])
    );

    let (busy, _, _) = db.checkpoint_wal().await.expect("checkpoint_wal");
    assert_eq!(busy, 0);

    // Reopen twice to verify migrations and backfill are strictly idempotent.
    drop(db);
    let reopened = Database::open(&db_path).expect("first reopen");
    let after_reopen = reopened
        .list_media_activities(&["added", "deleted", "folder_deleted", "spared"], 50)
        .await
        .expect("list media activities after reopen");
    assert_eq!(
        after_reopen.len(),
        5,
        "reopening must not duplicate one-time backfilled media_activity rows"
    );
    drop(reopened);

    let reopened_again = Database::open(&db_path).expect("second reopen");
    reopened_again
        .health_check()
        .await
        .expect("health_check after second reopen");
    assert_eq!(
        reopened_again
            .get_drive("drv_legacy")
            .await
            .unwrap()
            .unwrap()
            .drive_name,
        "LegacyMedia"
    );
    drop(reopened_again);
    drop(dir);
}

#[tokio::test]
async fn test_config_cache_coherence_corrupt_json_fail_closed_and_recovery() {
    let (dir, db_path, db) = open_temp_db("config_coherence.db");
    let shared_handle = db.clone();

    // Arbitrary app_kv keys persist independently of AppConfig cache.
    db.set_kv("custom_meta", "v1").await.expect("set custom_kv");
    assert_eq!(
        shared_handle
            .get_kv("custom_meta")
            .await
            .unwrap()
            .as_deref(),
        Some("v1")
    );
    assert_eq!(shared_handle.get_kv("missing_key").await.unwrap(), None);

    // Write-through save_config updates all cloned handles and BlockingReadDb readers immediately.
    let mut cfg = db.load_config().expect("load initial config");
    assert!(cfg.auth.enabled, "first-run config enables auth by default");
    cfg.server.debounce_seconds = 19;
    cfg.logging.log_level = "debug".to_string();
    db.save_config(&cfg).await.expect("save_config");

    assert_eq!(
        shared_handle.load_config().unwrap().server.debounce_seconds,
        19
    );
    let blocking_cfg = shared_handle
        .run_blocking(|rdb| rdb.load_config())
        .await
        .expect("BlockingReadDb::load_config");
    assert_eq!(blocking_cfg.logging.log_level, "debug");

    // Corrupting app_kv('config') externally must cause reload_config() and subsequent load_config()
    // to fail closed (never silently resetting to defaults).
    {
        let ext = Connection::open(&db_path).expect("open external connection");
        ext.execute(
            "UPDATE app_kv SET val = ?1 WHERE key = 'config'",
            rusqlite::params!["{corrupt-json"],
        )
        .expect("corrupt config row");
    }

    assert!(
        db.reload_config().await.is_err(),
        "reload_config must fail closed on corrupt JSON"
    );
    assert!(
        shared_handle.load_config().is_err(),
        "shared handle must observe poisoned config cache after failed reload"
    );
    assert!(
        Database::open(&db_path).is_err(),
        "Database::open must fail closed on corrupt persisted config JSON"
    );

    // Explicit save_config recovers both SQLite and the in-memory cache.
    cfg.server.debounce_seconds = 27;
    db.save_config(&cfg)
        .await
        .expect("save_config recovers corrupt config");
    assert_eq!(
        shared_handle.load_config().unwrap().server.debounce_seconds,
        27
    );
    assert_eq!(
        db.reload_config().await.unwrap().server.debounce_seconds,
        27
    );

    // Deleting the config row externally causes reload_config() to fail closed, while reopening
    // initializes a fresh default config row.
    {
        let ext = Connection::open(&db_path).expect("open external connection");
        ext.execute("DELETE FROM app_kv WHERE key = 'config'", [])
            .expect("delete config row");
    }
    assert!(
        db.reload_config().await.is_err(),
        "reload_config must fail closed when config row is missing"
    );

    drop(shared_handle);
    drop(db);

    let reinit = Database::open(&db_path).expect("reopen reinitializes missing config row");
    let reinit_cfg = reinit.load_config().expect("load reinitialized config");
    assert!(reinit_cfg.auth.enabled);
    assert!(reinit.get_kv("config").await.unwrap().is_some());
    drop(reinit);
    drop(dir);
}

#[tokio::test]
async fn test_config_concurrent_read_write_safety() {
    let (dir, db_path, db) = open_temp_db("config_concurrent.db");
    let base_cfg = db.load_config().expect("load base config");

    let mut handles = Vec::new();
    for writer_id in 0..4u64 {
        let db_w = db.clone();
        let mut cfg = base_cfg.clone();
        handles.push(tokio::spawn(async move {
            for iter in 0..15u64 {
                cfg.server.debounce_seconds = 10 + writer_id * 100 + iter;
                cfg.server.public_url = format!("https://node-{writer_id}.example.test/{iter}");
                db_w.save_config(&cfg)
                    .await
                    .expect("concurrent save_config");
            }
        }));
    }

    for _ in 0..6 {
        let db_r = db.clone();
        handles.push(tokio::spawn(async move {
            for _ in 0..30 {
                let c1 = db_r.load_config().expect("concurrent load_config");
                assert!(c1.server.debounce_seconds >= 1);
                let c2 = db_r
                    .run_blocking(|rdb| rdb.load_config())
                    .await
                    .expect("concurrent blocking load_config");
                assert!(c2.server.debounce_seconds >= 1);
                let raw = db_r
                    .get_kv("config")
                    .await
                    .expect("concurrent get_kv(config)")
                    .expect("config row must always exist");
                assert!(!raw.is_empty());
            }
        }));
    }

    for h in handles {
        h.await.expect("concurrent config task panicked");
    }

    let cached = db.load_config().expect("final load_config");
    let reloaded = db.reload_config().await.expect("final reload_config");
    assert_eq!(
        cached.server.debounce_seconds,
        reloaded.server.debounce_seconds
    );
    assert_eq!(cached.server.public_url, reloaded.server.public_url);

    drop(db);
    let reopened = Database::open(&db_path).expect("reopen after concurrent writes");
    assert_eq!(
        reopened.load_config().unwrap().server.public_url,
        reloaded.server.public_url
    );
    drop(reopened);
    drop(dir);
}

#[tokio::test]
async fn test_account_and_pool_crud_import_and_membership_ordering_dedup() {
    let (dir, _db_path, db) = open_temp_db("accounts_pools_crud.db");

    // 1. Account CRUD and insertion ordering (ORDER BY rowid ASC).
    let acc_a = make_account("acc_a", "Alpha OAuth", GoogleAuthType::OAuth);
    let mut acc_b = make_account("acc_b", "Beta SA", GoogleAuthType::ServiceAccount);
    db.upsert_account(&acc_a).await.expect("upsert acc_a");
    db.upsert_account(&acc_b).await.expect("upsert acc_b");

    acc_b.name = "Beta SA Updated".to_string();
    acc_b.enabled = false;
    db.upsert_account(&acc_b).await.expect("update acc_b");

    let fetched_b = db.get_account("acc_b").await.unwrap().expect("acc_b");
    assert_eq!(fetched_b.name, "Beta SA Updated");
    assert!(!fetched_b.enabled);

    let listed = db.list_accounts().await.unwrap();
    let ids: Vec<&str> = listed.iter().map(|a| a.id.as_str()).collect();
    assert_eq!(ids, vec!["acc_a", "acc_b"]);

    // 2. import_service_accounts_tx: auto-creates a pool preserving order.
    let initial_items = [
        ServiceAccountImportItem {
            email: "sa-01@proj.iam.gserviceaccount.com".to_string(),
            default_label: "SA-01".to_string(),
            client_id: "c1".to_string(),
            sa_private_key: "key1".to_string(),
            sa_project_id: "proj-a".to_string(),
            sa_token_uri: "https://oauth2.googleapis.com/token".to_string(),
            qps_limit: Some(20.0),
            read_only_lock: true,
        },
        ServiceAccountImportItem {
            email: "sa-02@proj.iam.gserviceaccount.com".to_string(),
            default_label: "SA-02".to_string(),
            client_id: "c2".to_string(),
            sa_private_key: "key2".to_string(),
            sa_project_id: "proj-a".to_string(),
            sa_token_uri: "https://oauth2.googleapis.com/token".to_string(),
            qps_limit: Some(25.0),
            read_only_lock: false,
        },
    ];
    let (created, updated, added_ids, pool_opt) = db
        .run_blocking_write(move |wdb| {
            wdb.import_service_accounts_tx(&initial_items, "", "AutoPool")
        })
        .await
        .expect("import_service_accounts_tx create pool");
    assert_eq!(created, 2);
    assert_eq!(updated, 0);
    assert_eq!(added_ids.len(), 2);
    let pool_id = pool_opt.expect("new pool should be created");

    let created_pool = db.get_pool(&pool_id).await.unwrap().expect("AutoPool");
    assert_eq!(created_pool.name, "AutoPool");
    assert_eq!(created_pool.account_ids, added_ids);

    // Re-importing sa-01 with different casing updates in place without duplicating pool membership,
    // while sa-03 is appended at the end preserving order.
    let second_items = [
        ServiceAccountImportItem {
            email: "SA-01@PROJ.IAM.GSERVICEACCOUNT.COM".to_string(),
            default_label: "IgnoredNewLabel".to_string(),
            client_id: "c1-updated".to_string(),
            sa_private_key: "key1-rotated".to_string(),
            sa_project_id: "proj-a".to_string(),
            sa_token_uri: "https://oauth2.googleapis.com/token".to_string(),
            qps_limit: Some(40.0),
            read_only_lock: false,
        },
        ServiceAccountImportItem {
            email: "sa-03@proj.iam.gserviceaccount.com".to_string(),
            default_label: "SA-03".to_string(),
            client_id: "c3".to_string(),
            sa_private_key: "key3".to_string(),
            sa_project_id: "proj-b".to_string(),
            sa_token_uri: "https://oauth2.googleapis.com/token".to_string(),
            qps_limit: None,
            read_only_lock: true,
        },
    ];
    let pool_id_clone = pool_id.clone();
    let (created2, updated2, added_ids2, attached2) = db
        .run_blocking_write(move |wdb| {
            wdb.import_service_accounts_tx(&second_items, &pool_id_clone, "")
        })
        .await
        .expect("import_service_accounts_tx into existing pool");
    assert_eq!(created2, 1);
    assert_eq!(updated2, 1);
    assert_eq!(attached2.as_deref(), Some(pool_id.as_str()));
    assert_eq!(
        added_ids2[0], added_ids[0],
        "case-insensitive email match must reuse existing SA id"
    );

    let updated_sa1 = db.get_account(&added_ids[0]).await.unwrap().unwrap();
    assert_eq!(
        updated_sa1.name, "SA-01",
        "existing SA display name must be preserved on re-import"
    );
    assert_eq!(updated_sa1.sa_private_key, "key1-rotated");
    assert_eq!(updated_sa1.qps_limit, Some(40.0));

    let pool_after = db.get_pool(&pool_id).await.unwrap().unwrap();
    assert_eq!(
        pool_after.account_ids,
        vec![
            added_ids[0].clone(),
            added_ids[1].clone(),
            added_ids2[1].clone()
        ],
        "pool membership must preserve order and deduplicate re-imported SAs"
    );

    // 3. get_accounts_by_ids across the 500-parameter SQLite IN-clause chunk boundary.
    let mut bulk_ids = Vec::with_capacity(525);
    for i in 0..520 {
        let id = format!("bulk_acc_{i:04}");
        let acc = make_account(&id, &format!("Bulk {i}"), GoogleAuthType::ServiceAccount);
        db.upsert_account(&acc).await.expect("upsert bulk account");
        bulk_ids.push(id);
    }
    bulk_ids.push("bulk_acc_0000".to_string()); // duplicate
    bulk_ids.push("bulk_acc_missing".to_string()); // missing

    let loaded_map = db
        .get_accounts_by_ids(&bulk_ids)
        .await
        .expect("chunked get_accounts_by_ids");
    assert_eq!(loaded_map.len(), 520);
    assert!(loaded_map.contains_key("bulk_acc_0000"));
    assert!(loaded_map.contains_key("bulk_acc_0519"));
    assert!(!loaded_map.contains_key("bulk_acc_missing"));

    drop(db);
    drop(dir);
}

#[tokio::test]
async fn test_account_and_pool_cleanup_transactions_and_cascades() {
    let (dir, _db_path, db) = open_temp_db("accounts_pools_cleanup.db");

    for id in ["acc_bound", "acc_free_1", "acc_free_2", "acc_keep"] {
        db.upsert_account(&make_account(id, id, GoogleAuthType::ServiceAccount))
            .await
            .unwrap();
    }

    let pool_1 = AccountPool {
        id: "pool_1".to_string(),
        name: "Pool 1".to_string(),
        description: String::new(),
        account_ids: vec![
            "acc_bound".to_string(),
            "acc_free_1".to_string(),
            "acc_dangling_1".to_string(),
            "acc_keep".to_string(),
        ],
        strategy: PoolScheduleStrategy::LeastInflight,
        max_concurrency: 4,
        cooldown_base_secs: 15,
        created_at: Utc::now(),
    };
    let pool_2 = AccountPool {
        id: "pool_2".to_string(),
        name: "Pool 2".to_string(),
        description: String::new(),
        account_ids: vec![
            "acc_free_2".to_string(),
            "acc_dangling_2".to_string(),
            "acc_keep".to_string(),
        ],
        strategy: PoolScheduleStrategy::RoundRobin,
        max_concurrency: 2,
        cooldown_base_secs: 30,
        created_at: Utc::now(),
    };
    db.upsert_pool(&pool_1).await.unwrap();
    db.upsert_pool(&pool_2).await.unwrap();

    // Drive bound to acc_bound (primary) and acc_free_2 (watch_account_id).
    let mut drv = make_drive("drv_cleanup", "acc_bound", "CleanupDrive");
    drv.watch_account_id = "acc_free_2".to_string();
    drv.pool_id = "pool_1".to_string();
    db.upsert_drive(&drv).await.unwrap();

    for (aid, role) in [
        ("acc_bound", "organizer"),
        ("acc_free_2", "writer"),
        ("acc_keep", "reader"),
    ] {
        db.upsert_account_drive_role(&AccountDriveRole {
            account_id: aid.to_string(),
            drive_id: "drv_cleanup".to_string(),
            role: role.to_string(),
            can_read: true,
            can_upload: role != "reader",
            can_trash_move: role == "organizer",
            error: String::new(),
            checked_at: Utc::now(),
        })
        .await
        .unwrap();
    }

    // list_account_drive_roles orders by drive_id ASC, account_id ASC.
    let all_roles = db.list_account_drive_roles().await.unwrap();
    let role_aids: Vec<&str> = all_roles.iter().map(|r| r.account_id.as_str()).collect();
    assert_eq!(role_aids, vec!["acc_bound", "acc_free_2", "acc_keep"]);

    // 1. cleanup_remove_from_pool_tx: missing pool returns None; prune_dangling=false keeps dangling.
    let missing_res = db
        .run_blocking_write(|wdb| {
            wdb.cleanup_remove_from_pool_tx("no_such_pool", &HashSet::new(), true)
        })
        .await
        .unwrap();
    assert!(missing_res.is_none());

    let (removed, pruned) = db
        .run_blocking_write(|wdb| {
            let targets = HashSet::from(["acc_free_1".to_string()]);
            wdb.cleanup_remove_from_pool_tx("pool_1", &targets, false)
        })
        .await
        .unwrap()
        .expect("pool_1 exists");
    assert_eq!((removed, pruned), (1, 0));
    assert_eq!(
        db.get_pool("pool_1").await.unwrap().unwrap().account_ids,
        vec!["acc_bound", "acc_dangling_1", "acc_keep"]
    );

    // 2. cleanup_delete_accounts_tx with allow_bound=false & scoped prune_dangling on pool_1:
    //    - acc_bound is skipped because it is primary account_id on drv_cleanup
    //    - acc_free_2 is deleted, its role removed, watch_account_id cleared, removed from pool_2
    //    - acc_dangling_1 in pool_1 is pruned; acc_dangling_2 in pool_2 is untouched (scoped)
    let outcome = db
        .run_blocking_write(|wdb| {
            let targets = HashSet::from(["acc_bound".to_string(), "acc_free_2".to_string()]);
            wdb.cleanup_delete_accounts_tx(&targets, false, true, "pool_1")
        })
        .await
        .unwrap();
    assert_eq!(outcome.deleted_accounts, vec!["acc_free_2".to_string()]);
    assert_eq!(outcome.dangling_pruned, 1);
    assert_eq!(outcome.skipped_bound.len(), 1);
    assert_eq!(outcome.skipped_bound[0]["account_id"], "acc_bound");

    assert!(db.get_account("acc_bound").await.unwrap().is_some());
    assert!(db.get_account("acc_free_2").await.unwrap().is_none());
    assert_eq!(
        db.get_drive("drv_cleanup")
            .await
            .unwrap()
            .unwrap()
            .watch_account_id,
        ""
    );
    assert!(!db
        .list_account_drive_roles_for_drive("drv_cleanup")
        .await
        .unwrap()
        .contains_key("acc_free_2"));
    assert_eq!(
        db.get_pool("pool_1").await.unwrap().unwrap().account_ids,
        vec!["acc_bound", "acc_keep"]
    );
    assert_eq!(
        db.get_pool("pool_2").await.unwrap().unwrap().account_ids,
        vec!["acc_dangling_2", "acc_keep"]
    );

    // 3. cleanup_delete_accounts_tx with allow_bound=true & empty target_pool_id prunes all pools.
    let outcome2 = db
        .run_blocking_write(|wdb| {
            let targets = HashSet::from(["acc_bound".to_string()]);
            wdb.cleanup_delete_accounts_tx(&targets, true, true, "")
        })
        .await
        .unwrap();
    assert_eq!(outcome2.deleted_accounts, vec!["acc_bound".to_string()]);
    assert_eq!(outcome2.dangling_pruned, 1);
    assert!(outcome2.skipped_bound.is_empty());
    assert_eq!(
        db.get_drive("drv_cleanup")
            .await
            .unwrap()
            .unwrap()
            .account_id,
        ""
    );
    assert_eq!(
        db.get_pool("pool_1").await.unwrap().unwrap().account_ids,
        vec!["acc_keep"]
    );
    assert_eq!(
        db.get_pool("pool_2").await.unwrap().unwrap().account_ids,
        vec!["acc_keep"]
    );

    // 4. delete_drive cascades to gd_account_drive_roles.
    assert!(db
        .list_account_drive_roles_for_drive("drv_cleanup")
        .await
        .unwrap()
        .contains_key("acc_keep"));
    db.delete_drive("drv_cleanup").await.unwrap();
    assert!(db
        .list_account_drive_roles_for_drive("drv_cleanup")
        .await
        .unwrap()
        .is_empty());

    drop(db);
    drop(dir);
}

#[tokio::test]
async fn test_drive_and_sync_task_crud_token_and_self_uploads() {
    let (dir, db_path, db) = open_temp_db("drive_task_token.db");

    // 1. SyncTask CRUD including folder_mappings persistence.
    assert!(db.get_task("missing_task").await.unwrap().is_none());
    let mut t1 = make_task("task_1", "Movies", "drv_1", "/strm/movies");
    t1.folder_mappings = vec![TaskFolderMapping {
        cloud_path: "/Movies/4K".to_string(),
        cloud_folder_id: "fld_4k".to_string(),
        strm_sub_dir: "4K".to_string(),
        local_mount_path: "/mnt/4k".to_string(),
    }];
    let t2 = make_task("task_2", "Series", "drv_1", "/strm/series");
    db.upsert_task(&t1).await.expect("upsert t1");
    db.upsert_task(&t2).await.expect("upsert t2");

    let tasks = db.list_tasks().await.unwrap();
    let task_ids: Vec<&str> = tasks.iter().map(|t| t.id.as_str()).collect();
    assert_eq!(task_ids, vec!["task_1", "task_2"]);

    t1.name = "Movies Updated".to_string();
    t1.last_status = "ok".to_string();
    db.upsert_task(&t1).await.expect("update t1");
    let got_t1 = db.get_task("task_1").await.unwrap().expect("t1 exists");
    assert_eq!(got_t1.name, "Movies Updated");
    assert_eq!(got_t1.folder_mappings.len(), 1);
    assert_eq!(got_t1.folder_mappings[0].strm_sub_dir, "4K");

    db.delete_task("task_2").await.expect("delete t2");
    assert!(db.get_task("task_2").await.unwrap().is_none());
    assert_eq!(db.list_tasks().await.unwrap().len(), 1);

    // 2. Drive start_page_token persistence across full tree, stats refresh, incremental batch & reopen.
    let mut drv = make_drive("drv_1", "acc_1", "MainDrive");
    drv.start_page_token = "tok_0".to_string();
    db.upsert_drive(&drv).await.unwrap();

    drv.start_page_token = "tok_full_1".to_string();
    db.replace_drive_tree(
        &drv,
        &[make_file_node("f1", "drv_1", "drv_1", "Film1.mkv", "md5_1")],
    )
    .await
    .unwrap();
    let after_full = db.get_drive("drv_1").await.unwrap().unwrap();
    assert_eq!(after_full.start_page_token, "tok_full_1");
    assert_eq!(after_full.total_nodes, 1);
    assert!(after_full.last_full_sync_at.is_some());

    db.refresh_drive_stats_and_token("drv_1", "tok_refresh_2")
        .await
        .unwrap();
    let after_refresh = db.get_drive("drv_1").await.unwrap().unwrap();
    assert_eq!(after_refresh.start_page_token, "tok_refresh_2");
    assert!(after_refresh.last_inc_sync_at.is_some());

    // commit_incremental_batch with Some(token) updates token and total_nodes.
    db.commit_incremental_batch(
        "drv_1",
        &[make_file_node("f2", "drv_1", "drv_1", "Film2.mkv", "md5_2")],
        &[],
        &[],
        Some("tok_inc_3"),
    )
    .await
    .unwrap();
    let after_inc = db.get_drive("drv_1").await.unwrap().unwrap();
    assert_eq!(after_inc.start_page_token, "tok_inc_3");
    assert_eq!(after_inc.total_nodes, 2);

    // commit_incremental_batch with None preserves start_page_token while updating total_nodes.
    db.commit_incremental_batch("drv_1", &[], &[], &["f1".to_string()], None)
        .await
        .unwrap();
    let after_inc_no_tok = db.get_drive("drv_1").await.unwrap().unwrap();
    assert_eq!(after_inc_no_tok.start_page_token, "tok_inc_3");
    assert_eq!(after_inc_no_tok.total_nodes, 1);

    // 3. save_drive_calibrated_concurrency: auto unfinalized vs finalized vs manual guard.
    db.save_drive_calibrated_concurrency("drv_1", 6, false)
        .await
        .unwrap();
    let unfinalized = db.get_drive("drv_1").await.unwrap().unwrap();
    assert_eq!(unfinalized.pull_concurrency, 6);
    assert!(unfinalized.pull_calibrated_at.is_none());

    db.save_drive_calibrated_concurrency("drv_1", 10, true)
        .await
        .unwrap();
    let finalized = db.get_drive("drv_1").await.unwrap().unwrap();
    assert_eq!(finalized.pull_concurrency, 10);
    assert!(finalized.pull_calibrated_at.is_some());

    let mut manual_drv = finalized;
    manual_drv.pull_concurrency_mode = "manual".to_string();
    manual_drv.pull_concurrency = 4;
    db.upsert_drive(&manual_drv).await.unwrap();
    db.save_drive_calibrated_concurrency("drv_1", 16, true)
        .await
        .unwrap();
    assert_eq!(
        db.get_drive("drv_1")
            .await
            .unwrap()
            .unwrap()
            .pull_concurrency,
        4,
        "manual pull_concurrency_mode must not be overwritten by auto-calibration"
    );

    // 4. self_uploads single & batch recording + matching semantics.
    db.run_blocking_write(|wdb| wdb.record_self_upload("up_single", "md5_single"))
        .await
        .unwrap();
    let batch_nodes = [
        make_file_node("up_b1", "drv_1", "drv_1", "Sub1.nfo", "md5_b1"),
        make_file_node("up_b2", "drv_1", "drv_1", "Sub2.nfo", "md5_b2"),
    ];
    db.run_blocking_write(move |wdb| wdb.record_self_uploads_and_upsert_nodes(&batch_nodes))
        .await
        .unwrap();

    let (match_exact, match_empty_md5, mismatch_md5, md5_map) = db
        .run_blocking(|rdb| {
            let m1 = rdb.is_self_upload("up_single", "md5_single")?;
            let m2 = rdb.is_self_upload("up_single", "")?;
            let m3 = rdb.is_self_upload("up_single", "wrong_md5")?;
            let map =
                rdb.get_self_upload_md5s_batch(&["up_single", "up_b1", "up_b2", "missing"])?;
            Ok((m1, m2, m3, map))
        })
        .await
        .unwrap();
    assert!(match_exact);
    assert!(match_empty_md5);
    assert!(!mismatch_md5);
    assert_eq!(md5_map.len(), 3);
    assert!(BlockingReadDb::is_self_upload_match(
        &md5_map, "up_b1", "md5_b1"
    ));
    assert!(BlockingReadDb::is_self_upload_match(&md5_map, "up_b2", ""));
    assert!(!BlockingReadDb::is_self_upload_match(
        &md5_map, "up_b2", "other"
    ));
    assert!(!BlockingReadDb::is_self_upload_match(
        &md5_map, "missing", ""
    ));

    // Verify token & task survive reopen.
    drop(db);
    let reopened = Database::open(&db_path).expect("reopen db");
    assert_eq!(
        reopened
            .get_drive("drv_1")
            .await
            .unwrap()
            .unwrap()
            .start_page_token,
        "tok_inc_3"
    );
    assert_eq!(
        reopened.get_task("task_1").await.unwrap().unwrap().name,
        "Movies Updated"
    );
    drop(reopened);
    drop(dir);
}

#[tokio::test]
async fn test_sync_history_retention_pruning_and_media_activity_pagination() {
    let (dir, _db_path, db) = open_temp_db("history_media_retention.db");

    // 1. sync_history retention pruning cap (500 rows) + newest-first ordering + limit.
    for i in 0..515usize {
        let stats = SyncExecutionStats {
            task_id: format!("task_{i:04}"),
            task_name: format!("Run {i}"),
            mode: "incremental".to_string(),
            strm_created: i,
            ..Default::default()
        };
        db.append_history(&stats).await.expect("append_history");
    }

    let (today_runs, total_runs) = db.count_completed_runs().await.unwrap();
    assert_eq!(total_runs, 500, "sync_history must be pruned to 500 rows");
    assert_eq!(today_runs, 500);

    let latest_5 = db.list_history(5).await.unwrap();
    assert_eq!(latest_5.len(), 5);
    let latest_ids: Vec<&str> = latest_5.iter().map(|(_, s)| s.task_id.as_str()).collect();
    assert_eq!(
        latest_ids,
        vec![
            "task_0514",
            "task_0513",
            "task_0512",
            "task_0511",
            "task_0510"
        ]
    );

    let all_retained = db.list_history(600).await.unwrap();
    assert_eq!(all_retained.len(), 500);
    assert_eq!(
        all_retained.last().unwrap().1.task_id,
        "task_0015",
        "oldest 15 runs (0..15) must have been pruned"
    );

    // 2. media_activity: empty batch no-op, empty action filter, 600-row retention, action filtering & limit.
    db.append_media_activities(&[]).await.expect("empty no-op");
    assert!(db.list_media_activities(&[], 10).await.unwrap().is_empty());

    let now_ts = Utc::now().to_rfc3339();
    let old_ts = (Utc::now() - Duration::days(3)).to_rfc3339();
    let mut batch = Vec::with_capacity(620);
    for i in 0..610 {
        batch.push(make_media_activity(
            &old_ts,
            "t_old",
            "added",
            &format!("OldShow-{i:04}"),
            &format!("OldShow_{i:04}.mkv"),
        ));
    }
    // Final 10 rows are today with mixed actions to test filtering, pagination, and today counts.
    let today_actions = [
        ("added", "TodayAdd1"),
        ("updated", "TodayUpd1"),
        ("deleted", "TodayDel1"),
        ("folder_deleted", "TodayFdel1"),
        ("spared", "TodaySpared1"),
        ("added", "TodayAdd2"),
        ("deleted", "TodayDel2"),
        ("updated", "TodayUpd2"),
        ("folder_deleted", "TodayFdel2"),
        ("added", "TodayAdd3"),
    ];
    for (idx, (action, title)) in today_actions.iter().enumerate() {
        batch.push(make_media_activity(
            &now_ts,
            "t_today",
            action,
            title,
            &format!("{title}_{idx}.mkv"),
        ));
    }

    db.append_media_activities(&batch)
        .await
        .expect("append_media_activities");

    // Verify 600-row retention cap across all actions.
    let all_activities = db
        .list_media_activities(
            &["added", "updated", "deleted", "folder_deleted", "spared"],
            1000,
        )
        .await
        .unwrap();
    assert_eq!(
        all_activities.len(),
        600,
        "media_activity must be pruned to 600 rows"
    );
    assert_eq!(all_activities[0].media_title, "TodayAdd3");
    assert_eq!(
        all_activities.last().unwrap().media_title,
        "OldShow-0020",
        "oldest 20 records must be pruned"
    );

    // Paginated multi-action query: deleted + folder_deleted ordered by id DESC.
    let del_page = db
        .list_media_activities(&["deleted", "folder_deleted"], 2)
        .await
        .unwrap();
    let del_titles: Vec<&str> = del_page.iter().map(|r| r.media_title.as_str()).collect();
    assert_eq!(del_titles, vec!["TodayFdel2", "TodayDel2"]);

    let all_del = db
        .list_media_activities(&["deleted", "folder_deleted"], 10)
        .await
        .unwrap();
    let all_del_titles: Vec<&str> = all_del.iter().map(|r| r.media_title.as_str()).collect();
    assert_eq!(
        all_del_titles,
        vec!["TodayFdel2", "TodayDel2", "TodayFdel1", "TodayDel1"]
    );

    // Today's counters: added+updated = 5, deleted+folder_deleted = 4 (spared excluded).
    let (today_added, today_deleted) = db.count_today_media_activities().await.unwrap();
    assert_eq!(today_added, 5);
    assert_eq!(today_deleted, 4);

    drop(db);
    drop(dir);
}

#[tokio::test]
async fn test_workflow_crud_run_history_retention_and_cascade_delete() {
    let (dir, db_path, db) = open_temp_db("workflows_and_runs.db");

    assert!(db.get_workflow("missing_wf").await.unwrap().is_none());

    let mut wf_a = make_workflow("wf_a", "Nightly Sync");
    let wf_b = make_workflow("wf_b", "Webhook Refresh");
    db.upsert_workflow(&wf_a).await.expect("upsert wf_a");
    db.upsert_workflow(&wf_b).await.expect("upsert wf_b");

    let list = db.list_workflows().await.unwrap();
    let wf_ids: Vec<&str> = list.iter().map(|w| w.id.as_str()).collect();
    assert_eq!(wf_ids, vec!["wf_a", "wf_b"]);

    wf_a.name = "Nightly Sync v2".to_string();
    wf_a.last_status = "success".to_string();
    db.upsert_workflow(&wf_a).await.expect("update wf_a");
    let got_a = db.get_workflow("wf_a").await.unwrap().expect("wf_a");
    assert_eq!(got_a.name, "Nightly Sync v2");
    assert_eq!(got_a.nodes.len(), 2);
    assert_eq!(got_a.edges.len(), 1);

    // Seed 310 runs across wf_a and wf_b with deterministic ascending timestamps so global 300-row
    // retention pruning drops the oldest 10 runs (0..10).
    let base_time = DateTime::parse_from_rfc3339("2026-06-01T00:00:00Z")
        .unwrap()
        .with_timezone(&Utc);
    for i in 0..310i64 {
        let wf_id = if i % 2 == 0 { "wf_a" } else { "wf_b" };
        let run = make_workflow_run(
            &format!("run_{i:04}"),
            wf_id,
            base_time + Duration::seconds(i),
            if i % 10 == 0 { "failed" } else { "success" },
        );
        db.append_workflow_run(&run)
            .await
            .expect("append_workflow_run");
    }

    // Overwrite an existing run ID in place (INSERT OR REPLACE).
    let updated_run = make_workflow_run(
        "run_0308",
        "wf_a",
        base_time + Duration::seconds(308),
        "partial",
    );
    db.append_workflow_run(&updated_run)
        .await
        .expect("replace existing run");

    let runs_a = db.list_workflow_runs("wf_a", 500).await.unwrap();
    let runs_b = db.list_workflow_runs("wf_b", 500).await.unwrap();
    assert_eq!(
        runs_a.len() + runs_b.len(),
        300,
        "global workflow_runs retention cap must keep exactly 300 rows"
    );
    assert_eq!(runs_a.len(), 150);
    assert_eq!(runs_b.len(), 150);
    assert_eq!(runs_a[0].id, "run_0308");
    assert_eq!(runs_a[0].status, "partial");
    assert_eq!(runs_a.last().unwrap().id, "run_0010");
    assert_eq!(runs_b[0].id, "run_0309");
    assert_eq!(runs_b.last().unwrap().id, "run_0011");

    // Limit parameter bounds result count and preserves created_at DESC ordering.
    let top3_b = db.list_workflow_runs("wf_b", 3).await.unwrap();
    let top3_ids: Vec<&str> = top3_b.iter().map(|r| r.id.as_str()).collect();
    assert_eq!(top3_ids, vec!["run_0309", "run_0307", "run_0305"]);

    // Deleting wf_a cascades to its workflow_runs while leaving wf_b and its runs intact.
    db.delete_workflow("wf_a").await.expect("delete wf_a");
    assert!(db.get_workflow("wf_a").await.unwrap().is_none());
    assert!(db.list_workflow_runs("wf_a", 10).await.unwrap().is_empty());
    assert!(db.get_workflow("wf_b").await.unwrap().is_some());
    assert_eq!(db.list_workflow_runs("wf_b", 500).await.unwrap().len(), 150);

    // Persistence across reopen.
    drop(db);
    let reopened = Database::open(&db_path).expect("reopen workflows db");
    assert_eq!(reopened.list_workflows().await.unwrap().len(), 1);
    assert_eq!(
        reopened
            .list_workflow_runs("wf_b", 500)
            .await
            .unwrap()
            .len(),
        150
    );
    drop(reopened);
    drop(dir);
}

#[tokio::test]
async fn test_pending_approval_queue_dedup_ordering_and_take_transitions() {
    let (dir, db_path, db) = open_temp_db("pending_approvals_queue.db");

    assert!(db
        .get_pending_approval("missing_batch")
        .await
        .unwrap()
        .is_none());
    assert!(db
        .take_pending_approval("missing_batch")
        .await
        .unwrap()
        .is_none());

    let batch_1 = PendingApprovalBatch {
        id: "appr_1".to_string(),
        kind: ApprovalBatchKind::DeleteCircuitBreaker,
        task_id: "task_a".to_string(),
        task_name: "Task A".to_string(),
        created_at: Utc::now(),
        reason: "circuit breaker count".to_string(),
        breaker_meta: None,
        delete_strm_paths: vec!["/strm/b.strm".to_string(), "/strm/a.strm".to_string()],
        delete_folder_paths: vec!["/strm/dir2".to_string(), "/strm/dir1".to_string()],
        delete_meta_paths: Vec::new(),
        oversized_meta_items: Vec::new(),
        media_migration_items: Vec::new(),
    };
    db.save_pending_approval(&batch_1)
        .await
        .expect("save batch_1");

    // Saving a new batch for the same task with the exact same paths in a different order
    // must deduplicate and replace batch_1.
    let batch_1_dup = PendingApprovalBatch {
        id: "appr_1_replaced".to_string(),
        kind: ApprovalBatchKind::DeleteCircuitBreaker,
        task_id: "task_a".to_string(),
        task_name: "Task A".to_string(),
        created_at: Utc::now(),
        reason: "circuit breaker retry".to_string(),
        breaker_meta: None,
        delete_strm_paths: vec!["/strm/a.strm".to_string(), "/strm/b.strm".to_string()],
        delete_folder_paths: vec!["/strm/dir1".to_string(), "/strm/dir2".to_string()],
        delete_meta_paths: Vec::new(),
        oversized_meta_items: Vec::new(),
        media_migration_items: Vec::new(),
    };
    db.save_pending_approval(&batch_1_dup)
        .await
        .expect("save deduplicated batch");

    assert!(
        db.get_pending_approval("appr_1").await.unwrap().is_none(),
        "earlier duplicate batch id must be removed"
    );
    assert!(db
        .get_pending_approval("appr_1_replaced")
        .await
        .unwrap()
        .is_some());

    // Distinct task_id with the same paths is NOT a duplicate; distinct paths for task_a is NOT a duplicate.
    let batch_other_task = PendingApprovalBatch {
        id: "appr_other_task".to_string(),
        kind: ApprovalBatchKind::DeleteCircuitBreaker,
        task_id: "task_b".to_string(),
        task_name: "Task B".to_string(),
        created_at: Utc::now(),
        reason: "circuit breaker ratio".to_string(),
        breaker_meta: None,
        delete_strm_paths: vec!["/strm/a.strm".to_string(), "/strm/b.strm".to_string()],
        delete_folder_paths: vec!["/strm/dir1".to_string(), "/strm/dir2".to_string()],
        delete_meta_paths: Vec::new(),
        oversized_meta_items: Vec::new(),
        media_migration_items: Vec::new(),
    };
    let batch_diff_paths = PendingApprovalBatch {
        id: "appr_diff_paths".to_string(),
        kind: ApprovalBatchKind::DeleteCircuitBreaker,
        task_id: "task_a".to_string(),
        task_name: "Task A".to_string(),
        created_at: Utc::now(),
        reason: "circuit breaker different set".to_string(),
        breaker_meta: None,
        delete_strm_paths: vec!["/strm/c.strm".to_string()],
        delete_folder_paths: Vec::new(),
        delete_meta_paths: Vec::new(),
        oversized_meta_items: Vec::new(),
        media_migration_items: Vec::new(),
    };
    db.save_pending_approval(&batch_other_task).await.unwrap();
    db.save_pending_approval(&batch_diff_paths).await.unwrap();

    // list_pending_approvals returns newest first (ORDER BY rowid DESC).
    let queue = db.list_pending_approvals().await.unwrap();
    let queue_ids: Vec<&str> = queue.iter().map(|b| b.id.as_str()).collect();
    assert_eq!(
        queue_ids,
        vec!["appr_diff_paths", "appr_other_task", "appr_1_replaced"]
    );

    // Distinct delete_meta_paths for the same task and STRM/folder set must NOT deduplicate,
    // while identical sorted delete_meta_paths MUST deduplicate.
    let batch_with_meta_a = PendingApprovalBatch {
        id: "appr_meta_a".to_string(),
        kind: ApprovalBatchKind::DeleteCircuitBreaker,
        task_id: "task_a".to_string(),
        task_name: "Task A".to_string(),
        created_at: Utc::now(),
        reason: "meta set a".to_string(),
        breaker_meta: None,
        delete_strm_paths: vec!["/strm/a.strm".to_string(), "/strm/b.strm".to_string()],
        delete_folder_paths: vec!["/strm/dir1".to_string(), "/strm/dir2".to_string()],
        delete_meta_paths: vec!["/strm/b.nfo".to_string(), "/strm/a.nfo".to_string()],
        oversized_meta_items: Vec::new(),
        media_migration_items: Vec::new(),
    };
    db.save_pending_approval(&batch_with_meta_a).await.unwrap();
    assert!(
        db.get_pending_approval("appr_1_replaced")
            .await
            .unwrap()
            .is_some(),
        "batch with different delete_meta_paths must not evict earlier batch"
    );

    let batch_with_meta_a_dup = PendingApprovalBatch {
        id: "appr_meta_a_replaced".to_string(),
        kind: ApprovalBatchKind::DeleteCircuitBreaker,
        task_id: "task_a".to_string(),
        task_name: "Task A".to_string(),
        created_at: Utc::now(),
        reason: "meta set a duplicate".to_string(),
        breaker_meta: None,
        delete_strm_paths: vec!["/strm/b.strm".to_string(), "/strm/a.strm".to_string()],
        delete_folder_paths: vec!["/strm/dir2".to_string(), "/strm/dir1".to_string()],
        delete_meta_paths: vec!["/strm/a.nfo".to_string(), "/strm/b.nfo".to_string()],
        oversized_meta_items: Vec::new(),
        media_migration_items: Vec::new(),
    };
    db.save_pending_approval(&batch_with_meta_a_dup)
        .await
        .unwrap();
    assert!(db
        .get_pending_approval("appr_meta_a")
        .await
        .unwrap()
        .is_none());
    assert!(db
        .get_pending_approval("appr_meta_a_replaced")
        .await
        .unwrap()
        .is_some());
    let _ = db
        .take_pending_approval("appr_meta_a_replaced")
        .await
        .unwrap();

    // take_pending_approval consumes a batch exactly once (cannot be double-taken).
    let taken = db
        .take_pending_approval("appr_other_task")
        .await
        .expect("take_pending_approval")
        .expect("batch must be returned on first take");
    assert_eq!(taken.task_id, "task_b");
    assert!(db
        .get_pending_approval("appr_other_task")
        .await
        .unwrap()
        .is_none());
    assert!(db
        .take_pending_approval("appr_other_task")
        .await
        .unwrap()
        .is_none());

    // Remaining batches survive database reopen.
    drop(db);
    let reopened = Database::open(&db_path).expect("reopen pending approvals db");
    let remaining = reopened.list_pending_approvals().await.unwrap();
    let remaining_ids: Vec<&str> = remaining.iter().map(|b| b.id.as_str()).collect();
    assert_eq!(remaining_ids, vec!["appr_diff_paths", "appr_1_replaced"]);
    drop(reopened);
    drop(dir);
}

#[tokio::test]
async fn test_kv_store_boundaries_and_drive_tree_cascade_cleanup() {
    let (dir, db_path, db) = open_temp_db("kv_and_cascade.db");

    // Missing KV key returns None; empty string and Unicode values round-trip and overwrite cleanly.
    assert_eq!(db.get_kv("missing_key").await.unwrap(), None);
    db.set_kv("empty_val", "").await.unwrap();
    assert_eq!(db.get_kv("empty_val").await.unwrap().as_deref(), Some(""));

    db.set_kv("unicode_key", "初始值-🎬").await.unwrap();
    assert_eq!(
        db.get_kv("unicode_key").await.unwrap().as_deref(),
        Some("初始值-🎬")
    );
    db.set_kv("unicode_key", "更新值-📺").await.unwrap();
    assert_eq!(
        db.get_kv("unicode_key").await.unwrap().as_deref(),
        Some("更新值-📺")
    );

    // OversizedMeta and MediaMigration approval batches plus ignored oversized metadata persist across reopen.
    let oversized = PendingApprovalBatch {
        id: "appr_oversized_1".to_string(),
        kind: ApprovalBatchKind::OversizedMeta,
        task_id: "task_ov".to_string(),
        task_name: "Task Oversized".to_string(),
        created_at: Utc::now(),
        reason: "oversized meta".to_string(),
        breaker_meta: None,
        delete_strm_paths: Vec::new(),
        delete_folder_paths: Vec::new(),
        delete_meta_paths: Vec::new(),
        oversized_meta_items: vec![PendingOversizedMetaItem {
            item_key: "drv_ov:f1".to_string(),
            drive_id: "drv_ov".to_string(),
            file_id: "f1".to_string(),
            rel_path: "Movie/Poster.jpg".to_string(),
            full_cloud_path: "/Drive/Movie/Poster.jpg".to_string(),
            dst_path: "/strm/Movie/Poster.jpg".to_string(),
            local_mount_root: String::new(),
            use_local_mount: false,
            file_size: 150 * 1024 * 1024,
            limit_mb: 100,
        }],
        media_migration_items: Vec::new(),
    };
    let migration = PendingApprovalBatch {
        id: "appr_mig_1".to_string(),
        kind: ApprovalBatchKind::MediaMigration,
        task_id: "task_ov".to_string(),
        task_name: "Task Oversized".to_string(),
        created_at: Utc::now(),
        reason: "media migration".to_string(),
        breaker_meta: None,
        delete_strm_paths: Vec::new(),
        delete_folder_paths: Vec::new(),
        delete_meta_paths: Vec::new(),
        oversized_meta_items: Vec::new(),
        media_migration_items: Vec::new(),
    };
    db.save_pending_approval(&oversized).await.unwrap();
    db.save_pending_approval(&migration).await.unwrap();
    db.record_ignored_oversized_meta("task_ov", vec![("drv_ov:f2".to_string(), 999_999)])
        .await
        .unwrap();

    // Seeding a drive tree and deleting the drive removes all associated cloud_nodes.
    let acc = make_account("acc_cas", "CascadeAcc", GoogleAuthType::OAuth);
    db.upsert_account(&acc).await.unwrap();
    let drv = make_drive("drv_cas", "acc_cas", "CascadeDrive");
    db.upsert_drive(&drv).await.unwrap();
    db.replace_drive_tree(
        &drv,
        &[CloudNode {
            id: "node_cas_1".to_string(),
            drive_id: "drv_cas".to_string(),
            parent_id: "drv_cas".to_string(),
            name: "Video.mkv".to_string(),
            mime_type: "video/x-matroska".to_string(),
            is_dir: false,
            size: 4096,
            md5_checksum: "md5_cas".to_string(),
            modified_time: 1_700_000_000,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
            trashed: false,
        }],
    )
    .await
    .unwrap();
    let seeded_nodes = db.list_all_drive_nodes("drv_cas").await.unwrap();
    assert_eq!(
        seeded_nodes.len(),
        2,
        "replace_drive_tree stores synthetic drive root plus seeded file node"
    );
    assert!(seeded_nodes.iter().any(|n| n.id == "node_cas_1"));

    db.delete_drive("drv_cas").await.unwrap();
    assert!(db.get_drive("drv_cas").await.unwrap().is_none());
    assert!(
        db.list_all_drive_nodes("drv_cas").await.unwrap().is_empty(),
        "deleting a drive must cascade-remove its cloud_nodes"
    );

    // Reopen database and verify KV entries, approval kinds, and ignored metadata persisted.
    drop(db);
    let reopened = Database::open(&db_path).expect("reopen kv_and_cascade db");
    assert_eq!(
        reopened.get_kv("empty_val").await.unwrap().as_deref(),
        Some("")
    );
    assert_eq!(
        reopened.get_kv("unicode_key").await.unwrap().as_deref(),
        Some("更新值-📺")
    );
    let reopened_ov = reopened
        .get_pending_approval("appr_oversized_1")
        .await
        .unwrap()
        .expect("oversized batch persisted");
    assert_eq!(reopened_ov.kind, ApprovalBatchKind::OversizedMeta);
    assert_eq!(reopened_ov.oversized_meta_items.len(), 1);
    assert_eq!(reopened_ov.oversized_meta_items[0].item_key, "drv_ov:f1");

    let reopened_mig = reopened
        .get_pending_approval("appr_mig_1")
        .await
        .unwrap()
        .expect("migration batch persisted");
    assert_eq!(reopened_mig.kind, ApprovalBatchKind::MediaMigration);

    let ignored = reopened
        .list_ignored_oversized_meta("task_ov")
        .await
        .unwrap();
    assert_eq!(ignored.get("drv_ov:f2"), Some(&999_999));

    drop(reopened);
    drop(dir);
}

#[tokio::test]
async fn test_concurrent_writers_atomic_approval_take_and_idempotent_deletes() {
    let (dir, db_path, db) = open_temp_db("concurrent_and_idempotent.db");

    // Concurrent KV and task writers must serialize cleanly under SQLite WAL + busy_timeout.
    let mut writer_handles = Vec::new();
    for idx in 0..8usize {
        let db_c = db.clone();
        writer_handles.push(tokio::spawn(async move {
            let key = format!("concurrent_k_{}", idx);
            let val = format!("concurrent_v_{}", idx);
            db_c.set_kv(&key, &val).await.expect("concurrent set_kv");
            let task = make_task(
                &format!("task_conc_{}", idx),
                &format!("T{}", idx),
                "drv_conc",
                &format!("/strm/conc/{}", idx),
            );
            db_c.upsert_task(&task)
                .await
                .expect("concurrent upsert_task");
        }));
    }
    for handle in writer_handles {
        handle.await.expect("writer task should not panic");
    }

    for idx in 0..8usize {
        let got = db.get_kv(&format!("concurrent_k_{}", idx)).await.unwrap();
        assert_eq!(
            got.as_deref(),
            Some(format!("concurrent_v_{}", idx).as_str())
        );
    }
    assert_eq!(db.list_tasks().await.unwrap().len(), 8);

    // Racing take_pending_approval on the same ID must hand the batch to exactly one caller.
    let race_batch = PendingApprovalBatch {
        id: "appr_race_once".to_string(),
        kind: ApprovalBatchKind::DeleteCircuitBreaker,
        task_id: "task_conc_0".to_string(),
        task_name: "T0".to_string(),
        created_at: Utc::now(),
        reason: "race check".to_string(),
        breaker_meta: None,
        delete_strm_paths: vec!["/strm/conc/0/a.strm".to_string()],
        delete_folder_paths: Vec::new(),
        delete_meta_paths: Vec::new(),
        oversized_meta_items: Vec::new(),
        media_migration_items: Vec::new(),
    };
    db.save_pending_approval(&race_batch).await.unwrap();

    let barrier = std::sync::Arc::new(tokio::sync::Barrier::new(6));
    let mut take_handles = Vec::new();
    for _ in 0..6 {
        let db_c = db.clone();
        let bar_c = barrier.clone();
        take_handles.push(tokio::spawn(async move {
            bar_c.wait().await;
            db_c.take_pending_approval("appr_race_once")
                .await
                .expect("take_pending_approval should not error")
        }));
    }
    let mut winners = 0usize;
    for handle in take_handles {
        if handle.await.unwrap().is_some() {
            winners += 1;
        }
    }
    assert_eq!(
        winners, 1,
        "exactly one concurrent caller must win take_pending_approval"
    );
    assert!(db
        .get_pending_approval("appr_race_once")
        .await
        .unwrap()
        .is_none());

    // Deleting nonexistent entities must be idempotent and never error.
    db.delete_account("nonexistent_acc").await.unwrap();
    db.delete_drive("nonexistent_drv").await.unwrap();
    db.delete_task("nonexistent_task").await.unwrap();
    db.delete_workflow("nonexistent_wf").await.unwrap();
    assert!(db
        .take_pending_approval("nonexistent_appr")
        .await
        .unwrap()
        .is_none());

    // Repeated open/close cycles on an already-migrated DB must preserve existing records.
    drop(db);
    for _ in 0..2 {
        let reopened = Database::open(&db_path).expect("idempotent reopen");
        assert_eq!(reopened.list_tasks().await.unwrap().len(), 8);
        assert_eq!(
            reopened.get_kv("concurrent_k_7").await.unwrap().as_deref(),
            Some("concurrent_v_7")
        );
        drop(reopened);
    }
    drop(dir);
}

#[tokio::test]
async fn test_wal_checkpoint_reopen_and_integrity_check() {
    let (dir, db_path, db) = open_temp_db("wal_checkpoint_integrity.db");

    db.set_kv("checkpoint_key_1", "alpha")
        .await
        .expect("write checkpoint_key_1");
    db.set_kv("checkpoint_key_2", "beta")
        .await
        .expect("write checkpoint_key_2");
    drop(db);

    // Force a TRUNCATE checkpoint and run PRAGMA integrity_check on an independent connection.
    {
        let conn = Connection::open(&db_path).expect("open sqlite for checkpoint");
        let (busy, _log, _checkpointed): (i64, i64, i64) = conn
            .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?))
            })
            .expect("run wal_checkpoint(TRUNCATE)");
        assert_eq!(busy, 0, "checkpoint must complete without busy frames");

        let integrity: String = conn
            .query_row("PRAGMA integrity_check", [], |r| r.get(0))
            .expect("run PRAGMA integrity_check");
        assert_eq!(integrity, "ok");
    }

    // Reopen through Database and verify WAL mode and persisted KV entries remain intact.
    let reopened = Database::open(&db_path).expect("reopen after WAL checkpoint");
    assert_eq!(
        reopened
            .get_kv("checkpoint_key_1")
            .await
            .expect("read checkpoint_key_1")
            .as_deref(),
        Some("alpha")
    );
    assert_eq!(
        reopened
            .get_kv("checkpoint_key_2")
            .await
            .expect("read checkpoint_key_2")
            .as_deref(),
        Some("beta")
    );
    drop(reopened);
    drop(dir);
}
