use super::queries::DRIVE_SELECT_COLS;
use super::*;
use crate::db::test_helpers::*;
use crate::db::Database;
use crate::models::*;
use chrono::{DateTime, Utc};
use rusqlite::params;
use std::sync::atomic::Ordering;
use tempfile::TempDir;

#[test]
fn test_update_drive_watch_channel_preserves_sync_cursors_and_metadata() {
    let tmp = TempDir::new().unwrap();
    let db = Database::open(&tmp.path().join("partial_watch.db"))
        .unwrap()
        .blocking();

    let full_ts = DateTime::parse_from_rfc3339("2026-06-01T10:00:00Z")
        .unwrap()
        .with_timezone(&Utc);
    let inc_ts = DateTime::parse_from_rfc3339("2026-06-01T10:15:00Z")
        .unwrap()
        .with_timezone(&Utc);
    let cal_ts = DateTime::parse_from_rfc3339("2026-06-01T09:30:00Z")
        .unwrap()
        .with_timezone(&Utc);

    let mut drive = sample_drive("drv_watch", "WatchDrive");
    drive.start_page_token = "tok_old".to_string();
    drive.watch_channel_id = "ch_old".to_string();
    drive.watch_resource_id = "res_old".to_string();
    drive.watch_expiration = Some(1_700_000_000_000);
    drive.total_nodes = 10;
    db.upsert_drive(&drive).unwrap();

    // Simulate a concurrent sync advancing start_page_token, total_nodes, timestamps, and concurrency fields.
    let mut synced_drive = drive.clone();
    synced_drive.start_page_token = "tok_newer_999".to_string();
    synced_drive.total_nodes = 42_500;
    synced_drive.last_full_sync_at = Some(full_ts);
    synced_drive.last_inc_sync_at = Some(inc_ts);
    synced_drive.pull_concurrency_mode = "manual".to_string();
    synced_drive.pull_concurrency = 16;
    synced_drive.pull_stream_cap = 32;
    synced_drive.pull_calibrated_at = Some(cal_ts);
    db.upsert_drive(&synced_drive).unwrap();

    // Partial watch renewal update must only touch the 3 watch columns.
    db.update_drive_watch_channel("drv_watch", "ch_new", "res_new", Some(1_800_000_000_000))
        .unwrap();

    let after_renew = db.get_drive("drv_watch").unwrap().unwrap();
    assert_eq!(after_renew.watch_channel_id, "ch_new");
    assert_eq!(after_renew.watch_resource_id, "res_new");
    assert_eq!(after_renew.watch_expiration, Some(1_800_000_000_000));
    assert_eq!(after_renew.start_page_token, "tok_newer_999");
    assert_eq!(after_renew.total_nodes, 42_500);
    assert_eq!(after_renew.last_full_sync_at, Some(full_ts));
    assert_eq!(after_renew.last_inc_sync_at, Some(inc_ts));
    assert_eq!(after_renew.pull_concurrency_mode, "manual");
    assert_eq!(after_renew.pull_concurrency, 16);
    assert_eq!(after_renew.pull_stream_cap, 32);
    assert_eq!(after_renew.pull_calibrated_at, Some(cal_ts));

    // Clearing watch columns via partial update must also preserve sync state.
    db.update_drive_watch_channel("drv_watch", "", "", None)
        .unwrap();

    let after_stop = db.get_drive("drv_watch").unwrap().unwrap();
    assert!(after_stop.watch_channel_id.is_empty());
    assert!(after_stop.watch_resource_id.is_empty());
    assert_eq!(after_stop.watch_expiration, None);
    assert_eq!(after_stop.start_page_token, "tok_newer_999");
    assert_eq!(after_stop.total_nodes, 42_500);
    assert_eq!(after_stop.last_full_sync_at, Some(full_ts));
    assert_eq!(after_stop.last_inc_sync_at, Some(inc_ts));
}

#[test]
fn test_get_drive_uses_primary_key_index_and_skips_list_drives() {
    let tmp = TempDir::new().unwrap();
    let db_handle = Database::open(&tmp.path().join("pk_drive.db")).unwrap();
    let db = db_handle.blocking();

    for i in 0..5 {
        db.upsert_drive(&sample_drive(
            &format!("drv_{}", i),
            &format!("Drive {}", i),
        ))
        .unwrap();
    }

    db_handle.reset_query_stats();
    let found = db.get_drive("drv_3").unwrap().expect("drv_3 must exist");
    assert_eq!(found.drive_id, "drv_3");
    assert_eq!(found.drive_name, "Drive 3");
    assert!(db.get_drive("drv_missing").unwrap().is_none());

    let qstats = db_handle.query_stats();
    assert_eq!(qstats.get_drive_calls, 2);
    assert_eq!(
        qstats.list_drives_calls, 0,
        "get_drive must not fall back to full-table list_drives()"
    );

    // Verify SQLite query planner uses primary-key SEARCH instead of full-table SCAN.
    let conn = db.read_conn().unwrap();
    let plan: String = conn
        .query_row(
            &format!(
                "EXPLAIN QUERY PLAN SELECT {} FROM gd_drives WHERE drive_id = ?1",
                DRIVE_SELECT_COLS
            ),
            params!["drv_3"],
            |r| r.get::<_, String>(3),
        )
        .unwrap();
    assert!(
        plan.to_uppercase().contains("SEARCH"),
        "Expected indexed SEARCH plan for get_drive, got: {}",
        plan
    );
}

#[test]
fn test_get_drive_and_find_drive_by_channel_direct_select_and_index() {
    let tmp = TempDir::new().unwrap();
    let db = Database::open(&tmp.path().join("drive_lookup.db")).unwrap();
    let bdb = db.blocking();

    let mut d1 = sample_drive("drv_1", "Alpha");
    d1.watch_channel_id = "ch_alpha".into();
    let mut d2 = sample_drive("drv_2", "Beta");
    d2.watch_channel_id = String::new();
    let mut d3 = sample_drive("drv_3", "Gamma");
    d3.watch_channel_id = "ch_gamma".into();
    bdb.upsert_drive(&d1).unwrap();
    bdb.upsert_drive(&d2).unwrap();
    bdb.upsert_drive(&d3).unwrap();

    let list_before = db
        .inner
        .query_stats
        .list_drives_calls
        .load(Ordering::Relaxed);
    assert_eq!(bdb.get_drive("drv_1").unwrap().unwrap().drive_name, "Alpha");
    assert!(bdb.get_drive("drv_missing").unwrap().is_none());

    assert_eq!(
        bdb.find_drive_by_channel("ch_gamma")
            .unwrap()
            .unwrap()
            .drive_id,
        "drv_3"
    );
    assert!(bdb.find_drive_by_channel("ch_missing").unwrap().is_none());
    assert!(
        bdb.find_drive_by_channel("").unwrap().is_none(),
        "empty channel_id must never match drives with empty watch_channel_id"
    );
    let list_after = db
        .inner
        .query_stats
        .list_drives_calls
        .load(Ordering::Relaxed);
    assert_eq!(
        list_before, list_after,
        "get_drive and find_drive_by_channel must not call list_drives()"
    );

    let conn = bdb.read_conn().unwrap();
    let mut stmt = conn
        .prepare(&format!(
            "EXPLAIN QUERY PLAN SELECT {} FROM gd_drives WHERE watch_channel_id = ?1 LIMIT 1",
            DRIVE_SELECT_COLS
        ))
        .unwrap();
    let plan: Vec<String> = stmt
        .query_map(params!["ch_gamma"], |r| r.get::<_, String>(3))
        .unwrap()
        .map(|r| r.unwrap())
        .collect();
    let plan_joined = plan.join(" | ");
    assert!(
        plan_joined.contains("USING INDEX idx_drives_watch_channel"),
        "find_drive_by_channel must use idx_drives_watch_channel; plan was: {}",
        plan_joined
    );
}

#[test]
fn test_upsert_drive_metadata_and_update_drive_settings_preserve_sync_and_watch_state() {
    let tmp = TempDir::new().unwrap();
    let db = Database::open(&tmp.path().join("targeted_drive_updates.db"))
        .unwrap()
        .blocking();

    let full_ts = DateTime::parse_from_rfc3339("2026-06-01T10:00:00Z")
        .unwrap()
        .with_timezone(&Utc);
    let inc_ts = DateTime::parse_from_rfc3339("2026-06-01T10:15:00Z")
        .unwrap()
        .with_timezone(&Utc);
    let cal_ts = DateTime::parse_from_rfc3339("2026-06-01T09:30:00Z")
        .unwrap()
        .with_timezone(&Utc);

    let inserted = db
        .upsert_drive_metadata(&DriveMetadataUpsert {
            drive_id: "drv_meta".to_string(),
            account_id: "acc1".to_string(),
            watch_account_id: "acc_watch".to_string(),
            pool_id: "pool_a".to_string(),
            drive_name: "InitialDrive".to_string(),
            remark: "initial".to_string(),
            is_team_drive: true,
            provider_type: Default::default(),
            provider_config_json: "{}".to_string(),
        })
        .unwrap();
    assert_eq!(inserted.drive_id, "drv_meta");
    assert_eq!(inserted.drive_name, "InitialDrive");

    let root_rowid_before: i64 = db
        .read_conn()
        .unwrap()
        .query_row(
            "SELECT rowid FROM gd_nodes WHERE id = 'drv_meta'",
            [],
            |r| r.get(0),
        )
        .unwrap();

    // Simulate concurrent sync advancing cursor, node count, timestamps, calibration, and watch state.
    let mut synced = inserted.clone();
    synced.start_page_token = "tok_sync_777".to_string();
    synced.total_nodes = 12_345;
    synced.last_full_sync_at = Some(full_ts);
    synced.last_inc_sync_at = Some(inc_ts);
    synced.pull_concurrency_mode = "auto".to_string();
    synced.pull_concurrency = 12;
    synced.pull_stream_cap = 24;
    synced.pull_calibrated_at = Some(cal_ts);
    synced.watch_channel_id = "ch_live".to_string();
    synced.watch_resource_id = "res_live".to_string();
    synced.watch_expiration = Some(1_800_000_000_000);
    db.upsert_drive(&synced).unwrap();

    // Guard gd_nodes against writes when drive_name is unchanged.
    {
        let conn = db.lock_writer();
        conn.execute_batch(
            "CREATE TRIGGER fail_root_update_when_unchanged
             BEFORE UPDATE ON gd_nodes
             BEGIN
                 SELECT RAISE(ABORT, 'gd_nodes must not be updated when drive_name is unchanged');
             END;",
        )
        .unwrap();
    }

    // Targeted metadata upsert with unchanged drive_name and empty watch_account_id/pool_id.
    let after_meta = db
        .upsert_drive_metadata(&DriveMetadataUpsert {
            drive_id: "drv_meta".to_string(),
            account_id: "acc1".to_string(),
            watch_account_id: String::new(),
            pool_id: String::new(),
            drive_name: "InitialDrive".to_string(),
            remark: "reimported".to_string(),
            is_team_drive: true,
            provider_type: Default::default(),
            provider_config_json: "{}".to_string(),
        })
        .unwrap();
    assert_eq!(after_meta.remark, "reimported");
    assert_eq!(after_meta.watch_account_id, "acc_watch");
    assert_eq!(after_meta.pool_id, "pool_a");
    assert_eq!(after_meta.start_page_token, "tok_sync_777");
    assert_eq!(after_meta.total_nodes, 12_345);
    assert_eq!(after_meta.last_full_sync_at, Some(full_ts));
    assert_eq!(after_meta.last_inc_sync_at, Some(inc_ts));
    assert_eq!(after_meta.pull_calibrated_at, Some(cal_ts));
    assert_eq!(after_meta.watch_channel_id, "ch_live");
    assert_eq!(after_meta.watch_resource_id, "res_live");
    assert_eq!(after_meta.watch_expiration, Some(1_800_000_000_000));

    // Targeted settings update with unchanged drive_name and same watch account preserves sync and watch columns.
    let settings_outcome = db
        .update_drive_settings(
            "drv_meta",
            &DriveSettingsUpdate {
                account_id: None,
                watch_account_id: None,
                pool_id: Some("pool_b".to_string()),
                pull_concurrency_mode: None,
                pull_concurrency: None,
                pull_stream_cap: Some(64),
                drive_name: Some("InitialDrive".to_string()),
                remark: "edited remark".to_string(),
                provider_type: None,
                provider_config_json: None,
            },
        )
        .unwrap()
        .expect("drive must exist");
    assert!(settings_outcome.cleared_watch.is_none());
    let d = settings_outcome.drive;
    assert_eq!(d.pool_id, "pool_b");
    assert_eq!(d.pull_stream_cap, 64);
    assert_eq!(d.remark, "edited remark");
    assert_eq!(d.start_page_token, "tok_sync_777");
    assert_eq!(d.total_nodes, 12_345);
    assert_eq!(d.last_full_sync_at, Some(full_ts));
    assert_eq!(d.last_inc_sync_at, Some(inc_ts));
    assert_eq!(d.pull_calibrated_at, Some(cal_ts));
    assert_eq!(d.watch_channel_id, "ch_live");
    assert_eq!(d.watch_resource_id, "res_live");
    assert_eq!(d.watch_expiration, Some(1_800_000_000_000));

    // Drop guard trigger, rename drive, and verify root node updates in place without replacing rowid.
    {
        let conn = db.lock_writer();
        conn.execute_batch("DROP TRIGGER fail_root_update_when_unchanged;")
            .unwrap();
    }
    let renamed_outcome = db
        .update_drive_settings(
            "drv_meta",
            &DriveSettingsUpdate {
                watch_account_id: Some("acc_watch_2".to_string()),
                drive_name: Some("RenamedDrive".to_string()),
                remark: "renamed".to_string(),
                ..Default::default()
            },
        )
        .unwrap()
        .expect("drive must exist");
    assert_eq!(
        renamed_outcome.cleared_watch,
        Some(ClearedWatchChannel {
            account_id: "acc_watch".to_string(),
            channel_id: "ch_live".to_string(),
            resource_id: "res_live".to_string(),
        })
    );
    assert!(renamed_outcome.drive.watch_channel_id.is_empty());
    assert!(renamed_outcome.drive.watch_resource_id.is_empty());
    assert_eq!(renamed_outcome.drive.watch_expiration, None);
    assert_eq!(renamed_outcome.drive.start_page_token, "tok_sync_777");
    assert_eq!(renamed_outcome.drive.total_nodes, 12_345);
    assert_eq!(renamed_outcome.drive.last_full_sync_at, Some(full_ts));
    assert_eq!(renamed_outcome.drive.last_inc_sync_at, Some(inc_ts));
    assert_eq!(renamed_outcome.drive.pull_calibrated_at, Some(cal_ts));

    let (root_rowid_after, root_name_after): (i64, String) = db
        .read_conn()
        .unwrap()
        .query_row(
            "SELECT rowid, name FROM gd_nodes WHERE id = 'drv_meta'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(root_rowid_after, root_rowid_before);
    assert_eq!(root_name_after, "RenamedDrive");
}

#[test]
fn test_compare_and_swap_watch_channel_matches_prior_state_and_rejects_mismatches() {
    let tmp = TempDir::new().unwrap();
    let db = Database::open(&tmp.path().join("watch_cas.db"))
        .unwrap()
        .blocking();

    let mut drive = sample_drive("drv_cas", "CasDrive");
    drive.account_id = "acc_primary".to_string();
    drive.watch_account_id = String::new();
    drive.watch_channel_id = "ch_1".to_string();
    drive.watch_resource_id = "res_1".to_string();
    drive.watch_expiration = Some(1_700_000_000_000);
    db.upsert_drive(&drive).unwrap();

    // Mismatch on channel_id fails without mutating row.
    assert!(!db
        .compare_and_swap_watch_channel(&WatchChannelCas {
            drive_id: "drv_cas".to_string(),
            expected_channel_id: "ch_wrong".to_string(),
            expected_resource_id: "res_1".to_string(),
            expected_watch_account_id: "acc_primary".to_string(),
            new_channel_id: "ch_bad".to_string(),
            new_resource_id: "res_bad".to_string(),
            new_expiration: Some(1_900_000_000_000),
        })
        .unwrap());

    // Mismatch on resource_id fails without mutating row.
    assert!(!db
        .compare_and_swap_watch_channel(&WatchChannelCas {
            drive_id: "drv_cas".to_string(),
            expected_channel_id: "ch_1".to_string(),
            expected_resource_id: "res_wrong".to_string(),
            expected_watch_account_id: "acc_primary".to_string(),
            new_channel_id: "ch_bad".to_string(),
            new_resource_id: "res_bad".to_string(),
            new_expiration: Some(1_900_000_000_000),
        })
        .unwrap());

    // Mismatch on effective watch account fails without mutating row.
    assert!(!db
        .compare_and_swap_watch_channel(&WatchChannelCas {
            drive_id: "drv_cas".to_string(),
            expected_channel_id: "ch_1".to_string(),
            expected_resource_id: "res_1".to_string(),
            expected_watch_account_id: "acc_other".to_string(),
            new_channel_id: "ch_bad".to_string(),
            new_resource_id: "res_bad".to_string(),
            new_expiration: Some(1_900_000_000_000),
        })
        .unwrap());

    let unchanged = db.get_drive("drv_cas").unwrap().unwrap();
    assert_eq!(unchanged.watch_channel_id, "ch_1");
    assert_eq!(unchanged.watch_resource_id, "res_1");
    assert_eq!(unchanged.watch_expiration, Some(1_700_000_000_000));

    // Exact match with fallback account_id succeeds.
    assert!(db
        .compare_and_swap_watch_channel(&WatchChannelCas {
            drive_id: "drv_cas".to_string(),
            expected_channel_id: "ch_1".to_string(),
            expected_resource_id: "res_1".to_string(),
            expected_watch_account_id: "acc_primary".to_string(),
            new_channel_id: "ch_2".to_string(),
            new_resource_id: "res_2".to_string(),
            new_expiration: Some(1_800_000_000_000),
        })
        .unwrap());
    let updated = db.get_drive("drv_cas").unwrap().unwrap();
    assert_eq!(updated.watch_channel_id, "ch_2");
    assert_eq!(updated.watch_resource_id, "res_2");
    assert_eq!(updated.watch_expiration, Some(1_800_000_000_000));

    // Switch to dedicated watch_account_id and verify CAS requires dedicated account, not primary.
    db.update_drive_settings(
        "drv_cas",
        &DriveSettingsUpdate {
            watch_account_id: Some("acc_dedicated".to_string()),
            remark: String::new(),
            ..Default::default()
        },
    )
    .unwrap();

    assert!(!db
        .compare_and_swap_watch_channel(&WatchChannelCas {
            drive_id: "drv_cas".to_string(),
            expected_channel_id: String::new(),
            expected_resource_id: String::new(),
            expected_watch_account_id: "acc_primary".to_string(),
            new_channel_id: "ch_3".to_string(),
            new_resource_id: "res_3".to_string(),
            new_expiration: Some(1_900_000_000_000),
        })
        .unwrap());
    assert!(db
        .compare_and_swap_watch_channel(&WatchChannelCas {
            drive_id: "drv_cas".to_string(),
            expected_channel_id: String::new(),
            expected_resource_id: String::new(),
            expected_watch_account_id: "acc_dedicated".to_string(),
            new_channel_id: "ch_3".to_string(),
            new_resource_id: "res_3".to_string(),
            new_expiration: Some(1_900_000_000_000),
        })
        .unwrap());
    let final_drive = db.get_drive("drv_cas").unwrap().unwrap();
    assert_eq!(final_drive.watch_channel_id, "ch_3");
    assert_eq!(final_drive.watch_resource_id, "res_3");
    assert_eq!(final_drive.watch_expiration, Some(1_900_000_000_000));
}

#[test]
fn test_import_drive_trees_atomic_rolls_back_first_drive_on_second_drive_failure() {
    for (label, node_count) in [
        ("small_trigger_fts5", 2usize),
        ("bulk_rebuild_fts5", 300usize),
    ] {
        let tmp = TempDir::new().unwrap();
        let db_handle = Database::open(&tmp.path().join(format!("{}.db", label))).unwrap();
        let db = db_handle.blocking();

        let existing = sample_drive("drv_existing", "ExistingDrive");
        db.upsert_drive(&existing).unwrap();
        db.replace_drive_tree(
            &existing,
            &[sample_node(
                "existing_file",
                "drv_existing",
                "drv_existing",
                "KeepMe.mkv",
                false,
            )],
        )
        .unwrap();

        // Inject a deterministic SQLite failure on the second imported drive.
        {
            let writer = db_handle.lock_writer_raw();
            writer
                .execute_batch(
                    "CREATE TRIGGER fail_second_drive_import
                     BEFORE INSERT ON gd_nodes
                     WHEN NEW.drive_id = 'drv_import_2' AND NEW.id != 'drv_import_2'
                     BEGIN
                         SELECT RAISE(ABORT, 'simulated second drive failure');
                     END;",
                )
                .unwrap();
        }

        let d1 = sample_drive("drv_import_1", "ImportedDriveOne");
        let d1_nodes: Vec<CloudNode> = (0..node_count)
            .map(|i| {
                sample_node(
                    &format!("imp1_n{}", i),
                    "drv_import_1",
                    "drv_import_1",
                    &format!("RollbackTokenAlpha_{}.mkv", i),
                    false,
                )
            })
            .collect();
        let d2 = sample_drive("drv_import_2", "ImportedDriveTwo");
        let d2_nodes = vec![sample_node(
            "imp2_n0",
            "drv_import_2",
            "drv_import_2",
            "FailingNode.mkv",
            false,
        )];

        let err = db
            .import_drive_trees_atomic(&[(d1, d1_nodes), (d2, d2_nodes)])
            .expect_err("second drive failure must abort the atomic batch import");
        assert!(
            err.to_string().contains("simulated second drive failure"),
            "unexpected error for {}: {}",
            label,
            err
        );

        assert!(
            db.get_drive("drv_import_1").unwrap().is_none(),
            "first drive must be rolled back on second drive failure ({})",
            label
        );
        assert!(
            db.get_drive("drv_import_2").unwrap().is_none(),
            "second drive must be rolled back ({})",
            label
        );
        assert!(
            db.list_all_drive_nodes("drv_import_1").unwrap().is_empty(),
            "first drive nodes must be rolled back ({})",
            label
        );
        assert_eq!(
            db.list_drives().unwrap().len(),
            1,
            "pre-existing drive must remain intact ({})",
            label
        );
        assert_eq!(
            db.list_all_drive_nodes("drv_existing").unwrap().len(),
            2,
            "pre-existing drive root and file must remain intact ({})",
            label
        );

        // Verify FTS5 triggers and index survived rollback intact.
        let rolled_back_hits = db
            .search_drive_nodes("drv_import_1", "RollbackTokenAlpha", "all", 10)
            .unwrap();
        assert!(
            rolled_back_hits.is_empty(),
            "FTS5 index must not contain rolled-back nodes ({})",
            label
        );
        let existing_hits = db
            .search_drive_nodes("drv_existing", "KeepMe", "all", 10)
            .unwrap();
        assert_eq!(
            existing_hits.len(),
            1,
            "FTS5 index must still find pre-existing nodes ({})",
            label
        );
    }
}

#[test]
fn test_delete_drive_cleans_dependent_tasks_approvals_and_returns_watch_target() {
    let tmp = TempDir::new().unwrap();
    let db_handle = Database::open(&tmp.path().join("delete_drive_cleanup.db")).unwrap();
    let db = db_handle.blocking();

    let acc = GoogleAccount {
        id: "acc_watch_owner".into(),
        name: "Watch Owner".into(),
        email: "owner@example.com".into(),
        auth_type: GoogleAuthType::OAuth,
        client_id: "cid".into(),
        client_secret: "csec".into(),
        refresh_token: "rtok".into(),
        sa_private_key: String::new(),
        sa_project_id: String::new(),
        sa_token_uri: String::new(),
        oauth_scopes: String::new(),
        qps_limit: None,
        enabled: true,
        read_only_lock: false,
        created_at: Utc::now(),
    };
    db.upsert_account(&acc).unwrap();

    let mut drv_del = sample_drive("drv_del", "DeleteDrive");
    drv_del.account_id = "acc_watch_owner".into();
    drv_del.watch_channel_id = "ch-del-1".into();
    drv_del.watch_resource_id = "res-del-1".into();
    drv_del.watch_expiration = Some(1_900_000_000_000);
    db.upsert_drive(&drv_del).unwrap();

    let mut drv_keep = sample_drive("drv_keep", "KeepDrive");
    drv_keep.account_id = "acc_watch_owner".into();
    db.upsert_drive(&drv_keep).unwrap();

    let make_task = |id: &str, drive_id: &str| SyncTask {
        id: id.into(),
        name: format!("Task {}", id),
        enabled: true,
        drive_id: drive_id.into(),
        cloud_monitor_path: "/Movies".into(),
        cloud_monitor_folder_id: drive_id.into(),
        local_mount_root: String::new(),
        strm_output_dir: "/tmp/strm".into(),
        folder_mappings: vec![],
        mount_check_group_id: String::new(),
        realtime_webhook_enabled: false,
        poll_interval_seconds: 0,
        full_sync_interval_hours: 0,
        num_threads: 0,
        meta_download_cap: 0,
        meta_upload_streams: 0,
        meta_upload_cap: 0,
        strm_mode: StrmMode::Cloud,
        cloud_link_type: CloudLinkType::Custom,
        cloud_base_url: "https://example.com".into(),
        cloud_url_suffix: String::new(),
        strm_strip_prefix: String::new(),
        strm_exts: ".mkv".into(),
        min_video_size_mb: 0,
        exclude_keywords: String::new(),
        skip_bdmv_fragments: true,
        force_overwrite_strm: false,
        download_missing_meta: false,
        meta_download_source: MetaDownloadSource::DriveApi,
        meta_exts: ".nfo".into(),
        max_meta_size_mb: 100,
        oversized_meta_approval_enabled: true,
        conflict_policy: MetaConflictPolicy::KeepLocal,
        local_only_policy: MetaLocalOnlyPolicy::KeepLocal,
        upload_meta_whitelist: String::new(),
        enable_paired_orphan_gc: true,
        protect_subtitles_on_delete: false,
        clean_empty_folders: true,
        direct_folder_delete_fastpath: true,
        circuit_breaker_enabled: true,
        max_delete_count: 200,
        max_delete_ratio: 0.15,
        last_run_at: None,
        last_status: String::new(),
    };
    let make_approval = |id: &str, task_id: &str| PendingApprovalBatch {
        id: id.into(),
        kind: ApprovalBatchKind::DeleteCircuitBreaker,
        task_id: task_id.into(),
        task_name: format!("Task {}", task_id),
        created_at: Utc::now(),
        reason: "delete breaker".into(),
        breaker_meta: None,
        delete_strm_paths: vec!["/tmp/strm/a.strm".into()],
        delete_folder_paths: vec![],
        delete_meta_paths: vec![],
        oversized_meta_items: Vec::new(),
        media_migration_items: Vec::new(),
    };

    db.upsert_task(&make_task("task_del_1", "drv_del")).unwrap();
    db.upsert_task(&make_task("task_del_2", "drv_del")).unwrap();
    db.upsert_task(&make_task("task_keep", "drv_keep")).unwrap();

    db.save_pending_approval(&make_approval("appr_del_1", "task_del_1"))
        .unwrap();
    db.save_pending_approval(&make_approval("appr_del_2", "task_del_2"))
        .unwrap();
    db.save_pending_approval(&make_approval("appr_keep", "task_keep"))
        .unwrap();
    db.record_ignored_oversized_meta("task_del_1", &[("big.nfo".to_string(), 1024)])
        .unwrap();
    db.record_task_delete_event_at("task_del_1", 5, 1_700_000_000, 3600)
        .unwrap();

    assert_eq!(db.get_overview_counts().unwrap().pending_approvals, 3);

    let outcome = db.delete_drive("drv_del").unwrap();
    assert_eq!(outcome.drive_name.as_deref(), Some("DeleteDrive"));
    assert_eq!(outcome.deleted_task_names.len(), 2);
    let cleared = outcome
        .cleared_watch
        .expect("active watch channel metadata must be returned");
    assert_eq!(cleared.drive_id, "drv_del");
    assert_eq!(cleared.watch.account_id, "acc_watch_owner");
    assert_eq!(cleared.watch.channel_id, "ch-del-1");
    assert_eq!(cleared.watch.resource_id, "res-del-1");
    assert_eq!(
        cleared.account.as_ref().map(|a| a.id.as_str()),
        Some("acc_watch_owner")
    );

    assert!(db.get_drive("drv_del").unwrap().is_none());
    assert!(db.get_task("task_del_1").unwrap().is_none());
    assert!(db.get_task("task_del_2").unwrap().is_none());
    assert!(db.get_task("task_keep").unwrap().is_some());

    let remaining_approvals = db.list_pending_approvals().unwrap();
    assert_eq!(remaining_approvals.len(), 1);
    assert_eq!(remaining_approvals[0].id, "appr_keep");
    assert_eq!(db.get_overview_counts().unwrap().pending_approvals, 1);

    assert!(db
        .list_ignored_oversized_meta("task_del_1")
        .unwrap()
        .is_empty());
    assert_eq!(
        db.sum_recent_task_deletes_at("task_del_1", 1_700_000_010, 3600)
            .unwrap(),
        0
    );
}

#[test]
fn test_list_expiring_watch_drives_and_row_deserialization_fallbacks() {
    let tmp = TempDir::new().unwrap();
    let db_handle = Database::open(&tmp.path().join("drives_queries_edges.db")).unwrap();
    let db = db_handle.blocking();

    let mut d_expiring = sample_drive("drv_b", "ExpiringSoon");
    d_expiring.watch_channel_id = "ch_b".into();
    d_expiring.watch_expiration = Some(1_000);
    db.upsert_drive(&d_expiring).unwrap();

    let mut d_boundary = sample_drive("drv_a", "Boundary");
    d_boundary.watch_channel_id = "ch_a".into();
    d_boundary.watch_expiration = Some(2_000);
    db.upsert_drive(&d_boundary).unwrap();

    let mut d_future = sample_drive("drv_c", "Future");
    d_future.watch_channel_id = "ch_c".into();
    d_future.watch_expiration = Some(2_001);
    db.upsert_drive(&d_future).unwrap();

    let mut d_no_channel = sample_drive("drv_d", "NoChannel");
    d_no_channel.watch_expiration = Some(500);
    db.upsert_drive(&d_no_channel).unwrap();

    let mut d_null_exp = sample_drive("drv_e", "NullExp");
    d_null_exp.watch_channel_id = "ch_e".into();
    d_null_exp.watch_expiration = None;
    db.upsert_drive(&d_null_exp).unwrap();

    let expiring = db.list_expiring_watch_drives(2_000).unwrap();
    assert_eq!(
        expiring,
        vec![
            DriveWatchSnapshot {
                drive_id: "drv_a".into(),
                drive_name: "Boundary".into(),
                watch_channel_id: "ch_a".into(),
                watch_expiration: Some(2_000),
            },
            DriveWatchSnapshot {
                drive_id: "drv_b".into(),
                drive_name: "ExpiringSoon".into(),
                watch_channel_id: "ch_b".into(),
                watch_expiration: Some(1_000),
            },
        ]
    );

    // Corrupt column values in gd_drives normalize safely during row deserialization.
    {
        let conn = db_handle.lock_writer_raw();
        conn.execute(
            "INSERT INTO gd_drives (
                drive_id, account_id, drive_name, is_team_drive, start_page_token,
                watch_channel_id, watch_resource_id, watch_expiration, total_nodes,
                last_full_sync_at, last_inc_sync_at, remark, pool_id,
                pull_concurrency_mode, pull_concurrency, pull_calibrated_at, watch_account_id,
                pull_stream_cap, provider_type, provider_config_json
            ) VALUES (
                'drv_corrupt', 'acc1', 'CorruptRow', 0, '',
                '', '', NULL, 0,
                'bad-full-ts', 'bad-inc-ts', '', '',
                'weird_mode', -5, 'bad-cal-ts', '',
                -10, 'unknown_provider', '{}'
            )",
            [],
        )
        .unwrap();
    }
    let loaded = db.get_drive("drv_corrupt").unwrap().unwrap();
    assert_eq!(loaded.pull_concurrency_mode, "auto");
    assert_eq!(loaded.pull_concurrency, 0);
    assert_eq!(loaded.pull_stream_cap, 0);
    assert_eq!(loaded.pull_calibrated_at, None);
    assert_eq!(loaded.last_full_sync_at, None);
    assert_eq!(loaded.last_inc_sync_at, None);
    assert_eq!(loaded.remark, "");
    assert_eq!(loaded.pool_id, "");
    assert_eq!(loaded.watch_account_id, "");
    assert_eq!(loaded.provider_type, CloudProviderType::GoogleDrive);
    assert_eq!(loaded.provider_config_json, "{}");

    // Verify drive_record_from_row NULL fallbacks for legacy/unmigrated rows.
    let null_loaded = db
        .read_conn()
        .unwrap()
        .query_row(
            "SELECT 'drv_null', 'acc1', 'NullRow', 1, '', '', '', NULL, 0,
                    NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL",
            [],
            crate::db::BlockingReadDb::drive_record_from_row,
        )
        .unwrap();
    assert_eq!(null_loaded.pull_concurrency_mode, "auto");
    assert_eq!(null_loaded.pull_concurrency, 0);
    assert_eq!(null_loaded.pull_stream_cap, 0);
    assert_eq!(null_loaded.remark, "");
    assert_eq!(null_loaded.pool_id, "");
    assert_eq!(null_loaded.watch_account_id, "");
    assert_eq!(null_loaded.provider_type, CloudProviderType::GoogleDrive);
    assert_eq!(null_loaded.provider_config_json, "{}");
    assert!(null_loaded.is_team_drive);
}

#[test]
fn test_drive_calibration_and_settings_concurrency_transitions() {
    let tmp = TempDir::new().unwrap();
    let db_handle = Database::open(&tmp.path().join("drive_calibration_settings.db")).unwrap();
    let db = db_handle.blocking();

    assert!(db
        .update_drive_settings("drv_missing", &DriveSettingsUpdate::default())
        .unwrap()
        .is_none());

    let mut drv = sample_drive("drv_cal", "CalDrive");
    drv.account_id = "acc_1".into();
    drv.watch_channel_id = "ch_active".into();
    drv.watch_resource_id = "res_active".into();
    drv.watch_expiration = Some(1_900_000_000_000);
    db.upsert_drive(&drv).unwrap();

    // Unfinalized calibration clamps 0 -> 1 and leaves pull_calibrated_at None.
    db.save_drive_calibrated_concurrency("drv_cal", 0, false)
        .unwrap();
    let after_probe = db.get_drive("drv_cal").unwrap().unwrap();
    assert_eq!(after_probe.pull_concurrency, 1);
    assert!(after_probe.pull_calibrated_at.is_none());

    // Finalized calibration stamps pull_calibrated_at.
    db.save_drive_calibrated_concurrency("drv_cal", 12, true)
        .unwrap();
    let after_final = db.get_drive("drv_cal").unwrap().unwrap();
    assert_eq!(after_final.pull_concurrency, 12);
    assert!(after_final.pull_calibrated_at.is_some());

    // Setting pull_concurrency = Some(0) in auto mode clears pull_calibrated_at; stream cap clamps to 512.
    let out_auto_zero = db
        .update_drive_settings(
            "drv_cal",
            &DriveSettingsUpdate {
                pull_concurrency: Some(0),
                pull_stream_cap: Some(9999),
                account_id: Some("   ".into()),
                drive_name: Some("   ".into()),
                remark: "  trimmed remark  ".into(),
                ..Default::default()
            },
        )
        .unwrap()
        .unwrap();
    assert_eq!(out_auto_zero.drive.pull_concurrency_mode, "auto");
    assert_eq!(out_auto_zero.drive.pull_concurrency, 0);
    assert!(out_auto_zero.drive.pull_calibrated_at.is_none());
    assert_eq!(out_auto_zero.drive.pull_stream_cap, 512);
    assert_eq!(out_auto_zero.drive.account_id, "acc_1");
    assert_eq!(out_auto_zero.drive.drive_name, "CalDrive");
    assert_eq!(out_auto_zero.drive.remark, "trimmed remark");
    assert!(out_auto_zero.cleared_watch.is_none());

    // Switching auto -> manual with current concurrency 0 defaults to 4.
    let out_manual_default = db
        .update_drive_settings(
            "drv_cal",
            &DriveSettingsUpdate {
                pull_concurrency_mode: Some(" MANUAL ".into()),
                ..Default::default()
            },
        )
        .unwrap()
        .unwrap();
    assert_eq!(out_manual_default.drive.pull_concurrency_mode, "manual");
    assert_eq!(out_manual_default.drive.pull_concurrency, 4);

    // Manual mode clamps 0 -> 1 and blocks save_drive_calibrated_concurrency.
    let out_manual_clamp = db
        .update_drive_settings(
            "drv_cal",
            &DriveSettingsUpdate {
                pull_concurrency: Some(0),
                ..Default::default()
            },
        )
        .unwrap()
        .unwrap();
    assert_eq!(out_manual_clamp.drive.pull_concurrency, 1);

    db.save_drive_calibrated_concurrency("drv_cal", 24, true)
        .unwrap();
    let still_manual = db.get_drive("drv_cal").unwrap().unwrap();
    assert_eq!(still_manual.pull_concurrency_mode, "manual");
    assert_eq!(still_manual.pull_concurrency, 1);
    assert!(still_manual.pull_calibrated_at.is_none());

    // Switching manual -> auto with explicit 0 clears calibration; reset_drive_calibration also resets manual.
    let out_back_auto = db
        .update_drive_settings(
            "drv_cal",
            &DriveSettingsUpdate {
                pull_concurrency_mode: Some("manual".into()),
                pull_concurrency: Some(8),
                ..Default::default()
            },
        )
        .unwrap()
        .unwrap();
    assert_eq!(out_back_auto.drive.pull_concurrency, 8);
    db.reset_drive_calibration("drv_cal").unwrap();
    let after_reset = db.get_drive("drv_cal").unwrap().unwrap();
    assert_eq!(after_reset.pull_concurrency_mode, "auto");
    assert_eq!(after_reset.pull_concurrency, 0);
    assert!(after_reset.pull_calibrated_at.is_none());

    // Changing primary account_id when watch_account_id is empty clears the active watch.
    let out_watch_clear = db
        .update_drive_settings(
            "drv_cal",
            &DriveSettingsUpdate {
                account_id: Some("acc_2".into()),
                provider_type: Some(CloudProviderType::GoogleDrive),
                provider_config_json: Some("{\"k\":1}".into()),
                ..Default::default()
            },
        )
        .unwrap()
        .unwrap();
    assert_eq!(
        out_watch_clear.cleared_watch,
        Some(ClearedWatchChannel {
            account_id: "acc_1".into(),
            channel_id: "ch_active".into(),
            resource_id: "res_active".into(),
        })
    );
    assert_eq!(out_watch_clear.drive.provider_config_json, "{\"k\":1}");

    // Renaming when root node is missing recreates root node via fallback INSERT.
    {
        let conn = db_handle.lock_writer_raw();
        conn.execute("DELETE FROM gd_nodes WHERE id = 'drv_cal'", [])
            .unwrap();
    }
    db.update_drive_settings(
        "drv_cal",
        &DriveSettingsUpdate {
            drive_name: Some("RecreatedRoot".into()),
            ..Default::default()
        },
    )
    .unwrap();
    let root_name: String = db
        .read_conn()
        .unwrap()
        .query_row("SELECT name FROM gd_nodes WHERE id = 'drv_cal'", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(root_name, "RecreatedRoot");
}

#[test]
fn test_clear_drive_watch_channel_and_delete_drive_edge_cases() {
    let tmp = TempDir::new().unwrap();
    let db_handle = Database::open(&tmp.path().join("watch_clear_delete_edges.db")).unwrap();
    let db = db_handle.blocking();

    assert!(db
        .clear_drive_watch_channel("drv_missing")
        .unwrap()
        .is_none());
    let missing_outcome = db.delete_drive("drv_missing").unwrap();
    assert!(missing_outcome.drive_name.is_none());
    assert!(missing_outcome.cleared_watch.is_none());
    assert!(missing_outcome.deleted_task_names.is_empty());

    // Drive without watch returns cleared_watch = None.
    let drv_plain = sample_drive("drv_plain", "PlainDrive");
    db.upsert_drive(&drv_plain).unwrap();
    let plain_outcome = db
        .clear_drive_watch_channel("drv_plain")
        .unwrap()
        .expect("existing drive must return outcome");
    assert!(plain_outcome.cleared_watch.is_none());

    // Drive with resource-only watch and dedicated watch_account_id clears atomically.
    let mut drv_res = sample_drive("drv_res", "ResourceOnlyWatch");
    drv_res.account_id = "acc_primary".into();
    drv_res.watch_account_id = "acc_dedicated".into();
    drv_res.watch_resource_id = "res_only".into();
    drv_res.watch_expiration = Some(1_800_000_000_000);
    db.upsert_drive(&drv_res).unwrap();

    let cleared = db
        .clear_drive_watch_channel("drv_res")
        .unwrap()
        .expect("drive must exist");
    assert_eq!(
        cleared.cleared_watch,
        Some(ClearedWatchChannel {
            account_id: "acc_dedicated".into(),
            channel_id: String::new(),
            resource_id: "res_only".into(),
        })
    );
    assert!(cleared.drive.watch_resource_id.is_empty());
    assert_eq!(cleared.drive.watch_expiration, None);

    // Delete drive with missing watch account returns ClearedWatchTarget with account=None and cleans roles/nodes (bulk FTS5 path).
    let mut drv_bulk = sample_drive("drv_bulk_del", "BulkDelDrive");
    drv_bulk.account_id = "acc_ghost".into();
    drv_bulk.watch_channel_id = "ch_ghost".into();
    db.upsert_drive(&drv_bulk).unwrap();
    db.upsert_account_drive_role(&AccountDriveRole {
        account_id: "acc_ghost".into(),
        drive_id: "drv_bulk_del".into(),
        role: "viewer".into(),
        can_read: true,
        can_upload: false,
        can_trash_move: false,
        error: String::new(),
        checked_at: Utc::now(),
    })
    .unwrap();

    let bulk_nodes: Vec<CloudNode> = (0..300)
        .map(|i| {
            sample_node(
                &format!("bd_n{}", i),
                "drv_bulk_del",
                "drv_bulk_del",
                &format!("BulkDeleteTarget_{}.mkv", i),
                false,
            )
        })
        .collect();
    db.replace_drive_tree(&drv_bulk, &bulk_nodes).unwrap();

    let drv_keep = sample_drive("drv_keep_fts", "KeepFtsDrive");
    db.upsert_drive(&drv_keep).unwrap();
    db.replace_drive_tree(
        &drv_keep,
        &[sample_node(
            "keep_n0",
            "drv_keep_fts",
            "drv_keep_fts",
            "SurvivorVideo.mkv",
            false,
        )],
    )
    .unwrap();

    let del_target = db
        .delete_drive("drv_bulk_del")
        .unwrap()
        .cleared_watch
        .expect("watch target must be returned");
    assert_eq!(del_target.watch.account_id, "acc_ghost");
    assert!(del_target.account.is_none());
    assert!(db
        .list_account_drive_roles_for_drive("drv_bulk_del")
        .unwrap()
        .is_empty());
    assert!(db.list_all_drive_nodes("drv_bulk_del").unwrap().is_empty());
    assert_eq!(
        db.search_drive_nodes("drv_keep_fts", "SurvivorVideo", "all", 10)
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn test_replace_drive_tree_counts_alive_non_root_nodes_and_empty_atomic_import() {
    let tmp = TempDir::new().unwrap();
    let db = Database::open(&tmp.path().join("tree_replace.db"))
        .unwrap()
        .blocking();

    // Empty batch is a safe no-op.
    db.import_drive_trees_atomic(&[]).unwrap();

    let mut drv = sample_drive("drv_tree", "TreeDrive");
    drv.start_page_token = "tok_v2".into();
    db.upsert_drive(&drv).unwrap();

    let mut trashed_node = sample_node("n_trash", "drv_tree", "drv_tree", "Gone.mkv", false);
    trashed_node.trashed = true;
    let nodes = vec![
        sample_node("n_dir", "drv_tree", "drv_tree", "Movies", true),
        sample_node("n_alive", "drv_tree", "n_dir", "Alive.mkv", false),
        trashed_node,
    ];
    db.replace_drive_tree(&drv, &nodes).unwrap();

    let loaded = db.get_drive("drv_tree").unwrap().unwrap();
    assert_eq!(loaded.start_page_token, "tok_v2");
    assert_eq!(loaded.total_nodes, 2);
    assert!(loaded.last_full_sync_at.is_some());
}

#[tokio::test]
async fn test_drives_async_api_round_trip() {
    let tmp = TempDir::new().unwrap();
    let db = Database::open(&tmp.path().join("drives_async.db")).unwrap();

    let drv = sample_drive("drv_async_1", "AsyncDrive");
    db.upsert_drive(&drv).await.unwrap();
    assert_eq!(db.list_drives().await.unwrap().len(), 1);
    assert_eq!(
        db.get_drive("drv_async_1")
            .await
            .unwrap()
            .unwrap()
            .drive_name,
        "AsyncDrive"
    );

    let meta = db
        .upsert_drive_metadata(DriveMetadataUpsert {
            drive_id: "drv_async_1".into(),
            account_id: "acc_a".into(),
            watch_account_id: String::new(),
            pool_id: "pool_1".into(),
            drive_name: "AsyncDriveRenamed".into(),
            remark: "async".into(),
            is_team_drive: true,
            provider_type: CloudProviderType::GoogleDrive,
            provider_config_json: "{}".into(),
        })
        .await
        .unwrap();
    assert_eq!(meta.drive_name, "AsyncDriveRenamed");

    db.update_drive_watch_channel("drv_async_1", "ch_a", "res_a", Some(1_900_000_000_000))
        .await
        .unwrap();
    assert_eq!(
        db.find_drive_by_channel("ch_a")
            .await
            .unwrap()
            .unwrap()
            .drive_id,
        "drv_async_1"
    );
    assert!(db
        .compare_and_swap_watch_channel(WatchChannelCas {
            drive_id: "drv_async_1".into(),
            expected_channel_id: "ch_a".into(),
            expected_resource_id: "res_a".into(),
            expected_watch_account_id: "acc_a".into(),
            new_channel_id: "ch_b".into(),
            new_resource_id: "res_b".into(),
            new_expiration: Some(1_950_000_000_000),
        })
        .await
        .unwrap());

    let cleared = db
        .clear_drive_watch_channel("drv_async_1")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(cleared.cleared_watch.unwrap().channel_id, "ch_b");

    db.save_drive_calibrated_concurrency("drv_async_1", 6, true)
        .await
        .unwrap();
    assert_eq!(
        db.get_drive("drv_async_1")
            .await
            .unwrap()
            .unwrap()
            .pull_concurrency,
        6
    );
    db.reset_drive_calibration("drv_async_1").await.unwrap();
    assert_eq!(
        db.get_drive("drv_async_1")
            .await
            .unwrap()
            .unwrap()
            .pull_concurrency,
        0
    );

    db.update_drive_settings(
        "drv_async_1",
        DriveSettingsUpdate {
            remark: "updated".into(),
            ..Default::default()
        },
    )
    .await
    .unwrap();

    let current = db.get_drive("drv_async_1").await.unwrap().unwrap();
    db.replace_drive_tree(
        &current,
        &[sample_node(
            "n_async",
            "drv_async_1",
            "drv_async_1",
            "Async.mkv",
            false,
        )],
    )
    .await
    .unwrap();
    assert_eq!(
        db.get_drive("drv_async_1")
            .await
            .unwrap()
            .unwrap()
            .total_nodes,
        1
    );

    db.delete_drive("drv_async_1").await.unwrap();
    assert!(db.get_drive("drv_async_1").await.unwrap().is_none());
}

#[test]
fn test_drive_inputs_debug_redaction_watch_resource_clear_and_bounds() {
    let upsert = DriveMetadataUpsert {
        drive_id: "drv_sec".into(),
        account_id: "acc_1".into(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        drive_name: "SameName".into(),
        remark: String::new(),
        is_team_drive: true,
        provider_type: CloudProviderType::GoogleDrive,
        provider_config_json: r#"{"token":"top-secret-token","password":"p"}"#.into(),
    };
    let upsert_dbg = format!("{:?}", upsert);
    assert!(!upsert_dbg.contains("top-secret-token"));
    assert!(upsert_dbg.contains("[REDACTED]"));

    let settings = DriveSettingsUpdate {
        provider_config_json: Some(r#"{"token":"another-secret"}"#.into()),
        ..Default::default()
    };
    let settings_dbg = format!("{:?}", settings);
    assert!(!settings_dbg.contains("another-secret"));
    assert!(settings_dbg.contains("[REDACTED]"));

    let tmp = TempDir::new().unwrap();
    let db = Database::open(&tmp.path().join("drives_hardening.db"))
        .unwrap()
        .blocking();

    // Deterministic list_drives tie-breaking when drive_name is equal.
    db.upsert_drive_metadata(&DriveMetadataUpsert {
        drive_id: "drv_b".into(),
        drive_name: "Shared".into(),
        provider_config_json: "{}".into(),
        ..upsert.clone()
    })
    .unwrap();
    db.upsert_drive_metadata(&DriveMetadataUpsert {
        drive_id: "drv_a".into(),
        drive_name: "Shared".into(),
        provider_config_json: "{}".into(),
        ..upsert
    })
    .unwrap();
    let ids: Vec<String> = db
        .list_drives()
        .unwrap()
        .into_iter()
        .map(|d| d.drive_id)
        .collect();
    assert_eq!(ids, vec!["drv_a", "drv_b"]);

    // Resource-only watch state must be cleared when effective watch account changes.
    db.update_drive_watch_channel("drv_a", "", "res-only", Some(1_900_000_000_000))
        .unwrap();
    let outcome = db
        .update_drive_settings(
            "drv_a",
            &DriveSettingsUpdate {
                watch_account_id: Some("acc_2".into()),
                pull_concurrency_mode: Some("manual".into()),
                pull_concurrency: Some(usize::MAX),
                ..Default::default()
            },
        )
        .unwrap()
        .unwrap();
    let cleared = outcome
        .cleared_watch
        .expect("resource-only watch must be reported as cleared");
    assert_eq!(cleared.account_id, "acc_1");
    assert_eq!(cleared.resource_id, "res-only");
    assert!(outcome.drive.watch_resource_id.is_empty());
    assert_eq!(outcome.drive.pull_concurrency, i64::MAX as usize);
}
