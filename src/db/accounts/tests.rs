use crate::db::test_helpers::*;
use crate::db::{Database, ServiceAccountImportItem};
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

#[test]
fn test_accounts_and_pools_queries_handle_corrupt_rows_and_batch_chunking() {
    let tmp = TempDir::new().unwrap();
    let db_handle = Database::open(&tmp.path().join("accounts_corrupt_chunk.db")).unwrap();
    let db = db_handle.blocking();

    for i in 0..505 {
        db.upsert_account(&make_test_account(&format!("acc_{:03}", i)))
            .unwrap();
    }
    // Insert a corrupt JSON account row and a corrupt JSON pool row directly.
    {
        let conn = db_handle.lock_writer_raw();
        conn.execute(
            "INSERT INTO gd_accounts (id, json) VALUES ('acc_corrupt', '{bad json')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO gd_account_pools (id, json) VALUES ('pool_corrupt', '{bad json')",
            [],
        )
        .unwrap();
    }

    let pool_ok = AccountPool {
        id: "pool_ok".into(),
        name: "ValidPool".into(),
        description: String::new(),
        account_ids: vec!["acc_000".into()],
        strategy: PoolScheduleStrategy::RoundRobin,
        max_concurrency: 2,
        cooldown_base_secs: 30,
        created_at: Utc::now(),
    };
    db.upsert_pool(&pool_ok).unwrap();

    // Corrupt rows are skipped in list_* and return None in get_*.
    assert_eq!(db.list_accounts().unwrap().len(), 505);
    assert!(db.get_account("acc_corrupt").unwrap().is_none());
    assert!(db.get_account("acc_missing").unwrap().is_none());

    let pools = db.list_pools().unwrap();
    assert_eq!(pools.len(), 1);
    assert_eq!(pools[0].id, "pool_ok");
    assert!(db.get_pool("pool_corrupt").unwrap().is_none());
    assert!(db.get_pool("pool_missing").unwrap().is_none());

    // Batch lookup exceeding 500 IDs chunks into 2 queries and skips corrupt rows.
    db_handle.reset_query_stats();
    let mut ids: Vec<String> = (0..505).map(|i| format!("acc_{:03}", i)).collect();
    ids.push("acc_corrupt".to_string());
    let loaded = db.get_accounts_by_ids(&ids).unwrap();
    assert_eq!(loaded.len(), 505);
    assert!(!loaded.contains_key("acc_corrupt"));
    assert_eq!(db_handle.query_stats().get_accounts_by_ids_calls, 2);

    // Deleting non-existent account or pool is a safe no-op.
    assert!(db.delete_account("acc_nonexistent").unwrap().is_empty());
    db.delete_pool("pool_nonexistent").unwrap();
}

#[test]
fn test_cleanup_delete_accounts_tx_skips_bound_and_scopes_dangling_pruning() {
    let tmp = TempDir::new().unwrap();
    let db_handle = Database::open(&tmp.path().join("cleanup_scoped.db")).unwrap();
    let db = db_handle.blocking();

    db.upsert_account(&make_test_account("acc_bound")).unwrap();
    db.upsert_account(&make_test_account("acc_free")).unwrap();
    db.upsert_account(&make_test_account("acc_keep")).unwrap();

    // Corrupt account rows in gd_accounts must not be treated as dangling in pools.
    {
        let conn = db_handle.lock_writer_raw();
        conn.execute(
            "INSERT INTO gd_accounts (id, json) VALUES ('acc_corrupt_keep', '{bad')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO gd_accounts (id, json) VALUES ('acc_corrupt_bound', '{bad')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO gd_account_pools (id, json) VALUES ('pool_corrupt', '{bad')",
            [],
        )
        .unwrap();
    }

    let mut drv1 = sample_drive("drv_1", "BoundDrive1");
    drv1.account_id = "acc_bound".into();
    db.upsert_drive(&drv1).unwrap();

    let mut drv2 = sample_drive("drv_2", "BoundDrive2");
    drv2.account_id = "acc_corrupt_bound".into();
    db.upsert_drive(&drv2).unwrap();

    let make_pool = |id: &str, members: Vec<&str>| AccountPool {
        id: id.into(),
        name: id.into(),
        description: String::new(),
        account_ids: members.into_iter().map(String::from).collect(),
        strategy: PoolScheduleStrategy::RoundRobin,
        max_concurrency: 2,
        cooldown_base_secs: 30,
        created_at: Utc::now(),
    };
    db.upsert_pool(&make_pool(
        "pool_a",
        vec!["acc_free", "acc_keep", "acc_corrupt_keep", "acc_ghost_a"],
    ))
    .unwrap();
    db.upsert_pool(&make_pool(
        "pool_b",
        vec!["acc_free", "acc_keep", "acc_ghost_b"],
    ))
    .unwrap();

    // Empty targets with prune_dangling=false returns zero changes.
    let empty_outcome = db
        .cleanup_delete_accounts_tx(&HashSet::new(), false, false, "")
        .unwrap();
    assert!(empty_outcome.deleted_accounts.is_empty());
    assert_eq!(empty_outcome.dangling_pruned, 0);
    assert!(empty_outcome.skipped_bound.is_empty());

    // Scoped cleanup with allow_bound=false skips bound accounts (including corrupt JSON fallback),
    // deletes unbound target from all pools, and prunes dangling only in target_pool_id.
    let targets: HashSet<String> = [
        "acc_bound",
        "acc_corrupt_bound",
        "acc_free",
        "acc_missing_target",
    ]
    .into_iter()
    .map(String::from)
    .collect();
    let outcome = db
        .cleanup_delete_accounts_tx(&targets, false, true, "pool_a")
        .unwrap();
    assert_eq!(outcome.deleted_accounts, vec!["acc_free".to_string()]);
    assert_eq!(outcome.dangling_pruned, 1);
    assert_eq!(outcome.skipped_bound.len(), 2);

    let corrupt_skipped = outcome
        .skipped_bound
        .iter()
        .find(|v| v["account_id"] == "acc_corrupt_bound")
        .expect("corrupt bound account must be reported as skipped");
    assert_eq!(corrupt_skipped["name"], "acc_corrupt_bound");

    // pool_a lost acc_free and acc_ghost_a, but preserved acc_corrupt_keep.
    assert_eq!(
        db.get_pool("pool_a").unwrap().unwrap().account_ids,
        vec!["acc_keep".to_string(), "acc_corrupt_keep".to_string()]
    );
    // pool_b lost acc_free, but kept acc_ghost_b because pruning was scoped to pool_a.
    assert_eq!(
        db.get_pool("pool_b").unwrap().unwrap().account_ids,
        vec!["acc_keep".to_string(), "acc_ghost_b".to_string()]
    );

    // Unscoped prune_dangling=true clears remaining dangling IDs from all pools.
    let prune_all = db
        .cleanup_delete_accounts_tx(&HashSet::new(), false, true, "")
        .unwrap();
    assert_eq!(prune_all.dangling_pruned, 1);
    assert_eq!(
        db.get_pool("pool_b").unwrap().unwrap().account_ids,
        vec!["acc_keep".to_string()]
    );
}

#[test]
fn test_import_service_accounts_tx_create_update_pool_attachment_and_rollback() {
    let tmp = TempDir::new().unwrap();
    let db_handle = Database::open(&tmp.path().join("import_sa.db")).unwrap();
    let db = db_handle.blocking();

    // Seed an OAuth account with the same email and a corrupt row to verify matching ignores both.
    let mut oauth_same_email = make_test_account("oauth_1");
    oauth_same_email.email = "worker1@sa.example.com".into();
    db.upsert_account(&oauth_same_email).unwrap();
    {
        let conn = db_handle.lock_writer_raw();
        conn.execute(
            "INSERT INTO gd_accounts (id, json) VALUES ('acc_corrupt', '{bad')",
            [],
        )
        .unwrap();
    }

    // Empty import with new_pool_name creates neither accounts nor a pool.
    let (created0, updated0, ids0, pool0) = db
        .import_service_accounts_tx(&[], "", "ShouldNotCreate")
        .unwrap();
    assert_eq!((created0, updated0), (0, 0));
    assert!(ids0.is_empty());
    assert!(pool0.is_none());
    assert!(db.list_pools().unwrap().is_empty());

    let make_item =
        |email: &str, label: &str, key: &str, qps: Option<f64>| super::ServiceAccountImportItem {
            email: email.into(),
            default_label: label.into(),
            client_id: format!("cid-{}", label),
            sa_private_key: key.into(),
            sa_project_id: "proj-1".into(),
            sa_token_uri: "https://oauth2.googleapis.com/token".into(),
            qps_limit: qps,
            read_only_lock: true,
        };

    // Initial import creates new SAs and auto-creates a pool.
    let (created1, updated1, ids1, new_pool_id) = db
        .import_service_accounts_tx(
            &[
                make_item("worker1@sa.example.com", "SA-1", "key-v1", Some(5.0)),
                make_item("worker2@sa.example.com", "SA-2", "key-v1", None),
            ],
            "",
            "AutoPool",
        )
        .unwrap();
    assert_eq!((created1, updated1), (2, 0));
    assert_eq!(ids1.len(), 2);
    let pool_id = new_pool_id.expect("new pool must be created");
    let pool = db.get_pool(&pool_id).unwrap().unwrap();
    assert_eq!(pool.name, "AutoPool");
    assert_eq!(pool.account_ids, ids1);

    let sa1_before = db.get_account(&ids1[0]).unwrap().unwrap();
    assert_ne!(sa1_before.id, "oauth_1");
    assert_eq!(sa1_before.name, "SA-1");

    // Re-importing with different ASCII case updates existing SA in-place and deduplicates pool membership.
    let (created2, updated2, ids2, attached_existing) = db
        .import_service_accounts_tx(
            &[
                make_item(
                    "WORKER1@SA.EXAMPLE.COM",
                    "IgnoredLabel",
                    "key-v2",
                    Some(9.5),
                ),
                make_item("worker3@sa.example.com", "SA-3", "key-v1", None),
            ],
            &pool_id,
            "",
        )
        .unwrap();
    assert_eq!((created2, updated2), (1, 1));
    assert_eq!(ids2[0], sa1_before.id);
    assert_eq!(attached_existing.as_deref(), Some(pool_id.as_str()));

    let sa1_after = db.get_account(&sa1_before.id).unwrap().unwrap();
    assert_eq!(sa1_after.name, "SA-1");
    assert_eq!(sa1_after.created_at, sa1_before.created_at);
    assert_eq!(sa1_after.sa_private_key, "key-v2");
    assert_eq!(sa1_after.qps_limit, Some(9.5));

    let pool_after = db.get_pool(&pool_id).unwrap().unwrap();
    assert_eq!(pool_after.account_ids.len(), 3);
    assert!(pool_after.account_ids.contains(&ids2[1]));

    // Importing with a missing pool_id persists accounts and returns attached_pool_id = None.
    let (created3, updated3, ids3, attached_missing) = db
        .import_service_accounts_tx(
            &[make_item("worker4@sa.example.com", "SA-4", "key-v1", None)],
            "pool_does_not_exist",
            "",
        )
        .unwrap();
    assert_eq!((created3, updated3), (1, 0));
    assert!(attached_missing.is_none());
    assert!(db.get_account(&ids3[0]).unwrap().is_some());

    // Inject trigger error on pool insert and verify transaction rolls back newly inserted SA too.
    {
        let conn = db_handle.lock_writer_raw();
        conn.execute_batch(
            "CREATE TRIGGER fail_pool_insert BEFORE INSERT ON gd_account_pools
             BEGIN
                 SELECT RAISE(ABORT, 'injected_pool_fail');
             END;",
        )
        .unwrap();
    }
    let count_before = db.list_accounts().unwrap().len();
    let err = db
        .import_service_accounts_tx(
            &[make_item(
                "rollback@sa.example.com",
                "SA-RB",
                "key-rb",
                None,
            )],
            "",
            "FailingPool",
        )
        .expect_err("pool insert failure must roll back entire import");
    assert!(err.to_string().contains("injected_pool_fail"));
    assert_eq!(db.list_accounts().unwrap().len(), count_before);
}

#[test]
fn test_cleanup_remove_from_pool_tx_and_roles_edge_cases() {
    let tmp = TempDir::new().unwrap();
    let db_handle = Database::open(&tmp.path().join("pool_membership_roles.db")).unwrap();
    let db = db_handle.blocking();

    assert!(db
        .cleanup_remove_from_pool_tx("missing_pool", &HashSet::new(), true)
        .unwrap()
        .is_none());

    db.upsert_account(&make_test_account("acc_1")).unwrap();
    db.upsert_account(&make_test_account("acc_2")).unwrap();
    {
        let conn = db_handle.lock_writer_raw();
        conn.execute(
            "INSERT INTO gd_accounts (id, json) VALUES ('acc_corrupt', '{bad')",
            [],
        )
        .unwrap();
    }

    let pool = AccountPool {
        id: "pool_m".into(),
        name: "MembershipPool".into(),
        description: String::new(),
        account_ids: vec![
            "acc_1".into(),
            "acc_2".into(),
            "acc_corrupt".into(),
            "acc_dangling".into(),
        ],
        strategy: PoolScheduleStrategy::LeastInflight,
        max_concurrency: 0,
        cooldown_base_secs: 15,
        created_at: Utc::now(),
    };
    db.upsert_pool(&pool).unwrap();

    // Remove acc_1 without pruning dangling keeps acc_dangling and acc_corrupt.
    let target_one: HashSet<String> = ["acc_1".to_string()].into_iter().collect();
    assert_eq!(
        db.cleanup_remove_from_pool_tx("pool_m", &target_one, false)
            .unwrap(),
        Some((1, 0))
    );
    assert_eq!(
        db.get_pool("pool_m").unwrap().unwrap().account_ids,
        vec![
            "acc_2".to_string(),
            "acc_corrupt".to_string(),
            "acc_dangling".to_string(),
        ]
    );

    // Prune dangling removes acc_dangling while keeping valid and corrupt-JSON gd_accounts rows.
    assert_eq!(
        db.cleanup_remove_from_pool_tx("pool_m", &HashSet::new(), true)
            .unwrap(),
        Some((0, 1))
    );
    assert_eq!(
        db.get_pool("pool_m").unwrap().unwrap().account_ids,
        vec!["acc_2".to_string(), "acc_corrupt".to_string()]
    );

    // Roles: single upsert + replace, ordering, unknown drive empty map, corrupt checked_at fallback.
    let role_a = AccountDriveRole {
        account_id: "acc_b".into(),
        drive_id: "drv_2".into(),
        role: "reader".into(),
        can_read: true,
        can_upload: false,
        can_trash_move: false,
        error: String::new(),
        checked_at: Utc::now(),
    };
    db.upsert_account_drive_role(&role_a).unwrap();
    db.upsert_account_drive_role(&AccountDriveRole {
        account_id: "acc_a".into(),
        drive_id: "drv_1".into(),
        role: "writer".into(),
        can_read: true,
        can_upload: true,
        can_trash_move: false,
        error: String::new(),
        checked_at: Utc::now(),
    })
    .unwrap();
    db.upsert_account_drive_role(&AccountDriveRole {
        role: "organizer".into(),
        can_upload: true,
        ..role_a
    })
    .unwrap();

    // Corrupt checked_at must still deserialize via fallback to Utc::now().
    {
        let conn = db_handle.lock_writer_raw();
        conn.execute(
            "UPDATE gd_account_drive_roles SET checked_at = 'not-a-timestamp' WHERE account_id = 'acc_b'",
            [],
        )
        .unwrap();
    }

    let all_roles = db.list_account_drive_roles().unwrap();
    assert_eq!(all_roles.len(), 2);
    assert_eq!(all_roles[0].drive_id, "drv_1");
    assert_eq!(all_roles[1].drive_id, "drv_2");
    assert_eq!(all_roles[1].role, "organizer");
    assert!(all_roles[1].can_upload);
    assert!(db
        .list_account_drive_roles_for_drive("drv_unknown")
        .unwrap()
        .is_empty());
}

#[test]
fn test_delete_account_watch_cache_resource_only_and_corrupt_pool_rows() {
    let tmp = TempDir::new().unwrap();
    let db_handle = Database::open(&tmp.path().join("delete_watch_edges.db")).unwrap();
    let db = db_handle.blocking();

    db.upsert_account(&make_test_account("acc_shared")).unwrap();
    {
        let conn = db_handle.lock_writer_raw();
        conn.execute(
            "INSERT INTO gd_account_pools (id, json) VALUES ('pool_bad', '{broken')",
            [],
        )
        .unwrap();
    }

    // Two drives share the same watch account (exercises account_cache) and one uses resource_id only.
    let mut d1 = sample_drive("drv_1", "Drive1");
    d1.account_id = "acc_shared".into();
    d1.watch_channel_id = "ch_1".into();
    db.upsert_drive(&d1).unwrap();

    let mut d2 = sample_drive("drv_2", "Drive2");
    d2.account_id = "acc_shared".into();
    d2.watch_resource_id = "res_only_2".into();
    db.upsert_drive(&d2).unwrap();

    // Third drive references a missing dedicated watch_account_id -> account: None.
    let mut d3 = sample_drive("drv_3", "Drive3");
    d3.account_id = "acc_shared".into();
    d3.watch_account_id = "acc_missing_watch".into();
    d3.watch_channel_id = "ch_3".into();
    db.upsert_drive(&d3).unwrap();

    let cleared = db.delete_account("acc_shared").unwrap();
    assert_eq!(cleared.len(), 3);
    let t1 = cleared.iter().find(|t| t.drive_id == "drv_1").unwrap();
    assert_eq!(
        t1.account.as_ref().map(|a| a.id.as_str()),
        Some("acc_shared")
    );
    let t2 = cleared.iter().find(|t| t.drive_id == "drv_2").unwrap();
    assert_eq!(t2.watch.resource_id, "res_only_2");
    assert_eq!(
        t2.account.as_ref().map(|a| a.id.as_str()),
        Some("acc_shared")
    );
    let t3 = cleared.iter().find(|t| t.drive_id == "drv_3").unwrap();
    assert_eq!(t3.watch.account_id, "acc_missing_watch");
    assert!(t3.account.is_none());
}

#[tokio::test]
async fn test_accounts_async_api_round_trip() {
    let tmp = TempDir::new().unwrap();
    let db = Database::open(&tmp.path().join("accounts_async.db")).unwrap();

    let acc1 = make_test_account("acc_async_1");
    let acc2 = make_test_account("acc_async_2");
    db.upsert_account(&acc1).await.unwrap();
    db.upsert_account(&acc2).await.unwrap();

    assert_eq!(db.list_accounts().await.unwrap().len(), 2);
    assert_eq!(
        db.get_account("acc_async_1").await.unwrap().unwrap().id,
        "acc_async_1"
    );
    let batch = db
        .get_accounts_by_ids(&["acc_async_1".into(), "acc_async_2".into()])
        .await
        .unwrap();
    assert_eq!(batch.len(), 2);

    let pool = AccountPool {
        id: "pool_async".into(),
        name: "AsyncPool".into(),
        description: String::new(),
        account_ids: vec!["acc_async_1".into(), "acc_async_2".into()],
        strategy: PoolScheduleStrategy::RoundRobin,
        max_concurrency: 2,
        cooldown_base_secs: 30,
        created_at: Utc::now(),
    };
    db.upsert_pool(&pool).await.unwrap();
    assert_eq!(db.list_pools().await.unwrap().len(), 1);
    assert_eq!(
        db.get_pool("pool_async").await.unwrap().unwrap().name,
        "AsyncPool"
    );

    let role = AccountDriveRole {
        account_id: "acc_async_1".into(),
        drive_id: "drv_async".into(),
        role: "viewer".into(),
        can_read: true,
        can_upload: false,
        can_trash_move: false,
        error: String::new(),
        checked_at: Utc::now(),
    };
    db.upsert_account_drive_role(&role).await.unwrap();
    db.upsert_account_drive_roles_batch(&[]).await.unwrap();
    db.upsert_account_drive_roles_batch(&[AccountDriveRole {
        account_id: "acc_async_2".into(),
        ..role
    }])
    .await
    .unwrap();
    assert_eq!(db.list_account_drive_roles().await.unwrap().len(), 2);
    assert_eq!(
        db.list_account_drive_roles_for_drive("drv_async")
            .await
            .unwrap()
            .len(),
        2
    );

    let cleanup = db
        .cleanup_delete_accounts_tx(
            &["acc_async_2".to_string()].into_iter().collect(),
            true,
            false,
            "",
        )
        .await
        .unwrap();
    assert_eq!(cleanup.deleted_accounts, vec!["acc_async_2".to_string()]);

    db.delete_account("acc_async_1").await.unwrap();
    assert!(db.list_accounts().await.unwrap().is_empty());

    db.delete_pool("pool_async").await.unwrap();
    assert!(db.list_pools().await.unwrap().is_empty());
}

#[test]
fn test_service_account_import_debug_redacts_private_key() {
    let item = ServiceAccountImportItem {
        email: "sa@example.iam.gserviceaccount.com".into(),
        default_label: "SA".into(),
        client_id: "cid-1".into(),
        sa_private_key: "-----BEGIN PRIVATE KEY-----\nSUPER_SECRET_KEY".into(),
        sa_project_id: "proj-1".into(),
        sa_token_uri: "https://oauth2.googleapis.com/token".into(),
        qps_limit: Some(5.0),
        read_only_lock: false,
    };
    let rendered = format!("{:?}", item);
    assert!(!rendered.contains("SUPER_SECRET_KEY"));
    assert!(rendered.contains("[REDACTED]"));
    assert!(rendered.contains("sa@example.iam.gserviceaccount.com"));
}

#[test]
fn test_import_service_accounts_deduplicates_batch_emails_and_fails_on_corrupt_pool() {
    let tmp = TempDir::new().unwrap();
    let db_handle = Database::open(&tmp.path().join("sa_batch_dedup.db")).unwrap();
    let db = db_handle.blocking();

    let items = vec![
        ServiceAccountImportItem {
            email: "DupSA@example.com".into(),
            default_label: "First".into(),
            client_id: "cid-1".into(),
            sa_private_key: "key-1".into(),
            sa_project_id: "proj-1".into(),
            sa_token_uri: "https://oauth2.googleapis.com/token".into(),
            qps_limit: None,
            read_only_lock: false,
        },
        ServiceAccountImportItem {
            email: "dupsa@example.com".into(),
            default_label: "Second".into(),
            client_id: "cid-2".into(),
            sa_private_key: "key-2".into(),
            sa_project_id: "proj-2".into(),
            sa_token_uri: "https://oauth2.googleapis.com/token".into(),
            qps_limit: Some(3.0),
            read_only_lock: true,
        },
    ];

    let (created, updated, added_ids, new_pool_id) = db
        .import_service_accounts_tx(&items, "", "DedupPool")
        .unwrap();
    assert_eq!(created, 1);
    assert_eq!(updated, 1);
    assert_eq!(added_ids.len(), 1);
    let pool = db.get_pool(&new_pool_id.unwrap()).unwrap().unwrap();
    assert_eq!(pool.account_ids, added_ids);
    let accounts = db.list_accounts().unwrap();
    assert_eq!(accounts.len(), 1);
    assert_eq!(accounts[0].sa_private_key, "key-2");
    assert!(accounts[0].read_only_lock);

    // Corrupted target pool JSON must fail closed and roll back imported accounts.
    {
        let conn = db_handle.lock_writer_raw();
        conn.execute(
            "INSERT INTO gd_account_pools (id, json) VALUES ('pool_corrupt', '{bad-json')",
            [],
        )
        .unwrap();
    }
    let fresh_item = ServiceAccountImportItem {
        email: "fresh@example.com".into(),
        default_label: "Fresh".into(),
        client_id: "cid-3".into(),
        sa_private_key: "key-3".into(),
        sa_project_id: "proj-3".into(),
        sa_token_uri: "https://oauth2.googleapis.com/token".into(),
        qps_limit: None,
        read_only_lock: false,
    };
    assert!(db
        .import_service_accounts_tx(&[fresh_item], "pool_corrupt", "")
        .is_err());
    assert_eq!(
        db.list_accounts().unwrap().len(),
        1,
        "failed import into corrupt pool must roll back account insert"
    );
    assert!(db
        .cleanup_remove_from_pool_tx("pool_corrupt", &HashSet::new(), true)
        .is_err());
}

#[test]
fn test_cleanup_delete_accounts_deterministic_order_and_existing_pool_import_dedup() {
    let tmp = TempDir::new().unwrap();
    let db_handle = Database::open(&tmp.path().join("acc_det_order.db")).unwrap();
    let db = db_handle.blocking();

    for id in ["acc_c", "acc_a", "acc_b"] {
        db.upsert_account(&make_test_account(id)).unwrap();
    }
    let targets: HashSet<String> = ["acc_c", "acc_a", "acc_b"]
        .into_iter()
        .map(String::from)
        .collect();
    let outcome = db
        .cleanup_delete_accounts_tx(&targets, true, false, "")
        .unwrap();
    assert_eq!(
        outcome.deleted_accounts,
        vec![
            "acc_a".to_string(),
            "acc_b".to_string(),
            "acc_c".to_string()
        ]
    );

    // Importing into an existing pool with overlapping members keeps pool.account_ids unique.
    let pool = AccountPool {
        id: "pool_existing".into(),
        name: "ExistingPool".into(),
        description: String::new(),
        account_ids: Vec::new(),
        strategy: PoolScheduleStrategy::LeastInflight,
        max_concurrency: 0,
        cooldown_base_secs: 15,
        created_at: Utc::now(),
    };
    db.upsert_pool(&pool).unwrap();

    let item_one = ServiceAccountImportItem {
        email: "one@sa.example.com".into(),
        default_label: "One".into(),
        client_id: "cid-1".into(),
        sa_private_key: "key-1".into(),
        sa_project_id: "proj-1".into(),
        sa_token_uri: "https://oauth2.googleapis.com/token".into(),
        qps_limit: None,
        read_only_lock: false,
    };
    let item_two = ServiceAccountImportItem {
        email: "two@sa.example.com".into(),
        default_label: "Two".into(),
        client_id: "cid-2".into(),
        sa_private_key: "key-2".into(),
        sa_project_id: "proj-2".into(),
        sa_token_uri: "https://oauth2.googleapis.com/token".into(),
        qps_limit: None,
        read_only_lock: false,
    };

    let (_, _, first_ids, attached) = db
        .import_service_accounts_tx(std::slice::from_ref(&item_one), "pool_existing", "")
        .unwrap();
    assert_eq!(attached.as_deref(), Some("pool_existing"));
    let (_, _, second_ids, attached2) = db
        .import_service_accounts_tx(&[item_one, item_two], "pool_existing", "")
        .unwrap();
    assert_eq!(attached2.as_deref(), Some("pool_existing"));
    assert_eq!(first_ids.len(), 1);
    assert_eq!(second_ids.len(), 2);

    let updated_pool = db.get_pool("pool_existing").unwrap().unwrap();
    assert_eq!(updated_pool.account_ids.len(), 2);
    assert_eq!(updated_pool.account_ids, second_ids);
}
