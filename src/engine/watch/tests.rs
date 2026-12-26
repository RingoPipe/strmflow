use super::reconcile::stop_drive_watch_channel_for_reconcile;
use super::throttle::{
    check_or_reset_throttle, prune_watch_renewal_throttles, record_terminal_suppression,
    WatchDriveFingerprint, WATCH_RENEWAL_SUPPRESSION_TTL_SECS,
};
use crate::db::Database;
use crate::engine::SyncCoordinator;
use crate::gdrive::GoogleDriveHub;
use crate::integrations::IntegrationDispatcher;
use crate::models::DriveRecord;
use std::time::{Duration, Instant};
use tempfile::TempDir;

fn make_test_coord() -> (TempDir, SyncCoordinator) {
    let dir = TempDir::new().expect("create temp dir");
    let db = Database::open(&dir.path().join("watch_unit.db")).expect("open db");
    let coord = SyncCoordinator::new(
        db,
        GoogleDriveHub::new("", 4.0).expect("create hub"),
        IntegrationDispatcher::new().expect("create dispatcher"),
    )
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
