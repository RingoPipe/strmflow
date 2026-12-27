use super::*;
use crate::db::Database;
use crate::engine::SyncCoordinator;
use crate::gdrive::GoogleDriveHub;
use crate::integrations::IntegrationDispatcher;
use crate::models::GoogleAuthType;
use axum::{routing::get, Json, Router};
use chrono::Utc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

#[tokio::test]
async fn test_refresh_sa_drive_role_cache_drop_without_control_aborts_probes() {
    let hits = Arc::new(AtomicUsize::new(0));
    let hits_c = Arc::clone(&hits);
    let (entered_tx, mut entered_rx) = tokio::sync::watch::channel(0usize);
    let (release_tx, release_rx) = tokio::sync::watch::channel(false);

    let app = Router::new().route(
        "/drive/v3/drives/:drive_id",
        get(move || {
            let hits = Arc::clone(&hits_c);
            let entered = entered_tx.clone();
            let mut rel = release_rx.clone();
            async move {
                let count = hits.fetch_add(1, Ordering::SeqCst) + 1;
                let _ = entered.send(count);
                let _ = rel.wait_for(|&v| v).await;
                Json(serde_json::json!({
                    "id": "drv_sa_drop",
                    "name": "SA Drop Drive",
                    "capabilities": { "canListChildren": true }
                }))
            }
        }),
    );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base_url = format!("http://{}", listener.local_addr().unwrap());
    let srv = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let tmp = tempfile::TempDir::new().unwrap();
    let db = Database::open(&tmp.path().join("sa_role_cache_drop.db")).unwrap();
    let gdrive = GoogleDriveHub::new_with_base_urls("", 1000.0, &base_url, &base_url).unwrap();

    let account_count = 20usize;
    let mut accounts = Vec::with_capacity(account_count);
    for i in 0..account_count {
        let acc_id = format!("sa-perm-drop-{}", i);
        let acc = GoogleAccount {
            id: acc_id.clone(),
            name: format!("SA Perm {}", i),
            email: format!("sa-perm-{}@demo.iam.gserviceaccount.com", i),
            auth_type: GoogleAuthType::ServiceAccount,
            client_id: String::new(),
            client_secret: String::new(),
            refresh_token: String::new(),
            sa_private_key: String::new(),
            sa_project_id: "proj-perm".into(),
            sa_token_uri: String::new(),
            oauth_scopes: String::new(),
            qps_limit: Some(500.0),
            enabled: true,
            read_only_lock: true,
            created_at: Utc::now(),
        };
        gdrive.seed_test_access_token(&acc_id, "tok-perm-drop");
        accounts.push(acc);
    }

    let drives = vec![DriveRecord {
        drive_id: "drv_sa_drop".into(),
        account_id: "sa-perm-drop-0".into(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        drive_name: "SA Drop Drive".into(),
        remark: String::new(),
        is_team_drive: true,
        start_page_token: String::new(),
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        total_nodes: 0,
        last_full_sync_at: None,
        last_inc_sync_at: None,
        provider_type: Default::default(),
        provider_config_json: "{}".to_string(),
    }];

    let coord = SyncCoordinator::new(db.clone(), gdrive, IntegrationDispatcher::new().unwrap())
        .with_disk_logging_disabled();
    let svc = SaProvisionService::from_coordinator(&coord);

    {
        let fut = svc.refresh_sa_drive_role_cache(&drives, &accounts, None);
        tokio::pin!(fut);
        tokio::select! {
            _ = &mut fut => panic!("refresh_sa_drive_role_cache should wait on release gate"),
            res = entered_rx.wait_for(|&n| n >= 1) => {
                res.unwrap();
            }
        }
    }

    release_tx.send(true).unwrap();
    tokio::time::sleep(Duration::from_millis(80)).await;
    let hits_after_drop = hits.load(Ordering::SeqCst);
    assert!(
        hits_after_drop < account_count,
        "dropping refresh_sa_drive_role_cache with control: None must abort remaining probes, got {}/{}",
        hits_after_drop,
        account_count
    );
    assert!(
        db.list_account_drive_roles().await.unwrap().is_empty(),
        "dropped role cache refresh must not persist partial roles"
    );

    srv.abort();
    coord.shutdown_log_writer().await;
}

#[tokio::test]
async fn test_acquire_probe_permit_cancellable_handles_none_pause_and_cancel_while_waiting() {
    let sem = Arc::new(Semaphore::new(1));

    let permit = permit::acquire_probe_permit_cancellable(&sem, None)
        .await
        .unwrap();
    assert!(permit.is_some());
    drop(permit);

    let pre_cancelled = JobControl::new();
    pre_cancelled.cancel();
    assert!(
        permit::acquire_probe_permit_cancellable(&sem, Some(&pre_cancelled))
            .await
            .unwrap()
            .is_none()
    );

    // Hold the sole semaphore permit and cancel while another waiter is blocked acquiring it.
    let held = sem.clone().acquire_owned().await.unwrap();
    let ctrl = Arc::new(JobControl::new());
    let sem_c = Arc::clone(&sem);
    let ctrl_c = Arc::clone(&ctrl);
    let waiter = tokio::spawn(async move {
        permit::acquire_probe_permit_cancellable(&sem_c, Some(ctrl_c.as_ref())).await
    });
    tokio::time::sleep(Duration::from_millis(20)).await;
    ctrl.cancel();
    let res = tokio::time::timeout(Duration::from_secs(1), waiter)
        .await
        .expect("cancelled waiter must exit promptly")
        .unwrap()
        .unwrap();
    assert!(res.is_none());
    drop(held);

    // Pause then resume should eventually acquire the permit.
    let pause_ctrl = Arc::new(JobControl::new());
    pause_ctrl.pause();
    let sem_p = Arc::clone(&sem);
    let pause_c = Arc::clone(&pause_ctrl);
    let resumed_waiter = tokio::spawn(async move {
        permit::acquire_probe_permit_cancellable(&sem_p, Some(pause_c.as_ref())).await
    });
    tokio::time::sleep(Duration::from_millis(20)).await;
    assert!(!resumed_waiter.is_finished());
    pause_ctrl.resume();
    let acquired = tokio::time::timeout(Duration::from_secs(1), resumed_waiter)
        .await
        .expect("resumed waiter must acquire permit")
        .unwrap()
        .unwrap();
    assert!(acquired.is_some());
}

#[tokio::test]
async fn test_collect_probe_roles_collects_and_aborts_on_cancel() {
    use crate::models::AccountDriveRole;

    let sample_role = |aid: &str| AccountDriveRole {
        account_id: aid.into(),
        drive_id: "drv-1".into(),
        role: "reader".into(),
        can_read: true,
        can_upload: false,
        can_trash_move: false,
        error: String::new(),
        checked_at: Utc::now(),
    };

    let mut js = tokio::task::JoinSet::new();
    js.spawn(async move { sample_role("sa-1") });
    js.spawn(async move { sample_role("sa-2") });
    let collected = collect::collect_probe_roles(&mut js, None).await.unwrap();
    assert_eq!(collected.len(), 2);

    let ctrl = Arc::new(JobControl::new());
    let mut js_cancel = tokio::task::JoinSet::new();
    js_cancel.spawn(async move {
        tokio::time::sleep(Duration::from_secs(30)).await;
        sample_role("sa-slow")
    });
    let ctrl_c = Arc::clone(&ctrl);
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(20)).await;
        ctrl_c.cancel();
    });
    let cancelled_out = tokio::time::timeout(
        Duration::from_secs(1),
        collect::collect_probe_roles(&mut js_cancel, Some(ctrl.as_ref())),
    )
    .await
    .expect("collect_probe_roles must exit promptly on cancel");
    assert!(cancelled_out.is_none());
}

#[tokio::test]
async fn test_refresh_sa_drive_role_cache_persists_probed_roles() {
    let app = Router::new().route(
        "/drive/v3/drives/:drive_id",
        get(|| async {
            Json(serde_json::json!({
                "id": "drv_ok",
                "name": "OK Drive",
                "capabilities": {
                    "canListChildren": true,
                    "canAddChildren": true,
                    "canDeleteChildren": false,
                    "canRename": true,
                    "canTrashChildren": false
                }
            }))
        }),
    );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base_url = format!("http://{}", listener.local_addr().unwrap());
    let srv = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let tmp = tempfile::TempDir::new().unwrap();
    let db = Database::open(&tmp.path().join("sa_role_cache_ok.db")).unwrap();
    let gdrive = GoogleDriveHub::new_with_base_urls("", 1000.0, &base_url, &base_url).unwrap();
    gdrive.seed_test_access_token("sa-ok-1", "tok-ok");

    let accounts = vec![GoogleAccount {
        id: "sa-ok-1".into(),
        name: "SA OK 1".into(),
        email: "sa-ok-1@demo.iam.gserviceaccount.com".into(),
        auth_type: GoogleAuthType::ServiceAccount,
        client_id: String::new(),
        client_secret: String::new(),
        refresh_token: String::new(),
        sa_private_key: String::new(),
        sa_project_id: "proj-ok".into(),
        sa_token_uri: String::new(),
        oauth_scopes: String::new(),
        qps_limit: Some(500.0),
        enabled: true,
        read_only_lock: true,
        created_at: Utc::now(),
    }];
    let drives = vec![DriveRecord {
        drive_id: "drv_ok".into(),
        account_id: "sa-ok-1".into(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        drive_name: "OK Drive".into(),
        remark: String::new(),
        is_team_drive: true,
        start_page_token: String::new(),
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        total_nodes: 0,
        last_full_sync_at: None,
        last_inc_sync_at: None,
        provider_type: crate::models::CloudProviderType::GoogleDrive,
        provider_config_json: "{}".to_string(),
    }];

    let coord = SyncCoordinator::new(db.clone(), gdrive, IntegrationDispatcher::new().unwrap())
        .with_disk_logging_disabled();
    let svc = SaProvisionService::from_coordinator(&coord);

    svc.refresh_sa_drive_role_cache(&drives, &accounts, None)
        .await
        .unwrap();
    let roles = db.list_account_drive_roles().await.unwrap();
    assert_eq!(roles.len(), 1);
    assert_eq!(roles[0].account_id, "sa-ok-1");
    assert_eq!(roles[0].drive_id, "drv_ok");
    assert!(roles[0].can_read);
    assert!(roles[0].can_upload);

    srv.abort();
    coord.shutdown_log_writer().await;
}

#[tokio::test]
async fn test_refresh_sa_drive_role_cache_handles_empty_and_deduplicates_pairs() {
    let hits = Arc::new(AtomicUsize::new(0));
    let hits_clone = Arc::clone(&hits);

    let app = Router::new().route(
        "/drive/v3/drives/:drive_id",
        get(move || {
            let hits = Arc::clone(&hits_clone);
            async move {
                hits.fetch_add(1, Ordering::SeqCst);
                (
                    axum::http::StatusCode::OK,
                    Json(serde_json::json!({
                        "id": "drv_dedup",
                        "name": "Dedup Drive",
                        "capabilities": {
                            "canListChildren": true,
                            "canAddChildren": false,
                            "canDeleteChildren": false,
                            "canRename": false,
                            "canTrashChildren": false
                        }
                    })),
                )
            }
        }),
    );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let srv = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    let base_url = format!("http://{}", addr);

    let tmp = tempfile::TempDir::new().unwrap();
    let db = Database::open(&tmp.path().join("sa_role_cache_dedup.db")).unwrap();
    let gdrive = GoogleDriveHub::new_with_base_urls("", 1000.0, &base_url, &base_url).unwrap();
    gdrive.seed_test_access_token("sa-dup-1", "tok-dup");

    let account = GoogleAccount {
        id: "sa-dup-1".into(),
        name: "SA Dup 1".into(),
        email: "sa-dup-1@demo.iam.gserviceaccount.com".into(),
        auth_type: GoogleAuthType::ServiceAccount,
        client_id: String::new(),
        client_secret: String::new(),
        refresh_token: String::new(),
        sa_private_key: String::new(),
        sa_project_id: "proj-dup".into(),
        sa_token_uri: String::new(),
        oauth_scopes: String::new(),
        qps_limit: Some(500.0),
        enabled: true,
        read_only_lock: true,
        created_at: Utc::now(),
    };
    let drive = DriveRecord {
        drive_id: "drv_dedup".into(),
        account_id: "sa-dup-1".into(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        drive_name: "Dedup Drive".into(),
        remark: String::new(),
        is_team_drive: true,
        start_page_token: String::new(),
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        total_nodes: 0,
        last_full_sync_at: None,
        last_inc_sync_at: None,
        provider_type: crate::models::CloudProviderType::GoogleDrive,
        provider_config_json: "{}".to_string(),
    };

    let coord = SyncCoordinator::new(db.clone(), gdrive, IntegrationDispatcher::new().unwrap())
        .with_disk_logging_disabled();
    let svc = SaProvisionService::from_coordinator(&coord);

    svc.refresh_sa_drive_role_cache(&[], std::slice::from_ref(&account), None)
        .await
        .unwrap();
    svc.refresh_sa_drive_role_cache(std::slice::from_ref(&drive), &[], None)
        .await
        .unwrap();
    assert_eq!(hits.load(Ordering::SeqCst), 0);

    svc.refresh_sa_drive_role_cache(
        &[drive.clone(), drive.clone()],
        &[account.clone(), account.clone()],
        None,
    )
    .await
    .unwrap();
    assert_eq!(
        hits.load(Ordering::SeqCst),
        1,
        "duplicate (drive_id, account_id) pairs must only be probed once"
    );

    let roles = db.list_account_drive_roles().await.unwrap();
    assert_eq!(roles.len(), 1);
    assert!(roles[0].can_read);
    assert!(!roles[0].can_upload);

    srv.abort();
    coord.shutdown_log_writer().await;
}
