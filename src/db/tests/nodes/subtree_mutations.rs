use super::open_blocking_test_db;
use crate::db::test_helpers::*;
use crate::db::*;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

#[test]
fn test_replace_folder_direct_children_concurrent_atomicity() {
    let (_tmp, db) = open_blocking_test_db("replace_children_conc.db");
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

#[test]
fn test_recursive_subtree_ctes_terminate_on_cycles_and_self_parent() {
    let (_tmp, db) = open_blocking_test_db("subtree_cycles.db");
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
    let (_tmp, db) = open_blocking_test_db("subtree_mixed_trashed.db");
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
fn test_replace_folder_direct_children_empty_parent_empty_set_and_rollback() {
    let (_tmp, db) = open_blocking_test_db("replace_children_edges.db");
    let drive = sample_drive("drv_rc", "ReplaceRoot");
    db.upsert_drive(&drive).unwrap();

    let mut trashed_root_child = sample_node("f_tr", "drv_rc", "drv_rc", "trashed.mkv", false);
    trashed_root_child.trashed = true;
    db.replace_drive_tree(
        &drive,
        &[
            sample_node("dir_keep", "drv_rc", "drv_rc", "SubDir", true),
            sample_node("grandchild", "drv_rc", "dir_keep", "deep.mkv", false),
            sample_node("f_old", "drv_rc", "drv_rc", "old.mkv", false),
            trashed_root_child,
        ],
    )
    .unwrap();

    // Empty parent_id defaults to drive_id and preserves the drive root row itself.
    let replacement = vec![
        sample_node("dir_keep", "drv_rc", "drv_rc", "SubDir", true),
        sample_node("f_new", "drv_rc", "drv_rc", "new.mkv", false),
    ];
    db.replace_folder_direct_children("drv_rc", "", &replacement)
        .unwrap();
    assert!(db.get_node("drv_rc").unwrap().is_some());
    assert!(db.get_node("f_old").unwrap().is_none());
    assert!(db.get_node("f_new").unwrap().is_some());
    assert!(db.get_node("grandchild").unwrap().is_some());
    assert!(db.get_node("f_tr").unwrap().is_some());

    // Empty live_children clears active direct children of the folder without touching trashed rows.
    db.replace_folder_direct_children("drv_rc", "", &[])
        .unwrap();
    assert!(db.browse_children("drv_rc", "").unwrap().is_empty());
    assert!(db.get_node("drv_rc").unwrap().is_some());
    assert!(db.get_node("f_tr").unwrap().is_some());

    // Seed two children, then inject a trigger failure mid-replace and verify full rollback.
    db.replace_folder_direct_children(
        "drv_rc",
        "",
        &[sample_node(
            "f_stable",
            "drv_rc",
            "drv_rc",
            "stable.mkv",
            false,
        )],
    )
    .unwrap();
    {
        let conn = db.lock_writer();
        conn.execute_batch(
            "CREATE TRIGGER fail_replace_child BEFORE INSERT ON gd_nodes
             WHEN NEW.id = 'f_boom'
             BEGIN
                 SELECT RAISE(ABORT, 'injected_replace_child_fail');
             END;",
        )
        .unwrap();
    }
    let err = db
        .replace_folder_direct_children(
            "drv_rc",
            "",
            &[
                sample_node("f_partial", "drv_rc", "drv_rc", "partial.mkv", false),
                sample_node("f_boom", "drv_rc", "drv_rc", "boom.mkv", false),
            ],
        )
        .expect_err("trigger failure must roll back replace_folder_direct_children");
    assert!(err.to_string().contains("injected_replace_child_fail"));

    // Previous child must still exist and partial insert must be rolled back.
    assert!(db.get_node("f_stable").unwrap().is_some());
    assert!(db.get_node("f_partial").unwrap().is_none());
}
