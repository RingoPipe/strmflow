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

#[test]
fn test_preview_helpers_classification_and_content_types() {
    use super::helpers::{guess_raw_content_type, is_text_previewable};

    assert!(is_text_previewable("strm", ".strm"));
    assert!(is_text_previewable("text", ".nfo"));
    assert!(is_text_previewable("subtitle", ".srt"));
    assert!(is_text_previewable("image", ".svg"));
    assert!(!is_text_previewable("image", ".jpg"));
    assert!(!is_text_previewable("video", ".mkv"));

    assert_eq!(guess_raw_content_type("poster.jpg"), "image/jpeg");
    assert_eq!(guess_raw_content_type("POSTER.JPEG"), "image/jpeg");
    assert_eq!(guess_raw_content_type("logo.png"), "image/png");
    assert_eq!(guess_raw_content_type("thumb.webp"), "image/webp");
    assert_eq!(guess_raw_content_type("anim.gif"), "image/gif");
    assert_eq!(
        guess_raw_content_type("movie.bin"),
        "application/octet-stream"
    );
}

#[tokio::test]
async fn test_preview_local_file_kinds_strm_targets_and_save_validation() {
    use super::local::{preview_local_file, save_local_file_content};
    use crate::models::FileManagerRoot;

    let tmp = tempfile::tempdir().unwrap();
    let data_dir = tmp.path().join("data");
    let media_dir = tmp.path().join("media");
    let outside_dir = tmp.path().join("outside");
    let sub_dir = media_dir.join("subdir");
    std::fs::create_dir_all(&data_dir).unwrap();
    std::fs::create_dir_all(&sub_dir).unwrap();
    std::fs::create_dir_all(&outside_dir).unwrap();

    let jpg = media_dir.join("poster.jpg");
    let svg = media_dir.join("logo.svg");
    let mkv = media_dir.join("movie.mkv");
    let target_ok = media_dir.join("real.mkv");
    let target_missing = media_dir.join("missing.mkv");
    let strm_http = media_dir.join("http.strm");
    let strm_empty = media_dir.join("empty.strm");
    let strm_ok = media_dir.join("local_ok.strm");
    let strm_missing = media_dir.join("local_missing.strm");
    let strm_outside = media_dir.join("local_outside.strm");

    std::fs::write(&jpg, b"fakejpg").unwrap();
    std::fs::write(&svg, b"<svg/>").unwrap();
    std::fs::write(&mkv, b"fakevideo").unwrap();
    std::fs::write(&target_ok, b"realvideo").unwrap();
    std::fs::write(&strm_http, b"https://cdn.example.com/v.mkv\n").unwrap();
    std::fs::write(&strm_empty, b"   \n").unwrap();
    std::fs::write(&strm_ok, target_ok.to_string_lossy().as_bytes()).unwrap();
    std::fs::write(&strm_missing, target_missing.to_string_lossy().as_bytes()).unwrap();
    std::fs::write(
        &strm_outside,
        outside_dir.join("secret.mkv").to_string_lossy().as_bytes(),
    )
    .unwrap();

    let db = Database::open(&data_dir.join("preview_local.db")).unwrap();
    let mut cfg = db.load_config().unwrap();
    cfg.file_manager_roots.push(FileManagerRoot {
        id: "r1".into(),
        name: "Media".into(),
        path: media_dir.to_string_lossy().to_string(),
    });
    db.save_config(&cfg).await.unwrap();

    let coord = SyncCoordinator::new(
        db,
        GoogleDriveHub::new("", 4.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );

    let img_resp = preview_local_file(&coord, &jpg.to_string_lossy())
        .await
        .unwrap();
    assert_eq!(img_resp.preview_kind, "image");
    assert!(!img_resp.editable);

    let svg_resp = preview_local_file(&coord, &svg.to_string_lossy())
        .await
        .unwrap();
    assert_eq!(svg_resp.preview_kind, "text");
    assert_eq!(svg_resp.content, "<svg/>");

    let bin_resp = preview_local_file(&coord, &mkv.to_string_lossy())
        .await
        .unwrap();
    assert_eq!(bin_resp.preview_kind, "binary");

    assert!(preview_local_file(&coord, &sub_dir.to_string_lossy())
        .await
        .is_err());

    let http_resp = preview_local_file(&coord, &strm_http.to_string_lossy())
        .await
        .unwrap();
    assert_eq!(http_resp.strm_target_exists, None);
    assert!(http_resp.strm_target_note.unwrap().contains("URL"));

    let empty_resp = preview_local_file(&coord, &strm_empty.to_string_lossy())
        .await
        .unwrap();
    assert_eq!(empty_resp.strm_target_exists, Some(false));

    let ok_resp = preview_local_file(&coord, &strm_ok.to_string_lossy())
        .await
        .unwrap();
    assert_eq!(ok_resp.strm_target_exists, Some(true));

    let miss_resp = preview_local_file(&coord, &strm_missing.to_string_lossy())
        .await
        .unwrap();
    assert_eq!(miss_resp.strm_target_exists, Some(false));

    let out_resp = preview_local_file(&coord, &strm_outside.to_string_lossy())
        .await
        .unwrap();
    assert_eq!(out_resp.strm_target_exists, None);

    let note_path = media_dir.join("note.nfo");
    save_local_file_content(&coord, &note_path.to_string_lossy(), "<movie/>")
        .await
        .unwrap();
    assert_eq!(std::fs::read_to_string(&note_path).unwrap(), "<movie/>");

    assert!(
        save_local_file_content(&coord, &sub_dir.to_string_lossy(), "x")
            .await
            .is_err()
    );
    assert!(save_local_file_content(
        &coord,
        &outside_dir.join("escape.nfo").to_string_lossy(),
        "x"
    )
    .await
    .is_err());

    coord.shutdown_log_writer().await;
}

#[tokio::test]
async fn test_preview_and_stream_cloud_file_validation_and_kinds() {
    use super::cloud::{open_cloud_raw_stream, preview_cloud_file, save_cloud_file_content};
    use super::helpers::{MAX_RAW_BYTES, MAX_TEXT_BYTES};

    let tmp = tempfile::tempdir().unwrap();
    let db = Database::open(&tmp.path().join("preview_cloud.db")).unwrap();
    let acc = GoogleAccount {
        id: "acc_pc".into(),
        name: "AccPC".into(),
        email: "pc@example.com".into(),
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
    let drive = DriveRecord {
        drive_id: "drv_pc".into(),
        drive_name: "CloudPC".into(),
        account_id: acc.id.clone(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        remark: String::new(),
        is_team_drive: true,
        start_page_token: "tok1".into(),
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        last_full_sync_at: None,
        last_inc_sync_at: None,
        total_nodes: 4,
        provider_type: Default::default(),
        provider_config_json: "{}".into(),
    };
    db.upsert_account(&acc).await.unwrap();
    db.upsert_drive(&drive).await.unwrap();
    let mk_node =
        |id: &str, drive_id: &str, name: &str, is_dir: bool, size: i64, mime: &str| CloudNode {
            id: id.into(),
            drive_id: drive_id.into(),
            parent_id: drive_id.into(),
            name: name.into(),
            is_dir,
            size,
            md5_checksum: String::new(),
            modified_time: 100,
            mime_type: mime.into(),
            trashed: false,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
        };
    db.upsert_nodes_batch(&[
        mk_node("img_1", "drv_pc", "poster.jpg", false, 512, "image/jpeg"),
        mk_node(
            "big_txt",
            "drv_pc",
            "huge.nfo",
            false,
            MAX_TEXT_BYTES as i64 + 1,
            "text/plain",
        ),
        mk_node(
            "dir_1",
            "drv_pc",
            "Folder",
            true,
            0,
            "application/vnd.google-apps.folder",
        ),
        mk_node(
            "huge_raw",
            "drv_pc",
            "huge.png",
            false,
            MAX_RAW_BYTES as i64 + 1,
            "image/png",
        ),
        mk_node(
            "other_drv_file",
            "drv_other",
            "other.nfo",
            false,
            10,
            "text/plain",
        ),
    ])
    .await
    .unwrap();

    let coord = SyncCoordinator::new(
        db,
        GoogleDriveHub::new("", 4.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );

    assert!(preview_cloud_file(&coord, "missing_drv", "img_1")
        .await
        .is_err());
    assert!(preview_cloud_file(&coord, "drv_pc", "other_drv_file")
        .await
        .is_err());

    let img = preview_cloud_file(&coord, "drv_pc", "img_1").await.unwrap();
    assert_eq!(img.preview_kind, "image");
    assert_eq!(img.name, "poster.jpg");

    let big_txt = preview_cloud_file(&coord, "drv_pc", "big_txt")
        .await
        .unwrap();
    assert_eq!(big_txt.preview_kind, "binary");

    let dir_save_err = save_cloud_file_content(&coord, "drv_pc", "dir_1", "hello")
        .await
        .unwrap_err();
    assert!(dir_save_err.to_string().contains("目录"));

    let raw_err = open_cloud_raw_stream(&coord, "drv_pc", "huge_raw")
        .await
        .unwrap_err();
    assert!(raw_err.to_string().contains("32MB"));

    let raw_dir_err = open_cloud_raw_stream(&coord, "drv_pc", "dir_1")
        .await
        .unwrap_err();
    assert!(raw_dir_err.to_string().contains("文件夹"));

    coord.shutdown_log_writer().await;
}

#[tokio::test]
async fn test_preview_cloud_file_bounds_stale_oversized_text_stream() {
    use super::cloud::preview_cloud_file;
    use super::helpers::MAX_TEXT_BYTES;
    use axum::{body::Body, routing::get, Router};

    let tmp = tempfile::tempdir().unwrap();
    let db = Database::open(&tmp.path().join("preview_cloud_bounded.db")).unwrap();

    let oversize_payload = vec![b'x'; MAX_TEXT_BYTES + 4096];
    let payload_c = oversize_payload.clone();
    let app = Router::new().route(
        "/drive/v3/files/:id",
        get(move || {
            let body = payload_c.clone();
            async move { Body::from(body) }
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base_url = format!("http://{}", listener.local_addr().unwrap());
    let srv = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let acc = GoogleAccount {
        id: "acc_bound".into(),
        name: "AccBound".into(),
        email: "bound@example.com".into(),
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
    let drive = DriveRecord {
        drive_id: "drv_bound".into(),
        drive_name: "BoundDrive".into(),
        account_id: acc.id.clone(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        remark: String::new(),
        is_team_drive: true,
        start_page_token: "tok".into(),
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        last_full_sync_at: None,
        last_inc_sync_at: None,
        total_nodes: 1,
        provider_type: Default::default(),
        provider_config_json: "{}".into(),
    };
    db.upsert_account(&acc).await.unwrap();
    db.upsert_drive(&drive).await.unwrap();
    db.upsert_nodes_batch(&[CloudNode {
        id: "stale_nfo".into(),
        drive_id: "drv_bound".into(),
        parent_id: "drv_bound".into(),
        name: "stale.nfo".into(),
        is_dir: false,
        size: 0,
        md5_checksum: String::new(),
        modified_time: 100,
        mime_type: "text/plain".into(),
        trashed: false,
        shortcut_target_id: String::new(),
        shortcut_target_mime: String::new(),
    }])
    .await
    .unwrap();

    let gdrive = GoogleDriveHub::new_with_base_urls("", 100.0, &base_url, &base_url).unwrap();
    gdrive.seed_test_access_token(&acc.id, "tok_bound");
    let coord = SyncCoordinator::new(db, gdrive, IntegrationDispatcher::new().unwrap());

    let resp = preview_cloud_file(&coord, "drv_bound", "stale_nfo")
        .await
        .unwrap();
    assert_eq!(resp.preview_kind, "text");
    assert_eq!(resp.content.len(), MAX_TEXT_BYTES);
    assert!(!resp.editable);

    srv.abort();
    coord.shutdown_log_writer().await;
}
