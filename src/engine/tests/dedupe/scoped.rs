use super::*;
use crate::models::*;

#[tokio::test]
async fn test_scoped_dedupe_matches_full_drive_across_all_policies() {
    let (_tmp_dir, db, coord) = open_test_coordinator("test.db");

    let acc = make_oauth_account("acc_ro", "ReadOnlyEquiv", "ro@test.local", true);
    db.upsert_account(&acc).await.unwrap();

    let drive = make_drive_record("drv_equiv", "acc_ro", "MediaDrive", "100");
    db.upsert_drive(&drive).await.unwrap();

    let mk_dir =
        |id: &str, pid: &str, name: &str, mt: i64| make_dir_node("drv_equiv", id, pid, name, mt);
    let mk_file = |id: &str, pid: &str, name: &str, size: i64, md5: &str, mt: i64| {
        make_file_node("drv_equiv", id, pid, name, size, md5, mt)
    };

    let nodes = vec![
        // Duplicate intermediate parent + duplicate target scope roots
        mk_dir("media_a", "drv_equiv", "Media", 10),
        mk_dir("media_b", "drv_equiv", "Media", 20),
        mk_dir("mov_a1", "media_a", "Movies", 10),
        mk_dir("mov_a2", "media_a", "Movies", 20),
        mk_dir("mov_b1", "media_b", "Movies", 30),
        mk_dir("sub_1", "mov_a1", "SciFi", 10),
        mk_dir("sub_2", "mov_a2", "SciFi", 20),
        mk_dir("empty_sub", "mov_b1", "EmptyDir", 15),
        // Identical files across duplicate dirs
        mk_file("f_id_1", "sub_1", "E01.mkv", 2000, "md5_same", 10),
        mk_file("f_id_2", "sub_2", "E01.mkv", 2000, "md5_same", 25),
        // Size-mismatch files with an existing "(1)" sibling to exercise RenameKeepAll
        mk_file("f_mm_big", "sub_1", "E02.mkv", 3000, "md5_big", 10),
        mk_file("f_mm_small", "sub_2", "E02.mkv", 1200, "md5_small", 50),
        mk_file("f_mm_sib", "sub_1", "E02 (1).mkv", 900, "md5_sib", 12),
        // Standalone zero-byte file and paired zero-byte file
        mk_file("f_zero_solo", "mov_b1", "broken.mkv", 0, "", 15),
        mk_file("f_zero_pair_ok", "mov_a1", "E03.mkv", 800, "md5_e03", 10),
        mk_file("f_zero_pair_0", "mov_a2", "E03.mkv", 0, "", 30),
        // Direct duplicate files under a single folder for file-prefix testing
        mk_dir("single_parent", "drv_equiv", "SingleDir", 10),
        mk_file("sf_1", "single_parent", "clip.mkv", 5000, "md5_c1", 10),
        mk_file("sf_2", "single_parent", "clip.mkv", 1500, "md5_c2", 40),
        mk_file(
            "sf_sib",
            "single_parent",
            "clip (1).mkv",
            700,
            "md5_csib",
            12,
        ),
        // Out-of-scope duplicates that must never affect scoped results
        mk_dir("other_1", "drv_equiv", "Outside", 10),
        mk_dir("other_2", "drv_equiv", "Outside", 20),
        mk_file("other_f1", "other_1", "out.mkv", 100, "md5_o", 10),
        mk_file("other_f2", "other_2", "out.mkv", 100, "md5_o", 20),
        mk_file("other_z", "other_1", "out_zero.mkv", 0, "", 10),
    ];
    db.replace_drive_tree(&drive, &nodes).await.unwrap();

    let all_nodes = db.list_all_drive_nodes("drv_equiv").await.unwrap();
    let prefixes = ["/Media/Movies", "/SingleDir/clip.mkv", "/NonExistent/Path"];
    let policies = [
        SizeMismatchPolicy::KeepLargest,
        SizeMismatchPolicy::KeepNewestValid,
        SizeMismatchPolicy::SmartByType,
        SizeMismatchPolicy::RenameKeepAll,
        SizeMismatchPolicy::Skip,
    ];

    let assert_reports_equal = |a: &DriveDedupeReport, b: &DriveDedupeReport, ctx: &str| {
        assert_eq!(a.drive_id, b.drive_id, "drive_id mismatch ({ctx})");
        assert_eq!(a.drive_name, b.drive_name, "drive_name mismatch ({ctx})");
        assert_eq!(a.dry_run, b.dry_run, "dry_run mismatch ({ctx})");
        assert_eq!(a.dirs_merged, b.dirs_merged, "dirs_merged mismatch ({ctx})");
        assert_eq!(
            a.children_moved, b.children_moved,
            "children_moved mismatch ({ctx})"
        );
        assert_eq!(
            a.duplicate_dirs_trashed, b.duplicate_dirs_trashed,
            "duplicate_dirs_trashed mismatch ({ctx})"
        );
        assert_eq!(
            a.identical_files_trashed, b.identical_files_trashed,
            "identical_files_trashed mismatch ({ctx})"
        );
        assert_eq!(
            a.mismatch_files_trashed, b.mismatch_files_trashed,
            "mismatch_files_trashed mismatch ({ctx})"
        );
        assert_eq!(
            a.mismatch_files_renamed, b.mismatch_files_renamed,
            "mismatch_files_renamed mismatch ({ctx})"
        );
        assert_eq!(
            a.mismatch_groups_skipped, b.mismatch_groups_skipped,
            "mismatch_groups_skipped mismatch ({ctx})"
        );
        assert_eq!(
            a.zero_byte_files_trashed, b.zero_byte_files_trashed,
            "zero_byte_files_trashed mismatch ({ctx})"
        );
        assert_eq!(
            a.empty_dirs_trashed, b.empty_dirs_trashed,
            "empty_dirs_trashed mismatch ({ctx})"
        );
        assert_eq!(
            a.remaining_duplicate_groups, b.remaining_duplicate_groups,
            "remaining_duplicate_groups mismatch ({ctx})"
        );
        assert_eq!(a.errors, b.errors, "errors mismatch ({ctx})");
        let mut a_actions: Vec<(&str, &str, &str, &str)> = a
            .actions
            .iter()
            .map(|x| {
                (
                    x.kind.as_str(),
                    x.path.as_str(),
                    x.node_id.as_str(),
                    x.detail.as_str(),
                )
            })
            .collect();
        let mut b_actions: Vec<(&str, &str, &str, &str)> = b
            .actions
            .iter()
            .map(|x| {
                (
                    x.kind.as_str(),
                    x.path.as_str(),
                    x.node_id.as_str(),
                    x.detail.as_str(),
                )
            })
            .collect();
        a_actions.sort_unstable();
        b_actions.sort_unstable();
        assert_eq!(a_actions, b_actions, "actions mismatch ({ctx})");
    };

    for prefix in prefixes {
        for policy in policies {
            let opts = DriveDedupeOptions {
                dry_run: true,
                path_prefix: prefix.to_string(),
                merge_duplicate_dirs: true,
                dedupe_identical_files: true,
                size_mismatch_policy: policy,
                clean_zero_byte_files: true,
                clean_empty_dirs: true,
                ..Default::default()
            };

            let scoped_report = coord
                .reconcile_drive_duplicates("drv_equiv", &opts)
                .await
                .unwrap();

            let (full_report, _) = coord
                .execute_dedupe_on_nodes(crate::engine::dedupe::DedupeExecutionContext {
                    drive: &drive,
                    pool: make_dry_run_pool_config(
                        vec![acc.clone()],
                        PoolScheduleStrategy::LeastInflight,
                        60,
                    ),
                    nodes_vec: all_nodes.clone(),
                    opts: &opts,
                    control: None,
                    job_id: None,
                })
                .await
                .unwrap();

            assert_reports_equal(
                &scoped_report,
                &full_report,
                &format!("prefix={prefix}, policy={policy:?}"),
            );
        }
    }
}

#[tokio::test]
async fn test_scoped_dedupe_loads_only_target_subtree_from_50k_drive() {
    let (_tmp_dir, db, coord) = open_test_coordinator("test.db");

    let acc = make_oauth_account("acc_50k", "ReadOnly50k", "ro50k@test.local", true);
    db.upsert_account(&acc).await.unwrap();

    let drive = make_drive_record("drv_50k", "acc_50k", "LargeDrive", "100");
    db.upsert_drive(&drive).await.unwrap();

    let mk_dir = |id: &str, pid: &str, name: &str| make_dir_node("drv_50k", id, pid, name, 100);
    let mk_file = |id: &str, pid: &str, name: &str, size: i64, md5: &str| {
        make_file_node("drv_50k", id, pid, name, size, md5, 100)
    };

    let mut nodes = Vec::with_capacity(50_010);
    nodes.push(mk_dir("d_media", "drv_50k", "Media"));
    nodes.push(mk_dir("d_target", "d_media", "Target"));

    // 100 nodes inside /LargeDrive/Media/Target (including 2 identical duplicates and 1 zero-byte file).
    nodes.push(mk_file("t_dup_1", "d_target", "dup.mkv", 4096, "md5_tdup"));
    nodes.push(mk_file("t_dup_2", "d_target", "dup.mkv", 4096, "md5_tdup"));
    nodes.push(mk_file("t_zero", "d_target", "zero.mkv", 0, ""));
    for i in 0..97usize {
        nodes.push(mk_file(
            &format!("t_file_{i}"),
            "d_target",
            &format!("item_{i:03}.mkv"),
            1024 + i as i64,
            "md5_u",
        ));
    }

    // 49,900 background nodes outside /LargeDrive/Media/Target across 100 sibling folders.
    let bg_folders = 100usize;
    let files_per_folder = 498usize;
    for f in 0..bg_folders {
        let fid = format!("bg_dir_{f}");
        nodes.push(mk_dir(&fid, "d_media", &format!("Other_{f:03}")));
        for j in 0..files_per_folder {
            nodes.push(mk_file(
                &format!("bg_f_{f}_{j}"),
                &fid,
                &format!("movie_{j:03}.mkv"),
                2048,
                "md5_bg",
            ));
        }
    }
    assert!(nodes.len() >= 50_000);
    db.replace_drive_tree(&drive, &nodes).await.unwrap();

    // Regression assertion: scoped load must return only root + ancestors + target subtree (< 200 rows).
    let t_scoped_start = std::time::Instant::now();
    let scoped_nodes = db
        .list_drive_nodes_for_scope("drv_50k", &["Media", "Target"])
        .await
        .unwrap();
    let scoped_query_ms = t_scoped_start.elapsed().as_secs_f64() * 1000.0;
    assert_eq!(scoped_nodes.len(), 103);
    assert!(
        scoped_nodes.len() < 200,
        "scoped snapshot must not load the full drive (got {} rows)",
        scoped_nodes.len()
    );

    let opts = DriveDedupeOptions {
        dry_run: true,
        path_prefix: "/Media/Target".into(),
        merge_duplicate_dirs: true,
        dedupe_identical_files: true,
        clean_zero_byte_files: true,
        clean_empty_dirs: true,
        ..Default::default()
    };

    let t_scoped_total = std::time::Instant::now();
    let scoped_report = coord
        .reconcile_drive_duplicates("drv_50k", &opts)
        .await
        .unwrap();
    let scoped_total_ms = t_scoped_total.elapsed().as_secs_f64() * 1000.0;

    let t_full_start = std::time::Instant::now();
    let full_nodes = db.list_all_drive_nodes("drv_50k").await.unwrap();
    let full_query_ms = t_full_start.elapsed().as_secs_f64() * 1000.0;
    let (full_report, _) = coord
        .execute_dedupe_on_nodes(crate::engine::dedupe::DedupeExecutionContext {
            drive: &drive,
            pool: make_dry_run_pool_config(vec![acc], PoolScheduleStrategy::LeastInflight, 60),
            nodes_vec: full_nodes.clone(),
            opts: &opts,
            control: None,
            job_id: None,
        })
        .await
        .unwrap();
    let full_total_ms = t_full_start.elapsed().as_secs_f64() * 1000.0;

    eprintln!(
        "[50k-bench] full_rows={} full_query_ms={:.2} full_total_ms={:.2} | scoped_rows={} scoped_query_ms={:.2} scoped_total_ms={:.2}",
        full_nodes.len(),
        full_query_ms,
        full_total_ms,
        scoped_nodes.len(),
        scoped_query_ms,
        scoped_total_ms
    );

    assert_eq!(scoped_report.identical_files_trashed, 1);
    assert_eq!(scoped_report.zero_byte_files_trashed, 1);
    assert_eq!(
        scoped_report.identical_files_trashed,
        full_report.identical_files_trashed
    );
    assert_eq!(
        scoped_report.zero_byte_files_trashed,
        full_report.zero_byte_files_trashed
    );
    assert_eq!(
        scoped_report.remaining_duplicate_groups,
        full_report.remaining_duplicate_groups
    );
}
