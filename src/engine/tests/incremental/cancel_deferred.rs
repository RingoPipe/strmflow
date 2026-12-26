use super::super::*;
use crate::db::Database;
use crate::gdrive::GoogleDriveHub;
use crate::integrations::IntegrationDispatcher;
use crate::models::*;
use std::time::Duration;

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn test_incremental_cancel_during_deferred_meta_download_preserves_cursor() {
    use axum::{
        extract::State,
        routing::{get, post},
        Json, Router,
    };
    use serde_json::json;

    #[derive(Clone)]
    struct CancelDlState {
        entered_tx: tokio::sync::watch::Sender<bool>,
        release_rx: tokio::sync::watch::Receiver<bool>,
    }

    let (entered_tx, mut entered_rx) = tokio::sync::watch::channel(false);
    let (release_tx, release_rx) = tokio::sync::watch::channel(false);
    let mock_state = CancelDlState {
        entered_tx,
        release_rx,
    };

    let tmp_dir = tempfile::tempdir().unwrap();
    let db = Database::open(&tmp_dir.path().join("inc_cancel_dl.db")).unwrap();
    let strm_dir = tmp_dir.path().join("strm_dl");
    let mount_dir = tmp_dir.path().join("mount");
    std::fs::create_dir_all(&strm_dir).unwrap();
    std::fs::create_dir_all(&mount_dir).unwrap();

    let app = Router::new()
        .route(
            "/token",
            post(|| async { Json(json!({ "access_token": "tok_cdl", "expires_in": 3600 })) }),
        )
        .route(
            "/drive/v3/changes",
            get(|| async {
                Json(json!({
                    "newStartPageToken": "tok_cdl_2",
                    "changes": [{
                        "fileId": "meta_dl_cancel",
                        "removed": false,
                        "file": {
                            "id": "meta_dl_cancel",
                            "name": "MovieA.nfo",
                            "mimeType": "text/xml",
                            "parents": ["dir_cdl"],
                            "size": "16",
                            "md5Checksum": "md5_cdl_1",
                            "modifiedTime": "2026-01-02T00:00:00Z",
                            "trashed": false
                        }
                    }]
                }))
            }),
        )
        .route(
            "/drive/v3/files/meta_dl_cancel",
            get(|State(st): State<CancelDlState>| async move {
                let _ = st.entered_tx.send(true);
                let mut rx = st.release_rx.clone();
                let _ = rx.wait_for(|&v| v).await;
                "<downloaded_nfo/>"
            }),
        )
        .with_state(mock_state);

    struct AbortOnDrop(tokio::task::JoinHandle<()>);
    impl Drop for AbortOnDrop {
        fn drop(&mut self) {
            self.0.abort();
        }
    }

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base_url = format!("http://{}", listener.local_addr().unwrap());
    let _srv = AbortOnDrop(tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    }));

    let coord = SyncCoordinator::new(
        db.clone(),
        GoogleDriveHub::new_with_base_urls("", 200.0, &base_url, &base_url).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );
    coord
        .gdrive
        .set_test_token_uri_override(format!("{}/token", base_url));

    let acc = make_test_sa_account_with_token_uri("acc_cdl", format!("{}/token", base_url));
    db.upsert_account(&acc).await.unwrap();

    let drive = DriveRecord {
        drive_id: "drv_cancel_dl".into(),
        account_id: acc.id.clone(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        drive_name: "CancelDlDrive".into(),
        remark: String::new(),
        is_team_drive: true,
        start_page_token: "tok_cdl_1".into(),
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
            id: "dir_cdl".into(),
            drive_id: "drv_cancel_dl".into(),
            parent_id: "drv_cancel_dl".into(),
            name: "Movies".into(),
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

    let mut task = make_test_meta_task("drv_cancel_dl", &strm_dir, &mount_dir);
    task.id = "task_cancel_dl".into();
    task.cloud_monitor_path = "/CancelDlDrive/Movies".into();
    task.download_missing_meta = true;
    task.num_threads = 1;
    db.upsert_task(&task).await.unwrap();

    let coord_bg = coord.clone();
    let inc_handle = tokio::spawn(async move {
        coord_bg
            .run_drive_incremental_sync("drv_cancel_dl", "ManualIncremental", false)
            .await
    });

    tokio::time::timeout(Duration::from_secs(5), entered_rx.wait_for(|&v| v))
        .await
        .expect("incremental sync must reach deferred metadata download")
        .unwrap();

    let jobs = coord.list_active_jobs();
    assert!(
        jobs.iter().any(|j| j.target_id == "drv_cancel_dl"),
        "standalone incremental job must be registered"
    );
    assert_eq!(coord.cancel_all_active_jobs(), 1);
    let _ = release_tx.send(true);

    let res = tokio::time::timeout(Duration::from_secs(5), inc_handle)
        .await
        .expect("cancelled incremental sync must terminate promptly")
        .unwrap();
    assert!(
        res.is_err(),
        "cancelling during deferred metadata download must return Err, got {:?}",
        res
    );

    let drive_after = db.get_drive("drv_cancel_dl").await.unwrap().unwrap();
    assert_eq!(
        drive_after.start_page_token, "tok_cdl_1",
        "start_page_token must not advance when deferred metadata download is cancelled"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn test_incremental_cancel_during_deferred_meta_upload_preserves_cursor() {
    use axum::{
        extract::State,
        routing::{get, patch, post},
        Json, Router,
    };
    use serde_json::json;

    #[derive(Clone)]
    struct CancelUpState {
        entered_tx: tokio::sync::watch::Sender<bool>,
        release_rx: tokio::sync::watch::Receiver<bool>,
    }

    let (entered_tx, mut entered_rx) = tokio::sync::watch::channel(false);
    let (release_tx, release_rx) = tokio::sync::watch::channel(false);
    let mock_state = CancelUpState {
        entered_tx,
        release_rx,
    };

    let tmp_dir = tempfile::tempdir().unwrap();
    let db = Database::open(&tmp_dir.path().join("inc_cancel_up.db")).unwrap();
    let strm_dir = tmp_dir.path().join("strm_up");
    let mount_dir = tmp_dir.path().join("mount");
    std::fs::create_dir_all(&strm_dir).unwrap();
    std::fs::create_dir_all(&mount_dir).unwrap();
    std::fs::write(strm_dir.join("Ep01.nfo"), "<local_newer/>").unwrap();

    let app = Router::new()
        .route(
            "/token",
            post(|| async { Json(json!({ "access_token": "tok_cup", "expires_in": 3600 })) }),
        )
        .route(
            "/drive/v3/changes",
            get(|| async {
                Json(json!({
                    "newStartPageToken": "tok_cup_2",
                    "changes": [{
                        "fileId": "meta_up_cancel",
                        "removed": false,
                        "file": {
                            "id": "meta_up_cancel",
                            "name": "Ep01.nfo",
                            "mimeType": "text/xml",
                            "parents": ["dir_cup"],
                            "size": "14",
                            "md5Checksum": "old_cloud_md5",
                            "modifiedTime": "2020-01-01T00:00:00Z",
                            "trashed": false
                        }
                    }]
                }))
            }),
        )
        .route(
            "/upload/drive/v3/files/meta_up_cancel",
            patch(|State(st): State<CancelUpState>| async move {
                let _ = st.entered_tx.send(true);
                let mut rx = st.release_rx.clone();
                let _ = rx.wait_for(|&v| v).await;
                Json(json!({
                    "id": "meta_up_cancel",
                    "name": "Ep01.nfo",
                    "parents": ["dir_cup"],
                    "mimeType": "text/xml",
                    "size": "14",
                    "md5Checksum": "new_uploaded_md5",
                    "modifiedTime": "2026-01-02T00:00:00Z"
                }))
            }),
        )
        .with_state(mock_state);

    struct AbortOnDrop(tokio::task::JoinHandle<()>);
    impl Drop for AbortOnDrop {
        fn drop(&mut self) {
            self.0.abort();
        }
    }

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base_url = format!("http://{}", listener.local_addr().unwrap());
    let _srv = AbortOnDrop(tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    }));

    let coord = SyncCoordinator::new(
        db.clone(),
        GoogleDriveHub::new_with_base_urls("", 200.0, &base_url, &base_url).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );
    coord
        .gdrive
        .set_test_token_uri_override(format!("{}/token", base_url));

    let acc = make_test_sa_account_with_token_uri("acc_cup", format!("{}/token", base_url));
    db.upsert_account(&acc).await.unwrap();

    let drive = DriveRecord {
        drive_id: "drv_cancel_up".into(),
        account_id: acc.id.clone(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        drive_name: "CancelUpDrive".into(),
        remark: String::new(),
        is_team_drive: true,
        start_page_token: "tok_cup_1".into(),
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
            id: "dir_cup".into(),
            drive_id: "drv_cancel_up".into(),
            parent_id: "drv_cancel_up".into(),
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

    let mut task = make_test_meta_task("drv_cancel_up", &strm_dir, &mount_dir);
    task.id = "task_cancel_up".into();
    task.cloud_monitor_path = "/CancelUpDrive/Shows".into();
    task.conflict_policy = MetaConflictPolicy::NewerWins;
    task.upload_meta_whitelist = ".nfo".into();
    task.meta_upload_streams = 1;
    db.upsert_task(&task).await.unwrap();

    let coord_bg = coord.clone();
    let inc_handle = tokio::spawn(async move {
        coord_bg
            .run_drive_incremental_sync("drv_cancel_up", "ManualIncremental", false)
            .await
    });

    tokio::time::timeout(Duration::from_secs(5), entered_rx.wait_for(|&v| v))
        .await
        .expect("incremental sync must reach deferred metadata upload")
        .unwrap();

    let jobs = coord.list_active_jobs();
    assert!(
        jobs.iter().any(|j| j.target_id == "drv_cancel_up"),
        "standalone incremental job must be registered"
    );
    assert_eq!(coord.cancel_all_active_jobs(), 1);
    let _ = release_tx.send(true);

    let res = tokio::time::timeout(Duration::from_secs(5), inc_handle)
        .await
        .expect("cancelled incremental sync must terminate promptly")
        .unwrap();
    assert!(
        res.is_err(),
        "cancelling during deferred metadata upload must return Err, got {:?}",
        res
    );

    let drive_after = db.get_drive("drv_cancel_up").await.unwrap().unwrap();
    assert_eq!(
        drive_after.start_page_token, "tok_cup_1",
        "start_page_token must not advance when deferred metadata upload is cancelled"
    );
}
