use super::{open_blocking_test_db, open_test_db};
use crate::db::test_helpers::*;
use crate::db::*;
use rusqlite::params;

#[tokio::test]
async fn test_record_self_uploads_and_upsert_nodes_atomic_batch() {
    let (_tmp, db) = open_test_db("batch_upload.db");
    let drive = sample_drive("drv_up", "UploadDrive");
    db.upsert_drive(&drive).await.unwrap();

    let n1 = CloudNode {
        md5_checksum: "md5_1".to_string(),
        ..sample_node("meta_1", "drv_up", "drv_up", "a.nfo", false)
    };
    let n2 = CloudNode {
        md5_checksum: "md5_2".to_string(),
        ..sample_node("meta_2", "drv_up", "drv_up", "b.nfo", false)
    };
    let nodes = vec![n1.clone(), n2.clone()];

    db.run_blocking_write(move |bdb| bdb.record_self_uploads_and_upsert_nodes(&nodes))
        .await
        .unwrap();

    let (got1, got2, self1, self2) = db
        .run_blocking(|bdb| {
            Ok((
                bdb.get_node("meta_1")?,
                bdb.get_node("meta_2")?,
                bdb.is_self_upload("meta_1", "md5_1")?,
                bdb.is_self_upload("meta_2", "md5_2")?,
            ))
        })
        .await
        .unwrap();
    assert!(got1.is_some());
    assert!(got2.is_some());
    assert!(self1);
    assert!(self2);

    // Inject a SQLite trigger failure on the 2nd node in a batch and verify full rollback.
    {
        let conn = db.lock_writer_raw();
        conn.execute_batch(
            "CREATE TRIGGER fail_meta_bad BEFORE INSERT ON gd_nodes
             WHEN NEW.id = 'meta_bad'
             BEGIN
                 SELECT RAISE(ABORT, 'injected_node_fail');
             END;",
        )
        .unwrap();
    }
    let n3 = CloudNode {
        md5_checksum: "md5_3".to_string(),
        ..sample_node("meta_3", "drv_up", "drv_up", "c.nfo", false)
    };
    let n_bad = CloudNode {
        md5_checksum: "md5_bad".to_string(),
        ..sample_node("meta_bad", "drv_up", "drv_up", "bad.nfo", false)
    };
    let failing_batch = vec![n3, n_bad];
    let err = db
        .run_blocking_write(move |bdb| bdb.record_self_uploads_and_upsert_nodes(&failing_batch))
        .await
        .expect_err("trigger failure must abort batch transaction");
    assert!(err.to_string().contains("injected_node_fail"));

    let (got3, self3) = db
        .run_blocking(|bdb| {
            Ok((
                bdb.get_node("meta_3")?,
                bdb.is_self_upload("meta_3", "md5_3")?,
            ))
        })
        .await
        .unwrap();
    assert!(
        got3.is_none(),
        "rolled-back node must not persist in gd_nodes"
    );
    assert!(!self3, "rolled-back self_upload must not persist");
}

#[test]
fn test_batched_self_uploads_and_nodes_with_paths_over_500_chunking() {
    let (_tmp, bdb) = open_blocking_test_db("batch_lookup.db");

    // Empty input handling
    assert!(bdb.get_self_upload_md5s_batch(&[]).unwrap().is_empty());
    assert!(bdb.get_nodes_with_paths_batch(&[]).unwrap().is_empty());

    let drive = sample_drive("drv_batch", "BatchDrive");
    bdb.upsert_drive(&drive).unwrap();

    let mut nodes = vec![
        sample_node("dir_movies", "drv_batch", "drv_batch", "Movies", true),
        sample_node("dir_sub", "drv_batch", "dir_movies", "2026", true),
    ];
    // Insert 620 alive files (> 500 chunk boundary) + 1 trashed file + 1 orphan file
    let mut query_ids: Vec<String> = Vec::new();
    for i in 0..620usize {
        let id = format!("file_{:04}", i);
        let mut n = sample_node(
            &id,
            "drv_batch",
            "dir_sub",
            &format!("ep_{:04}.mkv", i),
            false,
        );
        n.md5_checksum = format!("md5_{:04}", i);
        nodes.push(n);
        query_ids.push(id.clone());
        if i % 2 == 0 {
            bdb.record_self_upload(&id, &format!("md5_{:04}", i))
                .unwrap();
        }
    }
    let mut trashed_node = sample_node("file_trashed", "drv_batch", "dir_sub", "old.mkv", false);
    trashed_node.trashed = true;
    nodes.push(trashed_node);
    nodes.push(sample_node(
        "file_orphan",
        "drv_batch",
        "missing_parent",
        "orphan.mkv",
        false,
    ));
    bdb.replace_drive_tree(&drive, &nodes).unwrap();

    // Include duplicates, root, trashed, orphan, and non-existent IDs
    query_ids.push("file_0000".into());
    query_ids.push("file_0619".into());
    query_ids.push("drv_batch".into());
    query_ids.push("file_trashed".into());
    query_ids.push("file_orphan".into());
    query_ids.push("does_not_exist".into());
    let id_refs: Vec<&str> = query_ids.iter().map(|s| s.as_str()).collect();

    // Batched self_uploads parity
    let stored_md5s = bdb.get_self_upload_md5s_batch(&id_refs).unwrap();
    assert_eq!(stored_md5s.len(), 310);
    assert!(BlockingReadDb::is_self_upload_match(
        &stored_md5s,
        "file_0000",
        "md5_0000"
    ));
    assert!(BlockingReadDb::is_self_upload_match(
        &stored_md5s,
        "file_0000",
        ""
    ));
    assert!(!BlockingReadDb::is_self_upload_match(
        &stored_md5s,
        "file_0000",
        "wrong_md5"
    ));
    assert!(!BlockingReadDb::is_self_upload_match(
        &stored_md5s,
        "file_0001",
        "md5_0001"
    ));
    assert!(BlockingReadDb::is_self_upload_match(
        &stored_md5s,
        "file_0618",
        "md5_0618"
    ));

    // Batched get_nodes_with_paths parity
    let snapshots = bdb.get_nodes_with_paths_batch(&id_refs).unwrap();
    assert_eq!(snapshots.len(), 623); // 620 alive + root + trashed + orphan
    assert!(!snapshots.contains_key("does_not_exist"));

    let (n0, p0) = snapshots.get("file_0000").unwrap();
    assert_eq!(n0.name, "ep_0000.mkv");
    assert_eq!(p0.as_deref(), Some("/BatchDrive/Movies/2026/ep_0000.mkv"));

    let (n619, p619) = snapshots.get("file_0619").unwrap();
    assert_eq!(n619.name, "ep_0619.mkv");
    assert_eq!(p619.as_deref(), Some("/BatchDrive/Movies/2026/ep_0619.mkv"));

    let (_, proot) = snapshots.get("drv_batch").unwrap();
    assert_eq!(proot.as_deref(), Some("/BatchDrive"));

    let (nt, pt) = snapshots.get("file_trashed").unwrap();
    assert!(nt.trashed);
    assert!(pt.is_none(), "trashed node must resolve to None path");

    let (no, po) = snapshots.get("file_orphan").unwrap();
    assert_eq!(no.parent_id, "missing_parent");
    assert!(po.is_none(), "orphan node must resolve to None path");
}

#[test]
fn test_prune_expired_self_uploads_cutoff_and_index_plan() {
    let (_tmp, db) = open_blocking_test_db("prune_self_uploads.db");

    let now = chrono::Utc::now().timestamp();
    let expired_ts = now - DEFAULT_SELF_UPLOAD_TTL_SECS - 120;
    let boundary_kept_ts = now - DEFAULT_SELF_UPLOAD_TTL_SECS + 120;

    {
        let conn = db.inner.writer.lock();
        conn.execute(
            "INSERT INTO self_uploads (file_id, md5_checksum, uploaded_at) VALUES (?1, ?2, ?3)",
            params!["old_upload", "md5_old", expired_ts],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO self_uploads (file_id, md5_checksum, uploaded_at) VALUES (?1, ?2, ?3)",
            params!["recent_upload", "md5_recent", boundary_kept_ts],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO self_uploads (file_id, md5_checksum, uploaded_at) VALUES (?1, ?2, ?3)",
            params!["fresh_upload", "md5_fresh", now],
        )
        .unwrap();

        let plan: String = conn
            .query_row(
                "EXPLAIN QUERY PLAN DELETE FROM self_uploads WHERE uploaded_at < ?1",
                params![now - DEFAULT_SELF_UPLOAD_TTL_SECS],
                |r| r.get::<_, String>(3),
            )
            .unwrap();
        assert!(
            plan.contains("idx_self_uploads_uploaded_at"),
            "self_uploads TTL prune must use idx_self_uploads_uploaded_at; plan was: {}",
            plan
        );
    }

    let pruned = db
        .prune_expired_self_uploads(DEFAULT_SELF_UPLOAD_TTL_SECS)
        .unwrap();
    assert_eq!(pruned, 1);
    assert!(!db.is_self_upload("old_upload", "md5_old").unwrap());
    assert!(db.is_self_upload("recent_upload", "md5_recent").unwrap());
    assert!(db.is_self_upload("fresh_upload", "md5_fresh").unwrap());
}
