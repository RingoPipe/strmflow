use super::super::*;
use crate::db::Database;
use crate::gdrive::GoogleDriveHub;
use crate::integrations::IntegrationDispatcher;
use crate::models::*;
use chrono::Utc;
use std::sync::atomic::Ordering;
use std::sync::Arc;

#[tokio::test]
async fn test_incremental_meta_transfer_errors_defer_token_and_non_retryable_warning_advances() {
    use axum::{
        routing::{get, patch, post},
        Json, Router,
    };
    use std::sync::atomic::AtomicBool;

    let tmp_dir =
        std::env::temp_dir().join(format!("sf_inc_meta_err_gate_{}", Uuid::new_v4().simple()));
    let strm_dir = tmp_dir.join("strm");
    let mount_dir = tmp_dir.join("mount");
    std::fs::create_dir_all(strm_dir.join("ShowA")).unwrap();
    std::fs::create_dir_all(&mount_dir).unwrap();

    // Seed local metadata file newer than cloud for upload test.
    let local_up_nfo = strm_dir.join("ShowA").join("upload_me.nfo");
    std::fs::write(&local_up_nfo, b"<movie>local-newer</movie>").unwrap();

    let db = Database::open(&tmp_dir.join("test.db")).unwrap();
    let acc = GoogleAccount {
        id: "acc_meta_gate".into(),
        name: "AccMetaGate".into(),
        email: "mg@test.local".into(),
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

    let drive_id = "drv_meta_gate";
    let drive = DriveRecord {
        drive_id: drive_id.into(),
        account_id: acc.id.clone(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "manual".into(),
        pull_concurrency: 1,
        pull_stream_cap: 1,
        pull_calibrated_at: None,
        drive_name: "MediaDrive".into(),
        remark: String::new(),
        is_team_drive: true,
        start_page_token: "tok_1".into(),
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        total_nodes: 0,
        last_full_sync_at: None,
        last_inc_sync_at: None,
        provider_type: Default::default(),
        provider_config_json: "{}".to_string(),
    };
    db.upsert_drive(&drive).await.unwrap();

    let show_dir_node = CloudNode {
        id: "show_a".into(),
        drive_id: drive_id.into(),
        parent_id: drive_id.into(),
        name: "ShowA".into(),
        mime_type: "application/vnd.google-apps.folder".into(),
        is_dir: true,
        size: 0,
        md5_checksum: String::new(),
        modified_time: 10,
        shortcut_target_id: String::new(),
        shortcut_target_mime: String::new(),
        trashed: false,
    };
    db.replace_drive_tree(&drive, &[show_dir_node])
        .await
        .unwrap();

    let mut task = make_test_meta_task(drive_id, &strm_dir, &mount_dir);
    task.id = "task_mg".into();
    task.name = "TaskMg".into();
    task.download_missing_meta = true;
    task.conflict_policy = MetaConflictPolicy::LocalUpload;
    task.upload_meta_whitelist = ".nfo".into();
    db.upsert_task(&task).await.unwrap();

    let fail_transfers = Arc::new(AtomicBool::new(true));
    let fail_dl = fail_transfers.clone();
    let fail_up = fail_transfers.clone();

    let app = Router::new()
        .route(
            "/token",
            post(|| async {
                Json(serde_json::json!({
                    "access_token": "tok_mg",
                    "expires_in": 3600,
                    "token_type": "Bearer"
                }))
            }),
        )
        .route(
            "/drive/v3/changes",
            get(|| async {
                Json(serde_json::json!({
                    "newStartPageToken": "tok_2",
                    "changes": [
                        {
                            "fileId": "meta_dl_1",
                            "removed": false,
                            "file": {
                                "id": "meta_dl_1",
                                "name": "download_me.nfo",
                                "mimeType": "text/xml",
                                "parents": ["show_a"],
                                "size": "24",
                                "md5Checksum": "md5_dl_1",
                                "modifiedTime": "2026-01-01T00:00:00Z",
                                "trashed": false
                            }
                        },
                        {
                            "fileId": "meta_up_1",
                            "removed": false,
                            "file": {
                                "id": "meta_up_1",
                                "name": "upload_me.nfo",
                                "mimeType": "text/xml",
                                "parents": ["show_a"],
                                "size": "10",
                                "md5Checksum": "different_cloud_md5",
                                "modifiedTime": "2020-01-01T00:00:00Z",
                                "trashed": false
                            }
                        }
                    ]
                }))
            }),
        )
        .route(
            "/drive/v3/files/:id",
            get(move || {
                let fail = fail_dl.clone();
                async move {
                    if fail.load(Ordering::SeqCst) {
                        (
                            axum::http::StatusCode::INTERNAL_SERVER_ERROR,
                            "simulated download failure".to_string(),
                        )
                    } else {
                        (
                            axum::http::StatusCode::OK,
                            "<movie>downloaded</movie>".to_string(),
                        )
                    }
                }
            }),
        )
        .route(
            "/upload/drive/v3/files/:id",
            patch(move || {
                let fail = fail_up.clone();
                async move {
                    if fail.load(Ordering::SeqCst) {
                        (
                            axum::http::StatusCode::INTERNAL_SERVER_ERROR,
                            Json(serde_json::json!({ "error": "simulated upload failure" })),
                        )
                    } else {
                        (
                            axum::http::StatusCode::OK,
                            Json(serde_json::json!({
                                "id": "meta_up_1",
                                "name": "upload_me.nfo",
                                "mimeType": "text/xml",
                                "parents": ["show_a"],
                                "size": "26",
                                "md5Checksum": "md5_uploaded_ok",
                                "modifiedTime": "2026-01-01T00:05:00Z",
                                "trashed": false
                            })),
                        )
                    }
                }
            }),
        );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let base_url = format!("http://{}", addr);
    let srv = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let gdrive = GoogleDriveHub::new_with_base_urls("", 1000.0, &base_url, &base_url).unwrap();
    gdrive.set_test_token_uri_override(format!("{}/token", base_url));
    let coord = SyncCoordinator::new(db.clone(), gdrive, IntegrationDispatcher::new().unwrap());

    // First attempt: both metadata download and metadata upload fail with HTTP 500.
    let rep_fail = coord
        .run_drive_incremental_sync(drive_id, "IntervalPoll", false)
        .await
        .unwrap();
    assert_eq!(rep_fail.len(), 1);
    assert!(
        rep_fail[0].errors.len() >= 2,
        "both download and upload failures must be recorded in stats.errors"
    );
    assert_eq!(
        db.get_drive(drive_id)
            .await
            .unwrap()
            .unwrap()
            .start_page_token,
        "tok_1",
        "start_page_token must remain at tok_1 when metadata transfers fail"
    );
    assert!(
        db.get_node("meta_dl_1").await.unwrap().is_none(),
        "gd_nodes must remain at base_token while token advance is deferred"
    );

    // Clear fault: retry must succeed and advance token to tok_2.
    fail_transfers.store(false, Ordering::SeqCst);
    let rep_ok = coord
        .run_drive_incremental_sync(drive_id, "IntervalPoll", false)
        .await
        .unwrap();
    assert_eq!(rep_ok.len(), 1);
    assert!(rep_ok[0].errors.is_empty());
    assert_eq!(rep_ok[0].meta_downloaded, 1);
    assert_eq!(rep_ok[0].meta_uploaded, 1);
    assert_eq!(
        db.get_drive(drive_id)
            .await
            .unwrap()
            .unwrap()
            .start_page_token,
        "tok_2"
    );
    assert!(strm_dir.join("ShowA").join("download_me.nfo").exists());

    // Non-retryable config warning (read-only account with upload enabled) must NOT block
    // token advancement on the next batch.
    let mut ro_acc = acc.clone();
    ro_acc.read_only_lock = true;
    db.upsert_account(&ro_acc).await.unwrap();
    let mut drv_reset = db.get_drive(drive_id).await.unwrap().unwrap();
    drv_reset.start_page_token = "tok_1".into();
    db.upsert_drive(&drv_reset).await.unwrap();

    let rep_ro = coord
        .run_drive_incremental_sync(drive_id, "IntervalPoll", false)
        .await
        .unwrap();
    srv.abort();

    assert_eq!(rep_ro.len(), 1);
    assert!(
        rep_ro[0]
            .errors
            .iter()
            .any(|e| e.contains("元数据回传跳过：")),
        "missing writable account warning should still be surfaced"
    );
    assert_eq!(
        db.get_drive(drive_id)
            .await
            .unwrap()
            .unwrap()
            .start_page_token,
        "tok_2",
        "non-retryable missing writable account warning must not wedge start_page_token"
    );

    coord.shutdown_log_writer().await;
    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[test]
fn test_classify_non_retryable_apply_errors_http_and_os() {
    use crate::engine::helpers::is_non_retryable_apply_error;

    // Permanent Google Drive HTTP errors and reasons must not stall start_page_token.
    for permanent in [
        "ShowA/poster.nfo: 下载云端文件失败 (HTTP 403)：Forbidden",
        "ShowA/poster.nfo: 下载云端文件失败 (HTTP 403)：fileNotDownloadable",
        "ShowA/poster.nfo: Google Drive API 返回错误 (HTTP 403)：insufficientFilePermissions",
        "ShowA/poster.nfo: 下载云端文件失败 (HTTP 404)：File not found",
        "ShowA/poster.nfo: 下载云端文件失败 (HTTP 410)：Gone",
        "ShowA/poster.nfo: 下载云端文件失败 (HTTP 451)：Unavailable For Legal Reasons",
        "ShowA/poster.nfo: cannotDownloadAbusiveFile",
        "ShowA/poster.nfo: File name too long (os error 36)",
        "ShowA/poster.nfo: Invalid argument (os error 22)",
        "ShowA/poster.nfo: Read-only file system (os error 30)",
        "ShowA/poster.nfo: Permission denied (os error 13)",
        "ShowA/poster.nfo: Access is denied. (os error 5)",
        "ShowA/poster.nfo: No such file or directory (os error 2)",
        "ShowA/poster.nfo: The system cannot find the file specified. (os error 2)",
        "元数据回传跳过：无可用可写账号",
        "账号 'ro' 已开启只读保护，禁止上传元数据至 Google Drive",
        "ShowA/poster.nfo: 符号链接 '/strm/ShowA/link' 越界超出根目录 '/strm'",
        "ShowA/poster.nfo: 解析后的路径 '/strm/ShowA/link/file' 越界超出根目录 '/strm'",
        "ShowA/poster.nfo: 路径 '/strm/ShowA/bad' 经过无法解析的符号链接：No such file or directory",
        "ShowA/poster.nfo: 相对路径包含上级目录跳转 '..'：'../escape.mkv'",
        "ShowA/poster.nfo: 相对路径包含不安全片段 '..'：'ShowA/../escape.mkv'",
        "ShowA/poster.nfo: 相对路径不能为绝对路径：'/etc/passwd'",
        "ShowA/poster.nfo: 相对路径不能为空",
    ] {
        assert!(
            is_non_retryable_apply_error(permanent),
            "expected permanent/non-retryable classification for: {}",
            permanent
        );
    }

    // Transient HTTP rate-limit/5xx and transient OS errors must remain retryable.
    for retryable in [
        "ShowA/poster.nfo: 下载云端文件失败 (HTTP 403)：userRateLimitExceeded",
        "ShowA/poster.nfo: 下载云端文件失败 (HTTP 403)：rateLimitExceeded",
        "ShowA/poster.nfo: 下载云端文件失败 (HTTP 403)：dailyLimitExceeded",
        "ShowA/poster.nfo: 下载云端文件失败 (HTTP 403)：downloadQuotaExceeded",
        "ShowA/poster.nfo: HTTP 429 Too Many Requests",
        "ShowA/poster.nfo: 下载云端文件失败 (HTTP 500)：Internal Server Error",
        "ShowA/poster.nfo: 下载云端文件失败 (HTTP 503)：Service Unavailable",
        "ShowA/poster.nfo: operation timed out",
        "删除本地 STRM 失败 ShowA/Ep.strm: Is a directory (os error 21)",
        "删除本地 STRM 失败 ShowA/Ep.strm: sharing violation (os error 32)",
    ] {
        assert!(
            !is_non_retryable_apply_error(retryable),
            "expected retryable classification for: {}",
            retryable
        );
    }
}

#[tokio::test]
async fn test_incremental_permanent_errors_advance_immediately_without_stalling_drive() {
    use axum::{
        extract::Path as AxumPath,
        http::StatusCode,
        routing::{get, post},
        Json, Router,
    };

    let tmp_dir = std::env::temp_dir().join(format!("sf_inc_perm_err_{}", Uuid::new_v4().simple()));
    let strm_dir = tmp_dir.join("strm");
    let mount_dir = tmp_dir.join("mount");
    std::fs::create_dir_all(strm_dir.join("ShowA")).unwrap();
    std::fs::create_dir_all(mount_dir.join("ShowA")).unwrap();

    let db = Database::open(&tmp_dir.join("test.db")).unwrap();
    let acc = GoogleAccount {
        id: "acc_perm".into(),
        name: "AccPerm".into(),
        email: "perm@test.local".into(),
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
    };
    db.upsert_account(&acc).await.unwrap();

    let drive_id = "drv_perm";
    let drive = DriveRecord {
        drive_id: drive_id.into(),
        account_id: acc.id.clone(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "manual".into(),
        pull_concurrency: 1,
        pull_stream_cap: 1,
        pull_calibrated_at: None,
        drive_name: "MediaDrive".into(),
        remark: String::new(),
        is_team_drive: true,
        start_page_token: "tok_perm_1".into(),
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        total_nodes: 0,
        last_full_sync_at: None,
        last_inc_sync_at: None,
        provider_type: Default::default(),
        provider_config_json: "{}".to_string(),
    };
    db.upsert_drive(&drive).await.unwrap();
    db.replace_drive_tree(
        &drive,
        &[CloudNode {
            id: "show_a".into(),
            drive_id: drive_id.into(),
            parent_id: drive_id.into(),
            name: "ShowA".into(),
            mime_type: "application/vnd.google-apps.folder".into(),
            is_dir: true,
            size: 0,
            md5_checksum: String::new(),
            modified_time: 10,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
            trashed: false,
        }],
    )
    .await
    .unwrap();

    let mut api_task = make_test_meta_task(drive_id, &strm_dir, &mount_dir);
    api_task.id = "task_perm_api".into();
    api_task.name = "TaskPermApi".into();
    api_task.download_missing_meta = true;
    api_task.meta_download_source = MetaDownloadSource::DriveApi;
    db.upsert_task(&api_task).await.unwrap();

    let mount_strm_dir = tmp_dir.join("strm_mount");
    std::fs::create_dir_all(mount_strm_dir.join("ShowA")).unwrap();
    let mut mount_task = make_test_meta_task(drive_id, &mount_strm_dir, &mount_dir);
    mount_task.id = "task_perm_mount".into();
    mount_task.name = "TaskPermMount".into();
    mount_task.download_missing_meta = true;
    mount_task.meta_download_source = MetaDownloadSource::LocalMount;
    db.upsert_task(&mount_task).await.unwrap();

    let app = Router::new()
        .route(
            "/token",
            post(|| async {
                Json(serde_json::json!({
                    "access_token": "tok_perm",
                    "expires_in": 3600,
                    "token_type": "Bearer"
                }))
            }),
        )
        .route(
            "/drive/v3/changes",
            get(|| async {
                Json(serde_json::json!({
                    "newStartPageToken": "tok_perm_2",
                    "changes": [
                        {
                            "fileId": "meta_403",
                            "removed": false,
                            "file": {
                                "id": "meta_403",
                                "name": "forbidden.nfo",
                                "mimeType": "text/xml",
                                "parents": ["show_a"],
                                "size": "24",
                                "md5Checksum": "md5_403",
                                "modifiedTime": "2026-01-01T00:00:00Z",
                                "trashed": false
                            }
                        },
                        {
                            "fileId": "meta_404",
                            "removed": false,
                            "file": {
                                "id": "meta_404",
                                "name": "missing.nfo",
                                "mimeType": "text/xml",
                                "parents": ["show_a"],
                                "size": "24",
                                "md5Checksum": "md5_404",
                                "modifiedTime": "2026-01-01T00:00:00Z",
                                "trashed": false
                            }
                        }
                    ]
                }))
            }),
        )
        .route(
            "/drive/v3/files/:id",
            get(|AxumPath(id): AxumPath<String>| async move {
                if id == "meta_403" {
                    (
                        StatusCode::FORBIDDEN,
                        r#"{"error":{"code":403,"message":"Only files with binary content can be downloaded.","errors":[{"reason":"fileNotDownloadable"}]}}"#,
                    )
                } else {
                    (
                        StatusCode::NOT_FOUND,
                        r#"{"error":{"code":404,"message":"File not found"}}"#,
                    )
                }
            }),
        );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base_url = format!("http://{}", listener.local_addr().unwrap());
    let srv = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let gdrive = GoogleDriveHub::new_with_base_urls("", 1000.0, &base_url, &base_url).unwrap();
    gdrive.set_test_token_uri_override(format!("{}/token", base_url));
    let coord = SyncCoordinator::new(db.clone(), gdrive, IntegrationDispatcher::new().unwrap());

    let reports = coord
        .run_drive_incremental_sync(drive_id, "IntervalPoll", false)
        .await
        .unwrap();
    srv.abort();

    assert_eq!(reports.len(), 2);
    assert!(
        reports.iter().all(|r| !r.errors.is_empty()),
        "permanent HTTP 403/404 and missing local-mount errors must still be reported in stats.errors"
    );
    assert_eq!(
        db.get_drive(drive_id)
            .await
            .unwrap()
            .unwrap()
            .start_page_token,
        "tok_perm_2",
        "permanent per-file errors must not stall start_page_token"
    );

    coord.shutdown_log_writer().await;
    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[tokio::test]
async fn test_incremental_sync_rejects_missing_drive_and_non_cursor_provider() {
    let (_tmp, db, coord) = open_test_coordinator("inc_provider_err.db");

    let missing_err = coord
        .run_drive_incremental_sync("drv_missing_inc", "Manual", false)
        .await
        .unwrap_err();
    assert!(missing_err.to_string().contains("drv_missing_inc"));

    let mut openlist_drive =
        build_test_drive_record("drv_openlist_inc", "", "OpenListDrive", "tok_1");
    openlist_drive.provider_type = CloudProviderType::OpenList;
    db.upsert_drive(&openlist_drive).await.unwrap();

    let provider_err = coord
        .run_drive_incremental_sync("drv_openlist_inc", "Manual", false)
        .await
        .unwrap_err();
    assert!(
        provider_err.to_string().contains("不支持增量游标同步"),
        "expected unsupported incremental cursor error, got: {}",
        provider_err
    );

    coord.shutdown_log_writer().await;
}

#[tokio::test]
async fn test_incremental_empty_changes_and_out_of_scope_sibling_prefix_are_idempotent() {
    use axum::{routing::get, Json, Router};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    let tmp = tempfile::TempDir::new().unwrap();
    let strm_dir = tmp.path().join("strm");
    let mount_dir = tmp.path().join("mount");
    std::fs::create_dir_all(&strm_dir).unwrap();
    std::fs::create_dir_all(&mount_dir).unwrap();

    let db = Database::open(&tmp.path().join("inc_scope_idem.db")).unwrap();
    let acc = make_test_oauth_account("acc_inc_scope", "IncScope", "incscope@test.local", true);
    db.upsert_account(&acc).await.unwrap();

    let drive = build_test_drive_record("drv_inc_scope", &acc.id, "MediaDrive", "tok_s1");
    db.upsert_drive(&drive).await.unwrap();
    db.replace_drive_tree(
        &drive,
        &[
            make_test_dir_node("drv_inc_scope", "dir_anime", "drv_inc_scope", "Anime", 10),
            make_test_dir_node("drv_inc_scope", "dir_anime2", "drv_inc_scope", "Anime2", 10),
        ],
    )
    .await
    .unwrap();

    let mut task = make_test_meta_task("drv_inc_scope", &strm_dir, &mount_dir);
    task.id = "task_inc_scope".into();
    task.name = "AnimeOnlyTask".into();
    task.cloud_monitor_path = "/MediaDrive/Anime".into();
    task.cloud_monitor_folder_id = "dir_anime".into();
    task.download_missing_meta = false;
    db.upsert_task(&task).await.unwrap();

    let call_idx = Arc::new(AtomicUsize::new(0));
    let call_idx_srv = Arc::clone(&call_idx);
    let app = Router::new().route(
        "/drive/v3/changes",
        get(move || {
            let idx = call_idx_srv.fetch_add(1, Ordering::SeqCst);
            async move {
                if idx == 0 {
                    // Empty changes with token bump.
                    Json(serde_json::json!({
                        "newStartPageToken": "tok_s2",
                        "changes": []
                    }))
                } else {
                    // Change in sibling folder `/MediaDrive/Anime2/Ep01.mkv` outside `/MediaDrive/Anime`.
                    Json(serde_json::json!({
                        "newStartPageToken": "tok_s3",
                        "changes": [{
                            "fileId": "f_sibling",
                            "removed": false,
                            "file": {
                                "id": "f_sibling",
                                "name": "Ep01.mkv",
                                "mimeType": "video/x-matroska",
                                "parents": ["dir_anime2"],
                                "size": "20971520",
                                "md5Checksum": "md5_sib",
                                "modifiedTime": "2026-01-01T00:00:00Z",
                                "trashed": false
                            }
                        }]
                    }))
                }
            }
        }),
    );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base_url = format!("http://{}", listener.local_addr().unwrap());
    let srv = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let gdrive = GoogleDriveHub::new_with_base_urls("", 1000.0, &base_url, &base_url).unwrap();
    gdrive.seed_test_access_token(&acc.id, "tok_inc_scope");
    let coord = SyncCoordinator::new(db.clone(), gdrive, IntegrationDispatcher::new().unwrap());

    // First run: empty changes advances token cleanly without touching local disk.
    let rep1 = coord
        .run_drive_incremental_sync("drv_inc_scope", "IntervalPoll", false)
        .await
        .unwrap();
    assert!(rep1
        .iter()
        .all(|r| r.strm_created == 0 && r.errors.is_empty()));
    assert_eq!(
        db.get_drive("drv_inc_scope")
            .await
            .unwrap()
            .unwrap()
            .start_page_token,
        "tok_s2"
    );

    // Second run: sibling prefix `/MediaDrive/Anime2` must not match `/MediaDrive/Anime`.
    let rep2 = coord
        .run_drive_incremental_sync("drv_inc_scope", "IntervalPoll", false)
        .await
        .unwrap();
    srv.abort();

    assert!(rep2
        .iter()
        .all(|r| r.strm_created == 0 && r.errors.is_empty()));
    assert!(
        std::fs::read_dir(&strm_dir).unwrap().next().is_none(),
        "out-of-scope sibling prefix must not create any local STRM files"
    );
    assert_eq!(
        db.get_drive("drv_inc_scope")
            .await
            .unwrap()
            .unwrap()
            .start_page_token,
        "tok_s3"
    );
    assert!(db.get_node("f_sibling").await.unwrap().is_some());

    coord.shutdown_log_writer().await;
}
