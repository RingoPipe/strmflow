use super::{blank_cleanup_req, make_test_account, make_test_drive, new_test_service};
use crate::models::{AccountPool, PoolScheduleStrategy, SaCleanupReq};
use chrono::Utc;

#[tokio::test]
async fn test_run_sa_cleanup_validation_and_dry_run_isolation() {
    let (tmp_dir, db, svc, _runtime) = new_test_service("strmflow_sa_clean_guard");

    // No cleanup flags selected -> rejected with clear validation error
    let empty_req = blank_cleanup_req();
    let err = svc.run_sa_cleanup(&empty_req).await.unwrap_err();
    assert!(
        err.to_string().contains("请至少勾选一项要清理的目标"),
        "unexpected error: {}",
        err
    );

    // Dry-run local cleanup does not mutate DB or create active jobs
    db.upsert_account(&make_test_account(
        "sa_dry",
        "sa_dry@demo.iam.gserviceaccount.com",
        true,
        "demo",
    ))
    .unwrap();
    db.upsert_pool(&AccountPool {
        id: "pool_dry".into(),
        name: "DryPool".into(),
        description: String::new(),
        account_ids: vec!["sa_dry".into()],
        strategy: PoolScheduleStrategy::LeastInflight,
        max_concurrency: 0,
        cooldown_base_secs: 15,
        created_at: Utc::now(),
    })
    .unwrap();

    let mut dry_req = blank_cleanup_req();
    dry_req.dry_run = true;
    dry_req.pool_id = "pool_dry".into();
    dry_req.delete_local_sas = true;
    dry_req.delete_pool = true;

    let report = svc.run_sa_cleanup(&dry_req).await.unwrap();
    assert!(report.dry_run);
    assert_eq!(report.local_sas_matched, 1);
    assert_eq!(report.local_sas_deleted, 0);
    assert!(report.pool_will_delete);
    assert!(!report.pool_deleted);
    assert_eq!(report.total_matched, 2);
    assert_eq!(report.total_executed, 0);
    assert!(db.get_account("sa_dry").unwrap().is_some());
    assert!(db.get_pool("pool_dry").unwrap().is_some());

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[tokio::test]
async fn test_delete_pool_with_options_keep_sas_and_missing_pool() {
    let (tmp_dir, db, svc, _runtime) = new_test_service("strmflow_pool_opts");

    // Missing pool returns an error
    assert!(svc
        .delete_pool_with_options("no_such_pool", true)
        .await
        .is_err());

    db.upsert_account(&make_test_account(
        "sa_only",
        "sa_only@demo.iam.gserviceaccount.com",
        true,
        "demo",
    ))
    .unwrap();
    db.upsert_pool(&AccountPool {
        id: "pool_keep".into(),
        name: "KeepPool".into(),
        description: String::new(),
        account_ids: vec!["sa_only".into()],
        strategy: PoolScheduleStrategy::RoundRobin,
        max_concurrency: 0,
        cooldown_base_secs: 15,
        created_at: Utc::now(),
    })
    .unwrap();

    // delete_sa_members=false deletes pool but preserves exclusive SA
    let (deleted_sas, unbound) = svc
        .delete_pool_with_options("pool_keep", false)
        .await
        .unwrap();
    assert_eq!(deleted_sas, 0);
    assert!(unbound.is_empty());
    assert!(db.get_pool("pool_keep").unwrap().is_none());
    assert!(db.get_account("sa_only").unwrap().is_some());

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[tokio::test]
async fn test_delete_pool_and_local_cleanup_safety_isolation() {
    let (tmp_dir, db, svc, _runtime) = new_test_service("strmflow_cleanup_test");

    let oauth_mgr = make_test_account("oauth_mgr", "owner@gmail.com", false, "");
    let sa_exclusive = make_test_account(
        "sa_excl",
        "sa_excl@proj-demo.iam.gserviceaccount.com",
        true,
        "proj-demo",
    );
    let sa_shared = make_test_account(
        "sa_shared",
        "sa_shared@proj-demo.iam.gserviceaccount.com",
        true,
        "proj-demo",
    );
    let sa_primary = make_test_account(
        "sa_primary",
        "sa_primary@proj-demo.iam.gserviceaccount.com",
        true,
        "proj-demo",
    );
    for a in [&oauth_mgr, &sa_exclusive, &sa_shared, &sa_primary] {
        db.upsert_account(a).unwrap();
    }

    let pool_target = AccountPool {
        id: "pool_target".into(),
        name: "TargetPool".into(),
        description: String::new(),
        account_ids: vec![
            "oauth_mgr".into(),
            "sa_excl".into(),
            "sa_shared".into(),
            "sa_primary".into(),
        ],
        strategy: PoolScheduleStrategy::LeastInflight,
        max_concurrency: 0,
        cooldown_base_secs: 15,
        created_at: Utc::now(),
    };
    let pool_other = AccountPool {
        id: "pool_other".into(),
        name: "OtherPool".into(),
        description: String::new(),
        account_ids: vec!["sa_shared".into()],
        strategy: PoolScheduleStrategy::LeastInflight,
        max_concurrency: 0,
        cooldown_base_secs: 15,
        created_at: Utc::now(),
    };
    db.upsert_pool(&pool_target).unwrap();
    db.upsert_pool(&pool_other).unwrap();

    let drv = make_test_drive("drv_1", "DemoDrive", "sa_primary", "", "pool_target");
    db.upsert_drive(&drv).unwrap();

    // Dry-run cleanup flags ONLY sa_excl for deletion (protects oauth_mgr, sa_shared, sa_primary)
    let preview = svc
        .run_sa_cleanup(&SaCleanupReq {
            dry_run: true,
            pool_id: "pool_target".into(),
            account_ids: vec![],
            revoke_drive_permissions: false,
            drive_admin_account_id: String::new(),
            drive_ids: vec![],
            group_email: "my-free@googlegroups.com".into(),
            remove_from_org_group: true,
            delete_org_group: false,
            org_group_account_id: String::new(),
            delete_gcp_sas: false,
            gcp_account_id: String::new(),
            delete_local_sas: true,
            delete_pool: true,
        })
        .await
        .unwrap();
    assert!(preview.dry_run);
    assert!(preview.is_free_google_group);
    assert_eq!(preview.local_sas_matched, 1);
    assert!(preview.pool_will_delete);
    assert_eq!(preview.unbound_drives, vec!["DemoDrive".to_string()]);
    assert!(db.get_pool("pool_target").unwrap().is_some());
    assert!(db.get_account("sa_excl").unwrap().is_some());

    // Live delete_pool_with_options deletes ONLY sa_excl and unbinds DemoDrive
    let (deleted_sas, unbound) = svc
        .delete_pool_with_options("pool_target", true)
        .await
        .unwrap();
    assert_eq!(deleted_sas, 1);
    assert_eq!(unbound, vec!["DemoDrive".to_string()]);
    assert!(db.get_pool("pool_target").unwrap().is_none());
    assert!(db.get_account("sa_excl").unwrap().is_none());
    assert!(db.get_account("oauth_mgr").unwrap().is_some());
    assert!(db.get_account("sa_shared").unwrap().is_some());
    assert!(db.get_account("sa_primary").unwrap().is_some());
    assert_eq!(db.get_drive("drv_1").unwrap().unwrap().pool_id, "");

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[tokio::test]
async fn test_watch_account_id_persistence_fallback_and_sa_cleanup_protection() {
    let (tmp_dir, db, svc, _runtime) = new_test_service("strmflow_watch_acc");

    db.upsert_account(&make_test_account(
        "oauth_primary",
        "oauth_primary@demo-proj.iam.gserviceaccount.com",
        false,
        "demo-proj",
    ))
    .unwrap();
    db.upsert_account(&make_test_account(
        "sa_watch_bound",
        "sa_watch_bound@demo-proj.iam.gserviceaccount.com",
        true,
        "demo-proj",
    ))
    .unwrap();
    db.upsert_account(&make_test_account(
        "sa_unused",
        "sa_unused@demo-proj.iam.gserviceaccount.com",
        true,
        "demo-proj",
    ))
    .unwrap();
    db.upsert_pool(&AccountPool {
        id: "pool_w".into(),
        name: "SA Pool".into(),
        description: String::new(),
        account_ids: vec!["sa_watch_bound".into(), "sa_unused".into()],
        strategy: PoolScheduleStrategy::RoundRobin,
        max_concurrency: 0,
        cooldown_base_secs: 60,
        created_at: Utc::now(),
    })
    .unwrap();

    let mut drive = make_test_drive("drv_w", "DemoDrive", "oauth_primary", "", "pool_w");
    drive.total_nodes = 10;
    // Empty watch_account_id falls back to account_id
    assert_eq!(drive.effective_watch_account_id(), "oauth_primary");

    // Explicit watch_account_id persists to SQLite and overrides effective_watch_account_id
    drive.watch_account_id = "sa_watch_bound".into();
    db.upsert_drive(&drive).unwrap();
    let loaded = db.get_drive("drv_w").unwrap().unwrap();
    assert_eq!(loaded.watch_account_id, "sa_watch_bound");
    assert_eq!(loaded.effective_watch_account_id(), "sa_watch_bound");

    // Pool deletion with delete_sa_members=true must PROTECT sa_watch_bound while deleting sa_unused
    let (deleted_sas, _unbound) = svc.delete_pool_with_options("pool_w", true).await.unwrap();
    assert_eq!(deleted_sas, 1);
    assert!(db.get_account("sa_watch_bound").unwrap().is_some());
    assert!(db.get_account("sa_unused").unwrap().is_none());

    // Deleting an account directly clears dangling watch_account_id on drives
    db.delete_account("sa_watch_bound").unwrap();
    let after_del = db.get_drive("drv_w").unwrap().unwrap();
    assert_eq!(after_del.watch_account_id, "");
    assert_eq!(after_del.effective_watch_account_id(), "oauth_primary");

    // Free @googlegroups.com history dedup, domain filtering & local listing
    svc.record_free_group_history("not-free@example.com")
        .await
        .unwrap();
    svc.record_free_group_history("My-Pool@GoogleGroups.com")
        .await
        .unwrap();
    svc.record_free_group_history("second-pool@googlegroups.com")
        .await
        .unwrap();
    svc.record_free_group_history("my-pool@googlegroups.com")
        .await
        .unwrap();
    let hist = svc.list_free_group_history().await.unwrap();
    assert_eq!(
        hist,
        vec![
            "my-pool@googlegroups.com".to_string(),
            "second-pool@googlegroups.com".to_string()
        ]
    );
    let listed = svc.list_free_groups_for_account(None).await.unwrap();
    assert_eq!(listed.len(), 2);
    assert_eq!(listed[0]["email"], "my-pool@googlegroups.com");
    assert_eq!(
        listed[0]["manage_url"],
        "https://groups.google.com/g/my-pool/members"
    );

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[tokio::test]
async fn test_individual_sa_cleanup_unlinks_from_pool_and_protects_watch_bound() {
    let (tmp_dir, db, svc, _runtime) = new_test_service("strmflow_ind_sa_clean");

    db.upsert_account(&make_test_account(
        "sa_del",
        "sa_del@demo.iam.gserviceaccount.com",
        true,
        "demo",
    ))
    .unwrap();
    db.upsert_account(&make_test_account(
        "sa_keep",
        "sa_keep@demo.iam.gserviceaccount.com",
        true,
        "demo",
    ))
    .unwrap();
    db.upsert_account(&make_test_account(
        "sa_watch",
        "sa_watch@demo.iam.gserviceaccount.com",
        true,
        "demo",
    ))
    .unwrap();
    db.upsert_pool(&AccountPool {
        id: "pool_main".into(),
        name: "Main SA Pool".into(),
        description: String::new(),
        account_ids: vec!["sa_del".into(), "sa_keep".into(), "sa_watch".into()],
        strategy: PoolScheduleStrategy::RoundRobin,
        max_concurrency: 0,
        cooldown_base_secs: 60,
        created_at: Utc::now(),
    })
    .unwrap();
    db.upsert_drive(&make_test_drive(
        "drv1",
        "Demo",
        "oauth_1",
        "sa_watch",
        "pool_main",
    ))
    .unwrap();

    let req = SaCleanupReq {
        dry_run: false,
        pool_id: String::new(),
        account_ids: vec!["sa_del".into(), "sa_watch".into()],
        revoke_drive_permissions: false,
        drive_admin_account_id: String::new(),
        drive_ids: vec![],
        group_email: String::new(),
        remove_from_org_group: false,
        delete_org_group: true, // must be ignored in individual mode
        org_group_account_id: String::new(),
        delete_gcp_sas: false,
        gcp_account_id: String::new(),
        delete_local_sas: true,
        delete_pool: true, // must be ignored in individual mode
    };
    let rep = svc.run_sa_cleanup(&req).await.unwrap();
    assert_eq!(rep.local_sas_deleted, 1);
    assert!(!rep.pool_deleted);
    assert!(db.get_account("sa_del").unwrap().is_none());
    assert!(db.get_account("sa_keep").unwrap().is_some());
    assert!(db.get_account("sa_watch").unwrap().is_some());

    // Pool must still exist with sa_del automatically removed (no dangling ref)
    let pool_after = db.get_pool("pool_main").unwrap().unwrap();
    assert_eq!(
        pool_after.account_ids,
        vec!["sa_keep".to_string(), "sa_watch".to_string()]
    );

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[tokio::test]
async fn test_batched_exclusive_pool_sas_and_local_cleanup_tx_semantics() {
    let (tmp_dir, db, svc, _runtime) = new_test_service("strmflow_batch_sa_cleanup");

    let oauth_mgr = make_test_account("oauth_mgr", "mgr@gmail.com", false, "");
    let sa_a = make_test_account("sa_a", "sa_a@proj.iam.gserviceaccount.com", true, "proj");
    let sa_b = make_test_account("sa_b", "sa_b@proj.iam.gserviceaccount.com", true, "proj");
    let sa_c = make_test_account("sa_c", "sa_c@proj.iam.gserviceaccount.com", true, "proj");
    let sa_shared = make_test_account(
        "sa_shared",
        "sa_shared@proj.iam.gserviceaccount.com",
        true,
        "proj",
    );
    let sa_primary = make_test_account(
        "sa_primary",
        "sa_primary@proj.iam.gserviceaccount.com",
        true,
        "proj",
    );
    for a in [&oauth_mgr, &sa_a, &sa_b, &sa_c, &sa_shared, &sa_primary] {
        db.upsert_account(a).unwrap();
    }

    let now = Utc::now();
    let roles: Vec<crate::models::AccountDriveRole> = ["sa_a", "sa_b", "sa_c", "sa_shared"]
        .into_iter()
        .map(|aid| crate::models::AccountDriveRole {
            account_id: aid.into(),
            drive_id: "drv_batch".into(),
            role: "organizer".into(),
            can_read: true,
            can_upload: true,
            can_trash_move: true,
            error: String::new(),
            checked_at: now,
        })
        .collect();
    db.upsert_account_drive_roles_batch(&roles).unwrap();

    db.upsert_pool(&AccountPool {
        id: "pool_one".into(),
        name: "PoolOne".into(),
        description: String::new(),
        account_ids: vec![
            "oauth_mgr".into(),
            "sa_a".into(),
            "sa_b".into(),
            "sa_shared".into(),
            "sa_primary".into(),
        ],
        strategy: PoolScheduleStrategy::LeastInflight,
        max_concurrency: 0,
        cooldown_base_secs: 15,
        created_at: now,
    })
    .unwrap();
    db.upsert_pool(&AccountPool {
        id: "pool_two".into(),
        name: "PoolTwo".into(),
        description: String::new(),
        account_ids: vec!["sa_c".into(), "sa_shared".into()],
        strategy: PoolScheduleStrategy::LeastInflight,
        max_concurrency: 0,
        cooldown_base_secs: 15,
        created_at: now,
    })
    .unwrap();
    db.upsert_drive(&make_test_drive(
        "drv_batch",
        "BatchDrive",
        "sa_primary",
        "",
        "pool_one",
    ))
    .unwrap();

    // Live run_sa_cleanup on pool_one batch-deletes sa_a and sa_b, keeping oauth_mgr, sa_shared, sa_primary.
    let report = svc
        .run_sa_cleanup(&SaCleanupReq {
            dry_run: false,
            pool_id: "pool_one".into(),
            account_ids: vec![],
            revoke_drive_permissions: false,
            drive_admin_account_id: String::new(),
            drive_ids: vec![],
            group_email: String::new(),
            remove_from_org_group: false,
            delete_org_group: false,
            org_group_account_id: String::new(),
            delete_gcp_sas: false,
            gcp_account_id: String::new(),
            delete_local_sas: true,
            delete_pool: false,
        })
        .await
        .unwrap();
    assert_eq!(report.local_sas_matched, 2);
    assert_eq!(report.local_sas_deleted, 2);
    assert!(report.errors.is_empty());
    assert!(db.get_account("sa_a").unwrap().is_none());
    assert!(db.get_account("sa_b").unwrap().is_none());
    assert!(db.get_account("oauth_mgr").unwrap().is_some());
    assert!(db.get_account("sa_shared").unwrap().is_some());
    assert!(db.get_account("sa_primary").unwrap().is_some());
    let pool_one_after = db.get_pool("pool_one").unwrap().unwrap();
    assert_eq!(
        pool_one_after.account_ids,
        vec![
            "oauth_mgr".to_string(),
            "sa_shared".to_string(),
            "sa_primary".to_string()
        ]
    );
    let remaining_roles = db.list_account_drive_roles_for_drive("drv_batch").unwrap();
    assert!(!remaining_roles.contains_key("sa_a"));
    assert!(!remaining_roles.contains_key("sa_b"));
    assert!(remaining_roles.contains_key("sa_c"));
    assert!(remaining_roles.contains_key("sa_shared"));

    // delete_pool_with_options on pool_two batch-deletes only sa_c (sa_shared is still in pool_one).
    let (deleted_sas, _) = svc
        .delete_pool_with_options("pool_two", true)
        .await
        .unwrap();
    assert_eq!(deleted_sas, 1);
    assert!(db.get_pool("pool_two").unwrap().is_none());
    assert!(db.get_account("sa_c").unwrap().is_none());
    assert!(db.get_account("sa_shared").unwrap().is_some());
    let roles_after = db.list_account_drive_roles_for_drive("drv_batch").unwrap();
    assert!(!roles_after.contains_key("sa_c"));
    assert!(roles_after.contains_key("sa_shared"));

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[tokio::test]
async fn test_run_sa_cleanup_totals_and_completion_log_emission() {
    let (tmp_dir, db, svc, runtime) = new_test_service("strmflow_sa_clean_totals_log");

    db.upsert_account(&make_test_account(
        "sa_clean_1",
        "sa_clean_1@demo.iam.gserviceaccount.com",
        true,
        "demo",
    ))
    .unwrap();
    db.upsert_account(&make_test_account(
        "sa_clean_2",
        "sa_clean_2@demo.iam.gserviceaccount.com",
        true,
        "demo",
    ))
    .unwrap();
    db.upsert_pool(&AccountPool {
        id: "pool_clean_log".into(),
        name: "CleanupLogPool".into(),
        description: String::new(),
        account_ids: vec!["sa_clean_1".into(), "sa_clean_2".into()],
        strategy: PoolScheduleStrategy::LeastInflight,
        max_concurrency: 0,
        cooldown_base_secs: 15,
        created_at: Utc::now(),
    })
    .unwrap();

    // Dry-run computes total_matched without mutating records or emitting completion logs.
    let mut dry_req = blank_cleanup_req();
    dry_req.dry_run = true;
    dry_req.pool_id = "pool_clean_log".into();
    dry_req.delete_local_sas = true;
    dry_req.delete_pool = true;

    let dry_report = svc.run_sa_cleanup(&dry_req).await.unwrap();
    assert!(dry_report.dry_run);
    assert_eq!(dry_report.local_sas_matched, 2);
    assert_eq!(dry_report.local_sas_deleted, 0);
    assert!(dry_report.pool_will_delete);
    assert!(!dry_report.pool_deleted);
    assert_eq!(dry_report.total_matched, 3);
    assert_eq!(dry_report.total_executed, 0);
    assert!(
        runtime.logs.lock().is_empty(),
        "dry-run cleanup must not emit completion logs"
    );
    assert!(!svc.has_active_job("sa_cleanup", "pool_clean_log"));

    // Live run deletes both SAs and the pool, updates totals, emits AutoSA SUCCESS log, and releases job guard.
    let mut live_req = dry_req;
    live_req.dry_run = false;

    let live_report = svc.run_sa_cleanup(&live_req).await.unwrap();
    assert!(!live_report.dry_run);
    assert!(live_report.errors.is_empty());
    assert_eq!(live_report.local_sas_matched, 2);
    assert_eq!(live_report.local_sas_deleted, 2);
    assert!(live_report.pool_will_delete);
    assert!(live_report.pool_deleted);
    assert_eq!(live_report.total_matched, 3);
    assert_eq!(live_report.total_executed, 3);
    assert!(!svc.has_active_job("sa_cleanup", "pool_clean_log"));
    assert!(db.get_account("sa_clean_1").unwrap().is_none());
    assert!(db.get_account("sa_clean_2").unwrap().is_none());
    assert!(db.get_pool("pool_clean_log").unwrap().is_none());

    let logs = runtime.logs.lock().clone();
    assert!(
        logs.iter().any(|(level, scope, msg)| {
            level == "SUCCESS"
                && scope == "AutoSA"
                && msg.contains("全链路清理结束")
                && msg.contains("本地 SA 删除 2/2 +删池")
                && msg.contains("错误 0 条")
        }),
        "expected AutoSA SUCCESS completion log with totals, got: {:?}",
        logs
    );

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[tokio::test]
async fn test_run_sa_cleanup_idempotent_rerun_and_stage_input_validation() {
    let (tmp_dir, db, svc, _runtime) = new_test_service("strmflow_sa_clean_idem_valid");

    db.upsert_account(&make_test_account(
        "sa_idem_1",
        "sa_idem_1@demo.iam.gserviceaccount.com",
        true,
        "demo",
    ))
    .unwrap();
    db.upsert_pool(&AccountPool {
        id: "pool_idem".into(),
        name: "IdemPool".into(),
        description: String::new(),
        account_ids: vec!["sa_idem_1".into()],
        strategy: PoolScheduleStrategy::LeastInflight,
        max_concurrency: 0,
        cooldown_base_secs: 15,
        created_at: Utc::now(),
    })
    .unwrap();

    // First live cleanup removes the SA and pool.
    let mut req = blank_cleanup_req();
    req.dry_run = false;
    req.pool_id = "pool_idem".into();
    req.delete_local_sas = true;
    req.delete_pool = true;

    let first = svc.run_sa_cleanup(&req).await.unwrap();
    assert_eq!(first.local_sas_deleted, 1);
    assert!(first.pool_deleted);
    assert!(first.errors.is_empty());

    // Second identical live cleanup is idempotent with zero errors or mutations.
    let second = svc.run_sa_cleanup(&req).await.unwrap();
    assert_eq!(second.local_sas_matched, 0);
    assert_eq!(second.local_sas_deleted, 0);
    assert!(!second.pool_will_delete);
    assert!(!second.pool_deleted);
    assert!(second.errors.is_empty());

    // Stage-specific input validation errors for missing admin, drives, group, or GCP account.
    let mut bad_stage1_admin = blank_cleanup_req();
    bad_stage1_admin.revoke_drive_permissions = true;
    bad_stage1_admin.drive_admin_account_id = "missing_admin".into();
    assert!(svc
        .run_sa_cleanup(&bad_stage1_admin)
        .await
        .unwrap_err()
        .to_string()
        .contains("管理员账号"));

    let admin = super::make_oauth_admin("admin_valid", "admin@example.com");
    db.upsert_account(&admin).unwrap();

    let mut bad_stage1_drives = blank_cleanup_req();
    bad_stage1_drives.revoke_drive_permissions = true;
    bad_stage1_drives.drive_admin_account_id = "admin_valid".into();
    assert!(svc
        .run_sa_cleanup(&bad_stage1_drives)
        .await
        .unwrap_err()
        .to_string()
        .contains("目标共享盘"));

    let mut bad_stage2_group = blank_cleanup_req();
    bad_stage2_group.remove_from_org_group = true;
    assert!(svc
        .run_sa_cleanup(&bad_stage2_group)
        .await
        .unwrap_err()
        .to_string()
        .contains("群组邮箱"));

    let mut bad_stage2_admin = blank_cleanup_req();
    bad_stage2_admin.remove_from_org_group = true;
    bad_stage2_admin.group_email = "team@example.com".into();
    bad_stage2_admin.org_group_account_id = "missing_org".into();
    assert!(svc
        .run_sa_cleanup(&bad_stage2_admin)
        .await
        .unwrap_err()
        .to_string()
        .contains("域名群组管理员"));

    let mut bad_stage3_gcp = blank_cleanup_req();
    bad_stage3_gcp.delete_gcp_sas = true;
    bad_stage3_gcp.gcp_account_id = "missing_gcp".into();
    assert!(svc
        .run_sa_cleanup(&bad_stage3_gcp)
        .await
        .unwrap_err()
        .to_string()
        .contains("GCP"));

    let mut bad_stage3_empty_sas = blank_cleanup_req();
    bad_stage3_empty_sas.delete_gcp_sas = true;
    bad_stage3_empty_sas.gcp_account_id = "admin_valid".into();
    assert!(svc
        .run_sa_cleanup(&bad_stage3_empty_sas)
        .await
        .unwrap_err()
        .to_string()
        .contains("Service Account"));

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[tokio::test]
async fn test_cleanup_individual_sa_mode_preserves_shared_group_on_drive_and_org() {
    use axum::{
        extract::Path as AxumPath,
        http::StatusCode,
        response::IntoResponse,
        routing::{delete, get},
        Json, Router,
    };
    use parking_lot::Mutex;
    use std::sync::Arc;

    let deleted_perms = Arc::new(Mutex::new(Vec::<String>::new()));
    let org_group_deleted = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let dp_srv = Arc::clone(&deleted_perms);
    let ogd_srv = Arc::clone(&org_group_deleted);

    let app = Router::new()
        .route(
            "/drive/v3/files/:drive_id/permissions",
            get(|| async {
                Json(serde_json::json!({
                    "permissions": [
                        {
                            "id": "perm-group",
                            "type": "group",
                            "role": "reader",
                            "emailAddress": "shared-team@example.com"
                        },
                        {
                            "id": "perm-sa-target",
                            "type": "user",
                            "role": "reader",
                            "emailAddress": "sa-indiv@demo.iam.gserviceaccount.com"
                        }
                    ]
                }))
            }),
        )
        .route(
            "/drive/v3/files/:drive_id/permissions/:perm_id",
            delete(
                move |AxumPath((_drive_id, perm_id)): AxumPath<(String, String)>| {
                    let dp = Arc::clone(&dp_srv);
                    async move {
                        dp.lock().push(perm_id);
                        StatusCode::NO_CONTENT.into_response()
                    }
                },
            ),
        )
        .route(
            "/admin/directory/v1/groups/:group_key",
            delete(move || {
                let ogd = Arc::clone(&ogd_srv);
                async move {
                    ogd.store(true, std::sync::atomic::Ordering::SeqCst);
                    StatusCode::NO_CONTENT.into_response()
                }
            }),
        );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    let base_url = format!("http://{}", addr);

    let (tmp_dir, _db, bdb, gdrive, svc, _runtime) =
        super::new_mock_http_service("strmflow_clean_indiv_guard", &base_url);
    let admin = super::make_oauth_admin("admin_ig", "admin@example.com");
    let sa = make_test_account(
        "sa_indiv",
        "sa-indiv@demo.iam.gserviceaccount.com",
        true,
        "demo",
    );
    bdb.upsert_account(&admin).unwrap();
    bdb.upsert_account(&sa).unwrap();
    bdb.upsert_drive(&make_test_drive("drv_ig", "GuardDrive", "admin_ig", "", ""))
        .unwrap();
    gdrive.seed_test_access_token("admin_ig", "mock-token");

    let mut req = blank_cleanup_req();
    req.dry_run = false;
    req.account_ids = vec!["sa_indiv".into()];
    req.group_email = "shared-team@example.com".into();
    req.revoke_drive_permissions = true;
    req.drive_admin_account_id = "admin_ig".into();
    req.drive_ids = vec!["drv_ig".into()];
    req.delete_org_group = true;
    req.org_group_account_id = "admin_ig".into();
    req.delete_local_sas = true;

    let report = svc.run_sa_cleanup(&req).await.unwrap();
    assert!(report.errors.is_empty());
    assert_eq!(report.drive_matched, 1);
    assert_eq!(report.drive_revoked, 1);
    assert_eq!(
        deleted_perms.lock().clone(),
        vec!["perm-sa-target".to_string()]
    );
    assert!(
        !org_group_deleted.load(std::sync::atomic::Ordering::SeqCst),
        "individual SA cleanup must never delete the shared org group"
    );
    assert!(!report.org_group_deleted);
    assert_eq!(report.local_sas_deleted, 1);

    let _ = std::fs::remove_dir_all(&tmp_dir);
}
