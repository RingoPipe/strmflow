use chrono::Utc;
use strmflow::db::Database;
use strmflow::metrics::install_prometheus_recorder;
use strmflow::models::{ApprovalBatchKind, PendingApprovalBatch, PendingOversizedMetaItem};

#[tokio::test]
async fn test_pending_approval_gauges_split_by_kind_and_legacy_rows() {
    let handle = install_prometheus_recorder().expect("install prometheus recorder");
    let tmp = tempfile::TempDir::new().unwrap();
    let db_path = tmp.path().join("approval_gauges.db");

    {
        let db = Database::open(&db_path).unwrap();
        let initial = handle.render();
        assert!(initial.contains("strmflow_pending_approval_batches 0"));
        assert!(initial.contains("strmflow_pending_oversized_meta_batches 0"));

        let oversized_batch = PendingApprovalBatch {
            id: "batch-oversized-1".into(),
            kind: ApprovalBatchKind::OversizedMeta,
            task_id: "task-1".into(),
            task_name: "Task 1".into(),
            created_at: Utc::now(),
            reason: "oversized".into(),
            breaker_meta: None,
            delete_strm_paths: Vec::new(),
            delete_folder_paths: Vec::new(),
            delete_meta_paths: Vec::new(),
            oversized_meta_items: vec![PendingOversizedMetaItem {
                item_key: "big.nfo".into(),
                drive_id: "drv-1".into(),
                file_id: "file-1".into(),
                rel_path: "Movie/big.nfo".into(),
                full_cloud_path: "/Movie/big.nfo".into(),
                dst_path: "/tmp/Movie/big.nfo".into(),
                local_mount_root: String::new(),
                use_local_mount: false,
                file_size: 12 * 1024 * 1024,
                limit_mb: 10,
            }],
            media_migration_items: Vec::new(),
        };
        db.save_pending_approval(&oversized_batch).await.unwrap();

        let after_oversized = handle.render();
        assert!(after_oversized.contains("strmflow_pending_approval_batches 0"));
        assert!(after_oversized.contains("strmflow_pending_oversized_meta_batches 1"));
        assert_eq!(db.get_overview_counts().await.unwrap().pending_approvals, 1);

        let delete_batch = PendingApprovalBatch {
            id: "batch-delete-1".into(),
            kind: ApprovalBatchKind::DeleteCircuitBreaker,
            task_id: "task-1".into(),
            task_name: "Task 1".into(),
            created_at: Utc::now(),
            reason: "delete stop".into(),
            breaker_meta: None,
            delete_strm_paths: vec!["/tmp/a.strm".into()],
            delete_folder_paths: Vec::new(),
            delete_meta_paths: Vec::new(),
            oversized_meta_items: Vec::new(),
            media_migration_items: Vec::new(),
        };
        db.save_pending_approval(&delete_batch).await.unwrap();

        let after_delete = handle.render();
        assert!(after_delete.contains("strmflow_pending_approval_batches 1"));
        assert!(after_delete.contains("strmflow_pending_oversized_meta_batches 1"));
        assert_eq!(db.get_overview_counts().await.unwrap().pending_approvals, 2);
    }

    // Insert a legacy approval row without a `kind` field directly into SQLite before reopening.
    {
        let raw_conn = rusqlite::Connection::open(&db_path).unwrap();
        let legacy_json = serde_json::json!({
            "id": "batch-legacy-1",
            "task_id": "task-legacy",
            "task_name": "Legacy Task",
            "created_at": Utc::now().to_rfc3339(),
            "reason": "legacy delete stop",
            "delete_strm_paths": ["/tmp/legacy.strm"]
        })
        .to_string();
        raw_conn
            .execute(
                "INSERT INTO pending_approvals (id, json) VALUES (?1, ?2)",
                rusqlite::params!["batch-legacy-1", legacy_json],
            )
            .unwrap();
    }

    // Reopening the database must initialize both gauges accurately from persisted rows.
    let reopened = Database::open(&db_path).unwrap();
    let after_reopen = handle.render();
    assert!(after_reopen.contains("strmflow_pending_approval_batches 2"));
    assert!(after_reopen.contains("strmflow_pending_oversized_meta_batches 1"));

    assert_eq!(
        reopened
            .get_overview_counts()
            .await
            .unwrap()
            .pending_approvals,
        3
    );

    assert!(reopened
        .take_pending_approval("batch-oversized-1")
        .await
        .unwrap()
        .is_some());
    let after_take_oversized = handle.render();
    assert!(after_take_oversized.contains("strmflow_pending_approval_batches 2"));
    assert!(after_take_oversized.contains("strmflow_pending_oversized_meta_batches 0"));

    assert!(reopened
        .take_pending_approval("batch-delete-1")
        .await
        .unwrap()
        .is_some());
    assert!(reopened
        .take_pending_approval("batch-legacy-1")
        .await
        .unwrap()
        .is_some());
    let after_take_all = handle.render();
    assert!(after_take_all.contains("strmflow_pending_approval_batches 0"));
    assert!(after_take_all.contains("strmflow_pending_oversized_meta_batches 0"));
}
