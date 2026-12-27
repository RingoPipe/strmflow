use super::accounts::{audit_accounts_service, classify_audit_token_error};
use crate::drive_role::{drive_role_rank, normalize_drive_role_target};

#[test]
fn test_drive_role_normalization_and_hierarchy_rank() {
    assert_eq!(normalize_drive_role_target("reader"), Some("reader"));
    assert_eq!(normalize_drive_role_target("viewer"), Some("reader"));
    assert_eq!(normalize_drive_role_target("commenter"), Some("commenter"));
    assert_eq!(normalize_drive_role_target("writer"), Some("writer"));
    assert_eq!(normalize_drive_role_target("contributor"), Some("writer"));
    assert_eq!(
        normalize_drive_role_target("fileOrganizer"),
        Some("fileOrganizer")
    );
    assert_eq!(
        normalize_drive_role_target("content_manager"),
        Some("fileOrganizer")
    );
    assert_eq!(normalize_drive_role_target("organizer"), Some("organizer"));
    assert_eq!(normalize_drive_role_target("manager"), Some("organizer"));
    assert_eq!(normalize_drive_role_target("remove"), Some("remove"));
    assert_eq!(normalize_drive_role_target("owner"), None);
    assert_eq!(normalize_drive_role_target(""), None);

    assert!(drive_role_rank("manager") > drive_role_rank("fileOrganizer"));
    assert!(drive_role_rank("content_manager") > drive_role_rank("writer"));
    assert!(drive_role_rank("contributor") > drive_role_rank("commenter"));
    assert!(drive_role_rank("commenter") > drive_role_rank("viewer"));
    assert!(drive_role_rank("viewer") > drive_role_rank("remove"));
    assert_eq!(drive_role_rank("no_access"), 0);
}

#[test]
fn test_classify_audit_token_error_dead_vs_transient() {
    let (st1, _) = classify_audit_token_error(
        true,
        "SA 令牌交换失败 HTTP 400: {\"error\":\"invalid_grant\",\"error_description\":\"Invalid JWT Signature.\"}",
    );
    assert_eq!(st1, "dead");

    let (st2, _) = classify_audit_token_error(
        false,
        "OAuth token refresh failed HTTP 400: {\"error\":\"invalid_grant\",\"error_description\":\"Token has been expired or revoked.\"}",
    );
    assert_eq!(st2, "dead");

    let (st3, _) = classify_audit_token_error(
        true,
        "error sending request for url (https://oauth2.googleapis.com/token): operation timed out",
    );
    assert_eq!(st3, "transient_error");

    let (st4, _) = classify_audit_token_error(false, "Google OAuth HTTP 503 Service Unavailable");
    assert_eq!(st4, "transient_error");
}

mod audit_cancel_tests {
    use super::audit_accounts_service;
    use crate::db::Database;
    use crate::engine::SyncCoordinator;
    use crate::gdrive::GoogleDriveHub;
    use crate::integrations::IntegrationDispatcher;
    use crate::models::{GoogleAccount, GoogleAuthType};
    use axum::{http::StatusCode, routing::post, Router};
    use chrono::Utc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;
    use std::time::Duration;

    #[tokio::test]
    async fn test_audit_accounts_service_drop_and_shutdown_abort_tasks() {
        let hits = Arc::new(AtomicUsize::new(0));
        let hits_c = Arc::clone(&hits);
        let (entered_tx, mut entered_rx) = tokio::sync::watch::channel(0usize);
        let (release_tx, release_rx) = tokio::sync::watch::channel(false);

        let app = Router::new().route(
            "/token",
            post(move || {
                let hits = Arc::clone(&hits_c);
                let entered = entered_tx.clone();
                let mut rel = release_rx.clone();
                async move {
                    let count = hits.fetch_add(1, Ordering::SeqCst) + 1;
                    let _ = entered.send(count);
                    let _ = rel.wait_for(|&v| v).await;
                    (
                        StatusCode::INTERNAL_SERVER_ERROR,
                        r#"{"error":"server_error"}"#,
                    )
                }
            }),
        );

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let srv = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let tmp = tempfile::TempDir::new().unwrap();
        let db = Database::open(&tmp.path().join("audit_cancel.db")).unwrap();
        let pem = crate::gdrive::test_sa_private_key_pem().to_string();
        let account_count = 20usize;
        let mut accounts = Vec::with_capacity(account_count);
        for i in 0..account_count {
            let acc = GoogleAccount {
                id: format!("sa-audit-cancel-{}", i),
                name: format!("SA Audit {}", i),
                email: format!("sa-audit-{}@demo.iam.gserviceaccount.com", i),
                auth_type: GoogleAuthType::ServiceAccount,
                client_id: String::new(),
                client_secret: String::new(),
                refresh_token: String::new(),
                sa_private_key: pem.clone(),
                sa_project_id: "proj-audit".into(),
                sa_token_uri: String::new(),
                oauth_scopes: String::new(),
                qps_limit: None,
                enabled: true,
                read_only_lock: true,
                created_at: Utc::now(),
            };
            db.upsert_account(&acc).await.unwrap();
            accounts.push(acc);
        }

        let gdrive = GoogleDriveHub::new("", 1000.0).unwrap();
        gdrive.set_test_token_uri_override(format!("http://{}/token", addr));
        let coord_drop = SyncCoordinator::new(
            db.clone(),
            gdrive.clone(),
            IntegrationDispatcher::new().unwrap(),
        )
        .with_disk_logging_disabled();

        // Dropping audit_accounts_service mid-flight aborts remaining tasks and stops pool error writes.
        {
            let fut = audit_accounts_service(&coord_drop, "");
            tokio::pin!(fut);
            tokio::select! {
                _ = &mut fut => panic!("audit_accounts_service should wait on release gate"),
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
            "dropping audit_accounts_service must abort remaining tasks, got {}/{}",
            hits_after_drop,
            account_count
        );
        let health = gdrive.pool().get_account_health_snapshots(&accounts);
        assert!(
            health
                .iter()
                .all(|h| h.total_errors == 0 && h.consecutive_failures == 0 && h.inflight == 0),
            "aborted audit tasks must not mutate pool error state: {:?}",
            health
        );
        coord_drop.shutdown_log_writer().await;

        // Triggering shutdown_rx mid-flight aborts remaining audit tasks promptly.
        hits.store(0, Ordering::SeqCst);
        release_tx.send(false).unwrap();
        let (shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
        let coord_sd = SyncCoordinator::new(db, gdrive, IntegrationDispatcher::new().unwrap())
            .with_disk_logging_disabled()
            .with_shutdown_rx(shutdown_rx);

        let fut = audit_accounts_service(&coord_sd, "");
        tokio::pin!(fut);
        tokio::select! {
            _ = &mut fut => panic!("audit_accounts_service should wait before shutdown"),
            res = entered_rx.wait_for(|&n| n >= 1) => {
                res.unwrap();
            }
        }
        shutdown_tx.send(true).unwrap();
        let outcome = tokio::time::timeout(Duration::from_secs(3), fut)
            .await
            .expect("audit_accounts_service must exit promptly on shutdown")
            .ok()
            .expect("audit_accounts_service should succeed on shutdown");
        let hits_after_shutdown = hits.load(Ordering::SeqCst);
        assert!(
            hits_after_shutdown < account_count,
            "shutdown must abort remaining audit tasks, got {}/{} (total={})",
            hits_after_shutdown,
            account_count,
            outcome.total
        );

        srv.abort();
        coord_sd.shutdown_log_writer().await;
    }

    #[tokio::test]
    async fn test_audit_accounts_service_redacts_secrets_in_pool_health_snapshot() {
        let app = Router::new().route(
            "/token",
            post(|| async {
                (
                    StatusCode::UNAUTHORIZED,
                    r#"{"error":"invalid_grant","error_description":"rejected Bearer ya29.leak-secret refresh_token=1//0leak-rt"}"#,
                )
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let srv = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let tmp = tempfile::TempDir::new().unwrap();
        let db = Database::open(&tmp.path().join("audit_redact.db")).unwrap();
        let pem = crate::gdrive::test_sa_private_key_pem().to_string();
        let acc = GoogleAccount {
            id: "sa-audit-redact-1".into(),
            name: "SA Redact".into(),
            email: "sa-redact@demo.iam.gserviceaccount.com".into(),
            auth_type: GoogleAuthType::ServiceAccount,
            client_id: String::new(),
            client_secret: String::new(),
            refresh_token: String::new(),
            sa_private_key: pem,
            sa_project_id: "proj-redact".into(),
            sa_token_uri: String::new(),
            oauth_scopes: String::new(),
            qps_limit: None,
            enabled: true,
            read_only_lock: true,
            created_at: Utc::now(),
        };
        db.upsert_account(&acc).await.unwrap();

        let gdrive = GoogleDriveHub::new("", 100.0).unwrap();
        gdrive.set_test_token_uri_override(format!("http://{}/token", addr));
        let coord = SyncCoordinator::new(db, gdrive.clone(), IntegrationDispatcher::new().unwrap())
            .with_disk_logging_disabled();

        let outcome = audit_accounts_service(&coord, "").await.ok().unwrap();
        assert_eq!(outcome.dead_count, 1);
        assert!(!outcome.items[0].reason.contains("ya29.leak-secret"));
        assert!(!outcome.items[0].reason.contains("1//0leak-rt"));

        let health = gdrive.pool().get_account_health_snapshots(&[acc]);
        assert_eq!(health.len(), 1);
        let dead_reason = health[0]
            .dead_reason
            .as_deref()
            .expect("dead account should record sanitized dead_reason");
        assert!(!dead_reason.is_empty());
        assert!(!dead_reason.contains("ya29.leak-secret"));
        assert!(!dead_reason.contains("1//0leak-rt"));

        srv.abort();
        coord.shutdown_log_writer().await;
    }
}
