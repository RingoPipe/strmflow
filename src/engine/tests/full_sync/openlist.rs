use crate::db::Database;
use crate::engine::SyncCoordinator;
use crate::gdrive::GoogleDriveHub;
use crate::integrations::IntegrationDispatcher;
use crate::models::*;
use axum::{
    routing::{get, post},
    Json as AxumJson, Router,
};
use serde_json::json;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use tempfile::TempDir;

#[tokio::test]
async fn test_openlist_full_sync_without_google_account_writes_alist_strm_and_trips_circuit_breaker(
) {
    let hide_movies = Arc::new(AtomicBool::new(false));
    let hide_movies_list = Arc::clone(&hide_movies);

    let mock_app = Router::new()
        .route(
            "/api/fs/list",
            post(move |AxumJson(payload): AxumJson<serde_json::Value>| {
                let hide = Arc::clone(&hide_movies_list);
                async move {
                    let path = payload.get("path").and_then(|v| v.as_str()).unwrap_or("/");
                    if path == "/Media" {
                        return AxumJson(json!({
                            "code": 200,
                            "message": "success",
                            "data": {
                                "content": [
                                    { "name": "Movies", "size": 0, "is_dir": true, "modified": "2026-01-01T00:00:00Z" }
                                ],
                                "total": 1
                            }
                        }));
                    }
                    if path == "/Media/Movies" {
                        if hide.load(Ordering::SeqCst) {
                            return AxumJson(json!({
                                "code": 200,
                                "message": "success",
                                "data": {
                                    "content": [],
                                    "total": 0
                                }
                            }));
                        }
                        return AxumJson(json!({
                            "code": 200,
                            "message": "success",
                            "data": {
                                "content": [
                                    { "name": "Inception (2010).mkv", "size": 4096, "is_dir": false, "modified": "2026-01-01T00:00:00Z" },
                                    { "name": "Interstellar (2014).mkv", "size": 8192, "is_dir": false, "modified": "2026-01-01T00:00:00Z" },
                                    { "name": "Inception (2010).nfo", "size": 24, "is_dir": false, "modified": "2026-01-01T00:00:00Z" }
                                ],
                                "total": 3
                            }
                        }));
                    }
                    AxumJson(json!({
                        "code": 200,
                        "message": "success",
                        "data": { "content": [], "total": 0 }
                    }))
                }
            }),
        )
        .route(
            "/api/fs/get",
            post(move |AxumJson(payload): AxumJson<serde_json::Value>| async move {
                let path = payload.get("path").and_then(|v| v.as_str()).unwrap_or("");
                AxumJson(json!({
                    "code": 200,
                    "message": "success",
                    "data": {
                        "name": "Inception (2010).nfo",
                        "size": 24,
                        "is_dir": false,
                        "raw_url": format!("/raw{}", path)
                    }
                }))
            }),
        )
        .route(
            "/raw/*path",
            get(|| async { "<movie><title>Inception</title></movie>" }),
        );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let base_url = format!("http://{}", addr);
    let server = tokio::spawn(async move {
        axum::serve(listener, mock_app).await.unwrap();
    });

    let tmp = TempDir::new().unwrap();
    let db = Database::open(&tmp.path().join("openlist_sync.db")).unwrap();
    let gdrive = GoogleDriveHub::new("", 10.0).unwrap();
    let dispatcher = IntegrationDispatcher::new_with_policy(false, &[]).unwrap();
    let coord = SyncCoordinator::new(db.clone(), gdrive, dispatcher);

    // Ensure there are zero GoogleAccount records in SQLite.
    assert!(db.list_accounts().await.unwrap().is_empty());

    let ol_cfg = OpenListSourceConfig {
        host: base_url.clone(),
        token: "ol-test-token".to_string(),
        root_path: "/Media".to_string(),
        password: String::new(),
        qps_limit: 20.0,
        jitter_min_ms: 0,
        jitter_max_ms: 0,
        per_page: 200,
        max_depth: 12,
        force_refresh: false,
        prune_unchanged_dirs: false,
    };
    let drive = DriveRecord {
        drive_id: "ol-drv-1".to_string(),
        account_id: String::new(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "auto".to_string(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        drive_name: "OpenListMedia".to_string(),
        remark: String::new(),
        is_team_drive: false,
        start_page_token: String::new(),
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        total_nodes: 0,
        last_full_sync_at: None,
        last_inc_sync_at: None,
        provider_type: CloudProviderType::OpenList,
        provider_config_json: serde_json::to_string(&ol_cfg).unwrap(),
    };
    db.upsert_drive(&drive).await.unwrap();

    let strm_root = tmp.path().join("strm_out");
    std::fs::create_dir_all(&strm_root).unwrap();

    let task = SyncTask {
        id: "task-ol-1".to_string(),
        name: "OpenList Sync Task".to_string(),
        drive_id: "ol-drv-1".to_string(),
        enabled: true,
        cloud_monitor_path: "/Movies".to_string(),
        strm_output_dir: strm_root.to_string_lossy().to_string(),
        strm_mode: StrmMode::Cloud,
        cloud_link_type: CloudLinkType::Alist,
        cloud_base_url: base_url.clone(),
        download_missing_meta: true,
        meta_download_source: MetaDownloadSource::DriveApi,
        meta_exts: ".nfo".to_string(),
        strm_exts: ".mkv;.mp4".to_string(),
        local_only_policy: MetaLocalOnlyPolicy::DeleteLocal,
        circuit_breaker_enabled: true,
        max_delete_count: 1,
        max_delete_ratio: 0.01,
        ..Default::default()
    };
    db.upsert_task(&task).await.unwrap();

    // First full sync auto-pulls the OpenList tree, generates .strm with CloudLinkType::Alist,
    // and downloads .nfo metadata via OpenListProvider without any GoogleAccount.
    let report1 = coord
        .run_task_full_sync("task-ol-1", SyncTriggerMode::FullTree, false, false)
        .await
        .expect("first openlist full sync must succeed");
    assert_eq!(report1.strm_created, 2);

    let strm_file = strm_root.join("Inception (2010).strm");
    assert!(strm_file.exists(), "expected .strm file to be created");
    let strm_content = std::fs::read_to_string(&strm_file).unwrap();
    assert!(
        strm_content.starts_with(&format!("{}/d/OpenListMedia/Movies/", base_url)),
        "unexpected .strm content: {}",
        strm_content
    );
    assert!(
        strm_content.contains("Inception%20%282010%29.mkv")
            || strm_content.contains("Inception%20(2010).mkv"),
        "expected encoded filename in .strm: {}",
        strm_content
    );

    let nfo_file = strm_root.join("Inception (2010).nfo");
    assert!(nfo_file.exists(), "expected .nfo metadata to be downloaded");
    let nfo_content = std::fs::read_to_string(&nfo_file).unwrap();
    assert!(nfo_content.contains("<title>Inception</title>"));

    // Second pull removes all remote files; delete circuit breaker (limit=1, 2 orphans: strm + nfo)
    // must block local deletion and create a pending approval batch.
    hide_movies.store(true, Ordering::SeqCst);
    coord
        .pull_drive_full_tree("ol-drv-1")
        .await
        .expect("second openlist tree pull must succeed");

    let report2 = coord
        .run_task_full_sync("task-ol-1", SyncTriggerMode::FullTree, false, false)
        .await
        .expect("second openlist full sync must complete with circuit breaker");
    assert!(
        report2.circuit_breaker_triggered,
        "delete circuit breaker must trip when orphan count exceeds max_delete_count"
    );
    assert!(
        strm_file.exists(),
        "local .strm must be preserved when circuit breaker trips"
    );
    assert!(
        nfo_file.exists(),
        "local .nfo must be preserved when circuit breaker trips"
    );

    server.abort();
}
