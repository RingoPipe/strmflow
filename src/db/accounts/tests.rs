use crate::db::test_helpers::*;
use crate::db::Database;
use crate::models::*;
use chrono::Utc;
use std::collections::HashSet;
use std::sync::Arc;
use tempfile::TempDir;

#[test]
fn test_get_accounts_by_ids_batches_in_single_query() {
    let tmp = TempDir::new().unwrap();
    let db_handle = Database::open(&tmp.path().join("batch_accts.db")).unwrap();
    let db = db_handle.blocking();

    for i in 0..25 {
        let acc = GoogleAccount {
            id: format!("acc_{:02}", i),
            name: format!("Acc {}", i),
            email: format!("acc{}@example.com", i),
            auth_type: GoogleAuthType::ServiceAccount,
            client_id: String::new(),
            client_secret: String::new(),
            refresh_token: String::new(),
            sa_private_key: String::new(),
            sa_project_id: format!("proj_{}", i % 3),
            sa_token_uri: String::new(),
            oauth_scopes: String::new(),
            qps_limit: None,
            enabled: i % 5 != 0,
            read_only_lock: true,
            created_at: Utc::now(),
        };
        db.upsert_account(&acc).unwrap();
    }

    db_handle.reset_query_stats();
    assert!(db.get_accounts_by_ids(&[]).unwrap().is_empty());
    assert_eq!(db_handle.query_stats().get_accounts_by_ids_calls, 0);

    let mut req_ids: Vec<String> = (0..20).map(|i| format!("acc_{:02}", i)).collect();
    req_ids.push("acc_03".to_string()); // duplicate
    req_ids.push("acc_missing".to_string()); // non-existent

    let loaded = db.get_accounts_by_ids(&req_ids).unwrap();
    assert_eq!(loaded.len(), 20);
    assert!(loaded.contains_key("acc_00"));
    assert!(loaded.contains_key("acc_19"));
    assert!(!loaded.contains_key("acc_missing"));

    let qstats = db_handle.query_stats();
    assert_eq!(
        qstats.get_accounts_by_ids_calls, 1,
        "Batch account lookup must execute in a single SQLite query"
    );
    assert_eq!(qstats.get_account_calls, 0);
}

#[test]
fn test_transactional_writes_save_pending_approval_delete_account_delete_pool() {
    let tmp = TempDir::new().unwrap();
    let db = Database::open(&tmp.path().join("tx_writes.db"))
        .unwrap()
        .blocking();

    // save_pending_approval deduplicates and commits atomically under concurrency.
    let barrier = Arc::new(std::sync::Barrier::new(4));
    let mut handles = Vec::new();
    for i in 0..4 {
        let db_c = db.clone();
        let bar = barrier.clone();
        handles.push(std::thread::spawn(move || {
            let batch = PendingApprovalBatch {
                id: format!("batch_{}", i),
                kind: ApprovalBatchKind::DeleteCircuitBreaker,
                task_id: "task_tx".into(),
                task_name: "TxTask".into(),
                created_at: Utc::now(),
                reason: "tx test".into(),
                breaker_meta: None,
                delete_strm_paths: vec!["/a/b.strm".into(), "/a/a.strm".into()],
                delete_folder_paths: vec![],
                delete_meta_paths: vec![],
                oversized_meta_items: Vec::new(),
                media_migration_items: Vec::new(),
            };
            bar.wait();
            db_c.save_pending_approval(&batch).unwrap();
        }));
    }
    for h in handles {
        h.join().unwrap();
    }
    let pending = db.list_pending_approvals().unwrap();
    assert_eq!(
        pending.len(),
        1,
        "deduplicated save_pending_approval must leave exactly 1 batch"
    );

    // delete_account atomically removes account, drive roles, watch_account_id, and pool membership.
    let acc = GoogleAccount {
        id: "acc_tx_1".into(),
        name: "Acc1".into(),
        email: "sa@example.com".into(),
        auth_type: GoogleAuthType::ServiceAccount,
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
    };
    db.upsert_account(&acc).unwrap();
    db.upsert_account_drive_role(&AccountDriveRole {
        account_id: "acc_tx_1".into(),
        drive_id: "drv_tx".into(),
        role: "organizer".into(),
        can_read: true,
        can_upload: true,
        can_trash_move: true,
        error: String::new(),
        checked_at: Utc::now(),
    })
    .unwrap();
    let pool = AccountPool {
        id: "pool_tx_1".into(),
        name: "Pool1".into(),
        description: String::new(),
        account_ids: vec!["acc_tx_1".into(), "acc_other".into()],
        strategy: PoolScheduleStrategy::RoundRobin,
        max_concurrency: 4,
        cooldown_base_secs: 60,
        created_at: Utc::now(),
    };
    db.upsert_pool(&pool).unwrap();
    let mut drv = sample_drive("drv_tx", "TxDrive");
    drv.watch_account_id = "acc_tx_1".into();
    drv.pool_id = "pool_tx_1".into();
    db.upsert_drive(&drv).unwrap();

    db.delete_account("acc_tx_1").unwrap();
    assert!(db.get_account("acc_tx_1").unwrap().is_none());
    assert!(db.list_account_drive_roles().unwrap().is_empty());
    assert_eq!(
        db.get_drive("drv_tx").unwrap().unwrap().watch_account_id,
        ""
    );
    assert_eq!(
        db.get_pool("pool_tx_1").unwrap().unwrap().account_ids,
        vec!["acc_other".to_string()]
    );

    // delete_pool atomically removes pool and clears drive pool_id.
    db.delete_pool("pool_tx_1").unwrap();
    assert!(db.get_pool("pool_tx_1").unwrap().is_none());
    assert_eq!(db.get_drive("drv_tx").unwrap().unwrap().pool_id, "");
}

#[test]
fn test_upsert_account_drive_roles_batch_inserts_replaces_and_rolls_back() {
    let tmp = TempDir::new().unwrap();
    let db_handle = Database::open(&tmp.path().join("batch_roles.db")).unwrap();
    let db = db_handle.blocking();

    db.upsert_account_drive_roles_batch(&[]).unwrap();
    assert!(db.list_account_drive_roles().unwrap().is_empty());

    let now = Utc::now();
    let make_role = |acc_id: &str, drive_id: &str, role: &str, can_write: bool| AccountDriveRole {
        account_id: acc_id.into(),
        drive_id: drive_id.into(),
        role: role.into(),
        can_read: true,
        can_upload: can_write,
        can_trash_move: can_write,
        error: String::new(),
        checked_at: now,
    };

    let initial = vec![
        make_role("acc_1", "drv_1", "viewer", false),
        make_role("acc_2", "drv_1", "content_manager", true),
        make_role("acc_1", "drv_2", "manager", true),
    ];
    db.upsert_account_drive_roles_batch(&initial).unwrap();
    let loaded = db.list_account_drive_roles_for_drive("drv_1").unwrap();
    assert_eq!(loaded.len(), 2);
    assert_eq!(loaded["acc_1"].role, "viewer");
    assert!(!loaded["acc_1"].can_upload);
    assert_eq!(loaded["acc_2"].role, "content_manager");
    assert!(loaded["acc_2"].can_trash_move);

    let updates = vec![
        make_role("acc_1", "drv_1", "manager", true),
        make_role("acc_3", "drv_1", "contributor", true),
    ];
    db.upsert_account_drive_roles_batch(&updates).unwrap();
    let loaded_after = db.list_account_drive_roles_for_drive("drv_1").unwrap();
    assert_eq!(loaded_after.len(), 3);
    assert_eq!(loaded_after["acc_1"].role, "manager");
    assert!(loaded_after["acc_1"].can_upload);
    assert_eq!(loaded_after["acc_2"].role, "content_manager");
    assert_eq!(loaded_after["acc_3"].role, "contributor");
    assert_eq!(db.list_account_drive_roles().unwrap().len(), 4);

    {
        let conn = db_handle.lock_writer_raw();
        conn.execute_batch(
            "CREATE TRIGGER fail_role_bad BEFORE INSERT ON gd_account_drive_roles
             WHEN NEW.account_id = 'acc_bad'
             BEGIN
                 SELECT RAISE(ABORT, 'injected_role_fail');
             END;",
        )
        .unwrap();
    }
    let failing = vec![
        make_role("acc_4", "drv_1", "viewer", false),
        make_role("acc_bad", "drv_1", "viewer", false),
    ];
    let err = db
        .upsert_account_drive_roles_batch(&failing)
        .expect_err("trigger failure must roll back entire role batch");
    assert!(err.to_string().contains("injected_role_fail"));

    let after_rollback = db.list_account_drive_roles_for_drive("drv_1").unwrap();
    assert!(!after_rollback.contains_key("acc_4"));
    assert!(!after_rollback.contains_key("acc_bad"));
}

fn make_test_account(id: &str) -> GoogleAccount {
    GoogleAccount {
        id: id.into(),
        name: format!("Acc {}", id),
        email: format!("{}@example.com", id),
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
    }
}

#[test]
fn test_delete_account_clears_primary_binding_and_watch_columns() {
    let tmp = TempDir::new().unwrap();
    let db_handle = Database::open(&tmp.path().join("delete_account_watch.db")).unwrap();
    let db = db_handle.blocking();

    db.upsert_account(&make_test_account("acc_primary"))
        .unwrap();
    db.upsert_account(&make_test_account("acc_watch")).unwrap();

    let mut drv_primary = sample_drive("drv_primary", "PrimaryDrive");
    drv_primary.account_id = "acc_primary".into();
    drv_primary.watch_channel_id = "ch-primary".into();
    drv_primary.watch_resource_id = "res-primary".into();
    drv_primary.watch_expiration = Some(1_900_000_000_000);
    db.upsert_drive(&drv_primary).unwrap();

    let mut drv_split = sample_drive("drv_split", "SplitWatchDrive");
    drv_split.account_id = "acc_primary".into();
    drv_split.watch_account_id = "acc_watch".into();
    drv_split.watch_channel_id = "ch-split".into();
    drv_split.watch_resource_id = "res-split".into();
    drv_split.watch_expiration = Some(1_900_000_000_000);
    db.upsert_drive(&drv_split).unwrap();

    let cleared = db.delete_account("acc_primary").unwrap();
    assert_eq!(cleared.len(), 2);

    let primary_target = cleared
        .iter()
        .find(|t| t.drive_id == "drv_primary")
        .expect("primary drive watch must be returned");
    assert_eq!(primary_target.watch.account_id, "acc_primary");
    assert_eq!(primary_target.watch.channel_id, "ch-primary");
    assert_eq!(
        primary_target.account.as_ref().map(|a| a.id.as_str()),
        Some("acc_primary")
    );

    let split_target = cleared
        .iter()
        .find(|t| t.drive_id == "drv_split")
        .expect("split-watch drive must be returned");
    assert_eq!(split_target.watch.account_id, "acc_watch");
    assert_eq!(split_target.watch.channel_id, "ch-split");
    assert_eq!(
        split_target.account.as_ref().map(|a| a.id.as_str()),
        Some("acc_watch")
    );

    let loaded_primary = db.get_drive("drv_primary").unwrap().unwrap();
    assert_eq!(loaded_primary.account_id, "");
    assert_eq!(loaded_primary.watch_channel_id, "");
    assert_eq!(loaded_primary.watch_resource_id, "");
    assert_eq!(loaded_primary.watch_expiration, None);

    let loaded_split = db.get_drive("drv_split").unwrap().unwrap();
    assert_eq!(loaded_split.account_id, "");
    assert_eq!(loaded_split.watch_account_id, "acc_watch");
    assert_eq!(loaded_split.watch_channel_id, "");
    assert_eq!(loaded_split.watch_resource_id, "");
    assert_eq!(loaded_split.watch_expiration, None);
}

#[test]
fn test_cleanup_delete_accounts_tx_allow_bound_clears_primary_and_deduplicates_watches() {
    let tmp = TempDir::new().unwrap();
    let db_handle = Database::open(&tmp.path().join("cleanup_allow_bound.db")).unwrap();
    let db = db_handle.blocking();

    db.upsert_account(&make_test_account("acc_a")).unwrap();
    db.upsert_account(&make_test_account("acc_b")).unwrap();

    let mut drv = sample_drive("drv_both", "BothBoundDrive");
    drv.account_id = "acc_a".into();
    drv.watch_account_id = "acc_b".into();
    drv.watch_channel_id = "ch-both".into();
    drv.watch_resource_id = "res-both".into();
    drv.watch_expiration = Some(1_900_000_000_000);
    db.upsert_drive(&drv).unwrap();

    let targets: HashSet<String> = ["acc_a".to_string(), "acc_b".to_string()]
        .into_iter()
        .collect();
    let outcome = db
        .cleanup_delete_accounts_tx(&targets, true, false, "")
        .unwrap();
    assert_eq!(outcome.deleted_accounts.len(), 2);
    assert!(outcome.skipped_bound.is_empty());
    assert_eq!(
        outcome.cleared_watches.len(),
        1,
        "watch target must be deduplicated when both primary and watch accounts are deleted"
    );
    assert_eq!(outcome.cleared_watches[0].drive_id, "drv_both");
    assert_eq!(outcome.cleared_watches[0].watch.account_id, "acc_b");
    assert_eq!(
        outcome.cleared_watches[0]
            .account
            .as_ref()
            .map(|a| a.id.as_str()),
        Some("acc_b")
    );

    let loaded = db.get_drive("drv_both").unwrap().unwrap();
    assert_eq!(loaded.account_id, "");
    assert_eq!(loaded.watch_account_id, "");
    assert_eq!(loaded.watch_channel_id, "");
    assert_eq!(loaded.watch_resource_id, "");
    assert_eq!(loaded.watch_expiration, None);
}
