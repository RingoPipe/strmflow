use super::{open_blocking_test_db, open_test_db};
use crate::db::test_helpers::*;
use crate::db::READER_POOL_SIZE;
use crate::db::*;
use std::collections::HashSet;

#[test]
fn test_list_subtree_files_with_rel_path_sanitizes_traversal_segments() {
    let (_tmp, db) = open_blocking_test_db("subtree_sanitize.db");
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
fn test_list_drive_nodes_for_scope_edge_cases() {
    let (_tmp, db) = open_blocking_test_db("scoped_snapshot.db");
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

#[test]
fn test_list_active_descendants_for_dirs_nested_trashed_cycles_and_single_reader() {
    let (_tmp, db_full) = open_test_db("descendants_batch.db");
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
fn test_siblings_queries_chunking_and_browse_children_edge_cases() {
    let (_tmp, db) = open_blocking_test_db("siblings_browse.db");
    db.upsert_drive(&sample_drive("drv_sib", "SibDrive"))
        .unwrap();

    let mut dup_trashed = sample_node("dup_trashed", "drv_sib", "dir_a", "same.mkv", false);
    dup_trashed.trashed = true;
    let mut nodes = vec![
        sample_node("drv_sib", "drv_sib", "drv_sib", "SibDrive", true),
        sample_node("dir_z", "drv_sib", "drv_sib", "ZDir", true),
        sample_node("dir_a", "drv_sib", "drv_sib", "ADir", true),
        sample_node("dup_1", "drv_sib", "dir_a", "same.mkv", false),
        sample_node("dup_2", "drv_sib", "dir_a", "same.mkv", false),
        dup_trashed,
    ];
    for i in 0..520 {
        nodes.push(sample_node(
            &format!("f_{:03}", i),
            "drv_sib",
            "dir_z",
            &format!("ep_{:03}.mkv", i),
            false,
        ));
    }
    db.upsert_nodes_batch(&nodes).unwrap();

    // browse_children with empty parent_id defaults to drive_id, excludes root self-row, sorts dirs first.
    let browsed = db.browse_children("drv_sib", "").unwrap();
    let browsed_ids: Vec<&str> = browsed.iter().map(|n| n.id.as_str()).collect();
    assert_eq!(browsed_ids, vec!["dir_a", "dir_z"]);

    // list_siblings_by_name returns only non-trashed matching siblings.
    let sibs = db
        .list_siblings_by_name("drv_sib", "dir_a", "same.mkv")
        .unwrap();
    assert_eq!(sibs.len(), 2);

    // find_surviving_sibling excludes the specified ID and trashed siblings.
    let survivor = db
        .find_surviving_sibling("drv_sib", "dir_a", "same.mkv", "dup_1")
        .unwrap()
        .expect("dup_2 must survive");
    assert_eq!(survivor.id, "dup_2");
    assert!(db
        .find_surviving_sibling("drv_sib", "dir_a", "only_missing.mkv", "dup_1")
        .unwrap()
        .is_none());

    // list_sibling_ids_by_parent_and_names: empty/blank filtering, dedupe, and >500 chunking.
    assert!(db
        .list_sibling_ids_by_parent_and_names("drv_sib", &[])
        .unwrap()
        .is_empty());
    assert!(db
        .list_sibling_ids_by_parent_and_names(
            "drv_sib",
            &[("".into(), "x".into()), ("dir_a".into(), "".into())],
        )
        .unwrap()
        .is_empty());

    let mut pairs: Vec<(String, String)> = (0..520)
        .map(|i| ("dir_z".to_string(), format!("ep_{:03}.mkv", i)))
        .collect();
    pairs.push(("dir_a".into(), "same.mkv".into()));
    pairs.push(("dir_a".into(), "same.mkv".into()));

    let grouped = db
        .list_sibling_ids_by_parent_and_names("drv_sib", &pairs)
        .unwrap();
    assert_eq!(grouped.len(), 521);
    assert_eq!(grouped[&("dir_a".into(), "same.mkv".into())].len(), 2);
    assert_eq!(
        grouped[&("dir_z".into(), "ep_519.mkv".into())],
        vec!["f_519"]
    );
}

#[test]
fn test_subtree_queries_empty_drive_missing_folder_and_unicode_paths() {
    let (_tmp, db) = open_blocking_test_db("subtree_unicode_edges.db");
    let drive = sample_drive("drv_sub_u", "アニメ🎬");
    db.upsert_drive(&drive).unwrap();
    db.replace_drive_tree(&drive, &[]).unwrap();

    // Empty drive and missing folder boundaries.
    assert_eq!(db.count_subtree_files("missing_dir").unwrap(), 0);
    assert_eq!(db.count_subtree_files("drv_sub_u").unwrap(), 0);
    assert!(db
        .list_subtree_files_with_rel_path("drv_sub_u", "missing_dir")
        .unwrap()
        .is_empty());
    assert!(db
        .list_subtree_files_with_rel_path("drv_sub_u", "drv_sub_u")
        .unwrap()
        .is_empty());
    assert!(db
        .list_active_descendants_for_dirs(
            "drv_sub_u",
            &["missing_a".to_string(), "missing_a".to_string()],
        )
        .unwrap()
        .is_empty());

    // Populate Unicode/CJK/emoji hierarchy and a same-name folder+file pair at the same level.
    db.replace_drive_tree(
        &drive,
        &[
            sample_node("d_jp", "drv_sub_u", "drv_sub_u", "進撃の巨人", true),
            sample_node("d_season", "drv_sub_u", "d_jp", "Season 1/OVA", true),
            sample_node("f_ep", "drv_sub_u", "d_season", "第01話 🎬.mkv", false),
            sample_node("d_empty", "drv_sub_u", "drv_sub_u", "空のフォルダ", true),
            sample_node("d_clash", "drv_sub_u", "drv_sub_u", "SameName", true),
            sample_node("f_clash_child", "drv_sub_u", "d_clash", "inside.mkv", false),
            sample_node("f_clash_file", "drv_sub_u", "drv_sub_u", "SameName", false),
        ],
    )
    .unwrap();

    // count_subtree_files on empty dir returns 0, on leaf file returns 1, on parent returns nested count.
    assert_eq!(db.count_subtree_files("d_empty").unwrap(), 0);
    assert_eq!(db.count_subtree_files("f_ep").unwrap(), 1);
    assert_eq!(db.count_subtree_files("d_jp").unwrap(), 1);

    let rels = db
        .list_subtree_files_with_rel_path("drv_sub_u", "d_jp")
        .unwrap();
    let rel_map: std::collections::HashMap<&str, &str> = rels
        .iter()
        .map(|(n, p)| (n.id.as_str(), p.as_str()))
        .collect();
    assert_eq!(rel_map.get("d_season"), Some(&"Season 1\u{FF0F}OVA"));
    assert_eq!(
        rel_map.get("f_ep"),
        Some(&"Season 1\u{FF0F}OVA/第01話 🎬.mkv")
    );

    // Duplicate dir_ids in list_active_descendants_for_dirs must deduplicate results.
    let desc = db
        .list_active_descendants_for_dirs(
            "drv_sub_u",
            &[
                "d_jp".to_string(),
                "d_jp".to_string(),
                "d_empty".to_string(),
            ],
        )
        .unwrap();
    let desc_ids: HashSet<String> = desc.iter().map(|n| n.id.clone()).collect();
    assert_eq!(desc.len(), desc_ids.len());
    assert_eq!(
        desc_ids,
        HashSet::from(["d_season".to_string(), "f_ep".to_string()])
    );

    // Scoped query matching both a folder and a file with the same name includes both plus folder descendants.
    let clash_scope = db
        .list_drive_nodes_for_scope("drv_sub_u", &["SameName"])
        .unwrap();
    let clash_ids: HashSet<String> = clash_scope.iter().map(|n| n.id.clone()).collect();
    assert_eq!(
        clash_ids,
        HashSet::from([
            "drv_sub_u".to_string(),
            "d_clash".to_string(),
            "f_clash_child".to_string(),
            "f_clash_file".to_string(),
        ])
    );

    // Unicode scoped query resolves full nested subtree.
    let jp_scope = db
        .list_drive_nodes_for_scope("drv_sub_u", &["進撃の巨人", "Season 1\u{FF0F}OVA"])
        .unwrap();
    let jp_ids: HashSet<String> = jp_scope.iter().map(|n| n.id.clone()).collect();
    assert_eq!(
        jp_ids,
        HashSet::from([
            "drv_sub_u".to_string(),
            "d_jp".to_string(),
            "d_season".to_string(),
            "f_ep".to_string(),
        ])
    );
}
