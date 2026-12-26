use super::channel::{
    WatchRenewalAttemptOutcome, WatchRenewalMode, WatchRenewalOutcome, WatchWebhookConfig,
};
use super::reconcile::{
    reconcile_active_watch_channels, schedule_watch_reconciliation,
    stop_drive_watch_channel_for_reconcile,
};
use super::renewal::{renew_expiring_watch_channels, should_renew_watch_channel};
use super::target::{prepare_watch_renewal_target, LoadedWatchTarget, PreparedWatchRenewal};
use super::throttle::{
    check_or_reset_throttle, clear_watch_renewal_throttle, is_pre_db_throttled,
    prune_watch_renewal_throttles, record_terminal_suppression, record_transient_failure,
    WatchDriveFingerprint, WATCH_RENEWAL_SUPPRESSION_TTL_SECS,
};
use super::WATCH_RENEW_WINDOW_MS;
use crate::db::Database;
use crate::engine::SyncCoordinator;
use crate::gdrive::GoogleDriveHub;
use crate::integrations::IntegrationDispatcher;
use crate::models::{DriveRecord, GoogleAccount, GoogleAuthType};
use chrono::Utc;
use std::time::{Duration, Instant};
use tempfile::TempDir;

fn make_test_coord() -> (TempDir, SyncCoordinator) {
    let dir = TempDir::new().expect("create temp dir");
    let db = Database::open(&dir.path().join("watch_unit.db")).expect("open db");
    let (tx, rx) = tokio::sync::watch::channel(false);
    let coord = SyncCoordinator::new(
        db,
        GoogleDriveHub::new("", 4.0).expect("create hub"),
        IntegrationDispatcher::new().expect("create dispatcher"),
    )
    .with_shutdown_rx(rx)
    .with_shutdown_tx(tx)
    .with_disk_logging_disabled();
    (dir, coord)
}

fn sample_drive(drive_id: &str) -> DriveRecord {
    DriveRecord {
        drive_id: drive_id.to_string(),
        account_id: "acc1".to_string(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        drive_name: "TestDrive".to_string(),
        remark: String::new(),
        is_team_drive: true,
        start_page_token: "tok_1".to_string(),
        total_nodes: 10,
        last_full_sync_at: None,
        last_inc_sync_at: None,
        watch_channel_id: "ch_1".to_string(),
        watch_resource_id: "res_1".to_string(),
        watch_expiration: None,
        pull_concurrency_mode: "auto".to_string(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        provider_type: Default::default(),
        provider_config_json: "{}".to_string(),
    }
}

#[test]
fn test_fingerprint_includes_callback_settings_and_bounded_suppression_ttl_expires() {
    let (_dir, coord) = make_test_coord();
    let drv = sample_drive("drv_ttl");
    let fp_base =
        WatchDriveFingerprint::from_state(&drv, "https://a.example.com", "/gd-webhook", "secret_a");
    let fp_url =
        WatchDriveFingerprint::from_state(&drv, "https://b.example.com", "/gd-webhook", "secret_a");
    let fp_path = WatchDriveFingerprint::from_state(
        &drv,
        "https://a.example.com",
        "/gd-webhook-v2",
        "secret_a",
    );
    let fp_secret =
        WatchDriveFingerprint::from_state(&drv, "https://a.example.com", "/gd-webhook", "secret_b");
    assert_ne!(fp_base, fp_url);
    assert_ne!(fp_base, fp_path);
    assert_ne!(fp_base, fp_secret);

    let t0 = Instant::now();
    let ttl = record_terminal_suppression(&coord, "drv_ttl", fp_base.clone(), t0);
    assert_eq!(ttl, Duration::from_secs(WATCH_RENEWAL_SUPPRESSION_TTL_SECS));

    assert!(check_or_reset_throttle(
        &coord,
        "drv_ttl",
        &fp_base,
        t0 + ttl - Duration::from_secs(1)
    ));
    assert!(!check_or_reset_throttle(
        &coord,
        "drv_ttl",
        &fp_base,
        t0 + ttl
    ));
}

#[test]
fn test_prune_watch_renewal_throttles_removes_missing_drives_for_target_coordinator_only() {
    let (_dir1, coord1) = make_test_coord();
    let (_dir2, coord2) = make_test_coord();
    let t0 = Instant::now();

    let fp1 = WatchDriveFingerprint::from_state(
        &sample_drive("drv_keep"),
        "https://a.example.com",
        "/gd-webhook",
        "sec",
    );
    let fp2 = WatchDriveFingerprint::from_state(
        &sample_drive("drv_drop"),
        "https://a.example.com",
        "/gd-webhook",
        "sec",
    );
    record_terminal_suppression(&coord1, "drv_keep", fp1.clone(), t0);
    record_terminal_suppression(&coord1, "drv_drop", fp2.clone(), t0);
    record_terminal_suppression(&coord2, "drv_drop", fp2.clone(), t0);

    prune_watch_renewal_throttles(&coord1, ["drv_keep"]);

    assert!(check_or_reset_throttle(&coord1, "drv_keep", &fp1, t0));
    assert!(!check_or_reset_throttle(&coord1, "drv_drop", &fp2, t0));
    assert!(check_or_reset_throttle(&coord2, "drv_drop", &fp2, t0));
}

#[tokio::test]
async fn test_stop_drive_watch_channel_for_reconcile_aborts_when_live_public_url_is_https() {
    let (_dir, coord) = make_test_coord();
    let mut cfg = coord.db.load_config().unwrap();
    cfg.server.public_url = "https://restored.example.com".to_string();
    coord.db.save_config(&cfg).await.unwrap();

    let drv = sample_drive("drv_https_restored");
    coord.db.upsert_drive(&drv).await.unwrap();

    let stopped = stop_drive_watch_channel_for_reconcile(&coord, "drv_https_restored")
        .await
        .expect("stop helper should succeed");
    assert!(
        !stopped,
        "stop helper must abort when live public_url is https://"
    );

    let persisted = coord
        .db
        .get_drive("drv_https_restored")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(persisted.watch_channel_id, "ch_1");
    assert_eq!(persisted.watch_resource_id, "res_1");
}

fn sample_account(id: &str) -> GoogleAccount {
    GoogleAccount {
        id: id.to_string(),
        name: format!("Acc {id}"),
        email: format!("{id}@example.com"),
        auth_type: GoogleAuthType::OAuth,
        client_id: String::new(),
        client_secret: String::new(),
        refresh_token: String::new(),
        sa_private_key: String::new(),
        sa_project_id: String::new(),
        sa_token_uri: String::new(),
        qps_limit: None,
        enabled: true,
        read_only_lock: false,
        oauth_scopes: String::new(),
        created_at: Utc::now(),
    }
}

#[test]
fn test_should_renew_watch_channel_boundaries() {
    let now_ms = 1_700_000_000_000i64;
    let mut drv = sample_drive("drv_bound");

    // Empty channel id is never renewed even if expiration is in the past.
    drv.watch_channel_id.clear();
    drv.watch_expiration = Some(now_ms - 1_000);
    assert!(!should_renew_watch_channel(&drv, now_ms));

    // Active channel without expiration is not renewed.
    drv.watch_channel_id = "ch_1".to_string();
    drv.watch_expiration = None;
    assert!(!should_renew_watch_channel(&drv, now_ms));

    // Exact 24h boundary uses strict `<`, so it is not yet due.
    drv.watch_expiration = Some(now_ms + WATCH_RENEW_WINDOW_MS);
    assert!(!should_renew_watch_channel(&drv, now_ms));

    // One millisecond inside the window triggers renewal.
    drv.watch_expiration = Some(now_ms + WATCH_RENEW_WINDOW_MS - 1);
    assert!(should_renew_watch_channel(&drv, now_ms));

    // Extreme negative expiration saturates cleanly without panicking.
    drv.watch_expiration = Some(i64::MIN);
    assert!(should_renew_watch_channel(&drv, i64::MAX));
}

#[test]
fn test_watch_channel_types_modes_outcomes_and_callback_url() {
    assert_eq!(
        WatchRenewalAttemptOutcome::Renewed.into_outcome(),
        WatchRenewalOutcome::Renewed
    );
    assert_eq!(
        WatchRenewalAttemptOutcome::Skipped.into_outcome(),
        WatchRenewalOutcome::Skipped
    );
    assert_eq!(
        WatchRenewalAttemptOutcome::CasConflict.into_outcome(),
        WatchRenewalOutcome::Skipped
    );

    assert!(!WatchRenewalMode::DirectExpiring.enforce_throttle());
    assert!(WatchRenewalMode::ScheduledExpiring.enforce_throttle());
    assert!(!WatchRenewalMode::ForceActive.enforce_throttle());

    let now_ms = 1_700_000_000_000i64;
    let mut drv = sample_drive("drv_mode");
    drv.watch_expiration = Some(now_ms + WATCH_RENEW_WINDOW_MS * 3);
    assert!(WatchRenewalMode::ForceActive.matches_target(&drv, now_ms));
    assert!(!WatchRenewalMode::DirectExpiring.matches_target(&drv, now_ms));
    assert!(!WatchRenewalMode::ScheduledExpiring.matches_target(&drv, now_ms));

    drv.watch_channel_id.clear();
    assert!(!WatchRenewalMode::ForceActive.matches_target(&drv, now_ms));

    let cfg = WatchWebhookConfig {
        public_url: "https://example.com///",
        gd_webhook_path: "///gd-webhook",
        gd_webhook_secret: "sec",
    };
    assert_eq!(cfg.callback_url(), "https://example.com/gd-webhook");
}

#[test]
fn test_throttle_pre_db_transient_fingerprint_mismatch_and_clear() {
    let (_dir, coord) = make_test_coord();
    let t0 = Instant::now();

    // Pre-DB transient throttle (fingerprint = None).
    let delay = record_transient_failure(
        &coord,
        "drv_pre_db",
        None,
        Some(Duration::from_secs(60)),
        t0,
    );
    assert_eq!(delay, Duration::from_secs(60));
    assert!(is_pre_db_throttled(
        &coord,
        "drv_pre_db",
        t0 + Duration::from_secs(59)
    ));
    assert!(!is_pre_db_throttled(
        &coord,
        "drv_pre_db",
        t0 + Duration::from_secs(60)
    ));
    clear_watch_renewal_throttle(&coord, "drv_pre_db");
    assert!(!is_pre_db_throttled(&coord, "drv_pre_db", t0));

    // Fingerprinted transient failure throttles until next_attempt_at and resets on config drift.
    let drv = sample_drive("drv_fp");
    let fp1 = WatchDriveFingerprint::from_state(&drv, "https://a.example.com", "/wh", "s1");
    let fp2 = WatchDriveFingerprint::from_state(&drv, "https://b.example.com", "/wh", "s1");
    let d1 = record_transient_failure(
        &coord,
        "drv_fp",
        Some(fp1.clone()),
        Some(Duration::from_secs(45)),
        t0,
    );
    assert_eq!(d1, Duration::from_secs(45));
    assert!(check_or_reset_throttle(
        &coord,
        "drv_fp",
        &fp1,
        t0 + Duration::from_secs(44)
    ));
    assert!(!check_or_reset_throttle(
        &coord,
        "drv_fp",
        &fp1,
        t0 + Duration::from_secs(45)
    ));

    // Fingerprint change immediately clears the stale throttle entry.
    assert!(!check_or_reset_throttle(&coord, "drv_fp", &fp2, t0));
    assert!(!check_or_reset_throttle(&coord, "drv_fp", &fp1, t0));
}

#[tokio::test]
async fn test_prepare_watch_renewal_target_error_and_skip_paths() {
    let (_dir, coord) = make_test_coord();
    let webhook = WatchWebhookConfig {
        public_url: "https://watch.example.com",
        gd_webhook_path: "/gd-webhook",
        gd_webhook_secret: "secret",
    };

    // MissingDrive returns Err and clears any prior throttle.
    let drv_missing = sample_drive("drv_missing");
    let fp_missing = webhook.fingerprint(&drv_missing);
    record_terminal_suppression(&coord, "drv_missing", fp_missing.clone(), Instant::now());
    let err = prepare_watch_renewal_target(
        &coord,
        "drv_missing",
        webhook,
        WatchRenewalMode::ScheduledExpiring,
        LoadedWatchTarget::MissingDrive,
    );
    assert!(err.is_err());
    assert!(!check_or_reset_throttle(
        &coord,
        "drv_missing",
        &fp_missing,
        Instant::now()
    ));

    // MissingAccount when drive does not match target mode returns Skipped.
    let mut drv_far = sample_drive("drv_far");
    drv_far.watch_expiration = Some((Utc::now().timestamp() + 10 * 86_400) * 1000);
    let skipped = prepare_watch_renewal_target(
        &coord,
        "drv_far",
        webhook,
        WatchRenewalMode::ScheduledExpiring,
        LoadedWatchTarget::MissingAccount {
            drive: Box::new(drv_far),
            account_id: "missing-acc".to_string(),
        },
    )
    .unwrap();
    assert!(matches!(skipped, PreparedWatchRenewal::Skipped));

    // MissingAccount on expiring drive records terminal suppression on first call, then skips.
    let mut drv_due = sample_drive("drv_due_missing_acc");
    drv_due.watch_expiration = Some((Utc::now().timestamp() + 60) * 1000);
    let first = prepare_watch_renewal_target(
        &coord,
        "drv_due_missing_acc",
        webhook,
        WatchRenewalMode::ScheduledExpiring,
        LoadedWatchTarget::MissingAccount {
            drive: Box::new(drv_due.clone()),
            account_id: "missing-acc".to_string(),
        },
    );
    assert!(first.is_err());
    let second = prepare_watch_renewal_target(
        &coord,
        "drv_due_missing_acc",
        webhook,
        WatchRenewalMode::ScheduledExpiring,
        LoadedWatchTarget::MissingAccount {
            drive: Box::new(drv_due),
            account_id: "missing-acc".to_string(),
        },
    )
    .unwrap();
    assert!(matches!(second, PreparedWatchRenewal::Skipped));

    // Empty start_page_token fails and suppresses in scheduled mode.
    let mut drv_no_tok = sample_drive("drv_no_tok");
    drv_no_tok.watch_expiration = Some((Utc::now().timestamp() + 60) * 1000);
    drv_no_tok.start_page_token = "   ".to_string();
    let acc = sample_account("acc1");
    let res = prepare_watch_renewal_target(
        &coord,
        "drv_no_tok",
        webhook,
        WatchRenewalMode::ScheduledExpiring,
        LoadedWatchTarget::Found(Box::new((drv_no_tok.clone(), acc.clone()))),
    );
    assert!(res.is_err());
    let res_suppressed = prepare_watch_renewal_target(
        &coord,
        "drv_no_tok",
        webhook,
        WatchRenewalMode::ScheduledExpiring,
        LoadedWatchTarget::Found(Box::new((drv_no_tok, acc.clone()))),
    )
    .unwrap();
    assert!(matches!(res_suppressed, PreparedWatchRenewal::Skipped));

    // Valid expiring drive with token returns Ready.
    let mut drv_ready = sample_drive("drv_ready");
    drv_ready.watch_expiration = Some((Utc::now().timestamp() + 60) * 1000);
    let ready = prepare_watch_renewal_target(
        &coord,
        "drv_ready",
        webhook,
        WatchRenewalMode::DirectExpiring,
        LoadedWatchTarget::Found(Box::new((drv_ready, acc))),
    )
    .unwrap();
    assert!(matches!(ready, PreparedWatchRenewal::Ready { .. }));
    assert!(coord.drain_background_tasks(Duration::from_secs(2)).await);
}

#[tokio::test]
async fn test_renew_and_reconcile_edge_cases_and_non_https_stop() {
    let (_dir, coord) = make_test_coord();

    // Non-HTTPS public_url causes renew_expiring_watch_channels to return 0 immediately.
    let mut cfg = coord.db.load_config().unwrap();
    cfg.server.public_url = "http://plain.example.com".to_string();
    coord.db.save_config(&cfg).await.unwrap();

    let mut drv_active = sample_drive("drv_non_https");
    drv_active.watch_expiration = Some((Utc::now().timestamp() + 60) * 1000);
    coord.db.upsert_drive(&drv_active).await.unwrap();

    assert_eq!(renew_expiring_watch_channels(&coord).await, 0);

    // Non-HTTPS reconcile stops active watch channels and clears DB metadata.
    let report = reconcile_active_watch_channels(&coord).await;
    assert_eq!(report.stopped, 1);
    assert_eq!(report.reregistered, 0);
    assert_eq!(report.failed, 0);

    let cleared = coord.db.get_drive("drv_non_https").await.unwrap().unwrap();
    assert!(cleared.watch_channel_id.is_empty());
    assert!(cleared.watch_resource_id.is_empty());
    assert!(cleared.watch_expiration.is_none());

    // Calling stop helper again on already-cleared or missing drive returns Ok(false).
    assert!(
        !stop_drive_watch_channel_for_reconcile(&coord, "drv_non_https")
            .await
            .unwrap()
    );
    assert!(
        !stop_drive_watch_channel_for_reconcile(&coord, "drv_does_not_exist")
            .await
            .unwrap()
    );

    // schedule_watch_reconciliation coalesces calls and drains cleanly.
    assert!(schedule_watch_reconciliation(&coord));
    assert!(schedule_watch_reconciliation(&coord));
    assert!(coord.drain_background_tasks(Duration::from_secs(2)).await);

    // During shutdown, renew/reconcile/stop/schedule all short-circuit cleanly.
    coord.request_graceful_shutdown();
    assert_eq!(renew_expiring_watch_channels(&coord).await, 0);
    assert_eq!(
        reconcile_active_watch_channels(&coord).await,
        Default::default()
    );
    assert!(
        !stop_drive_watch_channel_for_reconcile(&coord, "drv_non_https")
            .await
            .unwrap()
    );
    assert!(!schedule_watch_reconciliation(&coord));
}
