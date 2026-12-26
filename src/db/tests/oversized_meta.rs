use crate::db::Database;
use crate::models::{ApprovalBatchKind, PendingApprovalBatch, PendingOversizedMetaItem, SyncTask};
use chrono::Utc;
use tempfile::TempDir;

fn make_oversized_item(key: &str, rel_path: &str, file_size: i64) -> PendingOversizedMetaItem {
    PendingOversizedMetaItem {
        item_key: key.to_string(),
        drive_id: "drv_db_test".to_string(),
        file_id: key.to_string(),
        rel_path: rel_path.to_string(),
        full_cloud_path: format!("/MediaDrive/{}", rel_path),
        dst_path: format!("/strm/{}", rel_path),
        local_mount_root: String::new(),
        use_local_mount: false,
        file_size,
        limit_mb: 100,
    }
}

fn make_oversized_batch(
    id: &str,
    task_id: &str,
    items: Vec<PendingOversizedMetaItem>,
) -> PendingApprovalBatch {
    PendingApprovalBatch {
        id: id.to_string(),
        kind: ApprovalBatchKind::OversizedMeta,
        task_id: task_id.to_string(),
        task_name: format!("Task {}", task_id),
        created_at: Utc::now(),
        reason: "initial oversized batch".to_string(),
        breaker_meta: None,
        delete_strm_paths: Vec::new(),
        delete_folder_paths: Vec::new(),
        delete_meta_paths: Vec::new(),
        oversized_meta_items: items,
        media_migration_items: Vec::new(),
    }
}

fn make_minimal_task(id: &str) -> SyncTask {
    let mut task: SyncTask = serde_json::from_str(&format!(
        r#"{{"id":"{}","name":"Task {}","drive_id":"drv_db_test","strm_output_dir":"/strm"}}"#,
        id, id
    ))
    .expect("minimal SyncTask JSON should deserialize with defaults");
    task.oversized_meta_approval_enabled = true;
    task
}

#[test]
fn test_save_pending_approval_oversized_meta_merges_sorts_and_truncates_to_200() {
    let tmp = TempDir::new().unwrap();
    let db = Database::open(&tmp.path().join("oversized_merge.db"))
        .unwrap()
        .blocking();

    let mut batch_one_items = Vec::with_capacity(120);
    batch_one_items.push(make_oversized_item("dup_key", "dup/old.mka", 500));
    batch_one_items.push(make_oversized_item("tie_b", "tie/b.mka", 500_000_000));
    for i in 0..118 {
        let size = 100_000 + (i as i64) * 1000;
        batch_one_items.push(make_oversized_item(
            &format!("first_{:03}", i),
            &format!("first/item_{:03}.mka", i),
            size,
        ));
    }

    let batch_one = make_oversized_batch("batch_a_1", "task_a", batch_one_items);
    db.save_pending_approval(&batch_one).unwrap();

    // Unrelated task and DeleteCircuitBreaker batch must remain untouched by merging.
    let other_task_batch = make_oversized_batch(
        "batch_b_1",
        "task_b",
        vec![make_oversized_item("other_item", "other.mka", 150_000_000)],
    );
    db.save_pending_approval(&other_task_batch).unwrap();

    let delete_batch = PendingApprovalBatch {
        id: "batch_a_del".to_string(),
        kind: ApprovalBatchKind::DeleteCircuitBreaker,
        task_id: "task_a".to_string(),
        task_name: "Task task_a".to_string(),
        created_at: Utc::now(),
        reason: "delete guard".to_string(),
        breaker_meta: None,
        delete_strm_paths: vec!["/strm/a.strm".to_string()],
        delete_folder_paths: Vec::new(),
        delete_meta_paths: Vec::new(),
        oversized_meta_items: Vec::new(),
        media_migration_items: Vec::new(),
    };
    db.save_pending_approval(&delete_batch).unwrap();

    let mut batch_two_items = Vec::with_capacity(120);
    batch_two_items.push(make_oversized_item("dup_key", "dup/new.mka", 999_999_999));
    batch_two_items.push(make_oversized_item("tie_a", "tie/a.mka", 500_000_000));
    for i in 0..118 {
        let size = 300_000 + (i as i64) * 1000;
        batch_two_items.push(make_oversized_item(
            &format!("second_{:03}", i),
            &format!("second/item_{:03}.mka", i),
            size,
        ));
    }
    let batch_two = make_oversized_batch("batch_a_2", "task_a", batch_two_items);
    db.save_pending_approval(&batch_two).unwrap();

    assert!(
        db.get_pending_approval("batch_a_1").unwrap().is_none(),
        "merged previous OversizedMeta batch row must be removed"
    );
    assert!(db.get_pending_approval("batch_b_1").unwrap().is_some());
    assert!(db.get_pending_approval("batch_a_del").unwrap().is_some());

    let merged = db
        .get_pending_approval("batch_a_2")
        .unwrap()
        .expect("merged OversizedMeta batch must exist");
    assert_eq!(merged.oversized_meta_items.len(), 200);
    assert_eq!(merged.oversized_meta_items[0].item_key, "dup_key");
    assert_eq!(merged.oversized_meta_items[0].file_size, 999_999_999);
    assert_eq!(merged.oversized_meta_items[0].rel_path, "dup/new.mka");
    assert_eq!(merged.oversized_meta_items[1].item_key, "tie_a");
    assert_eq!(merged.oversized_meta_items[2].item_key, "tie_b");

    // Verify descending file_size order with ascending rel_path tie-break.
    for pair in merged.oversized_meta_items.windows(2) {
        let ord = pair[1]
            .file_size
            .cmp(&pair[0].file_size)
            .then_with(|| pair[0].rel_path.cmp(&pair[1].rel_path));
        assert!(
            ord != std::cmp::Ordering::Greater,
            "items out of order: {:?} before {:?}",
            pair[0].rel_path,
            pair[1].rel_path
        );
    }

    // Smallest 39 items from batch_one (100_000..=138_000) must be truncated away.
    assert!(
        !merged
            .oversized_meta_items
            .iter()
            .any(|i| i.item_key == "first_000"),
        "smallest item should be dropped by 200-item truncation"
    );
    assert!(merged.reason.contains("200"));
}

#[test]
fn test_delete_task_cleans_ignored_oversized_meta_and_pending_approvals() {
    let tmp = TempDir::new().unwrap();
    let db = Database::open(&tmp.path().join("delete_task_oversized.db"))
        .unwrap()
        .blocking();

    let task_del = make_minimal_task("task_del");
    let task_keep = make_minimal_task("task_keep");
    db.upsert_task(&task_del).unwrap();
    db.upsert_task(&task_keep).unwrap();

    db.record_ignored_oversized_meta(
        &task_del.id,
        &[
            ("del_a.mka".to_string(), 150 * 1024 * 1024),
            ("del_b.mka".to_string(), 220 * 1024 * 1024),
        ],
    )
    .unwrap();
    db.record_ignored_oversized_meta(
        &task_keep.id,
        &[("keep_a.mka".to_string(), 180 * 1024 * 1024)],
    )
    .unwrap();

    db.save_pending_approval(&make_oversized_batch(
        "batch_del",
        &task_del.id,
        vec![make_oversized_item(
            "del_c.mka",
            "del_c.mka",
            190 * 1024 * 1024,
        )],
    ))
    .unwrap();
    db.save_pending_approval(&make_oversized_batch(
        "batch_keep",
        &task_keep.id,
        vec![make_oversized_item(
            "keep_b.mka",
            "keep_b.mka",
            210 * 1024 * 1024,
        )],
    ))
    .unwrap();

    db.delete_task(&task_del.id).unwrap();

    assert!(db.get_task(&task_del.id).unwrap().is_none());
    assert!(
        db.list_ignored_oversized_meta(&task_del.id)
            .unwrap()
            .is_empty(),
        "delete_task must remove ignored_oversized_meta rows for the deleted task"
    );
    assert!(
        db.get_pending_approval("batch_del").unwrap().is_none(),
        "delete_task must remove pending_approvals for the deleted task"
    );

    assert!(db.get_task(&task_keep.id).unwrap().is_some());
    assert_eq!(
        db.list_ignored_oversized_meta(&task_keep.id)
            .unwrap()
            .get("keep_a.mka"),
        Some(&(180 * 1024 * 1024))
    );
    assert!(db.get_pending_approval("batch_keep").unwrap().is_some());
}

#[test]
fn test_save_pending_approval_oversized_meta_tolerates_corrupt_sibling_row() {
    let (_tmp, db) = super::open_blocking_test_db("oversized_corrupt_sibling.db");

    {
        let conn = db.lock_writer();
        conn.execute(
            "INSERT INTO pending_approvals (id, json) VALUES (?1, ?2)",
            rusqlite::params!["appr_corrupt_sibling", "{corrupt-approval-payload"],
        )
        .unwrap();
    }

    let first = make_oversized_batch(
        "batch_ok_1",
        "task_merge",
        vec![make_oversized_item("k1", "a/first.mka", 150_000_000)],
    );
    db.save_pending_approval(&first).unwrap();

    let second = make_oversized_batch(
        "batch_ok_2",
        "task_merge",
        vec![make_oversized_item("k2", "b/second.mka", 250_000_000)],
    );
    db.save_pending_approval(&second).unwrap();

    // Corrupt sibling row must remain untouched while valid OversizedMeta batches merge cleanly.
    let corrupt_count: i64 = db
        .read_conn()
        .unwrap()
        .query_row(
            "SELECT COUNT(*) FROM pending_approvals WHERE id = 'appr_corrupt_sibling'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(corrupt_count, 1);
    assert!(db.get_pending_approval("batch_ok_1").unwrap().is_none());

    let merged = db
        .get_pending_approval("batch_ok_2")
        .unwrap()
        .expect("merged oversized batch must exist");
    assert_eq!(merged.oversized_meta_items.len(), 2);
    assert_eq!(merged.oversized_meta_items[0].item_key, "k2");
    assert_eq!(merged.oversized_meta_items[1].item_key, "k1");
}
