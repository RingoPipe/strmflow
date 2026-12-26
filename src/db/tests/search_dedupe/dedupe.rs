use crate::db::test_helpers::*;
use crate::db::READER_POOL_SIZE;
use crate::db::*;
use rusqlite::params;
use std::collections::HashMap;
use tempfile::TempDir;

#[test]
fn test_inspect_duplicate_siblings_summary_accuracy_all_categories() {
    let tmp = TempDir::new().unwrap();
    let db = Database::open(&tmp.path().join("dup_accuracy.db"))
        .unwrap()
        .blocking();

    let drive = sample_drive("drv_dup", "MediaDrive");
    db.upsert_drive(&drive).unwrap();

    let other_drive = sample_drive("drv_other", "OtherDrive");
    db.upsert_drive(&other_drive).unwrap();

    let mut nodes: Vec<CloudNode> = Vec::new();

    // Top-level directories under root
    nodes.push(sample_node(
        "dir_movies",
        "drv_dup",
        "drv_dup",
        "Movies",
        true,
    ));
    nodes.push(sample_node(
        "dir_empty_parent",
        "drv_dup",
        "drv_dup",
        "EmptyParent",
        true,
    ));
    nodes.push(sample_node(
        "dir_empty_child",
        "drv_dup",
        "dir_empty_parent",
        "EmptyChild",
        true,
    ));

    // Duplicate directories under /MediaDrive/Movies:
    //    dup_dir_b has 2 direct children, dup_dir_a has 1 direct child, dup_dir_c has 1 direct child + newer mtime
    let mut dup_dir_a = sample_node("dup_dir_a", "drv_dup", "dir_movies", "Season 1", true);
    dup_dir_a.modified_time = 100;
    let mut dup_dir_b = sample_node("dup_dir_b", "drv_dup", "dir_movies", "Season 1", true);
    dup_dir_b.modified_time = 50;
    let mut dup_dir_c = sample_node("dup_dir_c", "drv_dup", "dir_movies", "Season 1", true);
    dup_dir_c.modified_time = 200;
    nodes.push(dup_dir_a);
    nodes.push(dup_dir_b);
    nodes.push(dup_dir_c);

    // Children of duplicate directories (making all 3 non-empty, plus testing direct_child_count)
    nodes.push(sample_node(
        "f_b1",
        "drv_dup",
        "dup_dir_b",
        "ep1.mkv",
        false,
    ));
    nodes.push(sample_node(
        "f_b2",
        "drv_dup",
        "dup_dir_b",
        "ep2.mkv",
        false,
    ));
    nodes.push(sample_node(
        "f_a1",
        "drv_dup",
        "dup_dir_a",
        "ep1.mkv",
        false,
    ));
    nodes.push(sample_node(
        "f_c1",
        "drv_dup",
        "dup_dir_c",
        "ep1.mkv",
        false,
    ));
    // Trashed child of dup_dir_a must NOT count toward direct_child_count
    let mut trashed_child = sample_node("f_a_trashed", "drv_dup", "dup_dir_a", "old.mkv", false);
    trashed_child.trashed = true;
    nodes.push(trashed_child);

    // Identical duplicate files (same size, matching MD5 / one empty MD5)
    let mut id_f1 = sample_node("id_f1", "drv_dup", "dir_movies", "Same.mkv", false);
    id_f1.size = 5000;
    id_f1.md5_checksum = "abc123".to_string();
    id_f1.modified_time = 300;
    let mut id_f2 = sample_node("id_f2", "drv_dup", "dir_movies", "Same.mkv", false);
    id_f2.size = 5000;
    id_f2.md5_checksum = String::new();
    id_f2.modified_time = 400;
    nodes.push(id_f1);
    nodes.push(id_f2);

    // Size mismatch duplicate files
    let mut mm_f1 = sample_node("mm_f1", "drv_dup", "dir_movies", "DiffSize.mkv", false);
    mm_f1.size = 2000;
    mm_f1.modified_time = 100;
    let mut mm_f2 = sample_node("mm_f2", "drv_dup", "dir_movies", "DiffSize.mkv", false);
    mm_f2.size = 8000;
    mm_f2.modified_time = 50;
    nodes.push(mm_f1);
    nodes.push(mm_f2);

    // Same size, different MD5 -> also file_size_mismatch
    let mut md5_f1 = sample_node("md5_f1", "drv_dup", "dir_movies", "DiffMd5.mkv", false);
    md5_f1.size = 4096;
    md5_f1.md5_checksum = "aaa".to_string();
    md5_f1.modified_time = 200;
    let mut md5_f2 = sample_node("md5_f2", "drv_dup", "dir_movies", "DiffMd5.mkv", false);
    md5_f2.size = 4096;
    md5_f2.md5_checksum = "bbb".to_string();
    md5_f2.modified_time = 200;
    nodes.push(md5_f1);
    nodes.push(md5_f2);

    // Duplicate file group with a truly zero-byte file -> file_has_zero_byte
    let mut zb_f1 = sample_node("zb_f1", "drv_dup", "dir_movies", "Broken.mkv", false);
    zb_f1.size = 0;
    let mut zb_f2 = sample_node("zb_f2", "drv_dup", "dir_movies", "Broken.mkv", false);
    zb_f2.size = 1024;
    nodes.push(zb_f1);
    nodes.push(zb_f2);

    // Standalone truly zero-byte file (counted in standalone_zero_byte_files along with zb_f1)
    let mut zb_solo = sample_node("zb_solo", "drv_dup", "dir_movies", "Empty.bin", false);
    zb_solo.size = 0;
    nodes.push(zb_solo);

    // Google Docs (size=0, mime application/vnd.google-apps.document) -> NOT zero-byte
    let mut gdoc1 = sample_node("gdoc_1", "drv_dup", "dir_movies", "Notes", false);
    gdoc1.size = 0;
    gdoc1.mime_type = "application/vnd.google-apps.document".to_string();
    let mut gdoc2 = sample_node("gdoc_2", "drv_dup", "dir_movies", "Notes", false);
    gdoc2.size = 0;
    gdoc2.mime_type = "application/vnd.google-apps.document".to_string();
    nodes.push(gdoc1);
    nodes.push(gdoc2);

    // Shortcut (size=0, shortcut_target_id != "") -> NOT zero-byte
    let mut sc = sample_node("sc_1", "drv_dup", "dir_movies", "Link", false);
    sc.size = 0;
    sc.mime_type = "application/octet-stream".to_string();
    sc.shortcut_target_id = "f_a1".to_string();
    nodes.push(sc);

    // Trashed zero-byte file and trashed duplicate must be ignored
    let mut zb_trashed = sample_node("zb_trashed", "drv_dup", "dir_movies", "Dead.bin", false);
    zb_trashed.size = 0;
    zb_trashed.trashed = true;
    nodes.push(zb_trashed);

    db.replace_drive_tree(&drive, &nodes).unwrap();

    // Insert duplicate nodes in another drive to verify drive isolation
    db.replace_drive_tree(
        &other_drive,
        &[
            sample_node("o_f1", "drv_other", "drv_other", "Dup.mkv", false),
            sample_node("o_f2", "drv_other", "drv_other", "Dup.mkv", false),
        ],
    )
    .unwrap();

    let summary = db
        .inspect_duplicate_siblings_summary("drv_dup", true)
        .unwrap();
    assert!(summary.account_read_only);
    assert_eq!(summary.total_duplicate_groups, 6);
    assert_eq!(summary.duplicate_dir_groups, 1);
    assert_eq!(summary.duplicate_file_mismatch_groups, 2); // DiffSize.mkv, DiffMd5.mkv
    assert_eq!(summary.duplicate_file_zero_groups, 1); // Broken.mkv
    assert_eq!(summary.duplicate_file_identical_groups, 2); // Notes (gdoc), Same.mkv
    assert_eq!(summary.standalone_zero_byte_files, 2); // zb_f1 + zb_solo (excludes gdoc, shortcut, trashed)
    assert_eq!(summary.empty_dirs, 2); // dir_empty_parent + dir_empty_child

    // Verify exact group ordering: dir_duplicate -> file_size_mismatch -> file_has_zero_byte -> file_identical
    let kinds_and_names: Vec<(&str, &str, &str)> = summary
        .groups
        .iter()
        .map(|g| {
            (
                g.conflict_kind.as_str(),
                g.parent_path.as_str(),
                g.name.as_str(),
            )
        })
        .collect();
    assert_eq!(
        kinds_and_names,
        vec![
            ("dir_duplicate", "/MediaDrive/Movies", "Season 1"),
            ("file_size_mismatch", "/MediaDrive/Movies", "DiffMd5.mkv"),
            ("file_size_mismatch", "/MediaDrive/Movies", "DiffSize.mkv"),
            ("file_has_zero_byte", "/MediaDrive/Movies", "Broken.mkv"),
            ("file_identical", "/MediaDrive/Movies", "Notes"),
            ("file_identical", "/MediaDrive/Movies", "Same.mkv"),
        ]
    );

    // Verify duplicate dir member sorting: direct_child_count DESC, modified_time DESC, id ASC
    let dir_grp = &summary.groups[0];
    assert_eq!(
        dir_grp.node_ids,
        vec!["dup_dir_b", "dup_dir_c", "dup_dir_a"]
    );
    assert_eq!(dir_grp.nodes[0].child_count, 2);
    assert_eq!(dir_grp.nodes[1].child_count, 1);
    assert_eq!(dir_grp.nodes[2].child_count, 1);

    // Verify file member sorting: size DESC, modified_time DESC, id ASC
    let diff_size_grp = &summary.groups[2];
    assert_eq!(diff_size_grp.node_ids, vec!["mm_f2", "mm_f1"]);
    let same_grp = &summary.groups[5];
    assert_eq!(same_grp.node_ids, vec!["id_f2", "id_f1"]);
}

#[test]
fn test_inspect_duplicate_siblings_summary_cycles_and_unresolved_ancestors() {
    let tmp = TempDir::new().unwrap();
    let db = Database::open(&tmp.path().join("dup_cycles.db"))
        .unwrap()
        .blocking();

    let drive = sample_drive("drv_cyc", "CycleDrive");
    db.upsert_drive(&drive).unwrap();

    let mut trashed_anc = sample_node("trashed_anc", "drv_cyc", "drv_cyc", "TrashedAnc", true);
    trashed_anc.trashed = true;

    let nodes = vec![
        // Empty 2-node cycle: cyc_a <-> cyc_b (2 empty dirs)
        sample_node("cyc_a", "drv_cyc", "cyc_b", "CycA", true),
        sample_node("cyc_b", "drv_cyc", "cyc_a", "CycB", true),
        // Duplicate dirs inside cyc_a (also empty -> +2 empty dirs)
        sample_node("cyc_dup_1", "drv_cyc", "cyc_a", "DupInCyc", true),
        sample_node("cyc_dup_2", "drv_cyc", "cyc_a", "DupInCyc", true),
        // Non-empty 2-node cycle: cyc_c <-> cyc_d with a file in cyc_d (0 empty dirs)
        sample_node("cyc_c", "drv_cyc", "cyc_d", "CycC", true),
        sample_node("cyc_d", "drv_cyc", "cyc_c", "CycD", true),
        sample_node("cyc_file", "drv_cyc", "cyc_d", "movie.mkv", false),
        // Self-loop directory without files (1 empty dir)
        sample_node("self_empty", "drv_cyc", "self_empty", "SelfEmpty", true),
        // Self-loop directory with a file (0 empty dirs)
        sample_node("self_full", "drv_cyc", "self_full", "SelfFull", true),
        sample_node("self_file", "drv_cyc", "self_full", "video.mkv", false),
        // Missing parent_id ("ghost_parent") with duplicate files
        sample_node("ghost_f1", "drv_cyc", "ghost_parent", "Orphan.mkv", false),
        sample_node("ghost_f2", "drv_cyc", "ghost_parent", "Orphan.mkv", false),
        // Trashed ancestor -> active child dir with duplicate files
        trashed_anc,
        sample_node(
            "under_trashed",
            "drv_cyc",
            "trashed_anc",
            "UnderTrashed",
            true,
        ),
        sample_node("ut_f1", "drv_cyc", "under_trashed", "Clip.mkv", false),
        sample_node("ut_f2", "drv_cyc", "under_trashed", "Clip.mkv", false),
    ];

    db.replace_drive_tree(&drive, &nodes).unwrap();

    let summary = db
        .inspect_duplicate_siblings_summary("drv_cyc", false)
        .unwrap();
    assert!(!summary.account_read_only);
    // Empty dirs: cyc_a, cyc_b, cyc_dup_1, cyc_dup_2, self_empty = 5
    assert_eq!(summary.empty_dirs, 5);
    assert_eq!(summary.total_duplicate_groups, 3);

    let paths: HashMap<(String, String), String> = summary
        .groups
        .iter()
        .map(|g| ((g.parent_id.clone(), g.name.clone()), g.parent_path.clone()))
        .collect();
    assert_eq!(
        paths
            .get(&("cyc_a".to_string(), "DupInCyc".to_string()))
            .map(String::as_str),
        Some("/_unresolved/cyc_a")
    );
    assert_eq!(
        paths
            .get(&("ghost_parent".to_string(), "Orphan.mkv".to_string()))
            .map(String::as_str),
        Some("/_unresolved/ghost_parent")
    );
    assert_eq!(
        paths
            .get(&("under_trashed".to_string(), "Clip.mkv".to_string()))
            .map(String::as_str),
        Some("/_unresolved/under_trashed")
    );
}

#[test]
fn test_inspect_duplicate_siblings_summary_ordering_and_500_truncation() {
    let tmp = TempDir::new().unwrap();
    let db = Database::open(&tmp.path().join("dup_500.db"))
        .unwrap()
        .blocking();

    let drive = sample_drive("drv_500", "BigDrive");
    db.upsert_drive(&drive).unwrap();

    let mut nodes = vec![
        sample_node("dir_a", "drv_500", "drv_500", "Alpha", true),
        sample_node("dir_b", "drv_500", "drv_500", "Beta", true),
    ];

    // 10 dir_duplicate groups (prio 0)
    for i in 0..10usize {
        let name = format!("DupDir_{:03}", i);
        nodes.push(sample_node(
            &format!("dd_{}_1", i),
            "drv_500",
            "dir_a",
            &name,
            true,
        ));
        nodes.push(sample_node(
            &format!("dd_{}_2", i),
            "drv_500",
            "dir_a",
            &name,
            true,
        ));
    }
    // 15 file_size_mismatch groups (prio 1)
    for i in 0..15usize {
        let name = format!("Mismatch_{:03}.mkv", i);
        let mut f1 = sample_node(&format!("mm_{}_1", i), "drv_500", "dir_a", &name, false);
        f1.size = 100;
        let mut f2 = sample_node(&format!("mm_{}_2", i), "drv_500", "dir_a", &name, false);
        f2.size = 200;
        nodes.push(f1);
        nodes.push(f2);
    }
    // 20 file_has_zero_byte groups (prio 2)
    for i in 0..20usize {
        let name = format!("Zero_{:03}.mkv", i);
        let mut f1 = sample_node(&format!("zb_{}_1", i), "drv_500", "dir_a", &name, false);
        f1.size = 0;
        let f2 = sample_node(&format!("zb_{}_2", i), "drv_500", "dir_a", &name, false);
        nodes.push(f1);
        nodes.push(f2);
    }
    // 515 file_identical groups (prio 3): 5 with count=3, 510 with count=2 split across Alpha and Beta
    for i in 0..5usize {
        let name = format!("Ident3_{:03}.mkv", i);
        for k in 0..3usize {
            nodes.push(sample_node(
                &format!("id3_{}_{}", i, k),
                "drv_500",
                "dir_b",
                &name,
                false,
            ));
        }
    }
    for i in 0..510usize {
        let parent = if i % 2 == 0 { "dir_a" } else { "dir_b" };
        let name = format!("Ident2_{:03}.mkv", i);
        nodes.push(sample_node(
            &format!("id2_{}_1", i),
            "drv_500",
            parent,
            &name,
            false,
        ));
        nodes.push(sample_node(
            &format!("id2_{}_2", i),
            "drv_500",
            parent,
            &name,
            false,
        ));
    }

    db.replace_drive_tree(&drive, &nodes).unwrap();

    let summary = db
        .inspect_duplicate_siblings_summary("drv_500", false)
        .unwrap();
    assert_eq!(summary.total_duplicate_groups, 560);
    assert_eq!(summary.duplicate_dir_groups, 10);
    assert_eq!(summary.duplicate_file_mismatch_groups, 15);
    assert_eq!(summary.duplicate_file_zero_groups, 20);
    assert_eq!(summary.duplicate_file_identical_groups, 515);
    assert_eq!(summary.groups.len(), 500);

    // First 10 must be dir_duplicate
    assert!(summary.groups[..10]
        .iter()
        .all(|g| g.conflict_kind == "dir_duplicate"));
    // Next 15 must be file_size_mismatch
    assert!(summary.groups[10..25]
        .iter()
        .all(|g| g.conflict_kind == "file_size_mismatch"));
    // Next 20 must be file_has_zero_byte
    assert!(summary.groups[25..45]
        .iter()
        .all(|g| g.conflict_kind == "file_has_zero_byte"));
    // Next 5 must be the count=3 file_identical groups
    assert!(summary.groups[45..50]
        .iter()
        .all(|g| g.conflict_kind == "file_identical" && g.count == 3));
    // Remaining 450 must be count=2 file_identical groups sorted by (parent_path ASC, name ASC):
    // All 255 Alpha groups first, then the first 195 Beta groups
    assert!(summary.groups[50..305]
        .iter()
        .all(|g| g.parent_path == "/BigDrive/Alpha" && g.count == 2));
    assert!(summary.groups[305..500]
        .iter()
        .all(|g| g.parent_path == "/BigDrive/Beta" && g.count == 2));
    assert_eq!(summary.groups[305].name, "Ident2_001.mkv");
    assert_eq!(summary.groups[499].name, "Ident2_389.mkv");
}

#[test]
fn test_inspect_duplicate_siblings_summary_query_plans_use_covering_indexes() {
    let tmp = TempDir::new().unwrap();
    let db_path = tmp.path().join("dup_eqp.db");
    let db = Database::open(&db_path).unwrap();
    // Verify idempotent re-open with CREATE INDEX IF NOT EXISTS
    drop(db);
    let db = Database::open(&db_path).unwrap().blocking();

    let drive = sample_drive("drv_eqp", "PlanDrive");
    db.upsert_drive(&drive).unwrap();
    db.replace_drive_tree(
        &drive,
        &[
            sample_node("p1", "drv_eqp", "drv_eqp", "Dir", true),
            sample_node("f1", "drv_eqp", "p1", "dup.mkv", false),
            sample_node("f2", "drv_eqp", "p1", "dup.mkv", false),
        ],
    )
    .unwrap();

    let conn = db.read_conn().unwrap();

    let explain = |sql: &str| -> Vec<String> {
        let mut stmt = conn
            .prepare(&format!("EXPLAIN QUERY PLAN {}", sql))
            .unwrap();
        stmt.query_map(params!["drv_eqp"], |r| r.get::<_, String>(3))
            .unwrap()
            .map(|r| r.unwrap())
            .collect()
    };

    // Single ordered covering-index scan must use idx_nodes_drive_active_parent_name_dir
    // with no full table scan and no temporary B-tree.
    let single_scan_plan = explain(
        "SELECT parent_id, name, is_dir, id
         FROM gd_nodes INDEXED BY idx_nodes_drive_active_parent_name_dir
         WHERE drive_id = ?1 AND trashed = 0
         ORDER BY parent_id, name, is_dir",
    );
    let single_scan_plan_joined = single_scan_plan.join(" | ");
    assert!(
        single_scan_plan_joined
            .contains("USING COVERING INDEX idx_nodes_drive_active_parent_name_dir"),
        "single dedupe scan should use covering partial index; plan was: {}",
        single_scan_plan_joined
    );
    assert!(
        !single_scan_plan_joined.contains("SCAN gd_nodes")
            && !single_scan_plan_joined.contains("USE TEMP B-TREE"),
        "single dedupe scan must avoid full table scan and temp B-tree; plan was: {}",
        single_scan_plan_joined
    );

    // Standalone zero-byte count must use partial zero-byte index
    let zb_plan = explain(
        "SELECT COUNT(*)
         FROM gd_nodes
         WHERE drive_id = ?1
           AND trashed = 0
           AND id != ?1
           AND is_dir = 0
           AND size = 0
           AND shortcut_target_id = ''
           AND mime_type NOT GLOB 'application/vnd.google-apps.*'",
    );
    let zb_plan_joined = zb_plan.join(" | ");
    assert!(
        zb_plan_joined.contains("USING COVERING INDEX idx_nodes_drive_active_zero_files"),
        "zero-byte count should use covering partial index; plan was: {}",
        zb_plan_joined
    );

    // Batched duplicate member fetch must use primary-key index lookups without table scans
    let mut member_stmt = conn
        .prepare(
            "EXPLAIN QUERY PLAN
             SELECT id, parent_id, name, mime_type, is_dir,
                    size, md5_checksum, modified_time, shortcut_target_id
             FROM gd_nodes
             WHERE id IN (?1, ?2)",
        )
        .unwrap();
    let member_plan: Vec<String> = member_stmt
        .query_map(params!["f1", "f2"], |r| r.get::<_, String>(3))
        .unwrap()
        .map(|r| r.unwrap())
        .collect();
    let member_plan_joined = member_plan.join(" | ");
    assert!(
        member_plan_joined.contains("USING INDEX sqlite_autoindex_gd_nodes_1"),
        "duplicate member batch fetch should seek by primary key; plan was: {}",
        member_plan_joined
    );
    assert!(
        !member_plan_joined.contains("SCAN gd_nodes"),
        "duplicate member batch fetch must avoid full table scan; plan was: {}",
        member_plan_joined
    );

    // browse_children must use parent-scoped partial index with no temporary B-tree
    let mut browse_stmt = conn
        .prepare(
            "EXPLAIN QUERY PLAN
             SELECT id, drive_id, parent_id, name, mime_type, is_dir, size,
                    md5_checksum, modified_time, shortcut_target_id, shortcut_target_mime, trashed
             FROM gd_nodes INDEXED BY idx_nodes_drive_parent_dir_name
             WHERE drive_id = ?1 AND parent_id = ?2 AND id != ?1 AND trashed = 0
             ORDER BY is_dir DESC, name ASC
             LIMIT 1000",
        )
        .unwrap();
    let browse_plan: Vec<String> = browse_stmt
        .query_map(params!["drv_eqp", "p1"], |r| r.get::<_, String>(3))
        .unwrap()
        .map(|r| r.unwrap())
        .collect();
    let browse_plan_joined = browse_plan.join(" | ");
    assert!(
        browse_plan_joined.contains("USING INDEX idx_nodes_drive_parent_dir_name (drive_id=? AND parent_id=?)"),
        "browse_children should use idx_nodes_drive_parent_dir_name with (drive_id=? AND parent_id=?); plan was: {}",
        browse_plan_joined
    );
    assert!(
        !browse_plan_joined.contains("USE TEMP B-TREE"),
        "browse_children must avoid temporary B-tree; plan was: {}",
        browse_plan_joined
    );

    // list_subtree_files_with_rel_path must use parent-scoped partial index with no temporary B-tree
    let mut subtree_stmt = conn
        .prepare(
            "EXPLAIN QUERY PLAN
             WITH RECURSIVE sub(id, is_dir) AS (
                 SELECT g.id, g.is_dir
                 FROM gd_nodes g
                 WHERE g.drive_id = ?1 AND g.parent_id = ?2 AND g.trashed = 0
                 UNION
                 SELECT c.id, c.is_dir
                 FROM sub s
                 CROSS JOIN gd_nodes c
                 WHERE s.is_dir = 1
                   AND c.drive_id = ?1
                   AND c.parent_id = s.id
                   AND c.trashed = 0
             )
             SELECT n.id, n.drive_id, n.parent_id, n.name, n.mime_type, n.is_dir, n.size,
                    n.md5_checksum, n.modified_time, n.shortcut_target_id, n.shortcut_target_mime, n.trashed
             FROM sub s
             CROSS JOIN gd_nodes n
             WHERE n.id = s.id",
        )
        .unwrap();
    let subtree_plan: Vec<String> = subtree_stmt
        .query_map(params!["drv_eqp", "p1"], |r| r.get::<_, String>(3))
        .unwrap()
        .map(|r| r.unwrap())
        .collect();
    let subtree_plan_joined = subtree_plan.join(" | ");
    let setup_idx = subtree_plan
        .iter()
        .position(|line| line.contains("SETUP"))
        .unwrap_or_else(|| panic!("expected SETUP in query plan: {}", subtree_plan_joined));
    let recursive_idx = subtree_plan
        .iter()
        .position(|line| line.contains("RECURSIVE STEP"))
        .unwrap_or_else(|| {
            panic!(
                "expected RECURSIVE STEP in query plan: {}",
                subtree_plan_joined
            )
        });
    let setup_plan = subtree_plan[setup_idx + 1..recursive_idx].join(" | ");
    let recursive_plan = subtree_plan[recursive_idx + 1..].join(" | ");
    assert!(
        setup_plan.contains("idx_nodes_drive_active_parent_name_dir")
            || setup_plan.contains("idx_nodes_drive_parent_dir_name"),
        "SETUP must use covering/partial drive+parent index; setup plan was: {} (full: {})",
        setup_plan,
        subtree_plan_joined
    );
    assert!(
        recursive_plan.contains("idx_nodes_drive_active_parent_name_dir")
            || recursive_plan.contains("idx_nodes_drive_parent_dir_name"),
        "RECURSIVE STEP must use covering/partial drive+parent index; recursive plan was: {} (full: {})",
        recursive_plan,
        subtree_plan_joined
    );
    assert!(
        !subtree_plan_joined.contains("idx_nodes_parent"),
        "list_subtree_files_with_rel_path must not fall back to idx_nodes_parent; plan was: {}",
        subtree_plan_joined
    );
    assert!(
        !subtree_plan_joined.contains("SCAN n"),
        "list_subtree_files_with_rel_path outer join must not full-scan gd_nodes n; plan was: {}",
        subtree_plan_joined
    );
    assert!(
        !subtree_plan_joined.contains("AUTOMATIC COVERING INDEX"),
        "list_subtree_files_with_rel_path must not build an automatic covering index; plan was: {}",
        subtree_plan_joined
    );
    assert!(
        !subtree_plan_joined.contains("USE TEMP B-TREE"),
        "list_subtree_files_with_rel_path must avoid temporary B-tree; plan was: {}",
        subtree_plan_joined
    );
}

#[tokio::test]
async fn test_inspect_duplicate_siblings_summary_concurrent_run_blocking() {
    let tmp = TempDir::new().unwrap();
    let db = Database::open(&tmp.path().join("dup_concurrent.db")).unwrap();
    let drive = sample_drive("drv_conc", "ConcDrive");
    db.upsert_drive(&drive).await.unwrap();

    let mut nodes = vec![sample_node(
        "dir_root_c",
        "drv_conc",
        "drv_conc",
        "Media",
        true,
    )];
    for i in 0..50usize {
        nodes.push(sample_node(
            &format!("unique_{}", i),
            "drv_conc",
            "dir_root_c",
            &format!("Unique_{}.mkv", i),
            false,
        ));
    }
    nodes.push(sample_node(
        "dup_1",
        "drv_conc",
        "dir_root_c",
        "Clash.mkv",
        false,
    ));
    nodes.push(sample_node(
        "dup_2",
        "drv_conc",
        "dir_root_c",
        "Clash.mkv",
        false,
    ));
    db.replace_drive_tree(&drive, &nodes).await.unwrap();

    let concurrency = READER_POOL_SIZE * 3; // 18 concurrent requests > 6 reader pool connections
    let mut join_set = tokio::task::JoinSet::new();
    for _ in 0..concurrency {
        let db_c = db.clone();
        join_set.spawn(async move {
            let summary = db_c
                .run_blocking(|db| db.inspect_duplicate_siblings_summary("drv_conc", false))
                .await
                .unwrap();
            assert_eq!(summary.total_duplicate_groups, 1);
            assert_eq!(summary.groups.len(), 1);
            assert_eq!(summary.groups[0].parent_path, "/ConcDrive/Media");
        });
    }

    // Concurrent writer updating unrelated kv entries while duplicate inspections run
    let db_w = db.clone();
    join_set.spawn(async move {
        db_w.run_blocking_write(|db| {
            for i in 0..20 {
                db.set_kv("dup_conc_tick", &format!("{}", i))?;
            }
            Ok(())
        })
        .await
        .unwrap();
    });

    while let Some(res) = join_set.join_next().await {
        res.expect("concurrent duplicate inspection task must succeed");
    }
}

#[test]
fn test_inspect_duplicate_siblings_summary_empty_unicode_and_conflicting_keys() {
    let tmp = TempDir::new().unwrap();
    let db = Database::open(&tmp.path().join("dup_unicode_keys.db"))
        .unwrap()
        .blocking();

    // Nonexistent drive and empty drive return zeroed summaries.
    let missing_summary = db
        .inspect_duplicate_siblings_summary("drv_nonexistent", false)
        .unwrap();
    assert_eq!(missing_summary.total_duplicate_groups, 0);
    assert_eq!(missing_summary.empty_dirs, 0);
    assert_eq!(missing_summary.standalone_zero_byte_files, 0);
    assert!(missing_summary.groups.is_empty());

    let drive = sample_drive("drv_du", "媒體庫🎬");
    db.upsert_drive(&drive).unwrap();
    db.replace_drive_tree(&drive, &[]).unwrap();
    let empty_summary = db
        .inspect_duplicate_siblings_summary("drv_du", false)
        .unwrap();
    assert_eq!(empty_summary.total_duplicate_groups, 0);
    assert_eq!(empty_summary.empty_dirs, 0);
    assert!(empty_summary.groups.is_empty());

    // Populate conflicting keys:
    // - A single file and a single dir sharing the exact same (parent_id, name) must NOT collide.
    // - Case-only differences ("Movie.mkv" vs "movie.mkv") must remain distinct keys.
    // - Two dirs AND two files sharing the exact same Unicode/special name produce 2 separate groups.
    // - All-zero-byte duplicate group classifies as file_has_zero_byte and increments standalone_zero_byte_files.
    let mut z_all_1 = sample_node("z_all_1", "drv_du", "dir_uni", "空ファイル.mkv", false);
    z_all_1.size = 0;
    let mut z_all_2 = sample_node("z_all_2", "drv_du", "dir_uni", "空ファイル.mkv", false);
    z_all_2.size = 0;

    let nodes = vec![
        sample_node("dir_uni", "drv_du", "drv_du", "Sci/Fi 'Special' 🎬", true),
        sample_node("clash_dir_only", "drv_du", "dir_uni", "SoloClash", true),
        sample_node("clash_file_only", "drv_du", "dir_uni", "SoloClash", false),
        sample_node("case_upper", "drv_du", "dir_uni", "Movie.mkv", false),
        sample_node("case_lower", "drv_du", "dir_uni", "movie.mkv", false),
        sample_node("both_dir_1", "drv_du", "dir_uni", "重名🎬", true),
        sample_node("both_dir_2", "drv_du", "dir_uni", "重名🎬", true),
        sample_node("both_file_1", "drv_du", "dir_uni", "重名🎬", false),
        sample_node("both_file_2", "drv_du", "dir_uni", "重名🎬", false),
        z_all_1,
        z_all_2,
    ];
    db.replace_drive_tree(&drive, &nodes).unwrap();

    let summary = db
        .inspect_duplicate_siblings_summary("drv_du", false)
        .unwrap();
    assert_eq!(summary.total_duplicate_groups, 3);
    assert_eq!(summary.duplicate_dir_groups, 1);
    assert_eq!(summary.duplicate_file_zero_groups, 1);
    assert_eq!(summary.duplicate_file_identical_groups, 1);
    assert_eq!(summary.duplicate_file_mismatch_groups, 0);
    assert_eq!(summary.standalone_zero_byte_files, 2);

    let expected_parent_path = "/媒體庫🎬/Sci\u{FF0F}Fi 'Special' 🎬";
    let group_tuples: Vec<(&str, bool, &str, &str)> = summary
        .groups
        .iter()
        .map(|g| {
            (
                g.conflict_kind.as_str(),
                g.is_dir,
                g.parent_path.as_str(),
                g.name.as_str(),
            )
        })
        .collect();
    assert_eq!(
        group_tuples,
        vec![
            ("dir_duplicate", true, expected_parent_path, "重名🎬"),
            (
                "file_has_zero_byte",
                false,
                expected_parent_path,
                "空ファイル.mkv"
            ),
            ("file_identical", false, expected_parent_path, "重名🎬"),
        ]
    );
}
