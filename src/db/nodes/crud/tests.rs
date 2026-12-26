use super::*;
use crate::db::Database;
use crate::models::{ApprovalBatchKind, CloudNode, DriveRecord, PendingApprovalBatch};
use chrono::Utc;
use tempfile::TempDir;

fn sample_drive(drive_id: &str, token: &str) -> DriveRecord {
    DriveRecord {
        drive_id: drive_id.into(),
        account_id: "acc-atomic".into(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        drive_name: "AtomicDrive".into(),
        remark: String::new(),
        is_team_drive: true,
        start_page_token: token.into(),
        last_full_sync_at: None,
        last_inc_sync_at: None,
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        total_nodes: 0,
        provider_type: Default::default(),
        provider_config_json: "{}".to_string(),
    }
}

fn sample_node(id: &str, drive_id: &str, parent_id: &str, name: &str) -> CloudNode {
    CloudNode {
        id: id.into(),
        drive_id: drive_id.into(),
        parent_id: parent_id.into(),
        name: name.into(),
        mime_type: "video/x-matroska".into(),
        is_dir: false,
        size: 1024,
        md5_checksum: "md5".into(),
        modified_time: 100,
        shortcut_target_id: String::new(),
        shortcut_target_mime: String::new(),
        trashed: false,
    }
}

fn sample_approval(id: &str, task_id: &str) -> PendingApprovalBatch {
    PendingApprovalBatch {
        id: id.into(),
        kind: ApprovalBatchKind::DeleteCircuitBreaker,
        task_id: task_id.into(),
        task_name: "AtomicTask".into(),
        created_at: Utc::now(),
        reason: "delete guard triggered".into(),
        breaker_meta: None,
        delete_strm_paths: vec!["/tmp/a.strm".into()],
        delete_folder_paths: Vec::new(),
        delete_meta_paths: Vec::new(),
        oversized_meta_items: Vec::new(),
        media_migration_items: Vec::new(),
    }
}

#[test]
fn test_commit_incremental_batch_rolls_back_all_tables_atomically_on_error() {
    let tmp = TempDir::new().unwrap();
    let db = Database::open(&tmp.path().join("atomic_rollback.db"))
        .unwrap()
        .blocking();
    let drive = sample_drive("drv_atomic", "tok_1");
    db.upsert_drive(&drive).unwrap();
    db.upsert_node(&sample_node(
        "f_existing",
        "drv_atomic",
        "drv_atomic",
        "Old.mkv",
    ))
    .unwrap();

    // Inject a failure on the final statement in the transaction (`task_delete_events`).
    {
        let conn = db.lock_writer();
        conn.execute_batch(
            "CREATE TRIGGER fail_task_delete_events_insert
             BEFORE INSERT ON task_delete_events
             BEGIN
                 SELECT RAISE(ABORT, 'injected delete ledger failure');
             END;",
        )
        .unwrap();
    }

    let upserts = [sample_node("f_new", "drv_atomic", "drv_atomic", "New.mkv")];
    let deleted_files = vec!["f_existing".to_string()];
    let approvals = [sample_approval("appr_rollback", "task_atomic")];
    let now_ts = Utc::now().timestamp();
    let delete_events = [IncrementalDeleteEvent {
        task_id: "task_atomic".into(),
        net_deletes: 3,
        recorded_at: now_ts,
        window_secs: 3600,
    }];
    let side_effects = IncrementalCommitSideEffects {
        pending_approvals: &approvals,
        delete_events: &delete_events,
    };

    let err = db
        .commit_incremental_batch(
            "drv_atomic",
            &upserts,
            &[],
            &deleted_files,
            Some("tok_2"),
            &side_effects,
        )
        .expect_err("injected trigger failure must abort transaction");
    assert!(err.to_string().contains("injected delete ledger failure"));

    // All four tables must be completely unchanged after rollback.
    assert_eq!(
        db.get_drive("drv_atomic")
            .unwrap()
            .unwrap()
            .start_page_token,
        "tok_1",
        "start_page_token must roll back"
    );
    assert!(
        db.get_node("f_new").unwrap().is_none(),
        "gd_nodes upsert must roll back"
    );
    assert!(
        db.get_node("f_existing").unwrap().is_some(),
        "gd_nodes delete must roll back"
    );
    assert!(
        db.list_pending_approvals().unwrap().is_empty(),
        "pending_approvals insert must roll back"
    );
    assert_eq!(
        db.sum_recent_task_deletes_at("task_atomic", now_ts, 3600)
            .unwrap(),
        0,
        "task_delete_events insert must roll back"
    );

    // Dropping the fault trigger allows all four tables to commit together atomically.
    {
        let conn = db.lock_writer();
        conn.execute_batch("DROP TRIGGER fail_task_delete_events_insert;")
            .unwrap();
    }
    db.commit_incremental_batch(
        "drv_atomic",
        &upserts,
        &[],
        &deleted_files,
        Some("tok_2"),
        &side_effects,
    )
    .unwrap();

    assert_eq!(
        db.get_drive("drv_atomic")
            .unwrap()
            .unwrap()
            .start_page_token,
        "tok_2"
    );
    assert!(db.get_node("f_new").unwrap().is_some());
    assert!(db.get_node("f_existing").unwrap().is_none());
    assert_eq!(db.list_pending_approvals().unwrap().len(), 1);
    assert_eq!(
        db.sum_recent_task_deletes_at("task_atomic", now_ts, 3600)
            .unwrap(),
        3
    );
}

#[test]
fn test_delete_node_subtree_and_incremental_batch_skip_empty_and_duplicate_ids() {
    let tmp = TempDir::new().unwrap();
    let db = Database::open(&tmp.path().join("crud_dedup.db"))
        .unwrap()
        .blocking();
    let drive = sample_drive("drv_dedup", "tok_1");
    db.upsert_drive(&drive).unwrap();
    db.upsert_node(&sample_node("f1", "drv_dedup", "drv_dedup", "one.mkv"))
        .unwrap();
    db.upsert_node(&sample_node("f2", "drv_dedup", "drv_dedup", "two.mkv"))
        .unwrap();

    assert_eq!(db.delete_node_subtree("").unwrap(), 0);
    assert!(db.get_node("f1").unwrap().is_some());

    db.commit_incremental_batch(
        "drv_dedup",
        &[],
        &[String::new(), "missing_dir".into(), "missing_dir".into()],
        &[String::new(), "f1".into(), "f1".into()],
        Some("tok_2"),
        &IncrementalCommitSideEffects::default(),
    )
    .unwrap();
    assert!(db.get_node("f1").unwrap().is_none());
    assert!(db.get_node("f2").unwrap().is_some());
}
