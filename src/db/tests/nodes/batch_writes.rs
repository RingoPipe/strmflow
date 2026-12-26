use super::{open_blocking_test_db, open_test_db};
use crate::db::test_helpers::*;
use crate::db::{CloudTransferDbBatch, IncrementalCommitSideEffects};

#[tokio::test]
async fn test_upsert_nodes_batch_and_update_resolve_paths_batch_atomicity() {
    let (_tmp, db) = open_test_db("batch_node_ops.db");
    let drive = sample_drive("drv_b", "BatchRoot");
    db.upsert_drive(&drive).await.unwrap();
    db.replace_drive_tree(&drive, &[]).await.unwrap();

    db.upsert_nodes_batch(&[]).await.unwrap();
    assert!(db
        .update_nodes_name_and_resolve_paths_batch(&[])
        .await
        .unwrap()
        .is_empty());
    assert!(db
        .update_nodes_parent_and_resolve_paths_batch(&[])
        .await
        .unwrap()
        .is_empty());

    let dir_a = sample_node("dir_a", "drv_b", "drv_b", "DirA", true);
    let dir_b = sample_node("dir_b", "drv_b", "drv_b", "DirB", true);
    let f1 = sample_node("f1", "drv_b", "dir_a", "old1.mkv", false);
    let f2 = sample_node("f2", "drv_b", "dir_a", "old2.mkv", false);
    let mut f_trashed = sample_node("f_tr", "drv_b", "dir_a", "tr.mkv", false);
    f_trashed.trashed = true;
    let f_orphan = sample_node("f_orp", "drv_b", "missing_dir", "orp.mkv", false);

    db.upsert_nodes_batch(&[dir_a, dir_b, f1, f2, f_trashed, f_orphan])
        .await
        .unwrap();

    let name_updates = vec![
        ("f1".to_string(), "new1.mkv".to_string()),
        ("f2".to_string(), "new2.mkv".to_string()),
        ("f_tr".to_string(), "tr_new.mkv".to_string()),
        ("f_orp".to_string(), "orp_new.mkv".to_string()),
        ("missing_node".to_string(), "x.mkv".to_string()),
    ];
    let renamed_paths = db
        .update_nodes_name_and_resolve_paths_batch(&name_updates)
        .await
        .unwrap();
    assert_eq!(
        renamed_paths.get("f1").and_then(|v| v.as_deref()),
        Some("/BatchRoot/DirA/new1.mkv")
    );
    assert_eq!(
        renamed_paths.get("f2").and_then(|v| v.as_deref()),
        Some("/BatchRoot/DirA/new2.mkv")
    );
    assert_eq!(renamed_paths.get("f_tr").and_then(|v| v.as_deref()), None);
    assert_eq!(renamed_paths.get("f_orp").and_then(|v| v.as_deref()), None);
    assert_eq!(
        renamed_paths.get("missing_node").and_then(|v| v.as_deref()),
        None
    );

    let parent_updates = vec![
        ("f1".to_string(), "dir_b".to_string()),
        ("f2".to_string(), "dir_b".to_string()),
    ];
    let moved_paths = db
        .update_nodes_parent_and_resolve_paths_batch(&parent_updates)
        .await
        .unwrap();
    assert_eq!(
        moved_paths.get("f1").and_then(|v| v.as_deref()),
        Some("/BatchRoot/DirB/new1.mkv")
    );
    assert_eq!(
        moved_paths.get("f2").and_then(|v| v.as_deref()),
        Some("/BatchRoot/DirB/new2.mkv")
    );
    assert_eq!(db.get_node("f1").await.unwrap().unwrap().parent_id, "dir_b");
    assert_eq!(db.get_node("f2").await.unwrap().unwrap().parent_id, "dir_b");

    {
        let conn = db.lock_writer_raw();
        conn.execute_batch(
            "CREATE TRIGGER fail_insert_bad BEFORE INSERT ON gd_nodes
             WHEN NEW.id = 'bad_insert'
             BEGIN
                 SELECT RAISE(ABORT, 'injected_upsert_fail');
             END;
             CREATE TRIGGER fail_update_bad BEFORE UPDATE ON gd_nodes
             WHEN NEW.id = 'f2' AND (NEW.name = 'boom' OR NEW.parent_id = 'boom_parent')
             BEGIN
                 SELECT RAISE(ABORT, 'injected_update_fail');
             END;",
        )
        .unwrap();
    }

    let bad_nodes = vec![
        sample_node("f_rollback", "drv_b", "dir_b", "rb.mkv", false),
        sample_node("bad_insert", "drv_b", "dir_b", "bad.mkv", false),
    ];
    let err = db
        .upsert_nodes_batch(&bad_nodes)
        .await
        .expect_err("trigger failure must roll back upsert_nodes_batch");
    assert!(err.to_string().contains("injected_upsert_fail"));
    assert!(db.get_node("f_rollback").await.unwrap().is_none());

    let bad_renames = vec![
        ("f1".to_string(), "should_rollback.mkv".to_string()),
        ("f2".to_string(), "boom".to_string()),
    ];
    let err = db
        .update_nodes_name_and_resolve_paths_batch(&bad_renames)
        .await
        .expect_err("trigger failure must roll back name batch");
    assert!(err.to_string().contains("injected_update_fail"));
    assert_eq!(db.get_node("f1").await.unwrap().unwrap().name, "new1.mkv");

    let bad_moves = vec![
        ("f1".to_string(), "dir_a".to_string()),
        ("f2".to_string(), "boom_parent".to_string()),
    ];
    let err = db
        .update_nodes_parent_and_resolve_paths_batch(&bad_moves)
        .await
        .expect_err("trigger failure must roll back parent batch");
    assert!(err.to_string().contains("injected_update_fail"));
    assert_eq!(db.get_node("f1").await.unwrap().unwrap().parent_id, "dir_b");
}

#[tokio::test]
async fn test_upsert_nodes_batch_preserves_rowid_and_skips_fts5_rewrites_on_unchanged_name() {
    let (_tmp, db) = open_test_db("batch_upsert_rowid.db");
    let drive = sample_drive("drv_rid", "RowidRoot");
    db.upsert_drive(&drive).await.unwrap();
    db.replace_drive_tree(&drive, &[]).await.unwrap();

    let mut node = sample_node("n1", "drv_rid", "drv_rid", "StableMovie.mkv", false);
    db.upsert_nodes_batch(std::slice::from_ref(&node))
        .await
        .unwrap();

    let rowid_before: i64 = {
        let conn = db.lock_writer_raw();
        let rid: i64 = conn
            .query_row("SELECT rowid FROM gd_nodes WHERE id = 'n1'", [], |r| {
                r.get(0)
            })
            .unwrap();
        conn.execute_batch(
            "CREATE TABLE test_batch_fts_counts (event TEXT PRIMARY KEY, cnt INTEGER NOT NULL);
             INSERT INTO test_batch_fts_counts VALUES ('ai', 0), ('ad', 0), ('au', 0);

             CREATE TRIGGER test_batch_count_ai AFTER INSERT ON gd_nodes BEGIN
                 UPDATE test_batch_fts_counts SET cnt = cnt + 1 WHERE event = 'ai';
             END;
             CREATE TRIGGER test_batch_count_ad AFTER DELETE ON gd_nodes BEGIN
                 UPDATE test_batch_fts_counts SET cnt = cnt + 1 WHERE event = 'ad';
             END;
             CREATE TRIGGER test_batch_count_au AFTER UPDATE OF name ON gd_nodes
             WHEN old.name != new.name BEGIN
                 UPDATE test_batch_fts_counts SET cnt = cnt + 1 WHERE event = 'au';
             END;",
        )
        .unwrap();
        rid
    };

    let read_counts = || -> (i64, i64, i64) {
        let conn = db.lock_writer_raw();
        let ai: i64 = conn
            .query_row(
                "SELECT cnt FROM test_batch_fts_counts WHERE event = 'ai'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        let ad: i64 = conn
            .query_row(
                "SELECT cnt FROM test_batch_fts_counts WHERE event = 'ad'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        let au: i64 = conn
            .query_row(
                "SELECT cnt FROM test_batch_fts_counts WHERE event = 'au'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        (ai, ad, au)
    };

    node.size = 8192;
    node.modified_time = 2_000;
    db.upsert_nodes_batch(std::slice::from_ref(&node))
        .await
        .unwrap();
    assert_eq!(read_counts(), (0, 0, 0));
    let rowid_after_metadata: i64 = {
        let conn = db.lock_writer_raw();
        conn.query_row("SELECT rowid FROM gd_nodes WHERE id = 'n1'", [], |r| {
            r.get(0)
        })
        .unwrap()
    };
    assert_eq!(rowid_before, rowid_after_metadata);

    node.name = "RenamedMovie.mkv".to_string();
    db.upsert_nodes_batch(std::slice::from_ref(&node))
        .await
        .unwrap();
    assert_eq!(read_counts(), (0, 0, 1));
    let rowid_after_rename: i64 = {
        let conn = db.lock_writer_raw();
        conn.query_row("SELECT rowid FROM gd_nodes WHERE id = 'n1'", [], |r| {
            r.get(0)
        })
        .unwrap()
    };
    assert_eq!(rowid_before, rowid_after_rename);
}

#[tokio::test]
async fn test_commit_cloud_transfer_batch_atomic_mutations_counts_and_paths() {
    let (_tmp, db) = open_test_db("cloud_transfer_batch.db");
    let src_drive = sample_drive("drv_src", "SrcRoot");
    let dst_drive = sample_drive("drv_dst", "DstRoot");
    db.upsert_drive(&src_drive).await.unwrap();
    db.upsert_drive(&dst_drive).await.unwrap();

    db.replace_drive_tree(
        &src_drive,
        &[
            sample_node("src_dir", "drv_src", "drv_src", "OldDir", true),
            sample_node("src_child", "drv_src", "src_dir", "child.mkv", false),
            sample_node("src_file", "drv_src", "drv_src", "single.mkv", false),
            sample_node("src_keep", "drv_src", "drv_src", "keep.mkv", false),
        ],
    )
    .await
    .unwrap();
    db.replace_drive_tree(
        &dst_drive,
        &[
            sample_node("dst_dir_a", "drv_dst", "drv_dst", "DirA", true),
            sample_node("dst_dir_b", "drv_dst", "drv_dst", "DirB", true),
            sample_node("dst_mv", "drv_dst", "dst_dir_a", "moved.mkv", false),
        ],
    )
    .await
    .unwrap();

    db.reset_query_stats();
    let batch = crate::db::CloudTransferDbBatch {
        upserts: vec![sample_node(
            "dst_copied",
            "drv_dst",
            "dst_dir_b",
            "copied.mkv",
            false,
        )],
        parent_updates: vec![("dst_mv".to_string(), "dst_dir_b".to_string())],
        deleted_dir_ids: vec!["src_dir".to_string()],
        deleted_file_ids: vec!["src_file".to_string()],
        refresh_drive_ids: vec!["drv_dst".to_string(), "drv_src".to_string()],
        resolve_path_ids: vec!["dst_copied".to_string(), "dst_mv".to_string()],
    };
    let resolved = db.commit_cloud_transfer_batch(batch).await.unwrap();
    let qstats = db.query_stats();

    assert_eq!(qstats.blocking_write_calls, 1);
    assert_eq!(qstats.commit_cloud_transfer_batch_calls, 1);
    assert_eq!(
        resolved.get("dst_copied").and_then(|v| v.as_deref()),
        Some("/DstRoot/DirB/copied.mkv")
    );
    assert_eq!(
        resolved.get("dst_mv").and_then(|v| v.as_deref()),
        Some("/DstRoot/DirB/moved.mkv")
    );

    assert!(db.get_node("src_dir").await.unwrap().is_none());
    assert!(db.get_node("src_child").await.unwrap().is_none());
    assert!(db.get_node("src_file").await.unwrap().is_none());
    assert!(db.get_node("src_keep").await.unwrap().is_some());
    assert_eq!(
        db.get_node("dst_mv").await.unwrap().unwrap().parent_id,
        "dst_dir_b"
    );
    assert!(db.get_node("dst_copied").await.unwrap().is_some());

    assert_eq!(
        db.get_drive("drv_src").await.unwrap().unwrap().total_nodes,
        1
    );
    assert_eq!(
        db.get_drive("drv_dst").await.unwrap().unwrap().total_nodes,
        4
    );
}

#[test]
fn test_node_crud_empty_batches_single_mutations_and_drive_stats() {
    let (_tmp, bdb) = open_blocking_test_db("node_crud_edges.db");
    let mut drive = sample_drive("drv_crud", "CrudDrive");
    drive.start_page_token = "tok-initial".to_string();
    bdb.upsert_drive(&drive).unwrap();

    // Empty batch inputs must short-circuit cleanly without error.
    bdb.upsert_nodes_batch(&[]).unwrap();
    assert!(bdb
        .update_nodes_name_and_resolve_paths_batch(&[])
        .unwrap()
        .is_empty());
    assert!(bdb
        .update_nodes_parent_and_resolve_paths_batch(&[])
        .unwrap()
        .is_empty());
    assert!(bdb
        .commit_cloud_transfer_batch(&CloudTransferDbBatch::default())
        .unwrap()
        .is_empty());

    // Seed root, folders, files, and a trashed node.
    let mut trashed = sample_node("file_t", "drv_crud", "drv_crud", "trashed.mkv", false);
    trashed.trashed = true;
    bdb.upsert_nodes_batch(&[
        sample_node("drv_crud", "drv_crud", "", "CrudDrive", true),
        sample_node("dir_b", "drv_crud", "drv_crud", "Beta", true),
        sample_node("dir_a", "drv_crud", "drv_crud", "Alpha", true),
        sample_node("file_z", "drv_crud", "drv_crud", "z.mkv", false),
        sample_node("file_a", "drv_crud", "drv_crud", "a.mkv", false),
        trashed,
    ])
    .unwrap();

    // list_children sorts directories first, then by name ASC, excluding trashed rows.
    let children = bdb.list_children("drv_crud", "drv_crud").unwrap();
    let names: Vec<&str> = children.iter().map(|n| n.name.as_str()).collect();
    assert_eq!(names, vec!["Alpha", "Beta", "a.mkv", "z.mkv"]);

    // refresh_drive_node_count excludes drive root and trashed rows.
    bdb.refresh_drive_node_count("drv_crud").unwrap();
    assert_eq!(bdb.get_drive("drv_crud").unwrap().unwrap().total_nodes, 4);

    // Single-node rename, reparent, and delete.
    bdb.update_node_name("file_z", "renamed.mkv").unwrap();
    bdb.update_node_parent("file_z", "dir_a").unwrap();
    assert_eq!(
        bdb.resolve_node_path("file_z").unwrap().as_deref(),
        Some("/CrudDrive/Alpha/renamed.mkv")
    );
    bdb.delete_single_node("file_a").unwrap();
    assert!(bdb.get_node("file_a").unwrap().is_none());

    // commit_incremental_batch with new_token = None updates total_nodes but preserves token.
    bdb.commit_incremental_batch(
        "drv_crud",
        &[],
        &[],
        &[],
        None,
        &IncrementalCommitSideEffects::default(),
    )
    .unwrap();
    let drv_after_inc = bdb.get_drive("drv_crud").unwrap().unwrap();
    assert_eq!(drv_after_inc.total_nodes, 3);
    assert_eq!(drv_after_inc.start_page_token, "tok-initial");

    // refresh_drive_stats_and_token updates token, total_nodes, and last_inc_sync_at.
    bdb.refresh_drive_stats_and_token("drv_crud", "tok-next")
        .unwrap();
    let drv_after_refresh = bdb.get_drive("drv_crud").unwrap().unwrap();
    assert_eq!(drv_after_refresh.start_page_token, "tok-next");
    assert_eq!(drv_after_refresh.total_nodes, 3);
    assert!(drv_after_refresh.last_inc_sync_at.is_some());
}

#[tokio::test]
async fn test_commit_cloud_transfer_batch_rolls_back_atomically_on_injected_failure() {
    let (_tmp, db) = open_test_db("cloud_transfer_rollback.db");
    let src_drive = sample_drive("drv_src_rb", "SrcRb");
    let dst_drive = sample_drive("drv_dst_rb", "DstRb");
    db.upsert_drive(&src_drive).await.unwrap();
    db.upsert_drive(&dst_drive).await.unwrap();

    db.replace_drive_tree(
        &src_drive,
        &[
            sample_node("src_dir_rb", "drv_src_rb", "drv_src_rb", "Dir", true),
            sample_node("src_file_rb", "drv_src_rb", "src_dir_rb", "a.mkv", false),
        ],
    )
    .await
    .unwrap();
    db.replace_drive_tree(
        &dst_drive,
        &[
            sample_node("dst_dir_a", "drv_dst_rb", "drv_dst_rb", "A", true),
            sample_node("dst_dir_b", "drv_dst_rb", "drv_dst_rb", "B", true),
            sample_node("dst_mv_rb", "drv_dst_rb", "dst_dir_a", "mv.mkv", false),
        ],
    )
    .await
    .unwrap();

    {
        let conn = db.lock_writer_raw();
        conn.execute_batch(
            "CREATE TRIGGER fail_transfer_delete BEFORE DELETE ON gd_nodes
             WHEN OLD.id = 'src_file_rb'
             BEGIN
                 SELECT RAISE(ABORT, 'injected_transfer_fail');
             END;",
        )
        .unwrap();
    }

    let batch = CloudTransferDbBatch {
        upserts: vec![sample_node(
            "dst_new_rb",
            "drv_dst_rb",
            "dst_dir_b",
            "new.mkv",
            false,
        )],
        parent_updates: vec![("dst_mv_rb".to_string(), "dst_dir_b".to_string())],
        deleted_dir_ids: vec!["src_dir_rb".to_string()],
        deleted_file_ids: vec![],
        refresh_drive_ids: vec!["drv_src_rb".to_string(), "drv_dst_rb".to_string()],
        resolve_path_ids: vec!["dst_new_rb".to_string()],
    };
    let err = db
        .commit_cloud_transfer_batch(batch)
        .await
        .expect_err("injected delete abort must roll back entire cloud transfer batch");
    assert!(err.to_string().contains("injected_transfer_fail"));

    // All mutations inside the failed batch must be rolled back.
    assert!(db.get_node("dst_new_rb").await.unwrap().is_none());
    assert_eq!(
        db.get_node("dst_mv_rb").await.unwrap().unwrap().parent_id,
        "dst_dir_a"
    );
    assert!(db.get_node("src_dir_rb").await.unwrap().is_some());
    assert!(db.get_node("src_file_rb").await.unwrap().is_some());
    assert_eq!(
        db.get_drive("drv_src_rb")
            .await
            .unwrap()
            .unwrap()
            .total_nodes,
        2
    );
    assert_eq!(
        db.get_drive("drv_dst_rb")
            .await
            .unwrap()
            .unwrap()
            .total_nodes,
        3
    );
}

#[test]
fn test_commit_incremental_batch_rolls_back_atomically_on_injected_failure() {
    let (_tmp, bdb) = open_blocking_test_db("incremental_rollback.db");
    let mut drive = sample_drive("drv_inc_rb", "IncRb");
    drive.start_page_token = "tok_before".to_string();
    bdb.upsert_drive(&drive).unwrap();
    bdb.replace_drive_tree(
        &drive,
        &[sample_node(
            "keep_existing",
            "drv_inc_rb",
            "drv_inc_rb",
            "keep.mkv",
            false,
        )],
    )
    .unwrap();

    {
        let conn = bdb.lock_writer();
        conn.execute_batch(
            "CREATE TRIGGER fail_inc_token BEFORE UPDATE ON gd_drives
             WHEN NEW.start_page_token = 'tok_abort'
             BEGIN
                 SELECT RAISE(ABORT, 'injected_inc_fail');
             END;",
        )
        .unwrap();
    }

    let err = bdb
        .commit_incremental_batch(
            "drv_inc_rb",
            &[sample_node(
                "inc_new",
                "drv_inc_rb",
                "drv_inc_rb",
                "new.mkv",
                false,
            )],
            &[],
            &["keep_existing".to_string()],
            Some("tok_abort"),
            &IncrementalCommitSideEffects::default(),
        )
        .expect_err("injected token update abort must roll back incremental batch");
    assert!(err.to_string().contains("injected_inc_fail"));

    assert!(bdb.get_node("inc_new").unwrap().is_none());
    assert!(bdb.get_node("keep_existing").unwrap().is_some());
    let drv = bdb.get_drive("drv_inc_rb").unwrap().unwrap();
    assert_eq!(drv.start_page_token, "tok_before");
    assert_eq!(drv.total_nodes, 1);
}

#[test]
fn test_upsert_nodes_batch_conflicting_duplicate_ids_and_unicode_special_names() {
    let (_tmp, bdb) = open_blocking_test_db("batch_dup_unicode.db");
    let drive = sample_drive("drv_uni", "媒體庫🎬");
    bdb.upsert_drive(&drive).unwrap();
    bdb.replace_drive_tree(&drive, &[]).unwrap();

    let mut first = sample_node("dup_id", "drv_uni", "drv_uni", "初版.mkv", false);
    first.size = 100;
    let mut second = sample_node(
        "dup_id",
        "drv_uni",
        "drv_uni",
        "最終版 'Director\"s Cut' 🎬.mkv",
        false,
    );
    second.size = 4096;

    let special_dir = sample_node("dir_sp", "drv_uni", "drv_uni", "日本語/한국어", true);
    let special_file = sample_node("file_sp", "drv_uni", "dir_sp", "Café naïve_100%.mkv", false);

    bdb.upsert_nodes_batch(&[first, special_dir, special_file, second])
        .unwrap();

    let persisted = bdb.get_node("dup_id").unwrap().expect("dup_id must exist");
    assert_eq!(persisted.name, "最終版 'Director\"s Cut' 🎬.mkv");
    assert_eq!(persisted.size, 4096);

    assert_eq!(
        bdb.resolve_node_path("file_sp").unwrap().as_deref(),
        Some("/媒體庫🎬/日本語\u{FF0F}한국어/Café naïve_100%.mkv")
    );
    assert_fts5_integrity(&bdb);
}

#[test]
fn test_commit_incremental_batch_with_side_effects_atomicity_and_rollback() {
    use crate::db::IncrementalDeleteEvent;
    use crate::models::{ApprovalBatchKind, PendingApprovalBatch};
    use chrono::Utc;

    let (_tmp, bdb) = open_blocking_test_db("incremental_side_effects.db");
    let mut drive = sample_drive("drv_inc_se", "IncSideEffects");
    drive.start_page_token = "tok_v1".to_string();
    bdb.upsert_drive(&drive).unwrap();
    bdb.replace_drive_tree(
        &drive,
        &[sample_node(
            "existing_node",
            "drv_inc_se",
            "drv_inc_se",
            "existing.mkv",
            false,
        )],
    )
    .unwrap();

    let approval = PendingApprovalBatch {
        id: "appr_inc_1".to_string(),
        kind: ApprovalBatchKind::DeleteCircuitBreaker,
        task_id: "task_se".to_string(),
        task_name: "Task SE".to_string(),
        created_at: Utc::now(),
        reason: "delete guard triggered".to_string(),
        delete_strm_paths: vec!["/strm/existing.strm".to_string()],
        ..Default::default()
    };
    let delete_event = IncrementalDeleteEvent {
        task_id: "task_se".to_string(),
        net_deletes: 3,
        recorded_at: 1_700_000_000,
        window_secs: 3600,
    };
    let side_effects = IncrementalCommitSideEffects {
        pending_approvals: std::slice::from_ref(&approval),
        delete_events: std::slice::from_ref(&delete_event),
    };

    // Inject failure on task_delete_events insert and verify nodes, token, and approval roll back.
    {
        let conn = bdb.lock_writer();
        conn.execute_batch(
            "CREATE TRIGGER fail_delete_event BEFORE INSERT ON task_delete_events
             WHEN NEW.task_id = 'task_se'
             BEGIN
                 SELECT RAISE(ABORT, 'injected_side_effect_abort');
             END;",
        )
        .unwrap();
    }
    let err = bdb
        .commit_incremental_batch(
            "drv_inc_se",
            &[sample_node(
                "new_node_rb",
                "drv_inc_se",
                "drv_inc_se",
                "new.mkv",
                false,
            )],
            &[],
            &["existing_node".to_string()],
            Some("tok_v2"),
            &side_effects,
        )
        .expect_err("side-effect trigger abort must roll back entire incremental commit");
    assert!(err.to_string().contains("injected_side_effect_abort"));

    assert!(bdb.get_node("new_node_rb").unwrap().is_none());
    assert!(bdb.get_node("existing_node").unwrap().is_some());
    assert!(bdb.get_pending_approval("appr_inc_1").unwrap().is_none());
    assert_eq!(
        bdb.get_drive("drv_inc_se")
            .unwrap()
            .unwrap()
            .start_page_token,
        "tok_v1"
    );

    // After removing the failure trigger, all mutations and side effects commit atomically.
    {
        let conn = bdb.lock_writer();
        conn.execute_batch("DROP TRIGGER fail_delete_event;")
            .unwrap();
    }
    bdb.commit_incremental_batch(
        "drv_inc_se",
        &[sample_node(
            "new_node_ok",
            "drv_inc_se",
            "drv_inc_se",
            "new_ok.mkv",
            false,
        )],
        &[],
        &["existing_node".to_string()],
        Some("tok_v2"),
        &side_effects,
    )
    .unwrap();

    assert!(bdb.get_node("new_node_ok").unwrap().is_some());
    assert!(bdb.get_node("existing_node").unwrap().is_none());
    assert!(bdb.get_pending_approval("appr_inc_1").unwrap().is_some());
    assert_eq!(
        bdb.get_drive("drv_inc_se")
            .unwrap()
            .unwrap()
            .start_page_token,
        "tok_v2"
    );
    let event_count: i64 = bdb
        .read_conn()
        .unwrap()
        .query_row(
            "SELECT COUNT(*) FROM task_delete_events WHERE task_id = 'task_se'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(event_count, 1);
    assert_fts5_integrity(&bdb);
}

#[test]
fn test_large_batch_upsert_atomic_visibility_under_concurrent_readers() {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Barrier};

    let (_tmp, bdb) = open_blocking_test_db("batch_atomic_visibility.db");
    let drive = sample_drive("drv_vis", "VisDrive");
    bdb.upsert_drive(&drive).unwrap();
    bdb.replace_drive_tree(&drive, &[]).unwrap();

    let batch_size = 600usize;
    let batch: Vec<_> = (0..batch_size)
        .map(|i| {
            sample_node(
                &format!("vis_{:04}", i),
                "drv_vis",
                "drv_vis",
                &format!("Episode_{:04}.mkv", i),
                false,
            )
        })
        .collect();

    let reader_threads = 4usize;
    let barrier = Arc::new(Barrier::new(reader_threads + 1));
    let done = Arc::new(AtomicBool::new(false));

    let mut handles = Vec::with_capacity(reader_threads);
    for _ in 0..reader_threads {
        let db_r = bdb.clone();
        let bar = Arc::clone(&barrier);
        let done_c = Arc::clone(&done);
        handles.push(std::thread::spawn(move || {
            bar.wait();
            while !done_c.load(Ordering::Acquire) {
                let count = db_r.browse_children("drv_vis", "drv_vis").unwrap().len();
                assert!(
                    count == 0 || count == batch_size,
                    "reader observed partial batch write: count={}",
                    count
                );
            }
        }));
    }

    barrier.wait();
    bdb.upsert_nodes_batch(&batch).unwrap();
    done.store(true, Ordering::Release);

    for h in handles {
        h.join().expect("reader thread must complete cleanly");
    }
    assert_eq!(
        bdb.browse_children("drv_vis", "drv_vis").unwrap().len(),
        batch_size
    );
    assert_fts5_integrity(&bdb);
}
