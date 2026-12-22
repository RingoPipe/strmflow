use crate::db::nodes::AncestorRow;
use crate::db::test_helpers::*;
use crate::db::READER_POOL_SIZE;
use crate::db::*;
use rusqlite::params;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use tempfile::TempDir;

#[test]
fn test_list_subtree_files_with_rel_path_sanitizes_traversal_segments() {
    let tmp = TempDir::new().unwrap();
    let db = Database::open(&tmp.path().join("subtree_sanitize.db"))
        .unwrap()
        .blocking();
    let drive = sample_drive("drv_sec", "SecDrive");
    db.upsert_drive(&drive).unwrap();

    let nodes = vec![
        CloudNode {
            id: "node-bs".into(),
            drive_id: "drv_sec".into(),
            parent_id: "drv_sec".into(),
            name: r"..\canary_escape_bs.mkv".into(),
            mime_type: "video/x-matroska".into(),
            is_dir: false,
            size: 1024,
            md5_checksum: String::new(),
            modified_time: 1,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
            trashed: false,
        },
        CloudNode {
            id: "dir-dd".into(),
            drive_id: "drv_sec".into(),
            parent_id: "drv_sec".into(),
            name: "..".into(),
            mime_type: "application/vnd.google-apps.folder".into(),
            is_dir: true,
            size: 0,
            md5_checksum: String::new(),
            modified_time: 1,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
            trashed: false,
        },
        CloudNode {
            id: "node-dd".into(),
            drive_id: "drv_sec".into(),
            parent_id: "dir-dd".into(),
            name: "canary_escape_dd.mkv".into(),
            mime_type: "video/x-matroska".into(),
            is_dir: false,
            size: 1024,
            md5_checksum: String::new(),
            modified_time: 1,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
            trashed: false,
        },
        CloudNode {
            id: "dir-dot".into(),
            drive_id: "drv_sec".into(),
            parent_id: "drv_sec".into(),
            name: ".".into(),
            mime_type: "application/vnd.google-apps.folder".into(),
            is_dir: true,
            size: 0,
            md5_checksum: String::new(),
            modified_time: 1,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
            trashed: false,
        },
        CloudNode {
            id: "node-dot".into(),
            drive_id: "drv_sec".into(),
            parent_id: "dir-dot".into(),
            name: "dot_child.mkv".into(),
            mime_type: "video/x-matroska".into(),
            is_dir: false,
            size: 1024,
            md5_checksum: String::new(),
            modified_time: 1,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
            trashed: false,
        },
    ];
    db.replace_drive_tree(&drive, &nodes).unwrap();

    let sub = db
        .list_subtree_files_with_rel_path("drv_sec", "drv_sec")
        .unwrap();
    let find_rel = |id: &str| {
        sub.iter()
            .find(|(n, _)| n.id == id)
            .map(|(_, rel)| rel.clone())
            .unwrap()
    };
    assert_eq!(find_rel("node-bs"), "..\u{FF3C}canary_escape_bs.mkv");
    assert_eq!(find_rel("node-dd"), "\u{FF0E}\u{FF0E}/canary_escape_dd.mkv");
    assert_eq!(find_rel("node-dot"), "\u{FF0E}/dot_child.mkv");
}

#[test]
fn test_batch_path_resolver_caches_shared_ancestors_under_single_lock() {
    let tmp = TempDir::new().unwrap();
    let db = Database::open(&tmp.path().join("ancestor_cache.db"))
        .unwrap()
        .blocking();
    let drive = sample_drive("drv1", "MediaRoot");
    db.upsert_drive(&drive).unwrap();

    let mut nodes = vec![
        sample_node("d_lib", "drv1", "drv1", "Library", true),
        sample_node("d_show", "drv1", "d_lib", "MyShow", true),
        sample_node("d_s1", "drv1", "d_show", "Season 1", true),
        sample_node("d_s2", "drv1", "d_show", "Season 2", true),
    ];
    for i in 0..20 {
        nodes.push(sample_node(
            &format!("s1_ep_{:02}", i),
            "drv1",
            "d_s1",
            &format!("Episode {:02}.mkv", i),
            false,
        ));
    }
    for i in 0..10 {
        nodes.push(sample_node(
            &format!("s2_ep_{:02}", i),
            "drv1",
            "d_s2",
            &format!("Episode {:02}.mkv", i + 20),
            false,
        ));
    }
    db.replace_drive_tree(&drive, &nodes).unwrap();

    // Verify each shared ancestor is queried at most once across 30 matched siblings.
    let matched: Vec<CloudNode> = nodes.iter().filter(|n| !n.is_dir).cloned().collect();
    let mut fetch_counts: HashMap<String, usize> = HashMap::new();
    {
        let conn = db.read_conn().unwrap();
        let mut stmt = conn
            .prepare_cached(
                "SELECT id, drive_id, parent_id, name, trashed FROM gd_nodes WHERE id = ?1",
            )
            .unwrap();
        let mut cache: HashMap<String, Option<String>> = HashMap::new();
        let mut fetch_node = |id: &str| -> Result<Option<AncestorRow>> {
            *fetch_counts.entry(id.to_string()).or_insert(0) += 1;
            stmt.query_row(params![id], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, i64>(4)? != 0,
                ))
            })
            .optional()
            .map_err(Into::into)
        };

        let mut resolved = Vec::new();
        for n in &matched {
            resolved.push(
                BlockingReadDb::resolve_matched_node_path_cached(n, &mut cache, &mut fetch_node)
                    .unwrap(),
            );
        }
        assert_eq!(resolved.len(), 30);
        assert_eq!(
            resolved[0],
            "/MediaRoot/Library/MyShow/Season 1/Episode 00.mkv"
        );
        assert_eq!(
            resolved[20],
            "/MediaRoot/Library/MyShow/Season 2/Episode 20.mkv"
        );
    }

    // Every shared ancestor directory must be fetched at most once.
    for ancestor_id in ["d_s1", "d_s2", "d_show", "d_lib", "drv1"] {
        assert_eq!(
            fetch_counts.get(ancestor_id).copied().unwrap_or(0),
            1,
            "ancestor {} should be fetched exactly once",
            ancestor_id
        );
    }
    // Matched leaf files themselves must not be re-fetched from SQLite at all.
    assert_eq!(fetch_counts.len(), 5);

    // Verify search_drive_nodes holds at most ONE reader connection from the pool:
    // hold READER_POOL_SIZE - 1 connections so only 1 remains; nested acquire would deadlock.
    let _held_readers: Vec<_> = (0..(READER_POOL_SIZE - 1))
        .map(|_| db.read_conn().unwrap())
        .collect();
    let results = db.search_drive_nodes("drv1", "Episode", "all", 50).unwrap();
    assert_eq!(results.len(), 30);
    assert_eq!(
        results[0].1,
        "/MediaRoot/Library/MyShow/Season 1/Episode 00.mkv"
    );
}

#[test]
fn test_replace_folder_direct_children_concurrent_atomicity() {
    let tmp = TempDir::new().unwrap();
    let db = Database::open(&tmp.path().join("replace_children_conc.db"))
        .unwrap()
        .blocking();
    let drive = sample_drive("drv_rep", "ReplaceDrive");
    db.upsert_drive(&drive).unwrap();
    db.replace_drive_tree(
        &drive,
        &[sample_node("dir_p", "drv_rep", "drv_rep", "Folder", true)],
    )
    .unwrap();

    let worker_count = 6usize;
    let sets: Vec<Vec<CloudNode>> = (0..worker_count)
        .map(|w| {
            (0..8usize)
                .map(|j| {
                    sample_node(
                        &format!("set{}_child{}", w, j),
                        "drv_rep",
                        "dir_p",
                        &format!("S{}_File{}.mkv", w, j),
                        false,
                    )
                })
                .collect()
        })
        .collect();

    let valid_id_sets: Vec<HashSet<String>> = sets
        .iter()
        .map(|s| s.iter().map(|n| n.id.clone()).collect())
        .collect();

    for _round in 0..8 {
        let barrier = Arc::new(std::sync::Barrier::new(worker_count));
        let mut handles = Vec::with_capacity(worker_count);
        for children_set in sets.iter().take(worker_count) {
            let db_w = db.clone();
            let bar = barrier.clone();
            let children = children_set.clone();
            handles.push(std::thread::spawn(move || {
                bar.wait();
                db_w.replace_folder_direct_children("drv_rep", "dir_p", &children)
                    .unwrap();
            }));
        }
        for h in handles {
            h.join().unwrap();
        }

        let actual: HashSet<String> = db
            .browse_children("drv_rep", "dir_p")
            .unwrap()
            .into_iter()
            .map(|n| n.id)
            .collect();
        assert!(
            valid_id_sets.iter().any(|expected| expected == &actual),
            "concurrent replace_folder_direct_children must leave one complete child set without stale or missing rows; got {:?}",
            actual
        );
    }
}

#[tokio::test]
async fn test_record_self_uploads_and_upsert_nodes_atomic_batch() {
    let tmp = TempDir::new().unwrap();
    let db = Database::open(&tmp.path().join("batch_upload.db")).unwrap();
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
    let tmp = TempDir::new().unwrap();
    let db = Database::open(&tmp.path().join("batch_lookup.db")).unwrap();
    let bdb = db.blocking();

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

    // 1. Batched self_uploads parity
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

    // 2. Batched get_nodes_with_paths parity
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

#[tokio::test]
async fn test_upsert_nodes_batch_and_update_resolve_paths_batch_atomicity() {
    let tmp = TempDir::new().unwrap();
    let db = Database::open(&tmp.path().join("batch_node_ops.db")).unwrap();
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
    let tmp = TempDir::new().unwrap();
    let db = Database::open(&tmp.path().join("batch_upsert_rowid.db")).unwrap();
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

#[test]
fn test_find_folder_lookup_uses_four_column_seek_and_slash_fallback_parity() {
    let tmp = TempDir::new().unwrap();
    let db = Database::open(&tmp.path().join("folder_lookup_plan.db"))
        .unwrap()
        .blocking();
    let drive = sample_drive("drv_path", "MediaRoot");
    db.upsert_drive(&drive).unwrap();
    db.replace_drive_tree(
        &drive,
        &[
            sample_node("dir_music", "drv_path", "drv_path", "Music", true),
            sample_node("dir_acdc", "drv_path", "dir_music", "AC/DC", true),
            sample_node("dir_live", "drv_path", "dir_acdc", "Live", true),
            sample_node("dir_fw", "drv_path", "dir_music", "Sci\u{FF0F}Fi", true),
            sample_node("file_same", "drv_path", "dir_music", "OnlyFile", false),
        ],
    )
    .unwrap();

    // Verify exact lookup fast path seeks all four leading index columns.
    {
        let conn = db.read_conn().unwrap();
        let plan: String = conn
            .query_row(
                "EXPLAIN QUERY PLAN
                 SELECT id FROM gd_nodes
                 WHERE drive_id = ?1 AND parent_id = ?2
                   AND name = ?3
                   AND is_dir = 1 AND trashed = 0
                 LIMIT 1",
                params!["drv_path", "drv_path", "Music"],
                |r| r.get::<_, String>(3),
            )
            .unwrap();
        assert!(
            plan.contains("idx_nodes_drive_active_parent_name_dir")
                && plan.contains("drive_id=? AND parent_id=? AND name=? AND is_dir=?"),
            "exact folder lookup must seek all four columns on idx_nodes_drive_active_parent_name_dir; plan was: {}",
            plan
        );
    }

    assert_eq!(
        db.find_folder_id_by_path("drv_path", "/MediaRoot/Music")
            .unwrap()
            .as_deref(),
        Some("dir_music")
    );
    assert_eq!(
        db.find_folder_id_by_path("drv_path", "/MediaRoot/Music/AC\u{FF0F}DC/Live")
            .unwrap()
            .as_deref(),
        Some("dir_live")
    );
    assert_eq!(
        db.find_folder_id_by_path("drv_path", "/MediaRoot/Music/Sci\u{FF0F}Fi")
            .unwrap()
            .as_deref(),
        Some("dir_fw")
    );
    assert_eq!(
        db.find_folder_id_by_path("drv_path", "/MediaRoot/Music/OnlyFile")
            .unwrap(),
        None
    );

    let batch_paths = vec![
        "/MediaRoot/Music".to_string(),
        "/MediaRoot/Music/AC\u{FF0F}DC/Live".to_string(),
        "/MediaRoot/Music/Sci\u{FF0F}Fi".to_string(),
        "/MediaRoot/Music/Missing".to_string(),
    ];
    let resolved = db
        .find_folder_ids_by_paths("drv_path", &batch_paths)
        .unwrap();
    assert_eq!(
        resolved.get("/MediaRoot/Music").and_then(|v| v.as_deref()),
        Some("dir_music")
    );
    assert_eq!(
        resolved
            .get("/MediaRoot/Music/AC\u{FF0F}DC/Live")
            .and_then(|v| v.as_deref()),
        Some("dir_live")
    );
    assert_eq!(
        resolved
            .get("/MediaRoot/Music/Sci\u{FF0F}Fi")
            .and_then(|v| v.as_deref()),
        Some("dir_fw")
    );
    assert_eq!(
        resolved
            .get("/MediaRoot/Music/Missing")
            .and_then(|v| v.as_deref()),
        None
    );
}

#[test]
fn test_prune_expired_self_uploads_cutoff_and_index_plan() {
    let tmp = TempDir::new().unwrap();
    let db = Database::open(&tmp.path().join("prune_self_uploads.db"))
        .unwrap()
        .blocking();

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

#[test]
fn test_recursive_subtree_ctes_terminate_on_cycles_and_self_parent() {
    let tmp = TempDir::new().unwrap();
    let db = Database::open(&tmp.path().join("subtree_cycles.db"))
        .unwrap()
        .blocking();
    let drive = sample_drive("drv_cyc", "CycleDrive");
    db.upsert_drive(&drive).unwrap();

    // Seed:
    // - A 2-node directory cycle: dir_a <-> dir_b with attached files
    // - A self-parented directory: dir_self -> dir_self with an attached file
    // - A second 2-node cycle for commit_incremental_batch deletion: dir_c <-> dir_d
    // - A healthy sibling file that must survive all cyclic deletions
    let nodes = vec![
        sample_node("dir_a", "drv_cyc", "dir_b", "DirA", true),
        sample_node("dir_b", "drv_cyc", "dir_a", "DirB", true),
        sample_node("file_a", "drv_cyc", "dir_a", "a.mkv", false),
        sample_node("file_b", "drv_cyc", "dir_b", "b.mkv", false),
        sample_node("dir_self", "drv_cyc", "dir_self", "SelfDir", true),
        sample_node("file_self", "drv_cyc", "dir_self", "self.mkv", false),
        sample_node("dir_c", "drv_cyc", "dir_d", "DirC", true),
        sample_node("dir_d", "drv_cyc", "dir_c", "DirD", true),
        sample_node("file_c", "drv_cyc", "dir_c", "c.mkv", false),
        sample_node("file_d", "drv_cyc", "dir_d", "d.mkv", false),
        sample_node("file_keep", "drv_cyc", "drv_cyc", "keep.mkv", false),
    ];
    db.replace_drive_tree(&drive, &nodes).unwrap();

    // count_subtree_files must terminate with exact deduplicated file counts
    assert_eq!(db.count_subtree_files("dir_a").unwrap(), 2);
    assert_eq!(db.count_subtree_files("dir_b").unwrap(), 2);
    assert_eq!(db.count_subtree_files("dir_self").unwrap(), 1);

    // list_subtree_files_with_rel_path must terminate and return exact files once
    let pair_entries = db
        .list_subtree_files_with_rel_path("drv_cyc", "dir_a")
        .unwrap();
    let pair_files: HashMap<String, String> = pair_entries
        .iter()
        .filter(|(n, _)| !n.is_dir)
        .map(|(n, rel)| (n.id.clone(), rel.clone()))
        .collect();
    assert_eq!(pair_files.len(), 2);
    assert_eq!(pair_files.get("file_a").map(String::as_str), Some("a.mkv"));
    assert_eq!(
        pair_files.get("file_b").map(String::as_str),
        Some("DirB/b.mkv")
    );

    let self_entries = db
        .list_subtree_files_with_rel_path("drv_cyc", "dir_self")
        .unwrap();
    let self_files: HashMap<String, String> = self_entries
        .iter()
        .filter(|(n, _)| !n.is_dir)
        .map(|(n, rel)| (n.id.clone(), rel.clone()))
        .collect();
    assert_eq!(self_files.len(), 1);
    assert_eq!(
        self_files.get("file_self").map(String::as_str),
        Some("self.mkv")
    );

    // delete_node_subtree must terminate on both a cyclic pair and a self-parented dir
    assert_eq!(db.delete_node_subtree("dir_a").unwrap(), 2);
    for deleted_id in ["dir_a", "dir_b", "file_a", "file_b"] {
        assert!(
            db.get_node(deleted_id).unwrap().is_none(),
            "cyclic pair node {} should be deleted",
            deleted_id
        );
    }
    assert!(db.get_node("dir_self").unwrap().is_some());
    assert!(db.get_node("file_keep").unwrap().is_some());

    assert_eq!(db.delete_node_subtree("dir_self").unwrap(), 1);
    for deleted_id in ["dir_self", "file_self"] {
        assert!(
            db.get_node(deleted_id).unwrap().is_none(),
            "self-parented node {} should be deleted",
            deleted_id
        );
    }
    assert!(db.get_node("file_keep").unwrap().is_some());

    // commit_incremental_batch must terminate when deleting cyclic and self-parented dirs
    db.upsert_node(&sample_node(
        "dir_self_inc",
        "drv_cyc",
        "dir_self_inc",
        "SelfInc",
        true,
    ))
    .unwrap();
    db.upsert_node(&sample_node(
        "file_self_inc",
        "drv_cyc",
        "dir_self_inc",
        "self_inc.mkv",
        false,
    ))
    .unwrap();

    db.commit_incremental_batch(
        "drv_cyc",
        &[],
        &["dir_c".to_string(), "dir_self_inc".to_string()],
        &[],
        Some("tok_after_cycle"),
        &crate::db::IncrementalCommitSideEffects::default(),
    )
    .unwrap();

    for deleted_id in [
        "dir_c",
        "dir_d",
        "file_c",
        "file_d",
        "dir_self_inc",
        "file_self_inc",
    ] {
        assert!(
            db.get_node(deleted_id).unwrap().is_none(),
            "incremental batch should delete cyclic node {}",
            deleted_id
        );
    }
    assert!(
        db.get_node("file_keep").unwrap().is_some(),
        "unrelated healthy node must survive cyclic deletions"
    );
}

#[test]
fn test_delete_node_subtree_counts_and_deletes_mixed_active_and_trashed_nodes() {
    let tmp = TempDir::new().unwrap();
    let db = Database::open(&tmp.path().join("subtree_mixed_trashed.db"))
        .unwrap()
        .blocking();
    let drive = sample_drive("drv_mix", "MixedDrive");
    db.upsert_drive(&drive).unwrap();

    let mut trashed_file_root = sample_node("f_root_tr", "drv_mix", "dir_root", "tr.mkv", false);
    trashed_file_root.trashed = true;

    let mut trashed_file_sub = sample_node("f_sub_tr", "drv_mix", "dir_sub", "sub_tr.mkv", false);
    trashed_file_sub.trashed = true;

    let mut trashed_dir = sample_node("dir_tr", "drv_mix", "dir_root", "TrashedDir", true);
    trashed_dir.trashed = true;

    let mut trashed_nested_file =
        sample_node("f_tr_nested", "drv_mix", "dir_tr", "nested_tr.mkv", false);
    trashed_nested_file.trashed = true;

    let nodes = vec![
        sample_node("dir_root", "drv_mix", "drv_mix", "Root", true),
        sample_node("f_root_active", "drv_mix", "dir_root", "a.mkv", false),
        trashed_file_root,
        sample_node("dir_sub", "drv_mix", "dir_root", "Sub", true),
        sample_node("f_sub_active", "drv_mix", "dir_sub", "b.mkv", false),
        trashed_file_sub,
        trashed_dir,
        sample_node("f_tr_active", "drv_mix", "dir_tr", "c.mkv", false),
        trashed_nested_file,
        sample_node("f_sibling_keep", "drv_mix", "drv_mix", "keep.mkv", false),
    ];
    db.replace_drive_tree(&drive, &nodes).unwrap();

    // All 6 files under dir_root (3 active + 3 trashed) must be counted and deleted.
    assert_eq!(db.count_subtree_files("dir_root").unwrap(), 6);
    assert_eq!(db.delete_node_subtree("dir_root").unwrap(), 6);

    for deleted_id in [
        "dir_root",
        "f_root_active",
        "f_root_tr",
        "dir_sub",
        "f_sub_active",
        "f_sub_tr",
        "dir_tr",
        "f_tr_active",
        "f_tr_nested",
    ] {
        assert!(
            db.get_node(deleted_id).unwrap().is_none(),
            "subtree node {} should be deleted",
            deleted_id
        );
    }

    assert!(
        db.get_node("f_sibling_keep").unwrap().is_some(),
        "unrelated sibling must survive subtree deletion"
    );
    assert_eq!(db.delete_node_subtree("missing_folder").unwrap(), 0);
}

#[test]
fn test_list_drive_nodes_for_scope_edge_cases() {
    let tmp = TempDir::new().unwrap();
    let db = Database::open(&tmp.path().join("scoped_snapshot.db"))
        .unwrap()
        .blocking();
    let drive = sample_drive("drv_scope", "ScopeDrive");
    db.upsert_drive(&drive).unwrap();

    let mut trashed_child = sample_node("f_trashed", "drv_scope", "d_mov_1", "ghost.mkv", false);
    trashed_child.trashed = true;

    let nodes = vec![
        // Duplicate intermediate folders: Media
        sample_node("d_media_1", "drv_scope", "drv_scope", "Media", true),
        sample_node("d_media_2", "drv_scope", "drv_scope", "Media", true),
        // Duplicate target folders under d_media_1 and another under d_media_2
        sample_node("d_mov_1", "drv_scope", "d_media_1", "Movies", true),
        sample_node("d_mov_2", "drv_scope", "d_media_1", "Movies", true),
        sample_node("d_mov_3", "drv_scope", "d_media_2", "Movies", true),
        sample_node("d_mov_sub", "drv_scope", "d_mov_1", "Action", true),
        sample_node("f_mov_1", "drv_scope", "d_mov_1", "a.mkv", false),
        sample_node("f_mov_sub", "drv_scope", "d_mov_sub", "b.mkv", false),
        sample_node("f_mov_2", "drv_scope", "d_mov_2", "c.mkv", false),
        sample_node("f_mov_3", "drv_scope", "d_mov_3", "d.mkv", false),
        trashed_child,
        // Unrelated branch that must be excluded for scoped reads
        sample_node("d_other", "drv_scope", "drv_scope", "Other", true),
        sample_node("f_other", "drv_scope", "d_other", "ignore.mkv", false),
        // Sanitized segment folders (slash, backslash, dot, double-dot, empty)
        sample_node("d_san", "drv_scope", "drv_scope", "Sanitized", true),
        sample_node("d_slash", "drv_scope", "d_san", "Sci/Fi", true),
        sample_node("f_slash", "drv_scope", "d_slash", "dune.mkv", false),
        sample_node("d_bslash", "drv_scope", "d_san", r"Back\Slash", true),
        sample_node("f_bslash", "drv_scope", "d_bslash", "bs.mkv", false),
        sample_node("d_dot", "drv_scope", "d_san", ".", true),
        sample_node("f_dot", "drv_scope", "d_dot", "dot.mkv", false),
        sample_node("d_ddot", "drv_scope", "d_san", "..", true),
        sample_node("f_ddot", "drv_scope", "d_ddot", "ddot.mkv", false),
        sample_node("d_empty", "drv_scope", "d_san", "", true),
        sample_node("f_empty", "drv_scope", "d_empty", "empty.mkv", false),
        // File prefix cases: single file vs duplicate files with sibling
        sample_node("d_files", "drv_scope", "drv_scope", "Files", true),
        sample_node("f_single", "drv_scope", "d_files", "solo.mkv", false),
        sample_node("f_dup_a", "drv_scope", "d_files", "dup.mkv", false),
        sample_node("f_dup_b", "drv_scope", "d_files", "dup.mkv", false),
        sample_node("f_sib", "drv_scope", "d_files", "dup (1).mkv", false),
    ];
    db.replace_drive_tree(&drive, &nodes).unwrap();

    // Empty rel_segments returns the entire active drive tree (excluding trashed rows).
    let full_scope = db.list_drive_nodes_for_scope("drv_scope", &[]).unwrap();
    let full_all = db.list_all_drive_nodes("drv_scope").unwrap();
    let full_scope_ids: HashSet<String> = full_scope.iter().map(|n| n.id.clone()).collect();
    let full_all_ids: HashSet<String> = full_all.iter().map(|n| n.id.clone()).collect();
    assert_eq!(full_scope_ids, full_all_ids);
    assert!(!full_scope_ids.contains("f_trashed"));

    // Nested duplicate folders along prefix expand all matching branches and exclude unrelated trees.
    let nested = db
        .list_drive_nodes_for_scope("drv_scope", &["Media", "Movies"])
        .unwrap();
    let nested_ids: HashSet<String> = nested.iter().map(|n| n.id.clone()).collect();
    let expected_nested: HashSet<String> = [
        "drv_scope",
        "d_media_1",
        "d_media_2",
        "d_mov_1",
        "d_mov_2",
        "d_mov_3",
        "d_mov_sub",
        "f_mov_1",
        "f_mov_sub",
        "f_mov_2",
        "f_mov_3",
    ]
    .into_iter()
    .map(String::from)
    .collect();
    assert_eq!(nested_ids, expected_nested);
    assert_eq!(nested.len(), expected_nested.len());

    // Sanitized segments match raw Drive names containing '/', '\', '.', '..', or empty names.
    for (seg, expected_dir, expected_file) in [
        ("Sci\u{FF0F}Fi", "d_slash", "f_slash"),
        ("Back\u{FF3C}Slash", "d_bslash", "f_bslash"),
        ("\u{FF0E}", "d_dot", "f_dot"),
        ("\u{FF0E}\u{FF0E}", "d_ddot", "f_ddot"),
        ("_", "d_empty", "f_empty"),
    ] {
        let rows = db
            .list_drive_nodes_for_scope("drv_scope", &["Sanitized", seg])
            .unwrap();
        let ids: HashSet<String> = rows.iter().map(|n| n.id.clone()).collect();
        let expected: HashSet<String> = ["drv_scope", "d_san", expected_dir, expected_file]
            .into_iter()
            .map(String::from)
            .collect();
        assert_eq!(ids, expected, "sanitized segment {:?} mismatch", seg);
    }

    // Missing intermediate or final prefix returns an empty list.
    assert!(db
        .list_drive_nodes_for_scope("drv_scope", &["NoSuchDir", "Movies"])
        .unwrap()
        .is_empty());
    assert!(db
        .list_drive_nodes_for_scope("drv_scope", &["Media", "NoSuchLeaf"])
        .unwrap()
        .is_empty());
    assert!(db
        .list_drive_nodes_for_scope("drv_missing", &["Media"])
        .unwrap()
        .is_empty());

    // Single file prefix loads root, ancestors, and the matched file without unrelated siblings.
    let single_file = db
        .list_drive_nodes_for_scope("drv_scope", &["Files", "solo.mkv"])
        .unwrap();
    let single_ids: HashSet<String> = single_file.iter().map(|n| n.id.clone()).collect();
    let expected_single: HashSet<String> = ["drv_scope", "d_files", "f_single"]
        .into_iter()
        .map(String::from)
        .collect();
    assert_eq!(single_ids, expected_single);

    // Duplicate file prefix loads direct siblings of the parent folder for RenameKeepAll checks.
    let dup_file = db
        .list_drive_nodes_for_scope("drv_scope", &["Files", "dup.mkv"])
        .unwrap();
    let dup_ids: HashSet<String> = dup_file.iter().map(|n| n.id.clone()).collect();
    let expected_dup: HashSet<String> = [
        "drv_scope",
        "d_files",
        "f_single",
        "f_dup_a",
        "f_dup_b",
        "f_sib",
    ]
    .into_iter()
    .map(String::from)
    .collect();
    assert_eq!(dup_ids, expected_dup);

    // Parent cycles inside the matched scope terminate cleanly with deduplicated rows.
    db.upsert_node(&sample_node(
        "d_cyc_root",
        "drv_scope",
        "drv_scope",
        "Cyclic",
        true,
    ))
    .unwrap();
    db.upsert_node(&sample_node(
        "d_cyc_a",
        "drv_scope",
        "d_cyc_root",
        "LoopA",
        true,
    ))
    .unwrap();
    db.upsert_node(&sample_node(
        "d_cyc_b",
        "drv_scope",
        "d_cyc_a",
        "LoopB",
        true,
    ))
    .unwrap();
    db.upsert_node(&sample_node(
        "f_cyc",
        "drv_scope",
        "d_cyc_b",
        "loop.mkv",
        false,
    ))
    .unwrap();
    db.update_node_parent("d_cyc_root", "d_cyc_b").unwrap();
    // Keep one valid entry point under drv_scope pointing into the cycle.
    db.upsert_node(&sample_node(
        "d_cyc_entry",
        "drv_scope",
        "drv_scope",
        "CyclicEntry",
        true,
    ))
    .unwrap();
    db.update_node_parent("d_cyc_a", "d_cyc_entry").unwrap();
    db.update_node_parent("d_cyc_entry", "drv_scope").unwrap();
    db.update_node_parent("d_cyc_root", "d_cyc_b").unwrap();
    // Create cycle d_cyc_a <-> d_cyc_b reachable from d_cyc_entry.
    db.upsert_node(&sample_node(
        "d_cyc_c",
        "drv_scope",
        "d_cyc_b",
        "LoopC",
        true,
    ))
    .unwrap();
    db.update_node_parent("d_cyc_a", "d_cyc_c").unwrap();
    db.upsert_node(&sample_node(
        "d_cyc_bridge",
        "drv_scope",
        "d_cyc_entry",
        "Bridge",
        true,
    ))
    .unwrap();
    db.update_node_parent("d_cyc_b", "d_cyc_bridge").unwrap();

    let cyclic = db
        .list_drive_nodes_for_scope("drv_scope", &["CyclicEntry"])
        .unwrap();
    let cyclic_ids: HashSet<String> = cyclic.iter().map(|n| n.id.clone()).collect();
    assert_eq!(cyclic.len(), cyclic_ids.len());
    assert!(cyclic_ids.contains("drv_scope"));
    assert!(cyclic_ids.contains("d_cyc_entry"));
    assert!(cyclic_ids.contains("d_cyc_bridge"));
    assert!(cyclic_ids.contains("d_cyc_b"));
    assert!(cyclic_ids.contains("d_cyc_c"));
    assert!(cyclic_ids.contains("d_cyc_a"));
    assert!(cyclic_ids.contains("f_cyc"));
    assert!(!cyclic_ids.contains("d_other"));
}

#[tokio::test]
async fn test_commit_cloud_transfer_batch_atomic_mutations_counts_and_paths() {
    let tmp = TempDir::new().unwrap();
    let db = Database::open(&tmp.path().join("cloud_transfer_batch.db")).unwrap();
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
fn test_list_active_descendants_for_dirs_nested_trashed_cycles_and_single_reader() {
    let tmp = TempDir::new().unwrap();
    let db_full = Database::open(&tmp.path().join("descendants_batch.db")).unwrap();
    let db = db_full.blocking();
    let drive = sample_drive("drv_desc", "DescDrive");
    let other_drive = sample_drive("drv_other", "OtherDrive");
    db.upsert_drive(&drive).unwrap();
    db.upsert_drive(&other_drive).unwrap();

    let mut trashed_dir = sample_node("dir_trashed", "drv_desc", "dir_a", "TrashedDir", true);
    trashed_dir.trashed = true;
    let mut trashed_file = sample_node("file_trashed", "drv_desc", "dir_a", "old.mkv", false);
    trashed_file.trashed = true;

    let nodes = vec![
        sample_node("dir_a", "drv_desc", "drv_desc", "A", true),
        sample_node("dir_a1", "drv_desc", "dir_a", "A1", true),
        sample_node("file_a1", "drv_desc", "dir_a1", "a1.mkv", false),
        trashed_dir,
        sample_node(
            "file_under_trashed",
            "drv_desc",
            "dir_trashed",
            "hidden.mkv",
            false,
        ),
        trashed_file,
        sample_node("dir_b", "drv_desc", "drv_desc", "B", true),
        sample_node("file_b", "drv_desc", "dir_b", "b.mkv", false),
        sample_node("dir_unrequested", "drv_desc", "drv_desc", "Other", true),
        sample_node(
            "file_unrequested",
            "drv_desc",
            "dir_unrequested",
            "skip.mkv",
            false,
        ),
        sample_node("cyc_1", "drv_desc", "dir_b", "Cyc1", true),
        sample_node("cyc_2", "drv_desc", "cyc_1", "Cyc2", true),
        sample_node("cyc_file", "drv_desc", "cyc_2", "loop.mkv", false),
    ];
    db.replace_drive_tree(&drive, &nodes).unwrap();
    db.replace_drive_tree(
        &other_drive,
        &[sample_node(
            "other_child",
            "drv_other",
            "dir_a",
            "cross_drive.mkv",
            false,
        )],
    )
    .unwrap();

    // Introduce a cycle cyc_1 -> cyc_2 -> cyc_back -> cyc_1.
    {
        let conn = db_full.lock_writer_raw();
        conn.execute(
            "INSERT INTO gd_nodes (id, drive_id, parent_id, name, mime_type, is_dir, size,
                                   md5_checksum, modified_time, shortcut_target_id, shortcut_target_mime, trashed)
             VALUES ('cyc_back', 'drv_desc', 'cyc_2', 'Back', 'application/vnd.google-apps.folder', 1, 0, '', 0, '', '', 0)",
            [],
        )
        .unwrap();
        conn.execute(
            "UPDATE gd_nodes SET parent_id = 'cyc_back' WHERE id = 'cyc_1'",
            [],
        )
        .unwrap();
    }

    assert!(db
        .list_active_descendants_for_dirs("drv_desc", &[])
        .unwrap()
        .is_empty());

    // Hold READER_POOL_SIZE - 1 connections so only one reader remains available.
    let _held_readers: Vec<_> = (0..(READER_POOL_SIZE - 1))
        .map(|_| db.read_conn().unwrap())
        .collect();

    let desc_ids: HashSet<String> = db
        .list_active_descendants_for_dirs(
            "drv_desc",
            &[
                "dir_a".to_string(),
                "dir_b".to_string(),
                "cyc_1".to_string(),
            ],
        )
        .unwrap()
        .into_iter()
        .map(|n| n.id)
        .collect();

    let expected: HashSet<String> = [
        "dir_a1", "file_a1", "file_b", "cyc_1", "cyc_2", "cyc_file", "cyc_back",
    ]
    .into_iter()
    .map(String::from)
    .collect();
    assert_eq!(desc_ids, expected);

    // Verify cached prepared statement path for list_direct_children_alive across repeated calls.
    let first_direct: HashSet<String> = db
        .list_direct_children_alive("drv_desc", "dir_a")
        .unwrap()
        .into_iter()
        .map(|n| n.id)
        .collect();
    let second_direct: HashSet<String> = db
        .list_direct_children_alive("drv_desc", "dir_a")
        .unwrap()
        .into_iter()
        .map(|n| n.id)
        .collect();
    assert_eq!(first_direct, HashSet::from(["dir_a1".to_string()]));
    assert_eq!(second_direct, first_direct);
}

#[test]
fn test_find_folder_id_by_path_windows_sanitized_fallback() {
    let tmp = TempDir::new().unwrap();
    let db_handle = Database::open(&tmp.path().join("win_folder_lookup.db")).unwrap();
    let db = db_handle.blocking();

    let make_dir = |id: &str, parent_id: &str, name: &str| CloudNode {
        id: id.into(),
        drive_id: "drv_win".into(),
        parent_id: parent_id.into(),
        name: name.into(),
        mime_type: "application/vnd.google-apps.folder".into(),
        is_dir: true,
        size: 0,
        md5_checksum: String::new(),
        modified_time: 0,
        shortcut_target_id: String::new(),
        shortcut_target_mime: String::new(),
        trashed: false,
    };

    db.upsert_nodes_batch(&[
        make_dir("drv_win", "", "MediaRoot"),
        make_dir("dir_colon", "drv_win", "Mission: Impossible"),
        make_dir("dir_dot", "dir_colon", "Mr."),
        make_dir("dir_space", "dir_dot", "Title "),
        make_dir("dir_con", "dir_space", "CON"),
        make_dir("dir_q", "drv_win", "Who?"),
    ])
    .unwrap();

    let win_nested = "/MediaRoot/Mission\u{FF1A} Impossible/Mr\u{FF0E}/Title\u{2420}/_CON";
    let win_question = "/MediaRoot/Who\u{FF1F}";

    // Windows fallback resolves sanitized NTFS folder segments back to original Drive nodes.
    assert_eq!(
        db.find_folder_id_by_path_with_mode("drv_win", win_nested, true)
            .unwrap()
            .as_deref(),
        Some("dir_con")
    );
    assert_eq!(
        db.find_folder_id_by_path_with_mode("drv_win", win_question, true)
            .unwrap()
            .as_deref(),
        Some("dir_q")
    );

    let batch = db
        .find_folder_ids_by_paths_with_mode(
            "drv_win",
            &[
                win_nested.to_string(),
                win_question.to_string(),
                "/MediaRoot/Missing".to_string(),
            ],
            true,
        )
        .unwrap();
    assert_eq!(
        batch.get(win_nested).and_then(|v| v.as_deref()),
        Some("dir_con")
    );
    assert_eq!(
        batch.get(win_question).and_then(|v| v.as_deref()),
        Some("dir_q")
    );
    assert_eq!(
        batch.get("/MediaRoot/Missing").and_then(|v| v.as_deref()),
        None
    );

    // Unix mode does not match Windows-sanitized segments against unsanitized Drive names.
    assert_eq!(
        db.find_folder_id_by_path_with_mode("drv_win", win_nested, false)
            .unwrap(),
        None
    );
    assert_eq!(
        db.find_folder_id_by_path_with_mode("drv_win", win_question, false)
            .unwrap(),
        None
    );
}
