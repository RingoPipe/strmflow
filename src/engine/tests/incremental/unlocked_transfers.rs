use super::super::*;
use crate::db::Database;
use crate::gdrive::GoogleDriveHub;
use crate::integrations::IntegrationDispatcher;
use crate::models::*;
use std::time::Duration;

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn test_incremental_sync_releases_strm_dir_lock_for_download_and_upload_and_commits_cas() {
    use axum::{
        extract::State,
        routing::{get, patch, post},
        Json, Router,
    };
    use serde_json::json;

    #[derive(Clone)]
    struct IncBothState {
        dl_entered_tx: tokio::sync::watch::Sender<bool>,
        dl_release_rx: tokio::sync::watch::Receiver<bool>,
        up_entered_tx: tokio::sync::watch::Sender<bool>,
        up_release_rx: tokio::sync::watch::Receiver<bool>,
    }

    let (dl_entered_tx, mut dl_entered_rx) = tokio::sync::watch::channel(false);
    let (dl_release_tx, dl_release_rx) = tokio::sync::watch::channel(false);
    let (up_entered_tx, mut up_entered_rx) = tokio::sync::watch::channel(false);
    let (up_release_tx, up_release_rx) = tokio::sync::watch::channel(false);

    let mock_state = IncBothState {
        dl_entered_tx,
        dl_release_rx,
        up_entered_tx,
        up_release_rx,
    };

    let tmp_dir = tempfile::tempdir().unwrap();
    let db = Database::open(&tmp_dir.path().join("inc_dl_up_cas.db")).unwrap();
    let strm_dir = tmp_dir.path().join("strm_inc_both");
    let mount_dir = tmp_dir.path().join("mount");
    std::fs::create_dir_all(&strm_dir).unwrap();
    std::fs::create_dir_all(&mount_dir).unwrap();

    // Seed Ep02.nfo locally with newer mtime to trigger an overwrite upload alongside Ep01.nfo download.
    std::fs::write(strm_dir.join("Ep02.nfo"), "<local_newer_inc/>").unwrap();

    let app = Router::new()
        .route(
            "/token",
            post(|| async { Json(json!({ "access_token": "tok_both", "expires_in": 3600 })) }),
        )
        .route(
            "/drive/v3/changes",
            get(|| async {
                Json(json!({
                    "newStartPageToken": "tok_both_2",
                    "changes": [
                        {
                            "fileId": "meta_dl_1",
                            "removed": false,
                            "file": {
                                "id": "meta_dl_1",
                                "name": "Ep01.nfo",
                                "mimeType": "text/xml",
                                "parents": ["dir_shows"],
                                "size": "21",
                                "md5Checksum": "md5_dl_1",
                                "modifiedTime": "2026-01-02T00:00:00Z",
                                "trashed": false
                            }
                        },
                        {
                            "fileId": "meta_up_2",
                            "removed": false,
                            "file": {
                                "id": "meta_up_2",
                                "name": "Ep02.nfo",
                                "mimeType": "text/xml",
                                "parents": ["dir_shows"],
                                "size": "14",
                                "md5Checksum": "old_cloud_md5_2",
                                "modifiedTime": "2020-01-01T00:00:00Z",
                                "trashed": false
                            }
                        }
                    ]
                }))
            }),
        )
        .route(
            "/drive/v3/files/meta_dl_1",
            get(|State(st): State<IncBothState>| async move {
                let _ = st.dl_entered_tx.send(true);
                let mut release_rx = st.dl_release_rx.clone();
                let _ = release_rx.wait_for(|&released| released).await;
                "<inc_downloaded_nfo/>"
            }),
        )
        .route(
            "/upload/drive/v3/files/meta_up_2",
            patch(|State(st): State<IncBothState>| async move {
                let _ = st.up_entered_tx.send(true);
                let mut release_rx = st.up_release_rx.clone();
                let _ = release_rx.wait_for(|&released| released).await;
                Json(json!({
                    "id": "meta_up_2",
                    "name": "Ep02.nfo",
                    "parents": ["dir_shows"],
                    "mimeType": "text/xml",
                    "size": "18",
                    "md5Checksum": "committed_up_md5_2",
                    "modifiedTime": "2026-01-03T00:00:00Z"
                }))
            }),
        )
        .with_state(mock_state);

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base_url = format!("http://{}", listener.local_addr().unwrap());
    let srv = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let coord = SyncCoordinator::new(
        db.clone(),
        GoogleDriveHub::new_with_base_urls("", 200.0, &base_url, &base_url).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );
    coord
        .gdrive
        .set_test_token_uri_override(format!("{}/token", base_url));

    let acc = make_test_sa_account_with_token_uri("acc_inc_both", format!("{}/token", base_url));
    db.upsert_account(&acc).await.unwrap();

    let drive = DriveRecord {
        drive_id: "drv_inc_both".into(),
        account_id: acc.id.clone(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        drive_name: "BothDrive".into(),
        remark: String::new(),
        is_team_drive: true,
        start_page_token: "tok_both_1".into(),
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        total_nodes: 1,
        last_full_sync_at: None,
        last_inc_sync_at: None,
        provider_type: Default::default(),
        provider_config_json: "{}".to_string(),
    };
    db.upsert_drive(&drive).await.unwrap();
    db.replace_drive_tree(
        &drive,
        &[CloudNode {
            id: "dir_shows".into(),
            drive_id: "drv_inc_both".into(),
            parent_id: "drv_inc_both".into(),
            name: "Shows".into(),
            mime_type: "application/vnd.google-apps.folder".into(),
            is_dir: true,
            size: 0,
            md5_checksum: String::new(),
            modified_time: 100,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
            trashed: false,
        }],
    )
    .await
    .unwrap();

    let mut task = make_test_meta_task("drv_inc_both", &strm_dir, &mount_dir);
    task.id = "task_inc_both".into();
    task.cloud_monitor_path = "/BothDrive/Shows".into();
    task.download_missing_meta = true;
    task.conflict_policy = MetaConflictPolicy::NewerWins;
    task.upload_meta_whitelist = ".nfo".into();
    task.num_threads = 1;
    task.meta_upload_streams = 1;
    db.upsert_task(&task).await.unwrap();

    let coord_bg = coord.clone();
    let inc_handle = tokio::spawn(async move {
        coord_bg
            .run_drive_incremental_sync("drv_inc_both", "RealtimeWebhook", false)
            .await
    });

    tokio::time::timeout(Duration::from_secs(5), dl_entered_rx.wait_for(|&v| v))
        .await
        .expect("incremental sync must reach metadata download barrier")
        .unwrap();
    assert!(
        coord.try_lock_strm_dir(&strm_dir).is_some(),
        "strm_dir_locks must be released during incremental metadata download"
    );
    assert!(
        !strm_dir.join("Ep01.nfo").exists(),
        "downloaded metadata must stay staged until commit phase"
    );
    let _ = dl_release_tx.send(true);

    tokio::time::timeout(Duration::from_secs(5), up_entered_rx.wait_for(|&v| v))
        .await
        .expect("incremental sync must reach metadata upload barrier")
        .unwrap();
    assert!(
        coord.try_lock_strm_dir(&strm_dir).is_some(),
        "strm_dir_locks must be released during incremental metadata upload"
    );
    let _ = up_release_tx.send(true);

    let reports = tokio::time::timeout(Duration::from_secs(5), inc_handle)
        .await
        .expect("incremental sync must finish after barriers release")
        .unwrap()
        .unwrap();

    assert_eq!(reports.len(), 1);
    assert_eq!(reports[0].meta_downloaded, 1);
    assert_eq!(reports[0].meta_uploaded, 1);
    assert!(
        reports[0].errors.is_empty(),
        "errors: {:?}",
        reports[0].errors
    );
    assert_eq!(
        std::fs::read_to_string(strm_dir.join("Ep01.nfo")).unwrap(),
        "<inc_downloaded_nfo/>"
    );

    let updated_drive = db.get_drive("drv_inc_both").await.unwrap().unwrap();
    assert_eq!(updated_drive.start_page_token, "tok_both_2");
    let nodes = db.list_all_drive_nodes("drv_inc_both").await.unwrap();
    let up_node = nodes.iter().find(|n| n.id == "meta_up_2").unwrap();
    assert_eq!(up_node.md5_checksum, "committed_up_md5_2");

    let leftover_stage = std::fs::read_dir(&strm_dir).unwrap().flatten().any(|e| {
        e.file_name()
            .to_string_lossy()
            .starts_with(crate::engine::full_sync::META_STAGE_DIR_PREFIX)
    });
    assert!(
        !leftover_stage,
        "staging directory must be cleaned up after incremental sync"
    );

    srv.abort();
    coord.shutdown_log_writer().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn test_incremental_sync_concurrent_folder_delete_during_download_does_not_recreate_folder() {
    use axum::{
        extract::State,
        routing::{get, post},
        Json, Router,
    };
    use serde_json::json;

    #[derive(Clone)]
    struct IncDelBarrierState {
        dl_entered_tx: tokio::sync::watch::Sender<bool>,
        dl_release_rx: tokio::sync::watch::Receiver<bool>,
    }

    let (dl_entered_tx, mut dl_entered_rx) = tokio::sync::watch::channel(false);
    let (dl_release_tx, dl_release_rx) = tokio::sync::watch::channel(false);
    let mock_state = IncDelBarrierState {
        dl_entered_tx,
        dl_release_rx,
    };

    let tmp_dir = tempfile::tempdir().unwrap();
    let db = Database::open(&tmp_dir.path().join("inc_del_safe.db")).unwrap();
    let strm_dir = tmp_dir.path().join("strm_inc_delsafe");
    let mount_dir = tmp_dir.path().join("mount");
    std::fs::create_dir_all(&strm_dir).unwrap();
    std::fs::create_dir_all(&mount_dir).unwrap();

    let app = Router::new()
        .route(
            "/token",
            post(|| async { Json(json!({ "access_token": "tok_inc_ds", "expires_in": 3600 })) }),
        )
        .route(
            "/drive/v3/changes",
            get(|| async {
                Json(json!({
                    "newStartPageToken": "tok_ds_2",
                    "changes": [
                        {
                            "fileId": "inc_show_mkv",
                            "removed": false,
                            "file": {
                                "id": "inc_show_mkv",
                                "name": "Ep01.mkv",
                                "mimeType": "video/x-matroska",
                                "parents": ["dir_show_del"],
                                "size": "1048576",
                                "md5Checksum": "md5_inc_mkv",
                                "modifiedTime": "2026-01-02T00:00:00Z",
                                "trashed": false
                            }
                        },
                        {
                            "fileId": "inc_show_nfo",
                            "removed": false,
                            "file": {
                                "id": "inc_show_nfo",
                                "name": "Ep01.nfo",
                                "mimeType": "text/xml",
                                "parents": ["dir_show_del"],
                                "size": "24",
                                "md5Checksum": "md5_inc_nfo",
                                "modifiedTime": "2026-01-02T00:00:00Z",
                                "trashed": false
                            }
                        }
                    ]
                }))
            }),
        )
        .route(
            "/drive/v3/files/inc_show_nfo",
            get(|State(st): State<IncDelBarrierState>| async move {
                let _ = st.dl_entered_tx.send(true);
                let mut release_rx = st.dl_release_rx.clone();
                let _ = release_rx.wait_for(|&released| released).await;
                "<orphan_inc_metadata/>"
            }),
        )
        .with_state(mock_state);

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base_url = format!("http://{}", listener.local_addr().unwrap());
    let srv = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let coord = SyncCoordinator::new(
        db.clone(),
        GoogleDriveHub::new_with_base_urls("", 200.0, &base_url, &base_url).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );
    coord
        .gdrive
        .set_test_token_uri_override(format!("{}/token", base_url));

    let acc = make_test_sa_account_with_token_uri("acc_inc_ds", format!("{}/token", base_url));
    db.upsert_account(&acc).await.unwrap();

    let drive = DriveRecord {
        drive_id: "drv_inc_ds".into(),
        account_id: acc.id.clone(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        drive_name: "IncDelSafeDrive".into(),
        remark: String::new(),
        is_team_drive: true,
        start_page_token: "tok_ds_1".into(),
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        total_nodes: 2,
        last_full_sync_at: None,
        last_inc_sync_at: None,
        provider_type: Default::default(),
        provider_config_json: "{}".to_string(),
    };
    db.upsert_drive(&drive).await.unwrap();
    db.replace_drive_tree(
        &drive,
        &[
            CloudNode {
                id: "dir_shows".into(),
                drive_id: "drv_inc_ds".into(),
                parent_id: "drv_inc_ds".into(),
                name: "Shows".into(),
                mime_type: "application/vnd.google-apps.folder".into(),
                is_dir: true,
                size: 0,
                md5_checksum: String::new(),
                modified_time: 100,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
                trashed: false,
            },
            CloudNode {
                id: "dir_show_del".into(),
                drive_id: "drv_inc_ds".into(),
                parent_id: "dir_shows".into(),
                name: "ShowDel".into(),
                mime_type: "application/vnd.google-apps.folder".into(),
                is_dir: true,
                size: 0,
                md5_checksum: String::new(),
                modified_time: 100,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
                trashed: false,
            },
        ],
    )
    .await
    .unwrap();

    let mut task = make_test_meta_task("drv_inc_ds", &strm_dir, &mount_dir);
    task.id = "task_inc_ds".into();
    task.cloud_monitor_path = "/IncDelSafeDrive/Shows".into();
    task.download_missing_meta = true;
    task.num_threads = 1;
    db.upsert_task(&task).await.unwrap();

    let coord_bg = coord.clone();
    let inc_handle = tokio::spawn(async move {
        coord_bg
            .run_drive_incremental_sync("drv_inc_ds", "RealtimeWebhook", false)
            .await
    });

    tokio::time::timeout(Duration::from_secs(5), dl_entered_rx.wait_for(|&v| v))
        .await
        .expect("incremental sync must reach unlocked metadata download")
        .unwrap();

    let show_dir = strm_dir.join("ShowDel");
    assert!(
        show_dir.is_dir(),
        "incremental pre-commit STRM creation must have created ShowDel before releasing fs_guard"
    );
    assert!(
        coord.try_lock_strm_dir(&strm_dir).is_some(),
        "strm_dir_locks must be free during incremental metadata download"
    );

    // Delete ShowDel while metadata download is paused outside strm_dir_locks.
    std::fs::remove_dir_all(&show_dir).unwrap();
    let _ = dl_release_tx.send(true);

    let reports = tokio::time::timeout(Duration::from_secs(5), inc_handle)
        .await
        .expect("incremental sync must finish after download barrier release")
        .unwrap()
        .unwrap();

    assert_eq!(reports.len(), 1);
    assert_eq!(reports[0].meta_downloaded, 0);
    assert!(
        reports[0].errors.is_empty(),
        "errors: {:?}",
        reports[0].errors
    );
    assert!(
        !show_dir.exists(),
        "deleted folder must not be recreated when committing staged incremental metadata"
    );
    assert!(
        !show_dir.join("Ep01.nfo").exists(),
        "orphan metadata file must not remain after concurrent folder delete"
    );
    let updated_drive = db.get_drive("drv_inc_ds").await.unwrap().unwrap();
    assert_eq!(updated_drive.start_page_token, "tok_ds_2");

    let leftover_stage = std::fs::read_dir(&strm_dir).unwrap().flatten().any(|e| {
        e.file_name()
            .to_string_lossy()
            .starts_with(crate::engine::full_sync::META_STAGE_DIR_PREFIX)
    });
    assert!(
        !leftover_stage,
        "staging directory must be cleaned up after skipping deleted parent"
    );

    srv.abort();
    coord.shutdown_log_writer().await;
}
