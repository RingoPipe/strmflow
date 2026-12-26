use super::super::*;
use super::*;
use crate::api::test_support::*;
use crate::api::*;
use axum::body::Body;
use axum::http::{header, Request, StatusCode};
use serde_json::json;
use std::sync::Arc;
use std::time::Duration;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn test_emby_delete_webhook_respects_blocking_fs_semaphore_and_confinement() {
    use tower::ServiceExt;
    let tmp = tempfile::TempDir::new().unwrap();
    let strm_root = tmp.path().join("strm_root");
    let outside_dir = tmp.path().join("outside");
    std::fs::create_dir_all(&strm_root).unwrap();
    std::fs::create_dir_all(&outside_dir).unwrap();

    let confined_strm = strm_root.join("Movie.strm");
    let outside_strm = outside_dir.join("Secret.strm");
    std::fs::write(&confined_strm, "/mnt/media/Movie.mkv").unwrap();
    std::fs::write(&outside_strm, "/mnt/media/Secret.mkv").unwrap();

    let mut cfg = AppConfig::default();
    cfg.emby_webhook.callback_secret = "sem_secret".into();
    cfg.emby_webhook.sync_delete_enabled = true;
    cfg.emby_servers.push(EmbyServerConfig {
        id: "emby1".into(),
        name: "Emby".into(),
        server_type: crate::models::MediaServerType::Emby,
        enabled: true,
        host: "http://127.0.0.1:8096".into(),
        public_host: String::new(),
        api_key: String::new(),
        time_delay: 1,
        refresh_on_strm: true,
        refresh_on_metadata: true,
        refresh_on_wash: true,
        sync_subtitles_via_strm_assistant: false,
        path_mappings: vec![PathRule {
            from_prefix: strm_root.to_string_lossy().to_string(),
            to_prefix: "/emby_strm".into(),
        }],
    });

    let mut state = build_test_api_state(tmp.path(), &cfg);
    let task = sample_sync_task("t_emby_sem", &strm_root.to_string_lossy());
    state.coord.db.upsert_task(&task).await.unwrap();
    let bounded_sem = Arc::new(tokio::sync::Semaphore::new(1));
    state.blocking_fs_semaphore = Arc::clone(&bounded_sem);

    // Hold the sole semaphore permit so the webhook must wait before running blocking FS ops.
    let held_permit = bounded_sem.clone().acquire_owned().await.unwrap();
    let app = build_router(state);

    let confined_payload = json!({
        "Event": "library.deleted",
        "Item": {
            "Name": "Movie",
            "Path": "/emby_strm/Movie.strm"
        }
    });
    let app_req = app.clone();
    let mut handle = tokio::spawn(async move {
        app_req
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/webhook/emby?token=sem_secret")
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(confined_payload.to_string()))
                    .unwrap(),
            )
            .await
            .unwrap()
    });

    assert!(
        tokio::time::timeout(Duration::from_millis(80), &mut handle)
            .await
            .is_err(),
        "Emby delete webhook must wait when blocking_fs_semaphore is exhausted"
    );
    assert!(confined_strm.exists());

    drop(held_permit);
    let resp = tokio::time::timeout(Duration::from_secs(2), handle)
        .await
        .expect("Emby delete webhook must complete once permit is released")
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    assert!(!confined_strm.exists());

    // Confinement check: outside STRM must remain untouched.
    let outside_payload = json!({
        "Event": "library.deleted",
        "Item": {
            "Name": "Secret",
            "Path": outside_strm.to_string_lossy().to_string()
        }
    });
    let resp2 = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/webhook/emby?token=sem_secret")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(outside_payload.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp2.status(), StatusCode::OK);
    assert!(
        outside_strm.exists(),
        "Emby delete webhook must preserve STRM root confinement"
    );
}

#[tokio::test]
async fn test_emby_delete_webhook_supports_secondary_server_trailing_slash_and_confinement() {
    let tmp = tempfile::TempDir::new().unwrap();
    let strm_root_primary = tmp.path().join("strm_primary");
    let strm_root_secondary = tmp.path().join("strm_secondary");
    let sibling_dir = tmp.path().join("strm_secondary2");
    std::fs::create_dir_all(strm_root_primary.join("ShowA")).unwrap();
    std::fs::create_dir_all(strm_root_secondary.join("Anime")).unwrap();
    std::fs::create_dir_all(sibling_dir.join("Anime")).unwrap();

    let sec_ep1 = strm_root_secondary.join("Anime").join("ep1.strm");
    let sec_ep2 = strm_root_secondary.join("Anime").join("ep2.strm");
    let sibling_ep = sibling_dir.join("Anime").join("keep.strm");
    std::fs::write(&sec_ep1, "http://example.com/ep1.mkv").unwrap();
    std::fs::write(&sec_ep2, "http://example.com/ep2.mkv").unwrap();
    std::fs::write(&sibling_ep, "http://example.com/keep.mkv").unwrap();

    let mut cfg = AppConfig::default();
    cfg.emby_webhook.callback_secret = "multi-secret".into();
    cfg.emby_webhook.sync_delete_enabled = true;
    cfg.emby_servers = vec![
        EmbyServerConfig {
            id: "emby-1".into(),
            name: "PrimaryEmby".into(),
            server_type: crate::models::MediaServerType::Emby,
            enabled: true,
            host: "http://127.0.0.1:8096".into(),
            public_host: String::new(),
            api_key: String::new(),
            time_delay: 1,
            refresh_on_strm: true,
            refresh_on_metadata: true,
            refresh_on_wash: true,
            sync_subtitles_via_strm_assistant: false,
            path_mappings: vec![PathRule {
                from_prefix: format!("{}/", strm_root_primary.to_string_lossy()),
                to_prefix: "/media/primary/".into(),
            }],
        },
        EmbyServerConfig {
            id: "emby-2".into(),
            name: "SecondaryEmby".into(),
            server_type: crate::models::MediaServerType::Emby,
            enabled: true,
            host: "http://127.0.0.1:8097".into(),
            public_host: String::new(),
            api_key: String::new(),
            time_delay: 1,
            refresh_on_strm: true,
            refresh_on_metadata: true,
            refresh_on_wash: true,
            sync_subtitles_via_strm_assistant: false,
            path_mappings: vec![PathRule {
                from_prefix: format!("{}/", strm_root_secondary.to_string_lossy()),
                to_prefix: "/media/secondary/".into(),
            }],
        },
    ];

    let state = build_test_api_state(tmp.path(), &cfg);
    let task_primary = sample_sync_task("t_pri", &strm_root_primary.to_string_lossy());
    let task_secondary = sample_sync_task("t_sec", &strm_root_secondary.to_string_lossy());
    state.coord.db.upsert_task(&task_primary).await.unwrap();
    state.coord.db.upsert_task(&task_secondary).await.unwrap();

    // Secondary server matched via payload Server.Name with trailing-slash mapping.
    let status1 = send_emby_webhook_request(
        state.clone(),
        "/api/webhook/emby?token=multi-secret",
        json!({
            "Event": "library.deleted",
            "Server": { "Id": "remote-emby-2", "Name": "SecondaryEmby" },
            "Item": { "Name": "Ep1", "Path": "/media/secondary/Anime/ep1.strm" }
        }),
    )
    .await;
    assert_eq!(status1, StatusCode::OK);
    assert!(
        !sec_ep1.exists(),
        "secondary server confined .strm must be deleted via payload server match"
    );

    // Secondary server matched via optional server_id query parameter.
    let status2 = send_emby_webhook_request(
        state.clone(),
        "/api/webhook/emby?token=multi-secret&server_id=emby-2",
        json!({
            "Event": "library.deleted",
            "Item": { "Name": "Ep2", "Path": "/media/secondary/Anime/ep2.strm" }
        }),
    )
    .await;
    assert_eq!(status2, StatusCode::OK);
    assert!(
        !sec_ep2.exists(),
        "secondary server confined .strm must be deleted via server_id query parameter"
    );

    // Sibling prefix must never rewrite into strm_root_secondary and remains untouched.
    let status3 = send_emby_webhook_request(
        state.clone(),
        "/api/webhook/emby?token=multi-secret&server_id=emby-2",
        json!({
            "Event": "library.deleted",
            "Item": { "Name": "Keep", "Path": "/media/secondary2/Anime/keep.strm" }
        }),
    )
    .await;
    assert_eq!(status3, StatusCode::OK);
    assert!(
        sibling_ep.exists(),
        "sibling directory .strm outside configured roots must remain untouched"
    );

    state.coord.shutdown_log_writer().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn test_emby_delete_webhook_guards_locks_subtitles_and_circuit_breaker() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let default_root = tmp.path().join("default_root");
    let task_base = tmp.path().join("task_base");
    let mapping_override = tmp.path().join("mapped_anime");
    std::fs::create_dir_all(default_root.join("Movie")).unwrap();
    std::fs::create_dir_all(&task_base).unwrap();
    std::fs::create_dir_all(mapping_override.join("Show")).unwrap();

    let default_strm = default_root.join("Movie").join("Film.strm");
    let default_nfo = default_root.join("Movie").join("Film.nfo");
    let default_srt = default_root.join("Movie").join("Film.zh.srt");
    std::fs::write(&default_strm, "/mnt/Movie/Film.mkv").unwrap();
    std::fs::write(&default_nfo, "<movie/>").unwrap();
    std::fs::write(&default_srt, "1\n00:00:01,000 --> 00:00:02,000\nhi\n").unwrap();

    let ep1_strm = mapping_override.join("Show").join("Ep01.strm");
    let ep1_nfo = mapping_override.join("Show").join("Ep01.nfo");
    let ep1_srt = mapping_override.join("Show").join("Ep01.zh.srt");
    let ep2_strm = mapping_override.join("Show").join("Ep02.strm");
    let ep3_strm = mapping_override.join("Show").join("Ep03.strm");
    let ep4_strm = mapping_override.join("Show").join("Ep04.strm");
    std::fs::write(&ep1_strm, "/mnt/Show/Ep01.mkv").unwrap();
    std::fs::write(&ep1_nfo, "<episodedetails/>").unwrap();
    std::fs::write(&ep1_srt, "1\n00:00:01,000 --> 00:00:02,000\nsub\n").unwrap();
    std::fs::write(&ep2_strm, "/mnt/Show/Ep02.mkv").unwrap();
    std::fs::write(&ep3_strm, "/mnt/Show/Ep03.mkv").unwrap();
    std::fs::write(&ep4_strm, "/mnt/Show/Ep04.mkv").unwrap();

    let mut cfg = AppConfig::default();
    cfg.logging.log_save_enabled = false;
    cfg.strm_defaults.default_strm_output_root = default_root.to_string_lossy().to_string();
    cfg.emby_webhook.callback_secret = "guard-secret".into();
    cfg.emby_webhook.sync_delete_enabled = true;
    cfg.emby_servers.push(EmbyServerConfig {
        id: "emby-guard".into(),
        name: "GuardEmby".into(),
        server_type: crate::models::MediaServerType::Emby,
        enabled: true,
        host: "http://127.0.0.1:8096".into(),
        public_host: String::new(),
        api_key: String::new(),
        time_delay: 1,
        refresh_on_strm: true,
        refresh_on_metadata: true,
        refresh_on_wash: true,
        sync_subtitles_via_strm_assistant: false,
        path_mappings: vec![
            PathRule {
                from_prefix: default_root.to_string_lossy().to_string(),
                to_prefix: "/emby_default".into(),
            },
            PathRule {
                from_prefix: mapping_override.to_string_lossy().to_string(),
                to_prefix: "/emby_mapped".into(),
            },
        ],
    });

    let mut state = build_test_api_state(tmp.path(), &cfg);
    state.blocking_fs_semaphore = Arc::new(tokio::sync::Semaphore::new(1));
    let mut task = sample_sync_task("t_emby_guard", &task_base.to_string_lossy());
    task.folder_mappings = vec![TaskFolderMapping {
        cloud_path: "/Drive/Anime".into(),
        cloud_folder_id: "fid_anime".into(),
        strm_sub_dir: mapping_override.to_string_lossy().to_string(),
        local_mount_path: String::new(),
    }];
    task.enable_paired_orphan_gc = true;
    task.protect_subtitles_on_delete = true;
    task.clean_empty_folders = false;
    task.circuit_breaker_enabled = true;
    task.max_delete_count = 2;
    task.max_delete_ratio = 0.9;
    state.coord.db.upsert_task(&task).await.unwrap();

    // Global default root match must protect subtitles by default.
    let status_default = send_emby_webhook_request(
        state.clone(),
        "/api/webhook/emby?token=guard-secret",
        json!({
            "Event": "library.deleted",
            "Item": { "Name": "Film", "Path": "/emby_default/Movie/Film.strm" }
        }),
    )
    .await;
    assert_eq!(status_default, StatusCode::OK);
    assert!(!default_strm.exists());
    assert!(!default_nfo.exists(), "paired .nfo should be GC'd");
    assert!(
        default_srt.exists(),
        "global default root delete must protect subtitles by default"
    );

    // Hold strm_dir_locks on the mapped folder root and verify library.deleted waits.
    let held_guard = state
        .coord
        .lock_for_strm_dirs_cancellable(std::slice::from_ref(&mapping_override), None)
        .await
        .unwrap();
    let state_bg = state.clone();
    let mut ep1_handle = tokio::spawn(async move {
        send_emby_webhook_request(
            state_bg,
            "/api/webhook/emby?token=guard-secret",
            json!({
                "Event": "library.deleted",
                "Item": { "Name": "Ep01", "Path": "/emby_mapped/Show/Ep01.strm" }
            }),
        )
        .await
    });
    assert!(
        tokio::time::timeout(Duration::from_millis(80), &mut ep1_handle)
            .await
            .is_err(),
        "Emby delete webhook must wait while strm_dir_locks is held"
    );
    assert!(ep1_strm.exists());
    // While waiting on strm_dir_locks, the webhook must NOT hold blocking_fs_semaphore.
    let free_permit = state.blocking_fs_semaphore.try_acquire();
    assert!(
        free_permit.is_ok(),
        "Emby delete webhook must release blocking_fs_semaphore before awaiting strm_dir_locks"
    );
    drop(free_permit);

    drop(held_guard);
    let status1 = tokio::time::timeout(Duration::from_secs(2), ep1_handle)
        .await
        .expect("Emby delete webhook must complete once strm_dir_locks is released")
        .unwrap();
    assert_eq!(status1, StatusCode::OK);
    assert!(!ep1_strm.exists());
    assert!(!ep1_nfo.exists());
    assert!(
        ep1_srt.exists(),
        "matched task with protect_subtitles_on_delete=true must preserve paired subtitle"
    );

    // Second delete is still within max_delete_count = 2.
    let status2 = send_emby_webhook_request(
        state.clone(),
        "/api/webhook/emby?token=guard-secret",
        json!({
            "Event": "library.deleted",
            "Item": { "Name": "Ep02", "Path": "/emby_mapped/Show/Ep02.strm" }
        }),
    )
    .await;
    assert_eq!(status2, StatusCode::OK);
    assert!(!ep2_strm.exists());

    // Third delete in the sliding window exceeds max_delete_count = 2 and must trip breaker.
    let status3 = send_emby_webhook_request(
        state.clone(),
        "/api/webhook/emby?token=guard-secret",
        json!({
            "Event": "library.deleted",
            "Item": { "Name": "Ep03", "Path": "/emby_mapped/Show/Ep03.strm" }
        }),
    )
    .await;
    assert_eq!(status3, StatusCode::OK);
    assert!(
        ep3_strm.exists(),
        "third Emby delete exceeding task max_delete_count must be halted by circuit breaker"
    );

    let pending_after_ep3 = state.coord.db.list_pending_approvals().await.unwrap();
    assert_eq!(pending_after_ep3.len(), 1);
    let emby_batch_id = pending_after_ep3[0].id.clone();

    // Seed an unrelated sync DeleteCircuitBreaker batch for the same task; Emby coalescing must not overwrite it.
    let sync_batch = PendingApprovalBatch {
        id: "sync-batch-keep".into(),
        kind: ApprovalBatchKind::DeleteCircuitBreaker,
        task_id: task.id.clone(),
        task_name: task.name.clone(),
        created_at: chrono::Utc::now(),
        reason: "全量同步触发防炸库熔断".into(),
        breaker_meta: None,
        delete_strm_paths: vec!["/other/sync_item.strm".into()],
        delete_folder_paths: Vec::new(),
        delete_meta_paths: Vec::new(),
        oversized_meta_items: Vec::new(),
        media_migration_items: Vec::new(),
    };
    state
        .coord
        .db
        .save_pending_approval(&sync_batch)
        .await
        .unwrap();

    // Fourth delete and a duplicate third delete must coalesce into the existing open Emby batch.
    for (name, path) in [
        ("Ep04", "/emby_mapped/Show/Ep04.strm"),
        ("Ep03", "/emby_mapped/Show/Ep03.strm"),
    ] {
        let status = send_emby_webhook_request(
            state.clone(),
            "/api/webhook/emby?token=guard-secret",
            json!({
                "Event": "library.deleted",
                "Item": { "Name": name, "Path": path }
            }),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
    }
    assert!(
        ep4_strm.exists(),
        "fourth Emby delete while circuit breaker is tripped must also be halted"
    );

    let pending = state.coord.db.list_pending_approvals().await.unwrap();
    assert_eq!(
        pending.len(),
        2,
        "bulk Emby deletes must coalesce into one open Emby batch while keeping sync batch intact"
    );
    let emby_batch = pending
        .iter()
        .find(|b| b.id == emby_batch_id)
        .expect("coalesced Emby batch must keep its original ID");
    assert_eq!(emby_batch.task_id, task.id);
    assert_eq!(
        emby_batch.delete_strm_paths,
        vec![
            crate::path_utils::canonicalize_clean(&ep3_strm)
                .unwrap()
                .to_string_lossy()
                .to_string(),
            crate::path_utils::canonicalize_clean(&ep4_strm)
                .unwrap()
                .to_string_lossy()
                .to_string(),
        ]
    );
    assert!(
        pending.iter().any(|b| b.id == "sync-batch-keep"),
        "non-Emby circuit-breaker batch for the same task must remain separate"
    );
    let has_delete_guard_warn = state
        .coord
        .log_ring
        .lock()
        .iter()
        .any(|l| l.level == "WARN" && l.scope == "DeleteGuard");
    assert!(
        has_delete_guard_warn,
        "circuit breaker trip on Emby webhook must emit a DeleteGuard WARN log"
    );

    state.coord.shutdown_log_writer().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn test_emby_delete_webhook_fails_closed_on_sqlite_timeout_and_shutdown_faults() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let strm_root = tmp.path().join("strm_faults");
    std::fs::create_dir_all(strm_root.join("Movie")).unwrap();

    let target_strm = strm_root.join("Movie").join("FaultCase.strm");
    std::fs::write(&target_strm, "/mnt/Movie/FaultCase.mkv").unwrap();

    let mut cfg = AppConfig::default();
    cfg.logging.log_save_enabled = false;
    cfg.strm_defaults.default_strm_output_root = strm_root.to_string_lossy().to_string();
    cfg.emby_webhook.callback_secret = "fault-secret".into();
    cfg.emby_webhook.sync_delete_enabled = true;
    cfg.emby_servers.push(EmbyServerConfig {
        id: "emby-fault".into(),
        name: "FaultEmby".into(),
        server_type: crate::models::MediaServerType::Emby,
        enabled: true,
        host: "http://127.0.0.1:8096".into(),
        public_host: String::new(),
        api_key: String::new(),
        time_delay: 1,
        refresh_on_strm: true,
        refresh_on_metadata: true,
        refresh_on_wash: true,
        sync_subtitles_via_strm_assistant: false,
        path_mappings: vec![PathRule {
            from_prefix: strm_root.to_string_lossy().to_string(),
            to_prefix: "/emby_fault".into(),
        }],
    });

    let (shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
    let mut state = build_test_api_state(tmp.path(), &cfg);
    let sem = Arc::new(tokio::sync::Semaphore::new(1));
    state.blocking_fs_semaphore = Arc::clone(&sem);
    state.coord = state
        .coord
        .with_blocking_fs_semaphore(Arc::clone(&sem))
        .with_blocking_fs_timeouts(Duration::from_millis(60), Duration::from_millis(120))
        .with_shutdown_rx(shutdown_rx);

    let task = sample_sync_task("t_emby_fault", &strm_root.to_string_lossy());
    state.coord.db.upsert_task(&task).await.unwrap();

    // Genuine missing file preserves HTTP 200.
    let status_missing = send_emby_webhook_request(
        state.clone(),
        "/api/webhook/emby?token=fault-secret",
        json!({
            "Event": "library.deleted",
            "Item": { "Name": "Missing", "Path": "/emby_fault/Movie/DoesNotExist.strm" }
        }),
    )
    .await;
    assert_eq!(status_missing, StatusCode::OK);

    // Holding strm_dir_locks beyond the interactive timeout returns HTTP 503.
    let held_lock = state
        .coord
        .lock_for_strm_dirs_cancellable(std::slice::from_ref(&strm_root), None)
        .await
        .unwrap();
    let status_lock_timeout = send_emby_webhook_request(
        state.clone(),
        "/api/webhook/emby?token=fault-secret",
        json!({
            "Event": "library.deleted",
            "Item": { "Name": "FaultCase", "Path": "/emby_fault/Movie/FaultCase.strm" }
        }),
    )
    .await;
    assert_eq!(status_lock_timeout, StatusCode::SERVICE_UNAVAILABLE);
    assert!(target_strm.exists());
    drop(held_lock);

    // Saturating blocking_fs_semaphore beyond the timeout returns HTTP 503.
    let held_permit = Arc::clone(&sem).acquire_owned().await.unwrap();
    let status_sem_timeout = send_emby_webhook_request(
        state.clone(),
        "/api/webhook/emby?token=fault-secret",
        json!({
            "Event": "library.deleted",
            "Item": { "Name": "FaultCase", "Path": "/emby_fault/Movie/FaultCase.strm" }
        }),
    )
    .await;
    assert_eq!(status_sem_timeout, StatusCode::SERVICE_UNAVAILABLE);
    assert!(target_strm.exists());
    drop(held_permit);

    // Dropping sync_tasks forces a SQLite error in list_tasks and must return HTTP 503.
    {
        let raw_conn = rusqlite::Connection::open(tmp.path().join("test.db")).unwrap();
        raw_conn.execute_batch("DROP TABLE sync_tasks;").unwrap();
    }
    let status_db_err = send_emby_webhook_request(
        state.clone(),
        "/api/webhook/emby?token=fault-secret",
        json!({
            "Event": "library.deleted",
            "Item": { "Name": "FaultCase", "Path": "/emby_fault/Movie/FaultCase.strm" }
        }),
    )
    .await;
    assert_eq!(status_db_err, StatusCode::SERVICE_UNAVAILABLE);
    assert!(
        target_strm.exists(),
        "SQLite list_tasks error must fail closed without falling back to default_strm_output_root"
    );
    let has_db_err_log = state
        .coord
        .log_ring
        .lock()
        .iter()
        .any(|l| l.level == "ERROR" && l.scope == "EmbyDeleteSync");
    assert!(
        has_db_err_log,
        "SQLite error on Emby delete webhook must emit an ERROR EmbyDeleteSync log"
    );

    // Signaling shutdown cancels the webhook and returns HTTP 503.
    shutdown_tx.send(true).unwrap();
    let status_shutdown = send_emby_webhook_request(
        state.clone(),
        "/api/webhook/emby?token=fault-secret",
        json!({
            "Event": "library.deleted",
            "Item": { "Name": "FaultCase", "Path": "/emby_fault/Movie/FaultCase.strm" }
        }),
    )
    .await;
    assert_eq!(status_shutdown, StatusCode::SERVICE_UNAVAILABLE);
    assert!(target_strm.exists());

    state.coord.shutdown_log_writer().await;
}

#[cfg(unix)]
#[tokio::test]
async fn test_emby_delete_webhook_returns_500_on_non_notfound_filesystem_io_error() {
    use std::os::unix::fs::PermissionsExt;

    struct RestoreMode {
        path: PathBuf,
    }
    impl Drop for RestoreMode {
        fn drop(&mut self) {
            let _ = std::fs::set_permissions(&self.path, std::fs::Permissions::from_mode(0o755));
        }
    }

    let tmp = tempfile::tempdir().expect("tempdir");
    let strm_root = tmp.path().join("strm_io_fault");
    let movie_dir = strm_root.join("Movie");
    std::fs::create_dir_all(&movie_dir).unwrap();
    let target_strm = movie_dir.join("Protected.strm");
    std::fs::write(&target_strm, "/mnt/Movie/Protected.mkv").unwrap();

    let mut cfg = AppConfig::default();
    cfg.logging.log_save_enabled = false;
    cfg.emby_webhook.callback_secret = "io-secret".into();
    cfg.emby_webhook.sync_delete_enabled = true;
    cfg.emby_servers.push(EmbyServerConfig {
        id: "emby-io".into(),
        name: "IoEmby".into(),
        server_type: crate::models::MediaServerType::Emby,
        enabled: true,
        host: "http://127.0.0.1:8096".into(),
        public_host: String::new(),
        api_key: String::new(),
        time_delay: 1,
        refresh_on_strm: true,
        refresh_on_metadata: true,
        refresh_on_wash: true,
        sync_subtitles_via_strm_assistant: false,
        path_mappings: vec![PathRule {
            from_prefix: strm_root.to_string_lossy().to_string(),
            to_prefix: "/emby_io".into(),
        }],
    });

    let state = build_test_api_state(tmp.path(), &cfg);
    let task = sample_sync_task("t_emby_io", &strm_root.to_string_lossy());
    state.coord.db.upsert_task(&task).await.unwrap();

    std::fs::set_permissions(&movie_dir, std::fs::Permissions::from_mode(0o555)).unwrap();
    let _restore = RestoreMode {
        path: movie_dir.clone(),
    };

    let status = send_emby_webhook_request(
        state.clone(),
        "/api/webhook/emby?token=io-secret",
        json!({
            "Event": "library.deleted",
            "Item": { "Name": "Protected", "Path": "/emby_io/Movie/Protected.strm" }
        }),
    )
    .await;
    assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
    assert!(target_strm.exists());
    let has_io_err_log = state.coord.log_ring.lock().iter().any(|l| {
        l.level == "ERROR" && l.scope == "EmbyDeleteSync" && l.message.contains("文件系统 I/O 错误")
    });
    assert!(
        has_io_err_log,
        "non-NotFound filesystem I/O error must emit an ERROR EmbyDeleteSync log"
    );

    state.coord.shutdown_log_writer().await;
}
