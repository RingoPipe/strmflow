use super::super::*;
use crate::db::Database;
use crate::gdrive::GoogleDriveHub;
use crate::integrations::IntegrationDispatcher;
use crate::models::*;
use chrono::Utc;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

#[tokio::test]
async fn test_approve_pending_batch_dispatches_emby_and_webhook_delete_events() {
    use axum::{http::StatusCode, routing::post, Json, Router};

    let tmp = tempfile::tempdir().unwrap();
    let mount_root = tmp.path().join("mount");
    let mount_anime = mount_root.join("Anime");
    let strm_root = tmp.path().join("strm");
    let anime_dir = strm_root.join("Anime");
    let deleted_folder = anime_dir.join("OldShow");
    let movies_dir = strm_root.join("Movies");
    let deleted_strm = movies_dir.join("OldMovie.strm");
    std::fs::create_dir_all(&mount_anime).unwrap();
    std::fs::create_dir_all(&deleted_folder).unwrap();
    std::fs::create_dir_all(&movies_dir).unwrap();
    std::fs::write(
        deleted_folder.join("Ep01.strm"),
        "/mnt/Anime/OldShow/Ep01.mkv",
    )
    .unwrap();
    std::fs::write(&deleted_strm, "/mnt/Movies/OldMovie.mkv").unwrap();

    let emby_payloads: Arc<tokio::sync::Mutex<Vec<serde_json::Value>>> =
        Arc::new(tokio::sync::Mutex::new(Vec::new()));
    let webhook_payloads: Arc<tokio::sync::Mutex<Vec<serde_json::Value>>> =
        Arc::new(tokio::sync::Mutex::new(Vec::new()));

    let app = Router::new()
        .route(
            "/emby/Library/Media/Updated",
            post({
                let store = emby_payloads.clone();
                move |Json(body): Json<serde_json::Value>| {
                    let store = store.clone();
                    async move {
                        store.lock().await.push(body);
                        StatusCode::NO_CONTENT
                    }
                }
            }),
        )
        .route(
            "/webhook",
            post({
                let store = webhook_payloads.clone();
                move |Json(body): Json<serde_json::Value>| {
                    let store = store.clone();
                    async move {
                        store.lock().await.push(body);
                        StatusCode::OK
                    }
                }
            }),
        );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server_handle = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    let base_url = format!("http://{}", addr);

    let db = Database::open(&tmp.path().join("approve_downstream.db")).unwrap();
    let mut cfg = AppConfig::default();
    cfg.logging.log_save_enabled = false;
    cfg.emby_servers.push(EmbyServerConfig {
        id: "emby_appr_1".into(),
        name: "EmbyAppr".into(),
        enabled: true,
        host: base_url.clone(),
        public_host: String::new(),
        api_key: "secret_key".into(),
        refresh_on_strm: true,
        refresh_on_metadata: true,
        refresh_on_wash: true,
        sync_subtitles_via_strm_assistant: false,
        time_delay: 0,
        path_mappings: vec![],
    });
    cfg.outbound_webhooks.push(OutboundWebhookConfig {
        id: "wh_appr_1".into(),
        name: "WebhookAppr".into(),
        enabled: true,
        url: format!("{}/webhook", base_url),
        format: WebhookFormat::NativeJson,
        custom_body_template: String::new(),
        secret: String::new(),
        clear_secret: false,
        headers: HashMap::new(),
        timeout_seconds: 10,
        notify_unmatched: true,
        expand_folder_delete: false,
        regex_mappings: vec![],
        path_mappings: vec![],
    });
    db.save_config(&cfg).await.unwrap();

    let mut task = make_test_meta_task("", &strm_root, &mount_root);
    task.id = "task_appr_downstream".into();
    task.name = "ApprovalDownstreamTask".into();
    task.direct_folder_delete_fastpath = true;
    task.clean_empty_folders = false;
    task.folder_mappings = vec![
        TaskFolderMapping {
            cloud_path: "/Media/Library".into(),
            cloud_folder_id: String::new(),
            strm_sub_dir: String::new(),
            local_mount_path: mount_root.to_string_lossy().to_string(),
        },
        TaskFolderMapping {
            cloud_path: "/Media/Library/Anime".into(),
            cloud_folder_id: String::new(),
            strm_sub_dir: "Anime".into(),
            local_mount_path: mount_anime.to_string_lossy().to_string(),
        },
    ];
    db.upsert_task(&task).await.unwrap();

    let batch = PendingApprovalBatch {
        id: "batch_downstream_1".into(),
        kind: ApprovalBatchKind::DeleteCircuitBreaker,
        task_id: task.id.clone(),
        task_name: task.name.clone(),
        created_at: Utc::now(),
        reason: "circuit breaker delete".into(),
        breaker_meta: None,
        delete_strm_paths: vec![deleted_strm.to_string_lossy().to_string()],
        delete_folder_paths: vec![deleted_folder.to_string_lossy().to_string()],
        delete_meta_paths: vec![],
        oversized_meta_items: Vec::new(),
    };
    db.save_pending_approval(&batch).await.unwrap();

    let coord = SyncCoordinator::new(
        db.clone(),
        GoogleDriveHub::new("", 10.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );
    let stats = coord.approve_pending_batch(&batch.id).await.unwrap();
    assert_eq!(stats.strm_deleted, 2);
    assert_eq!(stats.folders_fast_deleted, 1);
    assert!(!deleted_folder.exists());
    assert!(!deleted_strm.exists());
    assert!(db.get_pending_approval(&batch.id).await.unwrap().is_none());

    let emby_reqs = emby_payloads.lock().await;
    assert_eq!(
        emby_reqs.len(),
        1,
        "Emby /emby/Library/Media/Updated must be called once for approved deletes"
    );
    let updates = emby_reqs[0]["Updates"]
        .as_array()
        .expect("Emby payload must contain Updates array");
    assert_eq!(updates.len(), 2);
    assert!(
        updates.iter().all(|u| u["UpdateType"] == "Deleted"),
        "all Emby updates must have UpdateType Deleted: {:?}",
        updates
    );

    let wh_reqs = webhook_payloads.lock().await;
    assert_eq!(
        wh_reqs.len(),
        1,
        "outbound webhook must receive approved delete payload"
    );
    let wh_events = wh_reqs[0]["changes"]
        .as_array()
        .expect("native JSON webhook payload must contain changes array");
    assert_eq!(wh_events.len(), 2);
    assert!(
        wh_events.iter().all(|e| e["action"] == "delete"),
        "all webhook events must have action delete: {:?}",
        wh_events
    );
    let cloud_paths: Vec<&str> = wh_events
        .iter()
        .filter_map(|e| e["cloud_path"].as_str())
        .collect();
    assert!(
        cloud_paths.contains(&"/Media/Library/Anime/OldShow"),
        "longest mapping must reconstruct folder cloud_rel_path: {:?}",
        cloud_paths
    );
    assert!(
        cloud_paths.contains(&"/Media/Library/Movies/OldMovie.strm"),
        "base mapping must reconstruct STRM cloud_rel_path: {:?}",
        cloud_paths
    );

    let activities = db
        .list_media_activities(&["folder_deleted", "deleted"], 20)
        .await
        .unwrap();
    assert_eq!(
        activities.len(),
        2,
        "media activities must record approved folder and STRM deletes"
    );
    assert!(activities
        .iter()
        .any(|a| a.action == "folder_deleted" && a.rel_path == "/Media/Library/Anime/OldShow"));
    assert!(activities
        .iter()
        .any(|a| a.action == "deleted" && a.rel_path == "/Media/Library/Movies/OldMovie.strm"));

    server_handle.abort();
    coord.shutdown_log_writer().await;
}

#[tokio::test]
async fn test_approve_pending_batch_releases_strm_dir_lock_before_slow_downstream_dispatch() {
    use axum::{http::StatusCode, routing::post, Router};

    let tmp = tempfile::tempdir().unwrap();
    let mount_dir = tmp.path().join("mount");
    let strm_dir = tmp.path().join("strm");
    let movie_strm = strm_dir.join("Movies").join("SlowHookMovie.strm");
    std::fs::create_dir_all(&mount_dir).unwrap();
    std::fs::create_dir_all(movie_strm.parent().unwrap()).unwrap();
    std::fs::write(&movie_strm, "/mnt/Movies/SlowHookMovie.mkv").unwrap();

    let webhook_entered = Arc::new(tokio::sync::Notify::new());
    let webhook_release = Arc::new(tokio::sync::Notify::new());
    let entered_c = webhook_entered.clone();
    let release_c = webhook_release.clone();

    let app = Router::new().route(
        "/slow-approval-hook",
        post(move || {
            let entered = entered_c.clone();
            let release = release_c.clone();
            async move {
                entered.notify_one();
                release.notified().await;
                StatusCode::OK
            }
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server_handle = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let db = Database::open(&tmp.path().join("approve_lock_release.db")).unwrap();
    let mut cfg = AppConfig::default();
    cfg.logging.log_save_enabled = false;
    cfg.outbound_webhooks.push(OutboundWebhookConfig {
        id: "wh_slow_appr".into(),
        name: "SlowApprovalHook".into(),
        enabled: true,
        url: format!("http://{}/slow-approval-hook", addr),
        format: WebhookFormat::NativeJson,
        custom_body_template: String::new(),
        secret: String::new(),
        clear_secret: false,
        headers: HashMap::new(),
        timeout_seconds: 10,
        notify_unmatched: true,
        expand_folder_delete: false,
        regex_mappings: vec![],
        path_mappings: vec![],
    });
    db.save_config(&cfg).await.unwrap();

    let mut task = make_test_meta_task("", &strm_dir, &mount_dir);
    task.id = "task_lock_release_appr".into();
    task.name = "LockReleaseApprovalTask".into();
    db.upsert_task(&task).await.unwrap();

    let batch = PendingApprovalBatch {
        id: "batch_lock_release_1".into(),
        kind: ApprovalBatchKind::DeleteCircuitBreaker,
        task_id: task.id.clone(),
        task_name: task.name.clone(),
        created_at: Utc::now(),
        reason: "slow webhook lock release test".into(),
        breaker_meta: None,
        delete_strm_paths: vec![movie_strm.to_string_lossy().to_string()],
        delete_folder_paths: vec![],
        delete_meta_paths: vec![],
        oversized_meta_items: Vec::new(),
    };
    db.save_pending_approval(&batch).await.unwrap();

    let coord = SyncCoordinator::new(
        db.clone(),
        GoogleDriveHub::new("", 10.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );
    let coord_bg = coord.clone();
    let batch_id = batch.id.clone();
    let handle = tokio::spawn(async move { coord_bg.approve_pending_batch(&batch_id).await });

    tokio::time::timeout(Duration::from_secs(5), webhook_entered.notified())
        .await
        .expect("downstream webhook must be invoked after local deletion");

    let fs_guard = coord.try_lock_strm_dir(&strm_dir);
    assert!(
        fs_guard.is_some(),
        "strm_dir_locks must be released before downstream HTTP dispatch runs"
    );
    drop(fs_guard);

    webhook_release.notify_one();
    let stats = tokio::time::timeout(Duration::from_secs(5), handle)
        .await
        .expect("approve_pending_batch must finish once webhook responds")
        .unwrap()
        .unwrap();
    assert_eq!(stats.strm_deleted, 1);
    assert!(!movie_strm.exists());

    server_handle.abort();
    coord.shutdown_log_writer().await;
}

#[tokio::test]
async fn test_approve_pending_batch_downstream_http_error_does_not_rollback_deletes() {
    use axum::{http::StatusCode, routing::post, Router};

    let tmp = tempfile::tempdir().unwrap();
    let mount_dir = tmp.path().join("mount");
    let strm_dir = tmp.path().join("strm");
    let doomed_strm = strm_dir.join("BrokenTarget.strm");
    std::fs::create_dir_all(&mount_dir).unwrap();
    std::fs::create_dir_all(&strm_dir).unwrap();
    std::fs::write(&doomed_strm, "/mnt/BrokenTarget.mkv").unwrap();

    let app = Router::new()
        .route(
            "/emby/Library/Media/Updated",
            post(|| async { StatusCode::INTERNAL_SERVER_ERROR }),
        )
        .route(
            "/webhook",
            post(|| async { StatusCode::INTERNAL_SERVER_ERROR }),
        );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server_handle = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    let base_url = format!("http://{}", addr);

    let db = Database::open(&tmp.path().join("approve_downstream_err.db")).unwrap();
    let mut cfg = AppConfig::default();
    cfg.logging.log_save_enabled = false;
    cfg.emby_servers.push(EmbyServerConfig {
        id: "emby_err".into(),
        name: "FailingEmby".into(),
        enabled: true,
        host: base_url.clone(),
        public_host: String::new(),
        api_key: "key".into(),
        refresh_on_strm: true,
        refresh_on_metadata: true,
        refresh_on_wash: true,
        sync_subtitles_via_strm_assistant: false,
        time_delay: 0,
        path_mappings: vec![],
    });
    cfg.outbound_webhooks.push(OutboundWebhookConfig {
        id: "wh_err".into(),
        name: "FailingHook".into(),
        enabled: true,
        url: format!("{}/webhook", base_url),
        format: WebhookFormat::NativeJson,
        custom_body_template: String::new(),
        secret: String::new(),
        clear_secret: false,
        headers: HashMap::new(),
        timeout_seconds: 5,
        notify_unmatched: true,
        expand_folder_delete: false,
        regex_mappings: vec![],
        path_mappings: vec![],
    });
    db.save_config(&cfg).await.unwrap();

    let mut task = make_test_meta_task("", &strm_dir, &mount_dir);
    task.id = "task_downstream_err".into();
    task.name = "DownstreamErrTask".into();
    db.upsert_task(&task).await.unwrap();

    let batch = PendingApprovalBatch {
        id: "batch_downstream_err".into(),
        kind: ApprovalBatchKind::DeleteCircuitBreaker,
        task_id: task.id.clone(),
        task_name: task.name.clone(),
        created_at: Utc::now(),
        reason: "downstream failure resilience test".into(),
        breaker_meta: None,
        delete_strm_paths: vec![doomed_strm.to_string_lossy().to_string()],
        delete_folder_paths: vec![],
        delete_meta_paths: vec![],
        oversized_meta_items: Vec::new(),
    };
    db.save_pending_approval(&batch).await.unwrap();

    let coord = SyncCoordinator::new(
        db.clone(),
        GoogleDriveHub::new("", 10.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );
    let stats = coord.approve_pending_batch(&batch.id).await.unwrap();
    assert_eq!(stats.strm_deleted, 1);
    assert!(!doomed_strm.exists());
    assert!(db.get_pending_approval(&batch.id).await.unwrap().is_none());

    server_handle.abort();
    coord.shutdown_log_writer().await;
}
