use super::super::super::*;
use super::super::*;
use crate::db::Database;
use crate::engine::SyncCoordinator;
use crate::models::*;

#[derive(Clone, Copy)]
enum WriteFaultKind {
    Forbidden403,
    RateLimit429,
    AuthDead401,
}

fn fault_http_response(
    kind: WriteFaultKind,
) -> (axum::http::StatusCode, axum::Json<serde_json::Value>) {
    match kind {
        WriteFaultKind::Forbidden403 => (
            axum::http::StatusCode::FORBIDDEN,
            axum::Json(serde_json::json!({
                "error": { "code": 403, "message": "insufficientFilePermissions" }
            })),
        ),
        WriteFaultKind::RateLimit429 => (
            axum::http::StatusCode::TOO_MANY_REQUESTS,
            axum::Json(serde_json::json!({
                "error": { "code": 429, "message": "rateLimitExceeded" }
            })),
        ),
        WriteFaultKind::AuthDead401 => (
            axum::http::StatusCode::UNAUTHORIZED,
            axum::Json(serde_json::json!({
                "error": { "code": 401, "message": "Invalid Credentials" }
            })),
        ),
    }
}

fn make_fault_test_account(id: &str, read_only: bool) -> GoogleAccount {
    GoogleAccount {
        id: id.into(),
        name: id.into(),
        email: format!("{}@example.com", id),
        auth_type: GoogleAuthType::OAuth,
        client_id: "cid".into(),
        client_secret: "csec".into(),
        refresh_token: "rt".into(),
        sa_private_key: String::new(),
        sa_project_id: String::new(),
        sa_token_uri: String::new(),
        oauth_scopes: String::new(),
        qps_limit: Some(500.0),
        enabled: true,
        read_only_lock: read_only,
        created_at: chrono::Utc::now(),
    }
}

pub(super) async fn setup_failover_pool_coord(
    db: &Database,
    drive_id: &str,
    base_url: &str,
) -> (SyncCoordinator, GoogleAccount, GoogleAccount) {
    let acc_primary = make_fault_test_account("acc_primary", true);
    let acc_w1 = make_fault_test_account("acc_w1", false);
    let acc_w2 = make_fault_test_account("acc_w2", false);
    db.upsert_account(&acc_primary).await.unwrap();
    db.upsert_account(&acc_w1).await.unwrap();
    db.upsert_account(&acc_w2).await.unwrap();

    let pool = AccountPool {
        id: format!("pool_{}", drive_id),
        name: "FailoverPool".into(),
        description: String::new(),
        account_ids: vec![acc_w1.id.clone(), acc_w2.id.clone()],
        strategy: PoolScheduleStrategy::Failover,
        max_concurrency: 4,
        cooldown_base_secs: 5,
        created_at: chrono::Utc::now(),
    };
    db.upsert_pool(&pool).await.unwrap();

    let drive = DriveRecord {
        drive_id: drive_id.into(),
        drive_name: "FaultDrive".into(),
        account_id: acc_primary.id.clone(),
        watch_account_id: String::new(),
        pool_id: pool.id.clone(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        remark: String::new(),
        is_team_drive: true,
        start_page_token: String::new(),
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        last_full_sync_at: None,
        last_inc_sync_at: None,
        total_nodes: 0,
        provider_type: Default::default(),
        provider_config_json: "{}".to_string(),
    };
    db.upsert_drive(&drive).await.unwrap();

    let gdrive =
        crate::gdrive::GoogleDriveHub::new_with_base_urls("", 500.0, base_url, base_url).unwrap();
    gdrive.set_retry_backoff_ms(0);
    gdrive.seed_test_access_token(&acc_w1.id, "tok_w1");
    gdrive.seed_test_access_token(&acc_w2.id, "tok_w2");
    let dispatcher = crate::integrations::IntegrationDispatcher::new().unwrap();
    (
        SyncCoordinator::new(db.clone(), gdrive, dispatcher),
        acc_w1,
        acc_w2,
    )
}

fn assert_fault_health(
    coord: &SyncCoordinator,
    acc_w1: &GoogleAccount,
    acc_w2: &GoogleAccount,
    fault: WriteFaultKind,
) {
    let snaps = coord
        .gdrive
        .pool()
        .get_account_health_snapshots(&[acc_w1.clone(), acc_w2.clone()]);
    let s1 = snaps.iter().find(|s| s.account_id == acc_w1.id).unwrap();
    let s2 = snaps.iter().find(|s| s.account_id == acc_w2.id).unwrap();
    assert!(s1.total_errors >= 1, "expected error recorded on acc_w1");
    assert!(
        s2.total_requests >= 1,
        "expected failover success on acc_w2"
    );
    assert_eq!(s2.total_errors, 0, "expected acc_w2 to stay error-free");
    match fault {
        WriteFaultKind::Forbidden403 => {
            assert!(s1.consecutive_failures >= 1);
        }
        WriteFaultKind::RateLimit429 => {
            assert_eq!(s1.status, "cooling");
            assert!(s1.cooldown_remaining_secs > 0);
        }
        WriteFaultKind::AuthDead401 => {
            assert_eq!(s1.status, "dead");
            assert!(s1.dead_reason.is_some());
        }
    }
}

async fn run_mkdir_cloud_fault_case(fault: WriteFaultKind) {
    use axum::{http::HeaderMap, routing::post, Json, Router};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    let tmp = tempfile::tempdir().unwrap();
    let db = Database::open(&tmp.path().join("mkdir_fault.db")).unwrap();
    let w1_hits = Arc::new(AtomicUsize::new(0));
    let w2_hits = Arc::new(AtomicUsize::new(0));
    let seq = Arc::new(AtomicUsize::new(0));

    let app = Router::new()
        .route(
            "/token",
            post(|| async {
                (
                    axum::http::StatusCode::BAD_REQUEST,
                    Json(serde_json::json!({ "error": "invalid_grant" })),
                )
            }),
        )
        .route(
            "/drive/v3/files",
            post({
                let w1_hits = w1_hits.clone();
                let w2_hits = w2_hits.clone();
                let seq = seq.clone();
                move |headers: HeaderMap, Json(body): Json<serde_json::Value>| {
                    let w1_hits = w1_hits.clone();
                    let w2_hits = w2_hits.clone();
                    let seq = seq.clone();
                    async move {
                        let auth = headers
                            .get(axum::http::header::AUTHORIZATION)
                            .and_then(|v| v.to_str().ok())
                            .unwrap_or("");
                        if auth == "Bearer tok_w1" {
                            w1_hits.fetch_add(1, Ordering::SeqCst);
                            return fault_http_response(fault);
                        }
                        w2_hits.fetch_add(1, Ordering::SeqCst);
                        let n = seq.fetch_add(1, Ordering::SeqCst) + 1;
                        let name = body
                            .get("name")
                            .and_then(|v| v.as_str())
                            .unwrap_or("folder");
                        (
                            axum::http::StatusCode::OK,
                            Json(serde_json::json!({
                                "id": format!("mk_dir_{}", n),
                                "name": name,
                                "parents": ["drv_mk"],
                                "mimeType": "application/vnd.google-apps.folder",
                                "modifiedTime": "2026-01-01T00:00:00Z"
                            })),
                        )
                    }
                }
            }),
        );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let srv = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let base_url = format!("http://{}", addr);
    let (coord, acc_w1, acc_w2) = setup_failover_pool_coord(&db, "drv_mk", &base_url).await;

    let entry = mkdir(
        &coord,
        &FmMkdirReq {
            medium: "gdrive".into(),
            drive_id: "drv_mk".into(),
            parent_id: "drv_mk".into(),
            parent_path: String::new(),
            name: "Season 1".into(),
        },
    )
    .await
    .unwrap();
    assert_eq!(entry.id, "mk_dir_1");
    assert!(db.get_node("mk_dir_1").await.unwrap().is_some());
    let w1_after_first = w1_hits.load(Ordering::SeqCst);
    assert!(w1_after_first >= 1);
    assert_eq!(w2_hits.load(Ordering::SeqCst), 1);
    assert_fault_health(&coord, &acc_w1, &acc_w2, fault);

    // Follow-up write confirms acc_w1 stays skipped after WriteDenied, RateLimited, or AuthDead.
    let entry2 = mkdir(
        &coord,
        &FmMkdirReq {
            medium: "gdrive".into(),
            drive_id: "drv_mk".into(),
            parent_id: "drv_mk".into(),
            parent_path: String::new(),
            name: "Season 2".into(),
        },
    )
    .await
    .unwrap();
    srv.abort();

    assert_eq!(entry2.id, "mk_dir_2");
    assert_eq!(w1_hits.load(Ordering::SeqCst), w1_after_first);
    assert_eq!(w2_hits.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn test_mkdir_cloud_pooled_failover_on_403_429_401() {
    run_mkdir_cloud_fault_case(WriteFaultKind::Forbidden403).await;
    run_mkdir_cloud_fault_case(WriteFaultKind::RateLimit429).await;
    run_mkdir_cloud_fault_case(WriteFaultKind::AuthDead401).await;
}

async fn run_delete_cloud_fault_case(fault: WriteFaultKind) {
    use axum::{
        extract::Path as AxumPath,
        http::HeaderMap,
        routing::{patch, post},
        Json, Router,
    };
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    let tmp = tempfile::tempdir().unwrap();
    let db = Database::open(&tmp.path().join("del_fault.db")).unwrap();
    let w1_hits = Arc::new(AtomicUsize::new(0));
    let w2_hits = Arc::new(AtomicUsize::new(0));

    let app = Router::new()
        .route(
            "/token",
            post(|| async {
                (
                    axum::http::StatusCode::BAD_REQUEST,
                    Json(serde_json::json!({ "error": "invalid_grant" })),
                )
            }),
        )
        .route(
            "/drive/v3/files/:id",
            patch({
                let w1_hits = w1_hits.clone();
                let w2_hits = w2_hits.clone();
                move |AxumPath(id): AxumPath<String>, headers: HeaderMap| {
                    let w1_hits = w1_hits.clone();
                    let w2_hits = w2_hits.clone();
                    async move {
                        let auth = headers
                            .get(axum::http::header::AUTHORIZATION)
                            .and_then(|v| v.to_str().ok())
                            .unwrap_or("");
                        if auth == "Bearer tok_w1" {
                            w1_hits.fetch_add(1, Ordering::SeqCst);
                            return fault_http_response(fault);
                        }
                        w2_hits.fetch_add(1, Ordering::SeqCst);
                        (
                            axum::http::StatusCode::OK,
                            Json(serde_json::json!({ "id": id, "trashed": true })),
                        )
                    }
                }
            }),
        );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let srv = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let base_url = format!("http://{}", addr);
    let (coord, acc_w1, acc_w2) = setup_failover_pool_coord(&db, "drv_del", &base_url).await;
    let drive = db.get_drive("drv_del").await.unwrap().unwrap();
    let make_file = |id: &str, name: &str| CloudNode {
        id: id.into(),
        drive_id: "drv_del".into(),
        parent_id: "drv_del".into(),
        name: name.into(),
        mime_type: "video/x-matroska".into(),
        is_dir: false,
        size: 100,
        md5_checksum: String::new(),
        modified_time: 1,
        shortcut_target_id: String::new(),
        shortcut_target_mime: String::new(),
        trashed: false,
    };
    db.replace_drive_tree(
        &drive,
        &[make_file("del_1", "a.mkv"), make_file("del_2", "b.mkv")],
    )
    .await
    .unwrap();

    let res = delete_items(
        &coord,
        &FmDeleteReq {
            medium: "gdrive".into(),
            drive_id: "drv_del".into(),
            item_ids: vec!["del_1".into(), "del_2".into()],
        },
    )
    .await
    .unwrap();
    srv.abort();

    assert_eq!(res.succeeded, 2);
    assert_eq!(res.failed, 0);
    assert!(res.errors.is_empty());
    assert!(db.get_node("del_1").await.unwrap().is_none());
    assert!(db.get_node("del_2").await.unwrap().is_none());
    assert!(w1_hits.load(Ordering::SeqCst) >= 1);
    assert_eq!(w2_hits.load(Ordering::SeqCst), 2);
    assert_fault_health(&coord, &acc_w1, &acc_w2, fault);
}

#[tokio::test]
async fn test_delete_cloud_items_pooled_failover_on_403_429_401() {
    run_delete_cloud_fault_case(WriteFaultKind::Forbidden403).await;
    run_delete_cloud_fault_case(WriteFaultKind::RateLimit429).await;
    run_delete_cloud_fault_case(WriteFaultKind::AuthDead401).await;
}
