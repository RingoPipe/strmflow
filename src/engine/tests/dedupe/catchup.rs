use super::super::*;
use super::*;
use crate::db::Database;
use crate::gdrive::GoogleDriveHub;
use crate::integrations::IntegrationDispatcher;
use crate::models::*;
use std::sync::Arc;

#[tokio::test]
async fn test_dedupe_cancelled_live_run_still_runs_decoupled_catchup() {
    use axum::{
        extract::Path,
        routing::{get, patch},
        Json, Router,
    };
    use std::sync::atomic::{AtomicUsize, Ordering};

    let tmp_dir = tempfile::TempDir::new().unwrap();
    let db = Database::open(&tmp_dir.path().join("dedupe_cancel_catchup.db")).unwrap();
    let acc = make_oauth_account("acc_dc", "DedupeCancel", "dc@example.com", false);
    db.upsert_account(&acc).await.unwrap();

    let mut drive = make_drive_record("drv_dc", &acc.id, "CancelDrive", "tok_1");
    drive.total_nodes = 3;
    db.upsert_drive(&drive).await.unwrap();

    let mk_file = |id: &str, name: &str, mt: i64| {
        make_file_node("drv_dc", id, "drv_dc", name, 1024, "md5_same", mt)
    };
    db.upsert_nodes_batch(&[
        mk_file("dup_keep", "Movie.mkv", 10),
        mk_file("dup_trash_1", "Movie.mkv", 20),
        mk_file("dup_trash_2", "Movie.mkv", 30),
    ])
    .await
    .unwrap();

    let parent_ctrl = Arc::new(JobControl::new());
    let parent_ctrl_c = Arc::clone(&parent_ctrl);
    let trashed_ids = Arc::new(parking_lot::Mutex::new(Vec::<String>::new()));
    let trashed_ids_patch = Arc::clone(&trashed_ids);
    let trashed_ids_changes = Arc::clone(&trashed_ids);
    let changes_hits = Arc::new(AtomicUsize::new(0));
    let changes_hits_c = Arc::clone(&changes_hits);

    let app = Router::new()
        .route(
            "/drive/v3/files/:id",
            patch(move |Path(id): Path<String>| {
                let ctrl = Arc::clone(&parent_ctrl_c);
                let trashed = Arc::clone(&trashed_ids_patch);
                async move {
                    trashed.lock().push(id.clone());
                    // Cancel the dedupe run right after the first cloud trash succeeds.
                    ctrl.cancel();
                    Json(serde_json::json!({ "id": id, "trashed": true }))
                }
            }),
        )
        .route(
            "/drive/v3/changes",
            get(move || {
                let trashed = Arc::clone(&trashed_ids_changes);
                let hits = Arc::clone(&changes_hits_c);
                async move {
                    hits.fetch_add(1, Ordering::SeqCst);
                    let changes: Vec<serde_json::Value> = trashed
                        .lock()
                        .iter()
                        .map(|fid| {
                            serde_json::json!({
                                "fileId": fid,
                                "removed": true
                            })
                        })
                        .collect();
                    Json(serde_json::json!({
                        "newStartPageToken": "tok_2",
                        "changes": changes
                    }))
                }
            }),
        );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base_url = format!("http://{}", listener.local_addr().unwrap());
    let srv = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let gdrive = GoogleDriveHub::new_with_base_urls("", 1000.0, &base_url, &base_url).unwrap();
    gdrive.seed_test_access_token(&acc.id, "tok_dc");
    let coord = SyncCoordinator::new(db.clone(), gdrive, IntegrationDispatcher::new().unwrap());

    let rep = coord
        .reconcile_drive_duplicates_with_control(
            "drv_dc",
            &DriveDedupeOptions {
                dry_run: false,
                concurrency: 1,
                ..Default::default()
            },
            Some(&parent_ctrl),
        )
        .await
        .unwrap();
    srv.abort();

    assert!(parent_ctrl.is_cancelled());
    assert!(rep.identical_files_trashed >= 1);
    assert!(
        changes_hits.load(Ordering::SeqCst) >= 1,
        "DedupeCatchup must run even when dedupe_ctrl was cancelled"
    );
    assert_eq!(
        db.get_drive("drv_dc")
            .await
            .unwrap()
            .unwrap()
            .start_page_token,
        "tok_2"
    );
    let trashed_snapshot = trashed_ids.lock().clone();
    for tid in &trashed_snapshot {
        assert!(
            db.get_node(tid).await.unwrap().is_none(),
            "trashed node {} must be reconciled out of SQLite",
            tid
        );
    }

    coord.shutdown_log_writer().await;
}

#[tokio::test]
async fn test_dedupe_untokenized_drive_runs_full_tree_refresh() {
    use axum::{
        extract::Path,
        routing::{get, patch},
        Json, Router,
    };
    use std::sync::atomic::{AtomicUsize, Ordering};

    let tmp_dir = tempfile::TempDir::new().unwrap();
    let db = Database::open(&tmp_dir.path().join("dedupe_untokenized.db")).unwrap();
    let acc = make_oauth_account("acc_du", "DedupeUntok", "du@example.com", false);
    db.upsert_account(&acc).await.unwrap();

    let mut drive = make_drive_record("drv_du", &acc.id, "UntokDrive", "");
    drive.total_nodes = 2;
    db.upsert_drive(&drive).await.unwrap();

    let strm_dir = tmp_dir.path().join("strm_du");
    std::fs::create_dir_all(&strm_dir).unwrap();
    let stale_strm = strm_dir.join("ZeroDup.strm");
    std::fs::write(&stale_strm, "/mnt/UntokDrive/ZeroDup.mkv").unwrap();

    let mut task_du = make_test_meta_task("drv_du", &strm_dir, std::path::Path::new("/mnt"));
    task_du.id = "task_du".into();
    task_du.name = "UntokDedupeTask".into();
    task_du.cloud_monitor_path = "/UntokDrive".into();
    task_du.realtime_webhook_enabled = false;
    task_du.download_missing_meta = false;
    task_du.meta_exts = ".nfo".into();
    task_du.conflict_policy = MetaConflictPolicy::KeepLocal;
    db.upsert_task(&task_du).await.unwrap();

    let mk_file = |id: &str, name: &str, size: i64, mt: i64| {
        make_file_node("drv_du", id, "drv_du", name, size, "md5_du", mt)
    };
    db.upsert_nodes_batch(&[
        mk_file("du_keep", "Same.mkv", 1024, 10),
        mk_file("du_trash", "Same.mkv", 1024, 20),
        mk_file("du_zero_1", "ZeroDup.mkv", 0, 10),
        mk_file("du_zero_2", "ZeroDup.mkv", 0, 20),
    ])
    .await
    .unwrap();

    let tree_list_hits = Arc::new(AtomicUsize::new(0));
    let tree_list_hits_c = Arc::clone(&tree_list_hits);

    let app = Router::new()
        .route(
            "/drive/v3/files/:id",
            patch(|Path(id): Path<String>| async move {
                Json(serde_json::json!({ "id": id, "trashed": true }))
            }),
        )
        .route(
            "/drive/v3/changes/startPageToken",
            get(|| async { Json(serde_json::json!({ "startPageToken": "tok_fresh" })) }),
        )
        .route(
            "/drive/v3/files",
            get(move || {
                let hits = Arc::clone(&tree_list_hits_c);
                async move {
                    hits.fetch_add(1, Ordering::SeqCst);
                    Json(serde_json::json!({
                        "files": [{
                            "id": "du_keep",
                            "name": "Same.mkv",
                            "mimeType": "video/x-matroska",
                            "parents": ["drv_du"],
                            "size": "1024",
                            "md5Checksum": "md5_du",
                            "modifiedTime": "2026-01-01T00:00:00Z",
                            "trashed": false
                        }]
                    }))
                }
            }),
        )
        .route(
            "/drive/v3/changes",
            get(|| async {
                Json(serde_json::json!({
                    "newStartPageToken": "tok_fresh",
                    "changes": []
                }))
            }),
        );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base_url = format!("http://{}", listener.local_addr().unwrap());
    let srv = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let gdrive = GoogleDriveHub::new_with_base_urls("", 1000.0, &base_url, &base_url).unwrap();
    gdrive.seed_test_access_token(&acc.id, "tok_du");
    let coord = SyncCoordinator::new(db.clone(), gdrive, IntegrationDispatcher::new().unwrap());

    let rep = coord
        .reconcile_drive_duplicates(
            "drv_du",
            &DriveDedupeOptions {
                dry_run: false,
                concurrency: 1,
                ..Default::default()
            },
        )
        .await
        .unwrap();
    srv.abort();

    assert_eq!(rep.identical_files_trashed, 1);
    assert!(
        tree_list_hits.load(Ordering::SeqCst) >= 1,
        "untokenized drive must run full-tree refresh after dedupe mutations"
    );
    assert_eq!(
        db.get_drive("drv_du")
            .await
            .unwrap()
            .unwrap()
            .start_page_token,
        "tok_fresh"
    );
    assert!(db.get_node("du_keep").await.unwrap().is_some());
    assert!(db.get_node("du_trash").await.unwrap().is_none());
    assert!(
        !stale_strm.exists(),
        "untokenized dedupe catchup must reconcile enabled tasks and remove trashed duplicate STRM"
    );
    assert!(
        strm_dir.join("Same.strm").exists(),
        "untokenized dedupe catchup must generate STRM for surviving node"
    );

    coord.shutdown_log_writer().await;
}

#[tokio::test]
async fn test_dedupe_skips_catchup_when_server_is_shutting_down() {
    use axum::{
        extract::Path,
        routing::{get, patch},
        Json, Router,
    };
    use std::sync::atomic::{AtomicUsize, Ordering};

    let tmp_dir = tempfile::TempDir::new().unwrap();
    let db = Database::open(&tmp_dir.path().join("dedupe_shutdown_skip.db")).unwrap();
    let acc = make_oauth_account("acc_ds", "DedupeShutdown", "ds@example.com", false);
    db.upsert_account(&acc).await.unwrap();

    let mut drive = make_drive_record("drv_ds", &acc.id, "ShutdownDrive", "tok_1");
    drive.total_nodes = 2;
    db.upsert_drive(&drive).await.unwrap();

    let mk_file =
        |id: &str, mt: i64| make_file_node("drv_ds", id, "drv_ds", "Movie.mkv", 1024, "md5_ds", mt);
    db.upsert_nodes_batch(&[mk_file("ds_keep", 10), mk_file("ds_trash", 20)])
        .await
        .unwrap();

    let (shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
    let shutdown_tx = Arc::new(shutdown_tx);
    let shutdown_tx_c = Arc::clone(&shutdown_tx);
    let changes_hits = Arc::new(AtomicUsize::new(0));
    let changes_hits_c = Arc::clone(&changes_hits);

    let app = Router::new()
        .route(
            "/drive/v3/files/:id",
            patch(move |Path(id): Path<String>| {
                let tx = Arc::clone(&shutdown_tx_c);
                async move {
                    let _ = tx.send(true);
                    Json(serde_json::json!({ "id": id, "trashed": true }))
                }
            }),
        )
        .route(
            "/drive/v3/changes",
            get(move || {
                let hits = Arc::clone(&changes_hits_c);
                async move {
                    hits.fetch_add(1, Ordering::SeqCst);
                    Json(serde_json::json!({
                        "newStartPageToken": "tok_2",
                        "changes": []
                    }))
                }
            }),
        );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base_url = format!("http://{}", listener.local_addr().unwrap());
    let srv = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let gdrive = GoogleDriveHub::new_with_base_urls("", 1000.0, &base_url, &base_url).unwrap();
    gdrive.seed_test_access_token(&acc.id, "tok_ds");
    let coord = SyncCoordinator::new(db.clone(), gdrive, IntegrationDispatcher::new().unwrap())
        .with_shutdown_rx(shutdown_rx);

    let rep = coord
        .reconcile_drive_duplicates(
            "drv_ds",
            &DriveDedupeOptions {
                dry_run: false,
                concurrency: 1,
                ..Default::default()
            },
        )
        .await
        .unwrap();
    srv.abort();

    assert_eq!(rep.identical_files_trashed, 1);
    assert_eq!(
        changes_hits.load(Ordering::SeqCst),
        0,
        "DedupeCatchup must be skipped during graceful server shutdown"
    );

    coord.shutdown_log_writer().await;
}
