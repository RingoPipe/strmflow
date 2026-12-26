use super::cloud::save_cloud_file_content;
use crate::db::Database;
use crate::engine::SyncCoordinator;
use crate::gdrive::GoogleDriveHub;
use crate::integrations::IntegrationDispatcher;
use crate::models::{CloudNode, DriveRecord, GoogleAccount, GoogleAuthType, RcloneTarget};
use axum::{
    extract::Path,
    routing::{get, patch, post},
    Json, Router,
};
use chrono::Utc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

#[tokio::test]
async fn test_save_cloud_file_content_preserves_tokenized_single_writer_and_updates_untokenized() {
    let tmp = tempfile::TempDir::new().unwrap();
    let db = Database::open(&tmp.path().join("fm_preview_fallback.db")).unwrap();
    let rclone_hits = Arc::new(AtomicUsize::new(0));
    let rclone_hits_c = Arc::clone(&rclone_hits);
    let cas_seq = Arc::new(AtomicUsize::new(0));
    let cas_seq_c = Arc::clone(&cas_seq);
    let db_c = db.clone();

    let app = Router::new()
        .route(
            "/upload/drive/v3/files/:id",
            patch(|Path(id): Path<String>| async move {
                Json(serde_json::json!({
                    "id": id,
                    "name": "movie.nfo",
                    "mimeType": "text/plain",
                    "parents": ["drv_prev"],
                    "size": "42",
                    "md5Checksum": "md5_updated",
                    "modifiedTime": "2026-01-02T00:00:00Z",
                    "trashed": false
                }))
            }),
        )
        .route(
            "/drive/v3/changes",
            get(move || {
                let cas_seq = Arc::clone(&cas_seq_c);
                let db = db_c.clone();
                async move {
                    let seq = cas_seq.fetch_add(1, Ordering::SeqCst) + 1;
                    let bumped = format!("tok_prev_race_{}", seq);
                    let _ = db.refresh_drive_stats_and_token("drv_prev", &bumped).await;
                    Json(serde_json::json!({
                        "newStartPageToken": format!("tok_prev_next_{}", seq),
                        "changes": [{
                            "fileId": "f_cas",
                            "removed": false,
                            "file": {
                                "id": "f_cas",
                                "name": "Cas.mkv",
                                "mimeType": "video/x-matroska",
                                "parents": ["drv_prev"],
                                "size": "1024",
                                "md5Checksum": "md5_cas",
                                "modifiedTime": "2026-01-01T00:00:00Z",
                                "trashed": false
                            }
                        }]
                    }))
                }
            }),
        )
        .route(
            "/vfs/refresh",
            post(move || {
                let hits = Arc::clone(&rclone_hits_c);
                async move {
                    hits.fetch_add(1, Ordering::SeqCst);
                    Json(serde_json::json!({ "result": {} }))
                }
            }),
        );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base_url = format!("http://{}", listener.local_addr().unwrap());
    let srv = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let acc = GoogleAccount {
        id: "acc_prev".into(),
        name: "PrevAcc".into(),
        email: "prev@example.com".into(),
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
    };
    db.upsert_account(&acc).await.unwrap();
    db.upsert_drive(&DriveRecord {
        drive_id: "drv_prev".into(),
        account_id: acc.id.clone(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        drive_name: "PrevDrive".into(),
        remark: String::new(),
        is_team_drive: true,
        start_page_token: "tok_prev_1".into(),
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        total_nodes: 1,
        last_full_sync_at: None,
        last_inc_sync_at: None,
        provider_type: Default::default(),
        provider_config_json: "{}".to_string(),
    })
    .await
    .unwrap();
    db.upsert_node(&CloudNode {
        id: "nfo_1".into(),
        drive_id: "drv_prev".into(),
        parent_id: "drv_prev".into(),
        name: "movie.nfo".into(),
        mime_type: "text/plain".into(),
        is_dir: false,
        size: 10,
        md5_checksum: "md5_old".into(),
        modified_time: 100,
        shortcut_target_id: String::new(),
        shortcut_target_mime: String::new(),
        trashed: false,
    })
    .await
    .unwrap();

    let mut cfg = db.load_config().unwrap();
    cfg.rclone_targets.push(RcloneTarget {
        id: "rc_prev".into(),
        name: "RC".into(),
        enabled: true,
        host: base_url.clone(),
        endpoint: "/vfs/refresh".into(),
        username: String::new(),
        password: String::new(),
        clear_password: false,
        timeout_seconds: 10,
        wait_sync: false,
        regex_mappings: vec![],
        mappings: vec![],
    });
    db.save_config(&cfg).await.unwrap();

    let gdrive = GoogleDriveHub::new_with_base_urls("", 1000.0, &base_url, &base_url).unwrap();
    gdrive.seed_test_access_token(&acc.id, "tok_prev");
    let coord = SyncCoordinator::new(db.clone(), gdrive, IntegrationDispatcher::new().unwrap());

    // Tokenized drive with CAS exhaustion must not fabricate gd_nodes writes.
    save_cloud_file_content(
        &coord,
        "drv_prev",
        "nfo_1",
        "<movie><title>New</title></movie>",
    )
    .await
    .unwrap();

    let untouched = db.get_node("nfo_1").await.unwrap().unwrap();
    assert_eq!(untouched.size, 10);
    assert_eq!(untouched.md5_checksum, "md5_old");
    assert_eq!(rclone_hits.load(Ordering::SeqCst), 0);

    // Untokenized drive runs locked SQLite fallback and Rclone refresh hint.
    let mut drive = db.get_drive("drv_prev").await.unwrap().unwrap();
    drive.start_page_token = String::new();
    db.upsert_drive(&drive).await.unwrap();

    save_cloud_file_content(
        &coord,
        "drv_prev",
        "nfo_1",
        "<movie><title>New</title></movie>",
    )
    .await
    .unwrap();

    let updated = db.get_node("nfo_1").await.unwrap().unwrap();
    assert_eq!(updated.size, 42);
    assert_eq!(updated.md5_checksum, "md5_updated");
    assert!(rclone_hits.load(Ordering::SeqCst) >= 1);

    srv.abort();
    coord.shutdown_log_writer().await;
}
