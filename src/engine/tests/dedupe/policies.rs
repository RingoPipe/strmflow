use super::*;
use crate::models::*;
use chrono::Utc;

#[tokio::test]
async fn test_reconcile_drive_duplicates_all_edge_cases_and_policies() {
    let (_tmp_dir, db, coord) = open_test_coordinator("test.db");

    let acc = make_oauth_account("acc_ro", "ReadOnlyTest", "ro@test.local", true);
    db.upsert_account(&acc).await.unwrap();

    let drive = make_drive_record("drv1", "acc_ro", "pilipili2", "100");
    db.upsert_drive(&drive).await.unwrap();

    let mk_dir =
        |id: &str, pid: &str, name: &str, mt: i64| make_dir_node("drv1", id, pid, name, mt);
    let mk_file = |id: &str, pid: &str, name: &str, size: i64, md5: &str, mt: i64| {
        make_file_node("drv1", id, pid, name, size, md5, mt)
    };
    let gdoc = CloudNode {
        id: "gdoc1".into(),
        drive_id: "drv1".into(),
        parent_id: "scope".into(),
        name: "Notes".into(),
        mime_type: "application/vnd.google-apps.document".into(),
        is_dir: false,
        size: 0,
        md5_checksum: String::new(),
        modified_time: 10,
        shortcut_target_id: String::new(),
        shortcut_target_mime: String::new(),
        trashed: false,
    };

    let nodes = vec![
        mk_dir("scope", "drv1", "_dedupe_test", 10),
        // Nested duplicate Show -> duplicate Season 1
        mk_dir("show_a", "scope", "TestShow", 10),
        mk_dir("show_b", "scope", "TestShow", 20),
        mk_dir("s1_a", "show_a", "Season 1", 10),
        mk_dir("s1_b", "show_b", "Season 1", 20),
        // Identical file split across two Season 1 folders
        mk_file("e01_a", "s1_a", "E01.mkv", 1000, "md5_e01", 10),
        mk_file("e01_b", "s1_b", "E01.mkv", 1000, "md5_e01", 20),
        // Same filename, different size (1000 vs 400)
        mk_file("e02_big", "s1_a", "E02.mkv", 1000, "md5_big", 10),
        mk_file("e02_small", "s1_b", "E02.mkv", 400, "md5_small", 25),
        // Same filename, one normal + one 0-byte placeholder
        mk_file("e03_ok", "s1_a", "E03.mkv", 500, "md5_e03", 10),
        mk_file("e03_zero", "s1_b", "E03.mkv", 0, "", 30),
        // Standalone 0-byte file
        mk_file("zero_alone", "scope", "broken.tmp", 0, "", 10),
        // Google Doc (0-byte virtual file must be spared)
        gdoc,
        // Nested empty dirs (must be cleaned bottom-up)
        mk_dir("empty_outer", "scope", "EmptyOuter", 10),
        mk_dir("empty_inner", "empty_outer", "EmptyInner", 10),
        // Outside scope duplicate (must not be touched when scoped to /_dedupe_test)
        mk_dir("outside_a", "drv1", "OtherShow", 10),
        mk_dir("outside_b", "drv1", "OtherShow", 20),
    ];
    db.replace_drive_tree(&drive, &nodes).await.unwrap();

    // Live mode must fail loudly when account has read_only_lock = true.
    let live_err = coord
        .reconcile_drive_duplicates(
            "drv1",
            &DriveDedupeOptions {
                dry_run: false,
                path_prefix: "/_dedupe_test".into(),
                ..Default::default()
            },
        )
        .await;
    assert!(live_err.is_err());

    // Dry-run with KeepLargest.
    let rep_keep = coord
        .reconcile_drive_duplicates(
            "drv1",
            &DriveDedupeOptions {
                dry_run: true,
                path_prefix: "/_dedupe_test".into(),
                size_mismatch_policy: SizeMismatchPolicy::KeepLargest,
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert_eq!(rep_keep.dirs_merged, 2); // TestShow + cascaded Season 1
    assert_eq!(rep_keep.duplicate_dirs_trashed, 2);
    assert_eq!(rep_keep.identical_files_trashed, 1); // E01 duplicate
    assert_eq!(rep_keep.mismatch_files_trashed, 1); // E02 small
    assert_eq!(rep_keep.zero_byte_files_trashed, 2); // E03_zero + zero_alone (not gdoc1)
    assert_eq!(rep_keep.empty_dirs_trashed, 2); // EmptyInner + EmptyOuter (not scope)
    assert_eq!(rep_keep.remaining_duplicate_groups, 0);

    // Dry-run with RenameKeepAll.
    let rep_ren = coord
        .reconcile_drive_duplicates(
            "drv1",
            &DriveDedupeOptions {
                dry_run: true,
                path_prefix: "/_dedupe_test".into(),
                size_mismatch_policy: SizeMismatchPolicy::RenameKeepAll,
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert_eq!(rep_ren.mismatch_files_trashed, 0);
    assert_eq!(rep_ren.mismatch_files_renamed, 1);
    assert_eq!(rep_ren.remaining_duplicate_groups, 0);

    // Dry-run with Skip.
    let rep_skip = coord
        .reconcile_drive_duplicates(
            "drv1",
            &DriveDedupeOptions {
                dry_run: true,
                path_prefix: "/_dedupe_test".into(),
                size_mismatch_policy: SizeMismatchPolicy::Skip,
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert_eq!(rep_skip.mismatch_files_trashed, 0);
    assert_eq!(rep_skip.mismatch_groups_skipped, 1);
    assert_eq!(rep_skip.remaining_duplicate_groups, 1);
}

#[tokio::test]
async fn test_dedupe_keep_newest_valid_smart_by_type_and_write_pool_filter() {
    let (_tmp_dir, db, coord) = open_test_coordinator("test.db");

    let mk_acc = |id: &str, ro: bool| GoogleAccount {
        id: id.into(),
        name: id.into(),
        email: format!("{}@test.local", id),
        auth_type: GoogleAuthType::ServiceAccount,
        client_id: String::new(),
        client_secret: String::new(),
        refresh_token: String::new(),
        sa_private_key: String::new(),
        sa_project_id: "proj".into(),
        sa_token_uri: String::new(),
        oauth_scopes: String::new(),
        qps_limit: None,
        enabled: true,
        read_only_lock: ro,
        created_at: Utc::now(),
    };
    let acc_viewer = mk_acc("sa_viewer", false);
    let acc_contrib = mk_acc("sa_contrib", false);
    let acc_cm_locked = mk_acc("sa_cm_locked", true);
    let acc_cm_ok = mk_acc("sa_cm_ok", false);
    for a in [&acc_viewer, &acc_contrib, &acc_cm_locked, &acc_cm_ok] {
        db.upsert_account(a).await.unwrap();
    }
    let pool = AccountPool {
        id: "pool_mix".into(),
        name: "MixPool".into(),
        description: String::new(),
        account_ids: vec![
            "sa_viewer".into(),
            "sa_contrib".into(),
            "sa_cm_locked".into(),
            "sa_cm_ok".into(),
        ],
        strategy: PoolScheduleStrategy::LeastInflight,
        max_concurrency: 0,
        cooldown_base_secs: 15,
        created_at: Utc::now(),
    };
    db.upsert_pool(&pool).await.unwrap();

    let mut drive = make_drive_record("drv_smart", "sa_viewer", "pilipili", "10");
    drive.pool_id = "pool_mix".into();
    db.upsert_drive(&drive).await.unwrap();

    let mk_role = |aid: &str, role: &str, can_up: bool, can_tm: bool| AccountDriveRole {
        account_id: aid.into(),
        drive_id: "drv_smart".into(),
        role: role.into(),
        can_read: true,
        can_upload: can_up,
        can_trash_move: can_tm,
        error: String::new(),
        checked_at: Utc::now(),
    };
    db.upsert_account_drive_role(&mk_role("sa_viewer", "viewer", false, false))
        .await
        .unwrap();
    db.upsert_account_drive_role(&mk_role("sa_contrib", "contributor", true, false))
        .await
        .unwrap();
    db.upsert_account_drive_role(&mk_role("sa_cm_locked", "content_manager", true, true))
        .await
        .unwrap();
    db.upsert_account_drive_role(&mk_role("sa_cm_ok", "content_manager", true, true))
        .await
        .unwrap();

    // Write pool role filtering: trash/move allows only unlocked content_manager; upload allows contributor + unlocked CM.
    let (trash_accts, _, _, _) = coord
        .resolve_drive_write_pool(&drive, &acc_viewer, Some("pool_mix"), true)
        .await;
    assert_eq!(trash_accts.len(), 1);
    assert_eq!(trash_accts[0].id, "sa_cm_ok");

    let (upload_accts, _, _, _) = coord
        .resolve_drive_write_pool(&drive, &acc_viewer, Some("pool_mix"), false)
        .await;
    assert_eq!(upload_accts.len(), 2);
    assert!(upload_accts.iter().any(|a| a.id == "sa_contrib"));
    assert!(upload_accts.iter().any(|a| a.id == "sa_cm_ok"));

    // Dedupe KeepNewestValid & SmartByType.
    let mk_file = |id: &str, name: &str, size: i64, mt: i64| {
        let mut node = make_file_node(
            "drv_smart",
            id,
            "drv_smart",
            name,
            size,
            &format!("md5_{}", id),
            mt,
        );
        node.mime_type = "application/octet-stream".into();
        node
    };
    let nodes = vec![
        // NFO group: 0B newest (must trash), 1KB newer (valid newest), 5KB older
        mk_file("nfo_zero", "tvshow.nfo", 0, 3000),
        mk_file("nfo_new_small", "tvshow.nfo", 1024, 2000),
        mk_file("nfo_old_big", "tvshow.nfo", 5120, 1000),
        // MKV group: 300MB newer vs 800MB older
        mk_file("vid_new_small", "E01.mkv", 300_000_000, 2000),
        mk_file("vid_old_big", "E01.mkv", 800_000_000, 1000),
    ];
    db.replace_drive_tree(&drive, &nodes).await.unwrap();

    // KeepNewestValid: trashes nfo_zero + nfo_old_big + vid_old_big (keeps nfo_new_small & vid_new_small).
    let rep_newest = coord
        .reconcile_drive_duplicates(
            "drv_smart",
            &DriveDedupeOptions {
                dry_run: true,
                size_mismatch_policy: SizeMismatchPolicy::KeepNewestValid,
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert_eq!(rep_newest.zero_byte_files_trashed, 1);
    assert_eq!(rep_newest.mismatch_files_trashed, 2);
    assert!(rep_newest
        .actions
        .iter()
        .any(|a| a.kind == "trash_older_file" && a.node_id == "nfo_old_big"));
    assert!(rep_newest
        .actions
        .iter()
        .any(|a| a.kind == "trash_older_file" && a.node_id == "vid_old_big"));

    // SmartByType: NFO keeps newer (trashes nfo_old_big), MKV keeps largest (trashes vid_new_small).
    let rep_smart = coord
        .reconcile_drive_duplicates(
            "drv_smart",
            &DriveDedupeOptions {
                dry_run: true,
                size_mismatch_policy: SizeMismatchPolicy::SmartByType,
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert_eq!(rep_smart.zero_byte_files_trashed, 1);
    assert_eq!(rep_smart.mismatch_files_trashed, 2);
    assert!(rep_smart
        .actions
        .iter()
        .any(|a| a.kind == "trash_older_file" && a.node_id == "nfo_old_big"));
    assert!(rep_smart
        .actions
        .iter()
        .any(|a| a.kind == "trash_smaller_file" && a.node_id == "vid_new_small"));
}

#[tokio::test]
async fn test_dedupe_empty_tree_all_disabled_flags_and_idempotent_dry_run() {
    let (_tmp_dir, db, coord) = open_test_coordinator("dedupe_empty_idem.db");
    let acc = make_oauth_account("acc_empty", "EmptyAcc", "empty@test.local", true);
    db.upsert_account(&acc).await.unwrap();

    let drive = make_drive_record("drv_empty", &acc.id, "EmptyDrive", "tok_0");
    db.upsert_drive(&drive).await.unwrap();

    // Empty drive (zero nodes) must complete cleanly with zero actions.
    let rep_empty = coord
        .reconcile_drive_duplicates(
            "drv_empty",
            &DriveDedupeOptions {
                dry_run: true,
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert_eq!(rep_empty.dirs_merged, 0);
    assert_eq!(rep_empty.identical_files_trashed, 0);
    assert_eq!(rep_empty.zero_byte_files_trashed, 0);
    assert_eq!(rep_empty.empty_dirs_trashed, 0);
    assert_eq!(rep_empty.remaining_duplicate_groups, 0);
    assert!(rep_empty.actions.is_empty());

    // Populate duplicates and verify all-disabled flags perform zero mutations.
    let nodes = vec![
        make_dir_node("drv_empty", "d_a", "drv_empty", "Shows", 10),
        make_dir_node("drv_empty", "d_b", "drv_empty", "Shows", 20),
        make_file_node("drv_empty", "f_1", "d_a", "E01.mkv", 1024, "md5_1", 10),
        make_file_node("drv_empty", "f_2", "d_b", "E01.mkv", 1024, "md5_1", 20),
        make_file_node("drv_empty", "f_z", "d_a", "broken.mkv", 0, "", 10),
        make_dir_node("drv_empty", "d_emp", "drv_empty", "Unused", 10),
    ];
    db.replace_drive_tree(&drive, &nodes).await.unwrap();

    let disabled_opts = DriveDedupeOptions {
        dry_run: true,
        merge_duplicate_dirs: false,
        dedupe_identical_files: false,
        size_mismatch_policy: SizeMismatchPolicy::Skip,
        clean_zero_byte_files: false,
        clean_empty_dirs: false,
        ..Default::default()
    };
    let rep_disabled = coord
        .reconcile_drive_duplicates("drv_empty", &disabled_opts)
        .await
        .unwrap();
    assert_eq!(rep_disabled.dirs_merged, 0);
    assert_eq!(rep_disabled.identical_files_trashed, 0);
    assert_eq!(rep_disabled.zero_byte_files_trashed, 0);
    assert_eq!(rep_disabled.empty_dirs_trashed, 0);
    assert!(rep_disabled.actions.is_empty());

    // Repeated dry-run with normalized prefix variants is idempotent.
    let opts_a = DriveDedupeOptions {
        dry_run: true,
        path_prefix: "/EmptyDrive/Shows/".into(),
        ..Default::default()
    };
    let opts_b = DriveDedupeOptions {
        dry_run: true,
        path_prefix: "Shows".into(),
        ..Default::default()
    };
    let rep_a = coord
        .reconcile_drive_duplicates("drv_empty", &opts_a)
        .await
        .unwrap();
    let rep_b = coord
        .reconcile_drive_duplicates("drv_empty", &opts_b)
        .await
        .unwrap();
    assert_eq!(rep_a.dirs_merged, 1);
    assert_eq!(rep_a.identical_files_trashed, 1);
    assert_eq!(rep_a.zero_byte_files_trashed, 1);
    assert_eq!(rep_a.dirs_merged, rep_b.dirs_merged);
    assert_eq!(rep_a.identical_files_trashed, rep_b.identical_files_trashed);
    assert_eq!(rep_a.zero_byte_files_trashed, rep_b.zero_byte_files_trashed);
    assert_eq!(rep_a.empty_dirs_trashed, rep_b.empty_dirs_trashed);
    assert_eq!(
        rep_a.remaining_duplicate_groups,
        rep_b.remaining_duplicate_groups
    );
}

#[tokio::test]
async fn test_dedupe_error_propagation_missing_drive_account_and_readonly_explicit_write_pool() {
    let (_tmp_dir, db, coord) = open_test_coordinator("dedupe_errors.db");

    // Missing drive fails synchronously and leaves no leaked active job.
    let err_missing_drive = coord
        .reconcile_drive_duplicates("drv_does_not_exist", &DriveDedupeOptions::default())
        .await
        .unwrap_err();
    assert!(err_missing_drive.to_string().contains("drv_does_not_exist"));

    let spawn_missing_drive = coord
        .spawn_reconcile_drive_duplicates("drv_does_not_exist", DriveDedupeOptions::default())
        .await;
    assert!(spawn_missing_drive.is_err());
    assert!(
        coord.list_active_jobs().is_empty(),
        "failed spawn_reconcile_drive_duplicates must not leak an active job"
    );

    // Drive referencing a missing account fails cleanly.
    let orphan_drive = make_drive_record("drv_no_acc", "acc_ghost", "GhostDrive", "1");
    db.upsert_drive(&orphan_drive).await.unwrap();
    let err_missing_acc = coord
        .reconcile_drive_duplicates("drv_no_acc", &DriveDedupeOptions::default())
        .await
        .unwrap_err();
    assert!(err_missing_acc.to_string().contains("acc_ghost"));

    // Explicit write pool containing only read-only accounts must fail with write-pool error
    // and leave no active job leaked.
    let acc_rw = make_oauth_account("acc_rw_main", "MainRW", "rw@test.local", false);
    let acc_ro = make_oauth_account("acc_ro_pool", "PoolRO", "ro@test.local", true);
    db.upsert_account(&acc_rw).await.unwrap();
    db.upsert_account(&acc_ro).await.unwrap();

    let ro_pool = AccountPool {
        id: "pool_ro_only".into(),
        name: "ReadOnlyPool".into(),
        description: String::new(),
        account_ids: vec![acc_ro.id.clone()],
        strategy: PoolScheduleStrategy::RoundRobin,
        max_concurrency: 2,
        cooldown_base_secs: 15,
        created_at: Utc::now(),
    };
    db.upsert_pool(&ro_pool).await.unwrap();

    let drive = make_drive_record("drv_wp_err", &acc_rw.id, "WpErrDrive", "1");
    db.upsert_drive(&drive).await.unwrap();

    let live_opts = DriveDedupeOptions {
        dry_run: false,
        write_pool_id: "pool_ro_only".into(),
        ..Default::default()
    };
    let err_wp = coord
        .reconcile_drive_duplicates("drv_wp_err", &live_opts)
        .await
        .unwrap_err();
    assert!(err_wp.to_string().contains("所选写入号池"));

    let spawn_wp_err = coord
        .spawn_reconcile_drive_duplicates("drv_wp_err", live_opts)
        .await;
    assert!(spawn_wp_err.is_err());
    assert!(
        coord.list_active_jobs().is_empty(),
        "failed explicit write-pool validation must not leak an active job"
    );
}

#[tokio::test]
async fn test_reconcile_drive_duplicates_empty_drive_and_unmatched_prefix_noop() {
    let (_tmp_dir, db, coord) = open_test_coordinator("dedupe_empty_noop.db");
    let acc = make_oauth_account("acc_empty", "EmptyAcc", "empty@test.local", false);
    db.upsert_account(&acc).await.unwrap();
    let drive = make_drive_record("drv_empty", &acc.id, "EmptyDrive", "1");
    db.upsert_drive(&drive).await.unwrap();

    // Empty drive tree must return an all-zero report without errors.
    let rep_empty = coord
        .reconcile_drive_duplicates(
            "drv_empty",
            &DriveDedupeOptions {
                dry_run: true,
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert_eq!(rep_empty.dirs_merged, 0);
    assert_eq!(rep_empty.duplicate_dirs_trashed, 0);
    assert_eq!(rep_empty.identical_files_trashed, 0);
    assert_eq!(rep_empty.mismatch_files_trashed, 0);
    assert_eq!(rep_empty.zero_byte_files_trashed, 0);
    assert_eq!(rep_empty.empty_dirs_trashed, 0);
    assert_eq!(rep_empty.remaining_duplicate_groups, 0);

    // Non-matching path_prefix on a populated drive must leave all duplicates untouched.
    let nodes = vec![
        make_dir_node("drv_empty", "show_1", "drv_empty", "ShowA", 10),
        make_dir_node("drv_empty", "show_2", "drv_empty", "ShowA", 20),
    ];
    db.replace_drive_tree(&drive, &nodes).await.unwrap();
    let rep_unmatched = coord
        .reconcile_drive_duplicates(
            "drv_empty",
            &DriveDedupeOptions {
                dry_run: true,
                path_prefix: "/NonExistentScope".into(),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert_eq!(rep_unmatched.dirs_merged, 0);
    assert_eq!(rep_unmatched.duplicate_dirs_trashed, 0);
    assert_eq!(rep_unmatched.remaining_duplicate_groups, 0);

    coord.shutdown_log_writer().await;
}
