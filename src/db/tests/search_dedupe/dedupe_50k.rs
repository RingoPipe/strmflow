use crate::db::test_helpers::*;
use crate::db::*;
use rusqlite::params;
use tempfile::TempDir;

fn build_50k_dedupe_fixture(db: &BlockingWriteDb) {
    let drive = sample_drive("bench_drive", "BenchDrive");
    db.upsert_drive(&drive).unwrap();

    // Build a 50,801-row drive in gd_nodes (1 root row created by replace_drive_tree + 50,800 nodes)
    // covering all duplicate categories, empty directories, zero-byte edge cases, and trashed rows.
    let mut nodes: Vec<CloudNode> = Vec::with_capacity(50_800);

    // 50 shows x 5 seasons = 300 active folders
    for s in 0..50usize {
        let show_id = format!("show_{:03}", s);
        nodes.push(sample_node(
            &show_id,
            "bench_drive",
            "bench_drive",
            &format!("Series {:03}", s),
            true,
        ));
        for sea in 0..5usize {
            let sea_id = format!("show_{:03}_s{:02}", s, sea);
            nodes.push(sample_node(
                &sea_id,
                "bench_drive",
                &show_id,
                &format!("Season {:02}", sea + 1),
                true,
            ));
        }
    }

    // 10 empty dirs (5 parent-child empty chains)
    for e in 0..5usize {
        let ep = format!("empty_parent_{:02}", e);
        let ec = format!("empty_child_{:02}", e);
        nodes.push(sample_node(
            &ep,
            "bench_drive",
            "bench_drive",
            &format!("EmptyParent {:02}", e),
            true,
        ));
        nodes.push(sample_node(
            &ec,
            "bench_drive",
            &ep,
            &format!("EmptyChild {:02}", e),
            true,
        ));
    }

    // 2 dir_duplicate groups (4 dirs total; one of each pair has 2 children, the other is empty -> +2 empty dirs)
    for d in 0..2usize {
        let parent = format!("show_{:03}", d);
        let a_id = format!("dup_dir_{}_a", d);
        let b_id = format!("dup_dir_{}_b", d);
        let mut da = sample_node(&a_id, "bench_drive", &parent, "Specials", true);
        da.modified_time = 200;
        let mut db_node = sample_node(&b_id, "bench_drive", &parent, "Specials", true);
        db_node.modified_time = 100;
        nodes.push(da);
        nodes.push(db_node);
        nodes.push(sample_node(
            &format!("dup_dir_{}_child1", d),
            "bench_drive",
            &a_id,
            "OVA1.mkv",
            false,
        ));
        nodes.push(sample_node(
            &format!("dup_dir_{}_child2", d),
            "bench_drive",
            &a_id,
            "OVA2.mkv",
            false,
        ));
    }

    // 3 file_size_mismatch groups (2 size mismatches + 1 MD5 mismatch)
    for m in 0..2usize {
        let parent = format!("show_{:03}_s00", m);
        let mut f1 = sample_node(
            &format!("mm_{}_1", m),
            "bench_drive",
            &parent,
            "Mismatch.mkv",
            false,
        );
        f1.size = 1_000;
        let mut f2 = sample_node(
            &format!("mm_{}_2", m),
            "bench_drive",
            &parent,
            "Mismatch.mkv",
            false,
        );
        f2.size = 5_000;
        nodes.push(f1);
        nodes.push(f2);
    }
    let mut md5_1 = sample_node(
        "mm_md5_1",
        "bench_drive",
        "show_002_s00",
        "Md5Diff.mkv",
        false,
    );
    md5_1.size = 4_096;
    md5_1.md5_checksum = "aaa111".to_string();
    let mut md5_2 = sample_node(
        "mm_md5_2",
        "bench_drive",
        "show_002_s00",
        "Md5Diff.mkv",
        false,
    );
    md5_2.size = 4_096;
    md5_2.md5_checksum = "bbb222".to_string();
    nodes.push(md5_1);
    nodes.push(md5_2);

    // 2 file_has_zero_byte groups (contributes 2 to standalone_zero_byte_files)
    for z in 0..2usize {
        let parent = format!("show_{:03}_s01", z);
        let mut z1 = sample_node(
            &format!("zb_grp_{}_1", z),
            "bench_drive",
            &parent,
            "ZeroBroken.mkv",
            false,
        );
        z1.size = 0;
        let mut z2 = sample_node(
            &format!("zb_grp_{}_2", z),
            "bench_drive",
            &parent,
            "ZeroBroken.mkv",
            false,
        );
        z2.size = 2_048;
        nodes.push(z1);
        nodes.push(z2);
    }

    // 3 file_identical groups (2 regular files + 1 Google Doc pair which is NOT zero-byte)
    for k in 0..2usize {
        let parent = format!("show_{:03}_s02", k);
        let mut i1 = sample_node(
            &format!("ident_{}_1", k),
            "bench_drive",
            &parent,
            "Clone.mkv",
            false,
        );
        i1.size = 8_192;
        i1.md5_checksum = "same_md5".to_string();
        i1.modified_time = 100;
        let mut i2 = sample_node(
            &format!("ident_{}_2", k),
            "bench_drive",
            &parent,
            "Clone.mkv",
            false,
        );
        i2.size = 8_192;
        i2.md5_checksum = "same_md5".to_string();
        i2.modified_time = 200;
        nodes.push(i1);
        nodes.push(i2);
    }
    let mut gdoc1 = sample_node("gdoc_dup_1", "bench_drive", "show_002_s02", "Notes", false);
    gdoc1.size = 0;
    gdoc1.mime_type = "application/vnd.google-apps.document".to_string();
    let mut gdoc2 = sample_node("gdoc_dup_2", "bench_drive", "show_002_s02", "Notes", false);
    gdoc2.size = 0;
    gdoc2.mime_type = "application/vnd.google-apps.document".to_string();
    nodes.push(gdoc1);
    nodes.push(gdoc2);

    // 2 standalone 0-byte files + 1 0-byte shortcut (excluded) + 2 trashed files (excluded)
    for s in 0..2usize {
        let mut solo = sample_node(
            &format!("zb_solo_{}", s),
            "bench_drive",
            "show_003_s00",
            &format!("SoloZero_{}.bin", s),
            false,
        );
        solo.size = 0;
        nodes.push(solo);
    }
    let mut sc = sample_node(
        "sc_zero",
        "bench_drive",
        "show_003_s00",
        "ZeroShortcut.lnk",
        false,
    );
    sc.size = 0;
    sc.shortcut_target_id = "show_000_s00".to_string();
    nodes.push(sc);

    for t in 0..2usize {
        let mut tr = sample_node(
            &format!("trashed_{}", t),
            "bench_drive",
            "show_003_s01",
            "TrashedDup.mkv",
            false,
        );
        tr.size = 0;
        tr.trashed = true;
        nodes.push(tr);
    }

    // Fill remaining nodes up to 50,800 (50,801 total rows in gd_nodes including root)
    let mut seq = 0usize;
    while nodes.len() < 50_800 {
        let s = seq % 50;
        let sea = (seq / 50) % 5;
        let parent = format!("show_{:03}_s{:02}", s, sea);
        nodes.push(sample_node(
            &format!("uniq_{:05}", seq),
            "bench_drive",
            &parent,
            &format!("Episode_{:05}.mkv", seq),
            false,
        ));
        seq += 1;
    }
    assert_eq!(nodes.len(), 50_800);
    db.replace_drive_tree(&drive, &nodes).unwrap();

    // Confirm exact 50,801 rows in gd_nodes (50,800 nodes + 1 drive root)
    let row_count: i64 = db
        .read_conn()
        .unwrap()
        .query_row(
            "SELECT COUNT(*) FROM gd_nodes WHERE drive_id = 'bench_drive'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(row_count, 50_801);
}

#[test]
fn test_inspect_duplicate_siblings_summary_50k_parity() {
    let tmp = TempDir::new().unwrap();
    let db = Database::open(&tmp.path().join("dup_50k_parity.db"))
        .unwrap()
        .blocking();
    build_50k_dedupe_fixture(&db);

    let summary = db
        .inspect_duplicate_siblings_summary("bench_drive", false)
        .unwrap();
    assert_eq!(summary.total_duplicate_groups, 10);
    assert_eq!(summary.duplicate_dir_groups, 2);
    assert_eq!(summary.duplicate_file_mismatch_groups, 3);
    assert_eq!(summary.duplicate_file_zero_groups, 2);
    assert_eq!(summary.duplicate_file_identical_groups, 3);
    assert_eq!(summary.standalone_zero_byte_files, 4);
    assert_eq!(summary.empty_dirs, 12);
    assert_eq!(summary.groups.len(), 10);

    // Verify priority ordering, paths, and direct child counts on dir_duplicate groups
    assert_eq!(summary.groups[0].conflict_kind, "dir_duplicate");
    assert_eq!(summary.groups[0].parent_path, "/BenchDrive/Series 000");
    assert_eq!(
        summary.groups[0].node_ids,
        vec!["dup_dir_0_a", "dup_dir_0_b"]
    );
    assert_eq!(summary.groups[0].nodes[0].child_count, 2);
    assert_eq!(summary.groups[0].nodes[1].child_count, 0);
    assert_eq!(summary.groups[1].conflict_kind, "dir_duplicate");
    assert_eq!(summary.groups[1].parent_path, "/BenchDrive/Series 001");
    assert_eq!(summary.groups[1].nodes[0].child_count, 2);
    assert_eq!(summary.groups[1].nodes[1].child_count, 0);
}

#[test]
#[ignore = "wall-clock 50k dedupe latency benchmark; run with cargo test --release -- --ignored"]
fn test_inspect_duplicate_siblings_summary_50k_latency_benchmark() {
    let tmp = TempDir::new().unwrap();
    let db = Database::open(&tmp.path().join("dup_50k.db"))
        .unwrap()
        .blocking();
    build_50k_dedupe_fixture(&db);

    // Warmup
    let warmup = db
        .inspect_duplicate_siblings_summary("bench_drive", false)
        .unwrap();
    assert_eq!(warmup.total_duplicate_groups, 10);
    assert_eq!(warmup.empty_dirs, 12);

    let rounds = 11usize;
    let mut elapsed_us = Vec::with_capacity(rounds);
    for _ in 0..rounds {
        let t0 = std::time::Instant::now();
        let s = db
            .inspect_duplicate_siblings_summary("bench_drive", false)
            .unwrap();
        assert_eq!(s.total_duplicate_groups, 10);
        assert_eq!(s.empty_dirs, 12);
        elapsed_us.push(t0.elapsed().as_micros());
    }
    elapsed_us.sort_unstable();
    let median_ms = elapsed_us[rounds / 2] as f64 / 1000.0;
    eprintln!(
        "[50,801-node dedupe bench] median = {:.2} ms (min = {:.2} ms, max = {:.2} ms)",
        median_ms,
        elapsed_us[0] as f64 / 1000.0,
        elapsed_us[rounds - 1] as f64 / 1000.0
    );
    assert!(
        median_ms < 100.0,
        "50,801-node inspect_duplicate_siblings_summary median ({:.2} ms) should stay below 100 ms",
        median_ms
    );
}

#[test]
fn test_active_descendants_recursive_query_plan_uses_partial_parent_index() {
    let tmp = TempDir::new().unwrap();
    let db = Database::open(&tmp.path().join("eqp_descendants.db")).unwrap();
    let bdb = db.blocking();
    let conn = bdb.read_conn().unwrap();

    let assert_plan = |label: &str, plan: &[String]| {
        let joined = plan.join(" | ");
        let setup_idx = plan
            .iter()
            .position(|line| line.contains("SETUP"))
            .unwrap_or_else(|| panic!("{label}: expected SETUP in query plan: {joined}"));
        let recursive_idx = plan
            .iter()
            .position(|line| line.contains("RECURSIVE STEP"))
            .unwrap_or_else(|| panic!("{label}: expected RECURSIVE STEP in query plan: {joined}"));
        let setup_plan = plan[setup_idx + 1..recursive_idx].join(" | ");
        let recursive_plan = plan[recursive_idx + 1..].join(" | ");
        assert!(
            setup_plan.contains("idx_nodes_drive_active_parent_name_dir")
                || setup_plan.contains("idx_nodes_drive_parent_dir_name"),
            "{label}: SETUP must use covering/partial drive+parent index; setup={setup_plan} (full={joined})"
        );
        assert!(
            recursive_plan.contains("idx_nodes_drive_active_parent_name_dir")
                || recursive_plan.contains("idx_nodes_drive_parent_dir_name"),
            "{label}: RECURSIVE STEP must use covering/partial drive+parent index; recursive={recursive_plan} (full={joined})"
        );
        assert!(
            !joined.contains("idx_nodes_parent"),
            "{label}: must not fall back to idx_nodes_parent; plan={joined}"
        );
        assert!(
            !joined.contains("SCAN n"),
            "{label}: outer join must seek gd_nodes n by primary key; plan={joined}"
        );
        assert!(
            !joined.contains("AUTOMATIC COVERING INDEX"),
            "{label}: must not build an automatic covering index; plan={joined}"
        );
        assert!(
            !joined.contains("USE TEMP B-TREE"),
            "{label}: must avoid temporary B-tree; plan={joined}"
        );
    };

    let mut single_stmt = conn
        .prepare(
            "EXPLAIN QUERY PLAN
             WITH RECURSIVE sub(id, is_dir) AS (
                 SELECT g.id, g.is_dir
                 FROM gd_nodes g
                 WHERE g.drive_id = ?1
                   AND g.parent_id = ?2
                   AND g.trashed = 0
                   AND g.id != ?1
                 UNION
                 SELECT c.id, c.is_dir
                 FROM sub s
                 CROSS JOIN gd_nodes c
                 WHERE s.is_dir = 1
                   AND c.drive_id = ?1
                   AND c.parent_id = s.id
                   AND c.trashed = 0
                   AND c.id != ?1
             )
             SELECT n.id, n.drive_id, n.parent_id, n.name, n.mime_type, n.is_dir, n.size,
                    n.md5_checksum, n.modified_time, n.shortcut_target_id, n.shortcut_target_mime, n.trashed
             FROM sub s
             CROSS JOIN gd_nodes n
             WHERE n.id = s.id",
        )
        .unwrap();
    let single_plan: Vec<String> = single_stmt
        .query_map(params!["drv_eqp", "p1"], |r| r.get::<_, String>(3))
        .unwrap()
        .map(|r| r.unwrap())
        .collect();
    assert_plan("single-root active descendants", &single_plan);

    let mut multi_stmt = conn
        .prepare(
            "EXPLAIN QUERY PLAN
             WITH RECURSIVE sub(id, is_dir) AS (
                 SELECT g.id, g.is_dir
                 FROM gd_nodes g
                 WHERE g.drive_id = ?1
                   AND g.parent_id IN (?2, ?3)
                   AND g.trashed = 0
                   AND g.id != ?1
                 UNION
                 SELECT c.id, c.is_dir
                 FROM sub s
                 CROSS JOIN gd_nodes c
                 WHERE s.is_dir = 1
                   AND c.drive_id = ?1
                   AND c.parent_id = s.id
                   AND c.trashed = 0
                   AND c.id != ?1
             )
             SELECT n.id, n.drive_id, n.parent_id, n.name, n.mime_type, n.is_dir, n.size,
                    n.md5_checksum, n.modified_time, n.shortcut_target_id, n.shortcut_target_mime, n.trashed
             FROM sub s
             CROSS JOIN gd_nodes n
             WHERE n.id = s.id",
        )
        .unwrap();
    let multi_plan: Vec<String> = multi_stmt
        .query_map(params!["drv_eqp", "p1", "p2"], |r| r.get::<_, String>(3))
        .unwrap()
        .map(|r| r.unwrap())
        .collect();
    assert_plan("multi-root active descendants", &multi_plan);
}
