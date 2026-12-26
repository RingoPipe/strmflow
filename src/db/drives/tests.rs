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

    let cleared = db
        .delete_drive("drv_del")
        .unwrap()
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
