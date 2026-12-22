use super::open_test_db;
use crate::db::test_helpers::*;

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
