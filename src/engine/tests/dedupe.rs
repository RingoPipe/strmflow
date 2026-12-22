use super::*;
use crate::db::Database;
use crate::gdrive::GoogleDriveHub;
use crate::integrations::IntegrationDispatcher;
use crate::models::*;
use chrono::Utc;
use std::collections::HashMap;
use std::sync::Arc;

#[tokio::test]
async fn test_reconcile_drive_duplicates_all_edge_cases_and_policies() {
    let _tmp_dir_guard = tempfile::TempDir::new().unwrap();
    let tmp_dir = _tmp_dir_guard.path().to_path_buf();
    let db = Database::open(&tmp_dir.join("test.db")).unwrap();
    let gdrive = GoogleDriveHub::new("", 4.0).unwrap();
    let dispatcher = IntegrationDispatcher::new().unwrap();
    let coord = SyncCoordinator::new(db.clone(), gdrive, dispatcher);

    let acc = GoogleAccount {
        id: "acc_ro".into(),
        name: "ReadOnlyTest".into(),
        email: "ro@test.local".into(),
        auth_type: GoogleAuthType::OAuth,
        client_id: "cid".into(),
        client_secret: "csec".into(),
        refresh_token: "rt".into(),
        sa_private_key: String::new(),
        sa_project_id: String::new(),
        sa_token_uri: String::new(),
        oauth_scopes: String::new(),
        qps_limit: None,
        enabled: true,
        read_only_lock: true,
        created_at: Utc::now(),
    };
    db.upsert_account(&acc).await.unwrap();

    let drive = DriveRecord {
        drive_id: "drv1".into(),
        account_id: "acc_ro".into(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        drive_name: "pilipili2".into(),
        remark: String::new(),
        is_team_drive: true,
        start_page_token: "100".into(),
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        total_nodes: 0,
        last_full_sync_at: None,
        last_inc_sync_at: None,
    };
    db.upsert_drive(&drive).await.unwrap();

    let mk_dir = |id: &str, pid: &str, name: &str, mt: i64| CloudNode {
        id: id.into(),
        drive_id: "drv1".into(),
        parent_id: pid.into(),
        name: name.into(),
        mime_type: "application/vnd.google-apps.folder".into(),
        is_dir: true,
        size: 0,
        md5_checksum: String::new(),
        modified_time: mt,
        shortcut_target_id: String::new(),
        shortcut_target_mime: String::new(),
        trashed: false,
    };
    let mk_file = |id: &str, pid: &str, name: &str, size: i64, md5: &str, mt: i64| CloudNode {
        id: id.into(),
        drive_id: "drv1".into(),
        parent_id: pid.into(),
        name: name.into(),
        mime_type: "video/x-matroska".into(),
        is_dir: false,
        size,
        md5_checksum: md5.into(),
        modified_time: mt,
        shortcut_target_id: String::new(),
        shortcut_target_mime: String::new(),
        trashed: false,
    };
    let gdoc = CloudNode {
        id: "gdoc1".into(),
        drive_id: "drv1".into(),
        parent_id: "scope".into(),
        name: "Notes".into(),
        mime_type: "application/vnd.google-apps.document".into(),
        is_dir: false,
        size: 0,
        md5_checksum: String::new(),
        modified_time: 10,
        shortcut_target_id: String::new(),
        shortcut_target_mime: String::new(),
        trashed: false,
    };

    let nodes = vec![
        mk_dir("scope", "drv1", "_dedupe_test", 10),
        // Nested duplicate Show -> duplicate Season 1
        mk_dir("show_a", "scope", "TestShow", 10),
        mk_dir("show_b", "scope", "TestShow", 20),
        mk_dir("s1_a", "show_a", "Season 1", 10),
        mk_dir("s1_b", "show_b", "Season 1", 20),
        // Identical file split across two Season 1 folders
        mk_file("e01_a", "s1_a", "E01.mkv", 1000, "md5_e01", 10),
        mk_file("e01_b", "s1_b", "E01.mkv", 1000, "md5_e01", 20),
        // Same filename, DIFFERENT size (1000 vs 400)
        mk_file("e02_big", "s1_a", "E02.mkv", 1000, "md5_big", 10),
        mk_file("e02_small", "s1_b", "E02.mkv", 400, "md5_small", 25),
        // Same filename, one normal + one 0-byte placeholder
        mk_file("e03_ok", "s1_a", "E03.mkv", 500, "md5_e03", 10),
        mk_file("e03_zero", "s1_b", "E03.mkv", 0, "", 30),
        // Standalone 0-byte file
        mk_file("zero_alone", "scope", "broken.tmp", 0, "", 10),
        // Google Doc (0-byte virtual file — MUST be spared!)
        gdoc,
        // Nested empty dirs (must be cleaned bottom-up)
        mk_dir("empty_outer", "scope", "EmptyOuter", 10),
        mk_dir("empty_inner", "empty_outer", "EmptyInner", 10),
        // Outside scope duplicate (must NOT be touched when scoped to /_dedupe_test)
        mk_dir("outside_a", "drv1", "OtherShow", 10),
        mk_dir("outside_b", "drv1", "OtherShow", 20),
    ];
    db.replace_drive_tree(&drive, &nodes).await.unwrap();

    // 1. Live mode MUST fail loudly when account has read_only_lock = true
    let live_err = coord
        .reconcile_drive_duplicates(
            "drv1",
            &DriveDedupeOptions {
                dry_run: false,
                path_prefix: "/_dedupe_test".into(),
                ..Default::default()
            },
        )
        .await;
    assert!(live_err.is_err());

    // 2. Dry-Run with KeepLargest
    let rep_keep = coord
        .reconcile_drive_duplicates(
            "drv1",
            &DriveDedupeOptions {
                dry_run: true,
                path_prefix: "/_dedupe_test".into(),
                size_mismatch_policy: SizeMismatchPolicy::KeepLargest,
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert_eq!(rep_keep.dirs_merged, 2); // TestShow + cascaded Season 1
    assert_eq!(rep_keep.duplicate_dirs_trashed, 2);
    assert_eq!(rep_keep.identical_files_trashed, 1); // E01 duplicate
    assert_eq!(rep_keep.mismatch_files_trashed, 1); // E02 small
    assert_eq!(rep_keep.zero_byte_files_trashed, 2); // E03_zero + zero_alone (NOT gdoc1!)
    assert_eq!(rep_keep.empty_dirs_trashed, 2); // EmptyInner + EmptyOuter (NOT scope!)
    assert_eq!(rep_keep.remaining_duplicate_groups, 0);

    // 3. Dry-Run with RenameKeepAll
    let rep_ren = coord
        .reconcile_drive_duplicates(
            "drv1",
            &DriveDedupeOptions {
                dry_run: true,
                path_prefix: "/_dedupe_test".into(),
                size_mismatch_policy: SizeMismatchPolicy::RenameKeepAll,
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert_eq!(rep_ren.mismatch_files_trashed, 0);
    assert_eq!(rep_ren.mismatch_files_renamed, 1);
    assert_eq!(rep_ren.remaining_duplicate_groups, 0);

    // 4. Dry-Run with Skip
    let rep_skip = coord
        .reconcile_drive_duplicates(
            "drv1",
            &DriveDedupeOptions {
                dry_run: true,
                path_prefix: "/_dedupe_test".into(),
                size_mismatch_policy: SizeMismatchPolicy::Skip,
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert_eq!(rep_skip.mismatch_files_trashed, 0);
    assert_eq!(rep_skip.mismatch_groups_skipped, 1);
    assert_eq!(rep_skip.remaining_duplicate_groups, 1);
}

#[tokio::test]
async fn test_dedupe_deterministic_primary_tiebreak_and_empty_dir_layer_order() {
    let _tmp_dir_guard = tempfile::TempDir::new().unwrap();
    let tmp_dir = _tmp_dir_guard.path().to_path_buf();
    let db = Database::open(&tmp_dir.join("test.db")).unwrap();
    let gdrive = GoogleDriveHub::new("", 4.0).unwrap();
    let dispatcher = IntegrationDispatcher::new().unwrap();
    let coord = SyncCoordinator::new(db.clone(), gdrive, dispatcher);

    let drive = DriveRecord {
        drive_id: "drv_ord".into(),
        account_id: "acc".into(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        drive_name: "OrderDrive".into(),
        remark: String::new(),
        is_team_drive: true,
        start_page_token: "1".into(),
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        total_nodes: 0,
        last_full_sync_at: None,
        last_inc_sync_at: None,
    };
    let mk_dir = |id: &str, pid: &str, name: &str, mt: i64| CloudNode {
        id: id.into(),
        drive_id: "drv_ord".into(),
        parent_id: pid.into(),
        name: name.into(),
        mime_type: "application/vnd.google-apps.folder".into(),
        is_dir: true,
        size: 0,
        md5_checksum: String::new(),
        modified_time: mt,
        shortcut_target_id: String::new(),
        shortcut_target_mime: String::new(),
        trashed: false,
    };
    let mk_file = |id: &str, pid: &str, name: &str| CloudNode {
        id: id.into(),
        drive_id: "drv_ord".into(),
        parent_id: pid.into(),
        name: name.into(),
        mime_type: "video/x-matroska".into(),
        is_dir: false,
        size: 1024,
        md5_checksum: "abc".into(),
        modified_time: 10,
        shortcut_target_id: String::new(),
        shortcut_target_mime: String::new(),
        trashed: false,
    };

    let nodes = vec![
        mk_dir("drv_ord", "", "OrderDrive", 0),
        // Tie-break 1: child_count wins (g1_b has 2 children vs g1_a has 1 child even though g1_a is newer)
        mk_dir("g1_a", "drv_ord", "GroupCount", 100),
        mk_dir("g1_b", "drv_ord", "GroupCount", 50),
        mk_file("f1", "g1_a", "a.mkv"),
        mk_file("f2", "g1_b", "b1.mkv"),
        mk_file("f3", "g1_b", "b2.mkv"),
        // Tie-break 2: equal child_count (1 each) -> newer modified_time wins (g2_new)
        mk_dir("g2_old", "drv_ord", "GroupMtime", 10),
        mk_dir("g2_new", "drv_ord", "GroupMtime", 99),
        mk_file("f4", "g2_old", "x.mkv"),
        mk_file("f5", "g2_new", "y.mkv"),
        // Tie-break 3: equal child_count (1 each) & modified_time (50) -> smaller id wins (g3_a)
        mk_dir("g3_b", "drv_ord", "GroupId", 50),
        mk_dir("g3_a", "drv_ord", "GroupId", 50),
        mk_file("f6", "g3_b", "p.mkv"),
        mk_file("f7", "g3_a", "q.mkv"),
        // Bottom-up empty dir layer ordering: depth desc, path asc
        mk_dir("eb", "drv_ord", "EmptyB", 10),
        mk_dir("ea", "drv_ord", "EmptyA", 10),
        mk_dir("eb_sub", "eb", "SubZ", 10),
        mk_dir("ea_sub", "ea", "SubA", 10),
    ];

    let opts = DriveDedupeOptions {
        dry_run: true,
        ..Default::default()
    };
    let (rep, _hints) = coord
        .execute_dedupe_on_nodes(super::super::dedupe::DedupeExecutionContext {
            drive: &drive,
            pool: super::super::dedupe::DedupePoolConfig {
                read_accts: Arc::new(Vec::new()),
                read_pkey: String::new(),
                read_strat: PoolScheduleStrategy::RoundRobin,
                read_cd: 0,
                write_accts: Arc::new(Vec::new()),
                write_pkey: String::new(),
                write_strat: PoolScheduleStrategy::RoundRobin,
                write_cd: 0,
                eff_conc: 1,
            },
            nodes_vec: nodes,
            opts: &opts,
            control: None,
            job_id: None,
        })
        .await
        .unwrap();

    let merged_primaries: Vec<(&str, &str)> = rep
        .actions
        .iter()
        .filter(|a| a.kind == "merge_dir")
        .map(|a| (a.path.as_str(), a.node_id.as_str()))
        .collect();
    assert_eq!(
        merged_primaries,
        vec![
            ("/OrderDrive/GroupCount", "g1_b"),
            ("/OrderDrive/GroupId", "g3_a"),
            ("/OrderDrive/GroupMtime", "g2_new"),
        ]
    );

    let empty_order: Vec<&str> = rep
        .actions
        .iter()
        .filter(|a| a.kind == "trash_empty_dir")
        .map(|a| a.path.as_str())
        .collect();
    assert_eq!(
        empty_order,
        vec![
            "/OrderDrive/EmptyA/SubA",
            "/OrderDrive/EmptyB/SubZ",
            "/OrderDrive/EmptyA",
            "/OrderDrive/EmptyB",
        ]
    );
}

#[test]
fn test_resolve_path_cached_matches_resolve_path_in_map_on_cycles_and_deep_chains() {
    let mk_node = |id: &str, pid: &str, name: &str, is_dir: bool| CloudNode {
        id: id.into(),
        drive_id: "drv_path".into(),
        parent_id: pid.into(),
        name: name.into(),
        mime_type: if is_dir {
            "application/vnd.google-apps.folder".into()
        } else {
            "video/x-matroska".into()
        },
        is_dir,
        size: if is_dir { 0 } else { 1024 },
        md5_checksum: String::new(),
        modified_time: 10,
        shortcut_target_id: String::new(),
        shortcut_target_mime: String::new(),
        trashed: false,
    };

    // 1. Cycle parity: A <-> B, C -> A, and files under A and B
    let mut cycle_nodes: HashMap<String, CloudNode> = HashMap::new();
    for n in [
        mk_node("A", "B", "A", true),
        mk_node("B", "A", "B", true),
        mk_node("C", "A", "C", true),
        mk_node("F_A", "A", "ep1.mkv", false),
        mk_node("F_B", "B", "ep2.mkv", false),
    ] {
        cycle_nodes.insert(n.id.clone(), n);
    }
    let mut cycle_cache: HashMap<String, (String, usize)> = HashMap::new();
    for id in ["A", "B", "C", "A", "B"] {
        let cached = SyncCoordinator::resolve_path_cached(&cycle_nodes, &mut cycle_cache, id);
        let direct = SyncCoordinator::resolve_path_in_map(&cycle_nodes, id);
        assert_eq!(cached, direct, "cycle mismatch for node {}", id);
    }
    assert!(
        cycle_cache.is_empty(),
        "cycle fallback must not poison path_cache: {:?}",
        cycle_cache
    );
    for fid in ["F_A", "F_B"] {
        let cached = SyncCoordinator::resolve_node_path_with_dir_cache(
            &cycle_nodes,
            &mut cycle_cache,
            &cycle_nodes[fid],
        );
        let direct = SyncCoordinator::resolve_path_in_map(&cycle_nodes, fid);
        assert_eq!(cached, direct, "cycle file mismatch for node {}", fid);
    }

    // 2. 66-deep acyclic chain: n0 (root) -> n1 -> ... -> n65, plus files at depth 64/66
    let mut deep_nodes: HashMap<String, CloudNode> = HashMap::new();
    for i in 0..66 {
        let id = format!("n{}", i);
        let pid = if i == 0 {
            String::new()
        } else {
            format!("n{}", i - 1)
        };
        deep_nodes.insert(id.clone(), mk_node(&id, &pid, &id, true));
    }
    let f63 = mk_node("f63", "n63", "deep64.mkv", false);
    let f65 = mk_node("f65", "n65", "deep66.mkv", false);
    deep_nodes.insert(f63.id.clone(), f63.clone());
    deep_nodes.insert(f65.id.clone(), f65.clone());

    // 2a. Cold cache, deepest-first (must not poison n2..n63 with truncated paths)
    let mut cold_cache: HashMap<String, (String, usize)> = HashMap::new();
    for id in ["n65", "n64", "n2", "n1", "n0", "n63"] {
        let cached = SyncCoordinator::resolve_path_cached(&deep_nodes, &mut cold_cache, id);
        let direct = SyncCoordinator::resolve_path_in_map(&deep_nodes, id);
        assert_eq!(cached, direct, "cold deep-chain mismatch for {}", id);
    }
    assert_eq!(
        cold_cache.get("n2"),
        Some(&("/n0/n1/n2".to_string(), 3)),
        "n2 must retain full root-anchored path"
    );
    assert!(!cold_cache.contains_key("n64"));
    assert!(!cold_cache.contains_key("n65"));
    for i in 0..66 {
        let id = format!("n{}", i);
        let cached = SyncCoordinator::resolve_path_cached(&deep_nodes, &mut cold_cache, &id);
        let direct = SyncCoordinator::resolve_path_in_map(&deep_nodes, &id);
        assert_eq!(cached, direct, "cold full sweep mismatch for {}", id);
    }
    for file_node in [&f63, &f65] {
        let cached = SyncCoordinator::resolve_node_path_with_dir_cache(
            &deep_nodes,
            &mut cold_cache,
            file_node,
        );
        let direct = SyncCoordinator::resolve_path_in_map(&deep_nodes, &file_node.id);
        assert_eq!(
            cached, direct,
            "depth-64+ file mismatch for {}",
            file_node.id
        );
        assert_eq!(cached.1, 64);
    }

    // 2b. Warm cache, shallow-first (base.1 + chain.len() > 64 fallback path)
    let mut warm_cache: HashMap<String, (String, usize)> = HashMap::new();
    for i in 0..66 {
        let id = format!("n{}", i);
        let cached = SyncCoordinator::resolve_path_cached(&deep_nodes, &mut warm_cache, &id);
        let direct = SyncCoordinator::resolve_path_in_map(&deep_nodes, &id);
        assert_eq!(cached, direct, "warm shallow-first mismatch for {}", id);
    }
    for file_node in [&f63, &f65] {
        let cached = SyncCoordinator::resolve_node_path_with_dir_cache(
            &deep_nodes,
            &mut warm_cache,
            file_node,
        );
        let direct = SyncCoordinator::resolve_path_in_map(&deep_nodes, &file_node.id);
        assert_eq!(
            cached, direct,
            "warm depth-64+ file mismatch for {}",
            file_node.id
        );
        assert_eq!(cached.1, 64);
    }
}

#[tokio::test]
async fn test_dedupe_large_tree_50k_nodes_500_dup_groups_linear_scaling() {
    let _tmp_dir_guard = tempfile::TempDir::new().unwrap();
    let tmp_dir = _tmp_dir_guard.path().to_path_buf();
    let db = Database::open(&tmp_dir.join("test.db")).unwrap();
    let gdrive = GoogleDriveHub::new("", 4.0).unwrap();
    let dispatcher = IntegrationDispatcher::new().unwrap();
    let coord = SyncCoordinator::new(db.clone(), gdrive, dispatcher);

    let drive = DriveRecord {
        drive_id: "drv_bench".into(),
        account_id: "acc".into(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        drive_name: "BenchDrive".into(),
        remark: String::new(),
        is_team_drive: true,
        start_page_token: "1".into(),
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        total_nodes: 0,
        last_full_sync_at: None,
        last_inc_sync_at: None,
    };

    let build_synthetic_tree = |dup_groups: usize, total_target_nodes: usize| -> Vec<CloudNode> {
        let mut nodes = Vec::with_capacity(total_target_nodes + 16);
        nodes.push(CloudNode {
            id: "drv_bench".into(),
            drive_id: "drv_bench".into(),
            parent_id: String::new(),
            name: "BenchDrive".into(),
            mime_type: "application/vnd.google-apps.folder".into(),
            is_dir: true,
            size: 0,
            md5_checksum: String::new(),
            modified_time: 0,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
            trashed: false,
        });

        // Duplicate directory groups (each has 2 duplicate show dirs + nested duplicate Season 1)
        for g in 0..dup_groups {
            let show_a = format!("show_{}_a", g);
            let show_b = format!("show_{}_b", g);
            let s1_a = format!("s1_{}_a", g);
            let s1_b = format!("s1_{}_b", g);
            for (id, pid, name, mt) in [
                (&show_a, "drv_bench", format!("Show_{:04}", g), 10i64),
                (&show_b, "drv_bench", format!("Show_{:04}", g), 20i64),
                (&s1_a, show_a.as_str(), "Season 1".to_string(), 10i64),
                (&s1_b, show_b.as_str(), "Season 1".to_string(), 20i64),
            ] {
                nodes.push(CloudNode {
                    id: id.clone(),
                    drive_id: "drv_bench".into(),
                    parent_id: pid.into(),
                    name,
                    mime_type: "application/vnd.google-apps.folder".into(),
                    is_dir: true,
                    size: 0,
                    md5_checksum: String::new(),
                    modified_time: mt,
                    shortcut_target_id: String::new(),
                    shortcut_target_mime: String::new(),
                    trashed: false,
                });
            }
            // One unique file in each Season 1
            nodes.push(CloudNode {
                id: format!("f_{}_a", g),
                drive_id: "drv_bench".into(),
                parent_id: s1_a,
                name: "E01.mkv".into(),
                mime_type: "video/x-matroska".into(),
                is_dir: false,
                size: 1024,
                md5_checksum: "m1".into(),
                modified_time: 10,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
                trashed: false,
            });
            nodes.push(CloudNode {
                id: format!("f_{}_b", g),
                drive_id: "drv_bench".into(),
                parent_id: s1_b,
                name: "E02.mkv".into(),
                mime_type: "video/x-matroska".into(),
                is_dir: false,
                size: 1024,
                md5_checksum: "m2".into(),
                modified_time: 20,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
                trashed: false,
            });
        }

        // Nested empty folder chains (depth 3 each)
        let empty_chains = dup_groups / 2;
        for e in 0..empty_chains {
            let d1 = format!("emp1_{}", e);
            let d2 = format!("emp2_{}", e);
            let d3 = format!("emp3_{}", e);
            for (id, pid, name) in [
                (&d1, "drv_bench", format!("EmptyRoot_{:04}", e)),
                (&d2, d1.as_str(), "EmptyMid".to_string()),
                (&d3, d2.as_str(), "EmptyLeaf".to_string()),
            ] {
                nodes.push(CloudNode {
                    id: id.clone(),
                    drive_id: "drv_bench".into(),
                    parent_id: pid.into(),
                    name,
                    mime_type: "application/vnd.google-apps.folder".into(),
                    is_dir: true,
                    size: 0,
                    md5_checksum: String::new(),
                    modified_time: 10,
                    shortcut_target_id: String::new(),
                    shortcut_target_mime: String::new(),
                    trashed: false,
                });
            }
        }

        // Fill remaining nodes with regular media files across healthy folders
        let mut idx = 0usize;
        while nodes.len() < total_target_nodes {
            let bucket = format!("lib_dir_{}", idx / 50);
            if idx.is_multiple_of(50) {
                nodes.push(CloudNode {
                    id: bucket.clone(),
                    drive_id: "drv_bench".into(),
                    parent_id: "drv_bench".into(),
                    name: format!("Library_{:05}", idx / 50),
                    mime_type: "application/vnd.google-apps.folder".into(),
                    is_dir: true,
                    size: 0,
                    md5_checksum: String::new(),
                    modified_time: 10,
                    shortcut_target_id: String::new(),
                    shortcut_target_mime: String::new(),
                    trashed: false,
                });
            }
            nodes.push(CloudNode {
                id: format!("media_{}", idx),
                drive_id: "drv_bench".into(),
                parent_id: bucket,
                name: format!("Episode_{:05}.mkv", idx),
                mime_type: "video/x-matroska".into(),
                is_dir: false,
                size: 4096,
                md5_checksum: "ok".into(),
                modified_time: 10,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
                trashed: false,
            });
            idx += 1;
        }
        nodes
    };

    let opts = DriveDedupeOptions {
        dry_run: true,
        ..Default::default()
    };

    // 10k nodes with 100 duplicate show groups (= 200 merged groups including cascaded Season 1)
    let nodes_10k = build_synthetic_tree(100, 10_000);
    let (rep_10k, _) = coord
        .execute_dedupe_on_nodes(super::super::dedupe::DedupeExecutionContext {
            drive: &drive,
            pool: super::super::dedupe::DedupePoolConfig {
                read_accts: Arc::new(Vec::new()),
                read_pkey: String::new(),
                read_strat: PoolScheduleStrategy::RoundRobin,
                read_cd: 0,
                write_accts: Arc::new(Vec::new()),
                write_pkey: String::new(),
                write_strat: PoolScheduleStrategy::RoundRobin,
                write_cd: 0,
                eff_conc: 1,
            },
            nodes_vec: nodes_10k,
            opts: &opts,
            control: None,
            job_id: None,
        })
        .await
        .unwrap();
    assert_eq!(rep_10k.dirs_merged, 200);
    assert_eq!(rep_10k.empty_dirs_trashed, 150);
    assert_eq!(rep_10k.remaining_duplicate_groups, 0);

    // 50k nodes with 500 duplicate show groups (= 1,000 merged groups including cascaded Season 1)
    let nodes_50k = build_synthetic_tree(500, 50_000);
    let (rep_50k, _) = coord
        .execute_dedupe_on_nodes(super::super::dedupe::DedupeExecutionContext {
            drive: &drive,
            pool: super::super::dedupe::DedupePoolConfig {
                read_accts: Arc::new(Vec::new()),
                read_pkey: String::new(),
                read_strat: PoolScheduleStrategy::RoundRobin,
                read_cd: 0,
                write_accts: Arc::new(Vec::new()),
                write_pkey: String::new(),
                write_strat: PoolScheduleStrategy::RoundRobin,
                write_cd: 0,
                eff_conc: 1,
            },
            nodes_vec: nodes_50k,
            opts: &opts,
            control: None,
            job_id: None,
        })
        .await
        .unwrap();
    assert_eq!(rep_50k.dirs_merged, 1000);
    assert_eq!(rep_50k.duplicate_dirs_trashed, 1000);
    assert_eq!(rep_50k.empty_dirs_trashed, 750);
    assert_eq!(rep_50k.remaining_duplicate_groups, 0);
    // Linear indexed implementation finishes 50k nodes + 1,000 merged groups in well under 5s even in debug mode
    assert!(
        rep_50k.duration_ms < 5_000,
        "50k-node dedupe dry-run took too long: {} ms (10k took {} ms)",
        rep_50k.duration_ms,
        rep_10k.duration_ms
    );
}

#[tokio::test]
async fn test_dedupe_keep_newest_valid_smart_by_type_and_write_pool_filter() {
    let _tmp_dir_guard = tempfile::TempDir::new().unwrap();
    let tmp_dir = _tmp_dir_guard.path().to_path_buf();
    let db = Database::open(&tmp_dir.join("test.db")).unwrap();
    let gdrive = GoogleDriveHub::new("", 4.0).unwrap();
    let dispatcher = IntegrationDispatcher::new().unwrap();
    let coord = SyncCoordinator::new(db.clone(), gdrive, dispatcher);

    let mk_acc = |id: &str, ro: bool| GoogleAccount {
        id: id.into(),
        name: id.into(),
        email: format!("{}@test.local", id),
        auth_type: GoogleAuthType::ServiceAccount,
        client_id: String::new(),
        client_secret: String::new(),
        refresh_token: String::new(),
        sa_private_key: String::new(),
        sa_project_id: "proj".into(),
        sa_token_uri: String::new(),
        oauth_scopes: String::new(),
        qps_limit: None,
        enabled: true,
        read_only_lock: ro,
        created_at: Utc::now(),
    };
    let acc_viewer = mk_acc("sa_viewer", false);
    let acc_contrib = mk_acc("sa_contrib", false);
    let acc_cm_locked = mk_acc("sa_cm_locked", true);
    let acc_cm_ok = mk_acc("sa_cm_ok", false);
    for a in [&acc_viewer, &acc_contrib, &acc_cm_locked, &acc_cm_ok] {
        db.upsert_account(a).await.unwrap();
    }
    let pool = AccountPool {
        id: "pool_mix".into(),
        name: "MixPool".into(),
        description: String::new(),
        account_ids: vec![
            "sa_viewer".into(),
            "sa_contrib".into(),
            "sa_cm_locked".into(),
            "sa_cm_ok".into(),
        ],
        strategy: PoolScheduleStrategy::LeastInflight,
        max_concurrency: 0,
        cooldown_base_secs: 15,
        created_at: Utc::now(),
    };
    db.upsert_pool(&pool).await.unwrap();

    let drive = DriveRecord {
        drive_id: "drv_smart".into(),
        account_id: "sa_viewer".into(),
        watch_account_id: String::new(),
        pool_id: "pool_mix".into(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        drive_name: "pilipili".into(),
        remark: String::new(),
        is_team_drive: true,
        start_page_token: "10".into(),
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        total_nodes: 0,
        last_full_sync_at: None,
        last_inc_sync_at: None,
    };
    db.upsert_drive(&drive).await.unwrap();

    let mk_role = |aid: &str, role: &str, can_up: bool, can_tm: bool| AccountDriveRole {
        account_id: aid.into(),
        drive_id: "drv_smart".into(),
        role: role.into(),
        can_read: true,
        can_upload: can_up,
        can_trash_move: can_tm,
        error: String::new(),
        checked_at: Utc::now(),
    };
    db.upsert_account_drive_role(&mk_role("sa_viewer", "viewer", false, false))
        .await
        .unwrap();
    db.upsert_account_drive_role(&mk_role("sa_contrib", "contributor", true, false))
        .await
        .unwrap();
    db.upsert_account_drive_role(&mk_role("sa_cm_locked", "content_manager", true, true))
        .await
        .unwrap();
    db.upsert_account_drive_role(&mk_role("sa_cm_ok", "content_manager", true, true))
        .await
        .unwrap();

    // 1. Write pool role filtering: trash/move allows ONLY unlocked content_manager; upload allows contributor + unlocked CM
    let (trash_accts, _, _, _) = coord
        .resolve_drive_write_pool(&drive, &acc_viewer, Some("pool_mix"), true)
        .await;
    assert_eq!(trash_accts.len(), 1);
    assert_eq!(trash_accts[0].id, "sa_cm_ok");

    let (upload_accts, _, _, _) = coord
        .resolve_drive_write_pool(&drive, &acc_viewer, Some("pool_mix"), false)
        .await;
    assert_eq!(upload_accts.len(), 2);
    assert!(upload_accts.iter().any(|a| a.id == "sa_contrib"));
    assert!(upload_accts.iter().any(|a| a.id == "sa_cm_ok"));

    // 2. Dedupe KeepNewestValid & SmartByType
    let mk_file = |id: &str, name: &str, size: i64, mt: i64| CloudNode {
        id: id.into(),
        drive_id: "drv_smart".into(),
        parent_id: "drv_smart".into(),
        name: name.into(),
        mime_type: "application/octet-stream".into(),
        is_dir: false,
        size,
        md5_checksum: format!("md5_{}", id),
        modified_time: mt,
        shortcut_target_id: String::new(),
        shortcut_target_mime: String::new(),
        trashed: false,
    };
    let nodes = vec![
        // NFO group: 0B newest (must trash!), 1KB newer (valid newest), 5KB older
        mk_file("nfo_zero", "tvshow.nfo", 0, 3000),
        mk_file("nfo_new_small", "tvshow.nfo", 1024, 2000),
        mk_file("nfo_old_big", "tvshow.nfo", 5120, 1000),
        // MKV group: 300MB newer vs 800MB older
        mk_file("vid_new_small", "E01.mkv", 300_000_000, 2000),
        mk_file("vid_old_big", "E01.mkv", 800_000_000, 1000),
    ];
    db.replace_drive_tree(&drive, &nodes).await.unwrap();

    // KeepNewestValid: trashes nfo_zero + nfo_old_big + vid_old_big (keeps nfo_new_small & vid_new_small)
    let rep_newest = coord
        .reconcile_drive_duplicates(
            "drv_smart",
            &DriveDedupeOptions {
                dry_run: true,
                size_mismatch_policy: SizeMismatchPolicy::KeepNewestValid,
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert_eq!(rep_newest.zero_byte_files_trashed, 1);
    assert_eq!(rep_newest.mismatch_files_trashed, 2);
    assert!(rep_newest
        .actions
        .iter()
        .any(|a| a.kind == "trash_older_file" && a.node_id == "nfo_old_big"));
    assert!(rep_newest
        .actions
        .iter()
        .any(|a| a.kind == "trash_older_file" && a.node_id == "vid_old_big"));

    // SmartByType: NFO keeps newer (trashes nfo_old_big), MKV keeps largest (trashes vid_new_small)!
    let rep_smart = coord
        .reconcile_drive_duplicates(
            "drv_smart",
            &DriveDedupeOptions {
                dry_run: true,
                size_mismatch_policy: SizeMismatchPolicy::SmartByType,
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert_eq!(rep_smart.zero_byte_files_trashed, 1);
    assert_eq!(rep_smart.mismatch_files_trashed, 2);
    assert!(rep_smart
        .actions
        .iter()
        .any(|a| a.kind == "trash_older_file" && a.node_id == "nfo_old_big"));
    assert!(rep_smart
        .actions
        .iter()
        .any(|a| a.kind == "trash_smaller_file" && a.node_id == "vid_new_small"));
}

#[tokio::test]
async fn test_spawn_reconcile_drive_duplicates_cancels_maint_lock_and_is_tracked() {
    use std::time::{Duration, Instant};

    let _tmp_dir_guard = tempfile::TempDir::new().unwrap();
    let tmp_dir = _tmp_dir_guard.path().to_path_buf();
    let db = Database::open(&tmp_dir.join("test.db")).unwrap();
    let coord = SyncCoordinator::new(
        db.clone(),
        GoogleDriveHub::new("", 4.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );

    let acc = GoogleAccount {
        id: "acc_rw".into(),
        name: "WritableTest".into(),
        email: "rw@test.local".into(),
        auth_type: GoogleAuthType::OAuth,
        client_id: "cid".into(),
        client_secret: "csec".into(),
        refresh_token: "rt".into(),
        sa_private_key: String::new(),
        sa_project_id: String::new(),
        sa_token_uri: String::new(),
        oauth_scopes: String::new(),
        qps_limit: None,
        enabled: true,
        read_only_lock: false,
        created_at: Utc::now(),
    };
    db.upsert_account(&acc).await.unwrap();

    let drive_id = "drv_dedupe_cancel";
    let drive = DriveRecord {
        drive_id: drive_id.into(),
        account_id: acc.id.clone(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        drive_name: "DedupeCancelDrive".into(),
        remark: String::new(),
        is_team_drive: true,
        start_page_token: "100".into(),
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        total_nodes: 0,
        last_full_sync_at: None,
        last_inc_sync_at: None,
    };
    db.upsert_drive(&drive).await.unwrap();

    let maint_guard = coord
        .maintenance_lock_for_drive(drive_id)
        .lock_owned()
        .await;
    assert!(coord
        .spawn_reconcile_drive_duplicates(drive_id, DriveDedupeOptions::default())
        .await
        .unwrap());
    assert!(
        !coord
            .spawn_reconcile_drive_duplicates(drive_id, DriveDedupeOptions::default())
            .await
            .unwrap(),
        "duplicate spawn_reconcile_drive_duplicates must return Ok(false)"
    );

    let job_id = coord
        .list_active_jobs()
        .into_iter()
        .find(|j| j.kind == "drive_dedupe" && j.target_id == drive_id)
        .expect("spawned drive_dedupe job must be active")
        .id;

    let started = Instant::now();
    coord.cancel_job(&job_id).unwrap();
    assert!(
        coord.drain_background_tasks(Duration::from_secs(2)).await,
        "spawned drive_dedupe must be tracked by drain_background_tasks and exit promptly on cancel"
    );
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "contended maintenance lock cancellation took {:?}",
        started.elapsed()
    );
    assert!(coord.list_active_jobs().is_empty());

    drop(maint_guard);
    coord.shutdown_log_writer().await;
}

#[tokio::test]
async fn test_dedupe_acquire_permit_cancellable_unblocks_when_permits_exhausted() {
    let sem = Arc::new(tokio::sync::Semaphore::new(1));
    let held_permit = sem.clone().acquire_owned().await.unwrap();
    assert_eq!(sem.available_permits(), 0);

    let ctrl = Arc::new(JobControl::new());
    let sem_waiter = Arc::clone(&sem);
    let ctrl_waiter = Arc::clone(&ctrl);
    let waiter = tokio::spawn(async move {
        super::super::dedupe::acquire_permit_cancellable(&sem_waiter, Some(ctrl_waiter.as_ref()))
            .await
    });

    tokio::time::sleep(std::time::Duration::from_millis(30)).await;
    assert!(
        !waiter.is_finished(),
        "waiter should block while permits are exhausted and not cancelled"
    );

    ctrl.cancel();
    let res = tokio::time::timeout(std::time::Duration::from_millis(200), waiter)
        .await
        .expect("cancellation must unblock immediately even with 0 available permits")
        .unwrap()
        .unwrap();
    assert!(res.is_none(), "cancelled acquisition should return None");
    assert_eq!(sem.available_permits(), 0);

    drop(held_permit);
    assert_eq!(sem.available_permits(), 1);
}

#[tokio::test]
async fn test_dedupe_acquire_permit_cancellable_pauses_without_holding_permit() {
    let sem = Arc::new(tokio::sync::Semaphore::new(1));
    let ctrl = Arc::new(JobControl::new());

    // Pausing before permit acquisition must park without consuming a permit
    ctrl.pause();
    let sem_waiter = Arc::clone(&sem);
    let ctrl_waiter = Arc::clone(&ctrl);
    let waiter = tokio::spawn(async move {
        super::super::dedupe::acquire_permit_cancellable(&sem_waiter, Some(ctrl_waiter.as_ref()))
            .await
    });

    tokio::time::sleep(std::time::Duration::from_millis(30)).await;
    assert!(
        !waiter.is_finished(),
        "waiter should stay parked while paused"
    );
    assert_eq!(
        sem.available_permits(),
        1,
        "paused waiter must not hold a semaphore permit"
    );

    ctrl.resume();
    let permit = tokio::time::timeout(std::time::Duration::from_millis(200), waiter)
        .await
        .expect("resumed waiter should acquire permit promptly")
        .unwrap()
        .unwrap()
        .expect("resumed waiter should return Some(permit)");
    assert_eq!(sem.available_permits(), 0);
    drop(permit);
    assert_eq!(sem.available_permits(), 1);

    // Pausing while waiting for an exhausted permit must drop the permit upon release and re-park
    let held_permit = sem.clone().acquire_owned().await.unwrap();
    let sem_waiter2 = Arc::clone(&sem);
    let ctrl_waiter2 = Arc::clone(&ctrl);
    let waiter2 = tokio::spawn(async move {
        super::super::dedupe::acquire_permit_cancellable(&sem_waiter2, Some(ctrl_waiter2.as_ref()))
            .await
    });

    tokio::time::sleep(std::time::Duration::from_millis(30)).await;
    assert!(!waiter2.is_finished());

    ctrl.pause();
    drop(held_permit);
    tokio::time::sleep(std::time::Duration::from_millis(30)).await;
    assert!(
        !waiter2.is_finished(),
        "waiter paused during acquisition must drop the permit and re-park"
    );
    assert_eq!(
        sem.available_permits(),
        1,
        "dropped permit must be available while waiter is paused"
    );

    ctrl.cancel();
    let res2 = tokio::time::timeout(std::time::Duration::from_millis(200), waiter2)
        .await
        .expect("cancel must wake paused waiter promptly")
        .unwrap()
        .unwrap();
    assert!(res2.is_none());
    assert_eq!(sem.available_permits(), 1);
}

#[tokio::test]
async fn test_scoped_dedupe_matches_full_drive_across_all_policies() {
    let _tmp_dir_guard = tempfile::TempDir::new().unwrap();
    let tmp_dir = _tmp_dir_guard.path().to_path_buf();
    let db = Database::open(&tmp_dir.join("test.db")).unwrap();
    let gdrive = GoogleDriveHub::new("", 4.0).unwrap();
    let dispatcher = IntegrationDispatcher::new().unwrap();
    let coord = SyncCoordinator::new(db.clone(), gdrive, dispatcher);

    let acc = GoogleAccount {
        id: "acc_ro".into(),
        name: "ReadOnlyEquiv".into(),
        email: "ro@test.local".into(),
        auth_type: GoogleAuthType::OAuth,
        client_id: "cid".into(),
        client_secret: "csec".into(),
        refresh_token: "rt".into(),
        sa_private_key: String::new(),
        sa_project_id: String::new(),
        sa_token_uri: String::new(),
        oauth_scopes: String::new(),
        qps_limit: None,
        enabled: true,
        read_only_lock: true,
        created_at: Utc::now(),
    };
    db.upsert_account(&acc).await.unwrap();

    let drive = DriveRecord {
        drive_id: "drv_equiv".into(),
        account_id: "acc_ro".into(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        drive_name: "MediaDrive".into(),
        remark: String::new(),
        is_team_drive: true,
        start_page_token: "100".into(),
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        total_nodes: 0,
        last_full_sync_at: None,
        last_inc_sync_at: None,
    };
    db.upsert_drive(&drive).await.unwrap();

    let mk_dir = |id: &str, pid: &str, name: &str, mt: i64| CloudNode {
        id: id.into(),
        drive_id: "drv_equiv".into(),
        parent_id: pid.into(),
        name: name.into(),
        mime_type: "application/vnd.google-apps.folder".into(),
        is_dir: true,
        size: 0,
        md5_checksum: String::new(),
        modified_time: mt,
        shortcut_target_id: String::new(),
        shortcut_target_mime: String::new(),
        trashed: false,
    };
    let mk_file = |id: &str, pid: &str, name: &str, size: i64, md5: &str, mt: i64| CloudNode {
        id: id.into(),
        drive_id: "drv_equiv".into(),
        parent_id: pid.into(),
        name: name.into(),
        mime_type: "video/x-matroska".into(),
        is_dir: false,
        size,
        md5_checksum: md5.into(),
        modified_time: mt,
        shortcut_target_id: String::new(),
        shortcut_target_mime: String::new(),
        trashed: false,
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
                .execute_dedupe_on_nodes(super::super::dedupe::DedupeExecutionContext {
                    drive: &drive,
                    pool: super::super::dedupe::DedupePoolConfig {
                        read_accts: Arc::new(vec![acc.clone()]),
                        read_pkey: String::new(),
                        read_strat: PoolScheduleStrategy::LeastInflight,
                        read_cd: 60,
                        write_accts: Arc::new(Vec::new()),
                        write_pkey: String::new(),
                        write_strat: PoolScheduleStrategy::LeastInflight,
                        write_cd: 60,
                        eff_conc: 1,
                    },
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
    let _tmp_dir_guard = tempfile::TempDir::new().unwrap();
    let tmp_dir = _tmp_dir_guard.path().to_path_buf();
    let db = Database::open(&tmp_dir.join("test.db")).unwrap();
    let gdrive = GoogleDriveHub::new("", 4.0).unwrap();
    let dispatcher = IntegrationDispatcher::new().unwrap();
    let coord = SyncCoordinator::new(db.clone(), gdrive, dispatcher);

    let acc = GoogleAccount {
        id: "acc_50k".into(),
        name: "ReadOnly50k".into(),
        email: "ro50k@test.local".into(),
        auth_type: GoogleAuthType::OAuth,
        client_id: "cid".into(),
        client_secret: "csec".into(),
        refresh_token: "rt".into(),
        sa_private_key: String::new(),
        sa_project_id: String::new(),
        sa_token_uri: String::new(),
        oauth_scopes: String::new(),
        qps_limit: None,
        enabled: true,
        read_only_lock: true,
        created_at: Utc::now(),
    };
    db.upsert_account(&acc).await.unwrap();

    let drive = DriveRecord {
        drive_id: "drv_50k".into(),
        account_id: "acc_50k".into(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        drive_name: "LargeDrive".into(),
        remark: String::new(),
        is_team_drive: true,
        start_page_token: "100".into(),
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        total_nodes: 0,
        last_full_sync_at: None,
        last_inc_sync_at: None,
    };
    db.upsert_drive(&drive).await.unwrap();

    let mk_dir = |id: String, pid: String, name: String| CloudNode {
        id,
        drive_id: "drv_50k".into(),
        parent_id: pid,
        name,
        mime_type: "application/vnd.google-apps.folder".into(),
        is_dir: true,
        size: 0,
        md5_checksum: String::new(),
        modified_time: 100,
        shortcut_target_id: String::new(),
        shortcut_target_mime: String::new(),
        trashed: false,
    };
    let mk_file = |id: String, pid: String, name: String, size: i64, md5: &str| CloudNode {
        id,
        drive_id: "drv_50k".into(),
        parent_id: pid,
        name,
        mime_type: "video/x-matroska".into(),
        is_dir: false,
        size,
        md5_checksum: md5.into(),
        modified_time: 100,
        shortcut_target_id: String::new(),
        shortcut_target_mime: String::new(),
        trashed: false,
    };

    let mut nodes = Vec::with_capacity(50_010);
    nodes.push(mk_dir("d_media".into(), "drv_50k".into(), "Media".into()));
    nodes.push(mk_dir("d_target".into(), "d_media".into(), "Target".into()));

    // 100 nodes inside /LargeDrive/Media/Target (including 2 identical duplicates and 1 zero-byte file).
    nodes.push(mk_file(
        "t_dup_1".into(),
        "d_target".into(),
        "dup.mkv".into(),
        4096,
        "md5_tdup",
    ));
    nodes.push(mk_file(
        "t_dup_2".into(),
        "d_target".into(),
        "dup.mkv".into(),
        4096,
        "md5_tdup",
    ));
    nodes.push(mk_file(
        "t_zero".into(),
        "d_target".into(),
        "zero.mkv".into(),
        0,
        "",
    ));
    for i in 0..97usize {
        nodes.push(mk_file(
            format!("t_file_{i}"),
            "d_target".into(),
            format!("item_{i:03}.mkv"),
            1024 + i as i64,
            "md5_u",
        ));
    }

    // 49,900 background nodes outside /LargeDrive/Media/Target across 100 sibling folders.
    let bg_folders = 100usize;
    let files_per_folder = 498usize;
    for f in 0..bg_folders {
        let fid = format!("bg_dir_{f}");
        nodes.push(mk_dir(
            fid.clone(),
            "d_media".into(),
            format!("Other_{f:03}"),
        ));
        for j in 0..files_per_folder {
            nodes.push(mk_file(
                format!("bg_f_{f}_{j}"),
                fid.clone(),
                format!("movie_{j:03}.mkv"),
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
        .execute_dedupe_on_nodes(super::super::dedupe::DedupeExecutionContext {
            drive: &drive,
            pool: super::super::dedupe::DedupePoolConfig {
                read_accts: Arc::new(vec![acc.clone()]),
                read_pkey: String::new(),
                read_strat: PoolScheduleStrategy::LeastInflight,
                read_cd: 60,
                write_accts: Arc::new(Vec::new()),
                write_pkey: String::new(),
                write_strat: PoolScheduleStrategy::LeastInflight,
                write_cd: 60,
                eff_conc: 1,
            },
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

#[tokio::test(flavor = "current_thread")]
async fn test_dedupe_dry_run_50k_tree_does_not_starve_async_heartbeat() {
    use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
    use std::time::Instant;

    let _tmp_dir_guard = tempfile::TempDir::new().unwrap();
    let tmp_dir = _tmp_dir_guard.path().to_path_buf();
    let db = Database::open(&tmp_dir.join("test.db")).unwrap();
    let gdrive = GoogleDriveHub::new("", 4.0).unwrap();
    let dispatcher = IntegrationDispatcher::new().unwrap();
    let coord = SyncCoordinator::new(db.clone(), gdrive, dispatcher);

    let acc = GoogleAccount {
        id: "acc_hb".into(),
        name: "ReadOnlyHb".into(),
        email: "rohb@test.local".into(),
        auth_type: GoogleAuthType::OAuth,
        client_id: "cid".into(),
        client_secret: "csec".into(),
        refresh_token: "rt".into(),
        sa_private_key: String::new(),
        sa_project_id: String::new(),
        sa_token_uri: String::new(),
        oauth_scopes: String::new(),
        qps_limit: None,
        enabled: true,
        read_only_lock: true,
        created_at: Utc::now(),
    };
    let drive = DriveRecord {
        drive_id: "drv_hb".into(),
        account_id: "acc_hb".into(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        drive_name: "HeartbeatDrive".into(),
        remark: String::new(),
        is_team_drive: true,
        start_page_token: "100".into(),
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        total_nodes: 0,
        last_full_sync_at: None,
        last_inc_sync_at: None,
    };

    let mk_dir = |id: String, pid: String, name: String| CloudNode {
        id,
        drive_id: "drv_hb".into(),
        parent_id: pid,
        name,
        mime_type: "application/vnd.google-apps.folder".into(),
        is_dir: true,
        size: 0,
        md5_checksum: String::new(),
        modified_time: 100,
        shortcut_target_id: String::new(),
        shortcut_target_mime: String::new(),
        trashed: false,
    };
    let mk_file = |id: String, pid: String, name: String, size: i64, md5: &str| CloudNode {
        id,
        drive_id: "drv_hb".into(),
        parent_id: pid,
        name,
        mime_type: "video/x-matroska".into(),
        is_dir: false,
        size,
        md5_checksum: md5.into(),
        modified_time: 100,
        shortcut_target_id: String::new(),
        shortcut_target_mime: String::new(),
        trashed: false,
    };

    let mut nodes = Vec::with_capacity(50_600);
    nodes.push(mk_dir(
        "drv_hb".into(),
        String::new(),
        "HeartbeatDrive".into(),
    ));
    nodes.push(mk_dir("d_root".into(), "drv_hb".into(), "Library".into()));
    let groups = 100usize;
    let unique_files_per_group = 496usize;
    for g in 0..groups {
        let dir_a = format!("grp_{g}_a");
        let dir_b = format!("grp_{g}_b");
        let dir_name = format!("Show_{g:03}");
        nodes.push(mk_dir(dir_a.clone(), "d_root".into(), dir_name.clone()));
        nodes.push(mk_dir(dir_b.clone(), "d_root".into(), dir_name));
        nodes.push(mk_dir(
            format!("empty_{g}"),
            dir_a.clone(),
            "EmptySub".into(),
        ));
        nodes.push(mk_file(
            format!("dup_{g}_a"),
            dir_a.clone(),
            "episode_dup.mkv".into(),
            4096,
            "md5_same",
        ));
        nodes.push(mk_file(
            format!("dup_{g}_b"),
            dir_b.clone(),
            "episode_dup.mkv".into(),
            4096,
            "md5_same",
        ));
        nodes.push(mk_file(
            format!("zero_{g}"),
            dir_b.clone(),
            "broken.mkv".into(),
            0,
            "",
        ));
        for f in 0..unique_files_per_group {
            let parent = if f % 2 == 0 { &dir_a } else { &dir_b };
            nodes.push(mk_file(
                format!("f_{g}_{f}"),
                parent.clone(),
                format!("ep_{f:03}.mkv"),
                2048 + f as i64,
                "md5_u",
            ));
        }
    }
    assert!(nodes.len() >= 50_000);

    let opts = DriveDedupeOptions {
        dry_run: true,
        path_prefix: "/".into(),
        merge_duplicate_dirs: true,
        dedupe_identical_files: true,
        clean_zero_byte_files: true,
        clean_empty_dirs: true,
        ..Default::default()
    };

    let ready = Arc::new(tokio::sync::Notify::new());
    let stop = Arc::new(tokio::sync::Notify::new());
    let tick_notify = Arc::new(tokio::sync::Notify::new());
    let ticks = Arc::new(AtomicUsize::new(0));
    let max_gap_ms = Arc::new(AtomicU64::new(0));
    let ready_bg = Arc::clone(&ready);
    let stop_bg = Arc::clone(&stop);
    let tick_notify_bg = Arc::clone(&tick_notify);
    let ticks_bg = Arc::clone(&ticks);
    let max_gap_bg = Arc::clone(&max_gap_ms);
    let heartbeat = tokio::spawn(async move {
        let mut interval = tokio::time::interval(std::time::Duration::from_millis(15));
        interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        interval.tick().await;
        ready_bg.notify_one();
        let mut last = Instant::now();
        loop {
            tokio::select! {
                biased;
                _ = stop_bg.notified() => break,
                _ = interval.tick() => {
                    let now = Instant::now();
                    let gap = now.duration_since(last).as_millis() as u64;
                    last = now;
                    ticks_bg.fetch_add(1, Ordering::Relaxed);
                    max_gap_bg.fetch_max(gap, Ordering::Relaxed);
                    tick_notify_bg.notify_waiters();
                }
            }
        }
    });

    // Wait for the probe task to register before kicking off the 50k-node dry-run.
    ready.notified().await;
    let ticks_before = ticks.load(Ordering::Relaxed);

    let (report, _) = coord
        .execute_dedupe_on_nodes(super::super::dedupe::DedupeExecutionContext {
            drive: &drive,
            pool: super::super::dedupe::DedupePoolConfig {
                read_accts: Arc::new(vec![acc]),
                read_pkey: String::new(),
                read_strat: PoolScheduleStrategy::LeastInflight,
                read_cd: 60,
                write_accts: Arc::new(Vec::new()),
                write_pkey: String::new(),
                write_strat: PoolScheduleStrategy::LeastInflight,
                write_cd: 60,
                eff_conc: 1,
            },
            nodes_vec: nodes,
            opts: &opts,
            control: None,
            job_id: None,
        })
        .await
        .unwrap();

    while ticks.load(Ordering::Relaxed) <= ticks_before {
        let notified = tick_notify.notified();
        tokio::pin!(notified);
        notified.as_mut().enable();
        if ticks.load(Ordering::Relaxed) > ticks_before {
            break;
        }
        notified.await;
    }

    stop.notify_one();
    heartbeat.await.unwrap();
    let ticks_during = ticks.load(Ordering::Relaxed).saturating_sub(ticks_before);

    assert!(
        ticks_during >= 1,
        "concurrent async heartbeat must continue ticking during 50k-node dry_run (ticks_during={ticks_during})"
    );
    assert!(
        max_gap_ms.load(Ordering::Relaxed) < 600,
        "concurrent async heartbeat gap too high ({} ms) during 50k-node dry_run",
        max_gap_ms.load(Ordering::Relaxed)
    );
    assert_eq!(report.dirs_merged, groups);
    assert_eq!(report.duplicate_dirs_trashed, groups);
    assert_eq!(report.identical_files_trashed, groups);
    assert_eq!(report.zero_byte_files_trashed, groups);
    assert_eq!(report.empty_dirs_trashed, groups);
    assert_eq!(report.remaining_duplicate_groups, 0);
}

#[tokio::test(flavor = "current_thread")]
async fn test_dedupe_dry_run_respects_linked_job_control_cancellation() {
    let _tmp_dir_guard = tempfile::TempDir::new().unwrap();
    let tmp_dir = _tmp_dir_guard.path().to_path_buf();
    let db = Database::open(&tmp_dir.join("test.db")).unwrap();
    let gdrive = GoogleDriveHub::new("", 4.0).unwrap();
    let dispatcher = IntegrationDispatcher::new().unwrap();
    let coord = SyncCoordinator::new(db.clone(), gdrive, dispatcher);

    let acc = GoogleAccount {
        id: "acc_cancel".into(),
        name: "ReadOnlyCancel".into(),
        email: "rocancel@test.local".into(),
        auth_type: GoogleAuthType::OAuth,
        client_id: "cid".into(),
        client_secret: "csec".into(),
        refresh_token: "rt".into(),
        sa_private_key: String::new(),
        sa_project_id: String::new(),
        sa_token_uri: String::new(),
        oauth_scopes: String::new(),
        qps_limit: None,
        enabled: true,
        read_only_lock: true,
        created_at: Utc::now(),
    };
    let drive = DriveRecord {
        drive_id: "drv_cancel".into(),
        account_id: "acc_cancel".into(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        drive_name: "CancelDrive".into(),
        remark: String::new(),
        is_team_drive: true,
        start_page_token: "100".into(),
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        total_nodes: 0,
        last_full_sync_at: None,
        last_inc_sync_at: None,
    };

    let mk_dir = |id: String, pid: String, name: String| CloudNode {
        id,
        drive_id: "drv_cancel".into(),
        parent_id: pid,
        name,
        mime_type: "application/vnd.google-apps.folder".into(),
        is_dir: true,
        size: 0,
        md5_checksum: String::new(),
        modified_time: 100,
        shortcut_target_id: String::new(),
        shortcut_target_mime: String::new(),
        trashed: false,
    };
    let mk_file = |id: String, pid: String, name: String, size: i64, md5: &str| CloudNode {
        id,
        drive_id: "drv_cancel".into(),
        parent_id: pid,
        name,
        mime_type: "video/x-matroska".into(),
        is_dir: false,
        size,
        md5_checksum: md5.into(),
        modified_time: 100,
        shortcut_target_id: String::new(),
        shortcut_target_mime: String::new(),
        trashed: false,
    };

    let mut nodes = Vec::with_capacity(10_200);
    nodes.push(mk_dir(
        "drv_cancel".into(),
        String::new(),
        "CancelDrive".into(),
    ));
    nodes.push(mk_dir("d_root".into(), "drv_cancel".into(), "Media".into()));
    for g in 0..50usize {
        let dir_a = format!("dir_{g}_a");
        let dir_b = format!("dir_{g}_b");
        let name = format!("Folder_{g:03}");
        nodes.push(mk_dir(dir_a.clone(), "d_root".into(), name.clone()));
        nodes.push(mk_dir(dir_b.clone(), "d_root".into(), name));
        nodes.push(mk_dir(
            format!("empty_{g}"),
            dir_a.clone(),
            "EmptyDir".into(),
        ));
        nodes.push(mk_file(
            format!("dup_{g}_1"),
            dir_a.clone(),
            "dup.mkv".into(),
            4096,
            "md5_dup",
        ));
        nodes.push(mk_file(
            format!("dup_{g}_2"),
            dir_b.clone(),
            "dup.mkv".into(),
            4096,
            "md5_dup",
        ));
        nodes.push(mk_file(
            format!("zero_{g}"),
            dir_b.clone(),
            "zero.mkv".into(),
            0,
            "",
        ));
        for f in 0..195usize {
            nodes.push(mk_file(
                format!("f_{g}_{f}"),
                dir_a.clone(),
                format!("item_{f:03}.mkv"),
                1024,
                "md5_item",
            ));
        }
    }

    let opts = DriveDedupeOptions {
        dry_run: true,
        path_prefix: "/".into(),
        merge_duplicate_dirs: true,
        dedupe_identical_files: true,
        clean_zero_byte_files: true,
        clean_empty_dirs: true,
        ..Default::default()
    };

    // Cancelling the parent JobControl before execution must propagate through the linked child
    // and abort all dry-run phases immediately.
    let parent_ctrl = Arc::new(JobControl::new());
    let child_ctrl = Arc::new(JobControl::new());
    parent_ctrl.link_child(&child_ctrl);
    parent_ctrl.cancel();

    let (report, _) = coord
        .execute_dedupe_on_nodes(super::super::dedupe::DedupeExecutionContext {
            drive: &drive,
            pool: super::super::dedupe::DedupePoolConfig {
                read_accts: Arc::new(vec![acc.clone()]),
                read_pkey: String::new(),
                read_strat: PoolScheduleStrategy::LeastInflight,
                read_cd: 60,
                write_accts: Arc::new(Vec::new()),
                write_pkey: String::new(),
                write_strat: PoolScheduleStrategy::LeastInflight,
                write_cd: 60,
                eff_conc: 1,
            },
            nodes_vec: nodes.clone(),
            opts: &opts,
            control: Some(child_ctrl.as_ref()),
            job_id: None,
        })
        .await
        .unwrap();

    assert_eq!(report.dirs_merged, 0);
    assert_eq!(report.children_moved, 0);
    assert_eq!(report.identical_files_trashed, 0);
    assert_eq!(report.zero_byte_files_trashed, 0);
    assert_eq!(report.empty_dirs_trashed, 0);
    assert!(report.remaining_duplicate_groups > 0);
    assert!(
        report.actions.iter().any(|a| a.kind == "cancelled"),
        "cancelled dry_run must record a cancelled action"
    );

    // Cancelling the parent JobControl concurrently while dry_run is running on spawn_blocking
    // must propagate to the internal linked child and stop without error.
    let live_parent = Arc::new(JobControl::new());
    let canceller_ctrl = Arc::clone(&live_parent);
    let canceller = tokio::spawn(async move {
        tokio::task::yield_now().await;
        canceller_ctrl.cancel();
    });

    let (mid_report, _) = coord
        .execute_dedupe_on_nodes(super::super::dedupe::DedupeExecutionContext {
            drive: &drive,
            pool: super::super::dedupe::DedupePoolConfig {
                read_accts: Arc::new(vec![acc]),
                read_pkey: String::new(),
                read_strat: PoolScheduleStrategy::LeastInflight,
                read_cd: 60,
                write_accts: Arc::new(Vec::new()),
                write_pkey: String::new(),
                write_strat: PoolScheduleStrategy::LeastInflight,
                write_cd: 60,
                eff_conc: 1,
            },
            nodes_vec: nodes,
            opts: &opts,
            control: Some(live_parent.as_ref()),
            job_id: None,
        })
        .await
        .unwrap();
    canceller.await.unwrap();

    assert!(
        mid_report.actions.iter().any(|a| a.kind == "cancelled"),
        "concurrently cancelled dry_run must record a cancelled action"
    );
}

#[tokio::test]
async fn test_bulk_dedupe_reconciles_all_enabled_tasks_and_defers_window_token_until_healthy() {
    use axum::{
        routing::{get, patch, post},
        Json, Router,
    };

    async fn run_case(fail_task_b_mount: bool) {
        let tmp_dir = std::env::temp_dir().join(format!(
            "sf_bulk_dedupe_reconcile_{}_{}",
            fail_task_b_mount,
            Uuid::new_v4().simple()
        ));
        let strm_a = tmp_dir.join("strm_a");
        let strm_b = tmp_dir.join("strm_b");
        let mount_a = tmp_dir.join("mount_a");
        let mount_b = tmp_dir.join("mount_b");
        std::fs::create_dir_all(strm_a.join("ShowA")).unwrap();
        std::fs::create_dir_all(strm_b.join("ShowB")).unwrap();
        std::fs::create_dir_all(&mount_a).unwrap();
        std::fs::create_dir_all(&mount_b).unwrap();

        let stale_a = strm_a.join("ShowA").join("StaleA.strm");
        let stale_b = strm_b.join("ShowB").join("StaleB.strm");
        std::fs::write(&stale_a, "/mnt/ShowA/StaleA.mkv").unwrap();
        std::fs::write(&stale_b, "/mnt/ShowB/StaleB.mkv").unwrap();

        let db = Database::open(&tmp_dir.join("test.db")).unwrap();
        let mut cfg = AppConfig::default();
        if fail_task_b_mount {
            cfg.mount_checks.push(CloudStatusRule {
                id: "mc_broken_b".into(),
                name: "BrokenMountB".into(),
                enabled: true,
                sign_file: tmp_dir
                    .join("missing_sign_file.txt")
                    .to_string_lossy()
                    .to_string(),
                sign_file_url: String::new(),
            });
            db.save_config(&cfg).await.unwrap();
        }

        let acc = GoogleAccount {
            id: "acc_bulk_dedupe".into(),
            name: "WritableBulkAcc".into(),
            email: "bulk@test.local".into(),
            auth_type: GoogleAuthType::OAuth,
            client_id: "cid".into(),
            client_secret: "csec".into(),
            refresh_token: "rt".into(),
            sa_private_key: String::new(),
            sa_project_id: String::new(),
            sa_token_uri: String::new(),
            oauth_scopes: String::new(),
            qps_limit: None,
            enabled: true,
            read_only_lock: false,
            created_at: Utc::now(),
        };
        db.upsert_account(&acc).await.unwrap();

        let drive_id = "drv_bulk_dedupe";
        let drive = DriveRecord {
            drive_id: drive_id.into(),
            account_id: acc.id.clone(),
            watch_account_id: String::new(),
            pool_id: String::new(),
            pull_concurrency_mode: "manual".into(),
            pull_concurrency: 1,
            pull_stream_cap: 1,
            pull_calibrated_at: None,
            drive_name: "BulkTeamDrive".into(),
            remark: String::new(),
            is_team_drive: true,
            start_page_token: "tok_init".into(),
            watch_channel_id: String::new(),
            watch_resource_id: String::new(),
            watch_expiration: None,
            total_nodes: 0,
            last_full_sync_at: None,
            last_inc_sync_at: None,
        };
        db.upsert_drive(&drive).await.unwrap();

        let mk_dir = |id: &str, pid: &str, name: &str| CloudNode {
            id: id.into(),
            drive_id: drive_id.into(),
            parent_id: pid.into(),
            name: name.into(),
            mime_type: "application/vnd.google-apps.folder".into(),
            is_dir: true,
            size: 0,
            md5_checksum: String::new(),
            modified_time: 10,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
            trashed: false,
        };
        let mk_file = |id: &str, pid: &str, name: &str, md5: &str| CloudNode {
            id: id.into(),
            drive_id: drive_id.into(),
            parent_id: pid.into(),
            name: name.into(),
            mime_type: "video/x-matroska".into(),
            is_dir: false,
            size: 20 * 1024 * 1024,
            md5_checksum: md5.into(),
            modified_time: 10,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
            trashed: false,
        };

        let mut initial_nodes = vec![
            mk_dir("dir_a", drive_id, "LibA"),
            mk_dir("show_a", "dir_a", "ShowA"),
            mk_dir("dir_b", drive_id, "LibB"),
            mk_dir("show_b", "dir_b", "ShowB"),
            mk_dir("dir_dup", drive_id, "DupPool"),
        ];
        // 500 identical duplicate pairs trigger the bulk >=500 ops tree-rebuild path.
        for i in 0..500 {
            let name = format!("Dup{:03}.mkv", i);
            let md5 = format!("md5_dup_{:03}", i);
            initial_nodes.push(mk_file(&format!("keep_{:03}", i), "dir_dup", &name, &md5));
            initial_nodes.push(mk_file(&format!("trash_{:03}", i), "dir_dup", &name, &md5));
        }
        db.replace_drive_tree(&drive, &initial_nodes).await.unwrap();

        let mut task_a = make_test_meta_task(drive_id, &strm_a, &mount_a);
        task_a.id = "task_bulk_a".into();
        task_a.name = "BulkTaskA".into();
        task_a.cloud_monitor_path = "/BulkTeamDrive/LibA".into();
        task_a.cloud_monitor_folder_id = "dir_a".into();
        task_a.download_missing_meta = false;

        let mut task_b = make_test_meta_task(drive_id, &strm_b, &mount_b);
        task_b.id = "task_bulk_b".into();
        task_b.name = "BulkTaskB".into();
        task_b.cloud_monitor_path = "/BulkTeamDrive/LibB".into();
        task_b.cloud_monitor_folder_id = "dir_b".into();
        task_b.download_missing_meta = false;
        if fail_task_b_mount {
            task_b.mount_check_group_id = "mc_broken_b".into();
        }
        db.upsert_task(&task_a).await.unwrap();
        db.upsert_task(&task_b).await.unwrap();

        let app = Router::new()
            .route(
                "/token",
                post(|| async {
                    Json(serde_json::json!({
                        "access_token": "tok_bulk",
                        "expires_in": 3600,
                        "token_type": "Bearer"
                    }))
                }),
            )
            .route(
                "/drive/v3/files/:id",
                patch(|| async { Json(serde_json::json!({ "id": "ok", "trashed": true })) }),
            )
            .route(
                "/drive/v3/changes/startPageToken",
                get(|| async { Json(serde_json::json!({ "startPageToken": "tok_500" })) }),
            )
            .route(
                "/drive/v3/files",
                get(move || async move {
                    Json(serde_json::json!({
                        "files": [
                            {
                                "id": "dir_a",
                                "name": "LibA",
                                "mimeType": "application/vnd.google-apps.folder",
                                "parents": [drive_id],
                                "modifiedTime": "2026-01-01T00:00:00Z",
                                "trashed": false
                            },
                            {
                                "id": "show_a",
                                "name": "ShowA",
                                "mimeType": "application/vnd.google-apps.folder",
                                "parents": ["dir_a"],
                                "modifiedTime": "2026-01-01T00:00:00Z",
                                "trashed": false
                            },
                            {
                                "id": "ep_a_new",
                                "name": "CleanA.mkv",
                                "mimeType": "video/x-matroska",
                                "parents": ["show_a"],
                                "size": "20971520",
                                "md5Checksum": "md5_a_new",
                                "modifiedTime": "2026-01-01T00:00:00Z",
                                "trashed": false
                            },
                            {
                                "id": "dir_b",
                                "name": "LibB",
                                "mimeType": "application/vnd.google-apps.folder",
                                "parents": [drive_id],
                                "modifiedTime": "2026-01-01T00:00:00Z",
                                "trashed": false
                            },
                            {
                                "id": "show_b",
                                "name": "ShowB",
                                "mimeType": "application/vnd.google-apps.folder",
                                "parents": ["dir_b"],
                                "modifiedTime": "2026-01-01T00:00:00Z",
                                "trashed": false
                            },
                            {
                                "id": "ep_b_new",
                                "name": "CleanB.mkv",
                                "mimeType": "video/x-matroska",
                                "parents": ["show_b"],
                                "size": "20971520",
                                "md5Checksum": "md5_b_new",
                                "modifiedTime": "2026-01-01T00:00:00Z",
                                "trashed": false
                            }
                        ]
                    }))
                }),
            )
            .route(
                "/drive/v3/changes",
                get(|| async {
                    Json(serde_json::json!({
                        "newStartPageToken": "tok_505",
                        "changes": [{
                            "fileId": "ep_b_win",
                            "removed": false,
                            "file": {
                                "id": "ep_b_win",
                                "name": "WindowB.mkv",
                                "mimeType": "video/x-matroska",
                                "parents": ["show_b"],
                                "size": "20971520",
                                "md5Checksum": "md5_b_win",
                                "modifiedTime": "2026-01-01T00:01:00Z",
                                "trashed": false
                            }
                        }]
                    }))
                }),
            );

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let base_url = format!("http://{}", addr);
        let srv = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let gdrive = GoogleDriveHub::new_with_base_urls("", 1000.0, &base_url, &base_url).unwrap();
        gdrive.set_test_token_uri_override(format!("{}/token", base_url));
        let coord = SyncCoordinator::new(db.clone(), gdrive, IntegrationDispatcher::new().unwrap());

        let rep = coord
            .reconcile_drive_duplicates(
                drive_id,
                &DriveDedupeOptions {
                    dry_run: false,
                    concurrency: 16,
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        srv.abort();

        assert_eq!(rep.identical_files_trashed, 500);
        assert!(
            strm_a.join("ShowA").join("CleanA.strm").exists(),
            "healthy task A must be reconciled after bulk dedupe"
        );
        assert!(
            !stale_a.exists(),
            "stale STRM in task A must be removed during bulk dedupe reconciliation"
        );

        let drv_after = db.get_drive(drive_id).await.unwrap().unwrap();
        if fail_task_b_mount {
            assert_eq!(
                drv_after.start_page_token, "tok_500",
                "pending_window_token must stay deferred when a sibling task fails mount health"
            );
            assert!(
                stale_b.exists(),
                "unhealthy task B must not be modified when mount check fails"
            );
            assert!(
                db.get_node("ep_b_win").await.unwrap().is_none(),
                "deferred window change must not be committed to gd_nodes when task B failed"
            );
        } else {
            assert_eq!(
                drv_after.start_page_token, "tok_505",
                "pending_window_token must commit after all enabled tasks reconcile cleanly"
            );
            assert!(strm_b.join("ShowB").join("CleanB.strm").exists());
            assert!(strm_b.join("ShowB").join("WindowB.strm").exists());
            assert!(!stale_b.exists());
            assert!(db.get_node("ep_b_win").await.unwrap().is_some());
        }

        coord.shutdown_log_writer().await;
        let _ = std::fs::remove_dir_all(&tmp_dir);
    }

    run_case(false).await;
    run_case(true).await;
}

#[tokio::test]
async fn test_dedupe_cancelled_live_run_still_runs_decoupled_catchup() {
    use axum::{
        extract::Path,
        routing::{get, patch},
        Json, Router,
    };
    use std::sync::atomic::{AtomicUsize, Ordering};

    let tmp_dir = tempfile::TempDir::new().unwrap();
    let db = Database::open(&tmp_dir.path().join("dedupe_cancel_catchup.db")).unwrap();
    let acc = GoogleAccount {
        id: "acc_dc".into(),
        name: "DedupeCancel".into(),
        email: "dc@example.com".into(),
        auth_type: GoogleAuthType::OAuth,
        client_id: "cid".into(),
        client_secret: "csec".into(),
        refresh_token: "rt".into(),
        sa_private_key: String::new(),
        sa_project_id: String::new(),
        sa_token_uri: String::new(),
        oauth_scopes: String::new(),
        qps_limit: None,
        enabled: true,
        read_only_lock: false,
        created_at: Utc::now(),
    };
    db.upsert_account(&acc).await.unwrap();

    let drive = DriveRecord {
        drive_id: "drv_dc".into(),
        account_id: acc.id.clone(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        drive_name: "CancelDrive".into(),
        remark: String::new(),
        is_team_drive: true,
        start_page_token: "tok_1".into(),
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        total_nodes: 3,
        last_full_sync_at: None,
        last_inc_sync_at: None,
    };
    db.upsert_drive(&drive).await.unwrap();

    let mk_file = |id: &str, name: &str, mt: i64| CloudNode {
        id: id.into(),
        drive_id: "drv_dc".into(),
        parent_id: "drv_dc".into(),
        name: name.into(),
        mime_type: "video/x-matroska".into(),
        is_dir: false,
        size: 1024,
        md5_checksum: "md5_same".into(),
        modified_time: mt,
        shortcut_target_id: String::new(),
        shortcut_target_mime: String::new(),
        trashed: false,
    };
    db.upsert_nodes_batch(&[
        mk_file("dup_keep", "Movie.mkv", 10),
        mk_file("dup_trash_1", "Movie.mkv", 20),
        mk_file("dup_trash_2", "Movie.mkv", 30),
    ])
    .await
    .unwrap();

    let parent_ctrl = Arc::new(JobControl::new());
    let parent_ctrl_c = Arc::clone(&parent_ctrl);
    let trashed_ids = Arc::new(parking_lot::Mutex::new(Vec::<String>::new()));
    let trashed_ids_patch = Arc::clone(&trashed_ids);
    let trashed_ids_changes = Arc::clone(&trashed_ids);
    let changes_hits = Arc::new(AtomicUsize::new(0));
    let changes_hits_c = Arc::clone(&changes_hits);

    let app = Router::new()
        .route(
            "/drive/v3/files/:id",
            patch(move |Path(id): Path<String>| {
                let ctrl = Arc::clone(&parent_ctrl_c);
                let trashed = Arc::clone(&trashed_ids_patch);
                async move {
                    trashed.lock().push(id.clone());
                    // Cancel the dedupe run right after the first cloud trash succeeds.
                    ctrl.cancel();
                    Json(serde_json::json!({ "id": id, "trashed": true }))
                }
            }),
        )
        .route(
            "/drive/v3/changes",
            get(move || {
                let trashed = Arc::clone(&trashed_ids_changes);
                let hits = Arc::clone(&changes_hits_c);
                async move {
                    hits.fetch_add(1, Ordering::SeqCst);
                    let changes: Vec<serde_json::Value> = trashed
                        .lock()
                        .iter()
                        .map(|fid| {
                            serde_json::json!({
                                "fileId": fid,
                                "removed": true
                            })
                        })
                        .collect();
                    Json(serde_json::json!({
                        "newStartPageToken": "tok_2",
                        "changes": changes
                    }))
                }
            }),
        );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base_url = format!("http://{}", listener.local_addr().unwrap());
    let srv = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let gdrive = GoogleDriveHub::new_with_base_urls("", 1000.0, &base_url, &base_url).unwrap();
    gdrive.seed_test_access_token(&acc.id, "tok_dc");
    let coord = SyncCoordinator::new(db.clone(), gdrive, IntegrationDispatcher::new().unwrap());

    let rep = coord
        .reconcile_drive_duplicates_with_control(
            "drv_dc",
            &DriveDedupeOptions {
                dry_run: false,
                concurrency: 1,
                ..Default::default()
            },
            Some(&parent_ctrl),
        )
        .await
        .unwrap();
    srv.abort();

    assert!(parent_ctrl.is_cancelled());
    assert!(rep.identical_files_trashed >= 1);
    assert!(
        changes_hits.load(Ordering::SeqCst) >= 1,
        "DedupeCatchup must run even when dedupe_ctrl was cancelled"
    );
    assert_eq!(
        db.get_drive("drv_dc")
            .await
            .unwrap()
            .unwrap()
            .start_page_token,
        "tok_2"
    );
    let trashed_snapshot = trashed_ids.lock().clone();
    for tid in &trashed_snapshot {
        assert!(
            db.get_node(tid).await.unwrap().is_none(),
            "trashed node {} must be reconciled out of SQLite",
            tid
        );
    }

    coord.shutdown_log_writer().await;
}

#[tokio::test]
async fn test_dedupe_untokenized_drive_runs_full_tree_refresh() {
    use axum::{
        extract::Path,
        routing::{get, patch},
        Json, Router,
    };
    use std::sync::atomic::{AtomicUsize, Ordering};

    let tmp_dir = tempfile::TempDir::new().unwrap();
    let db = Database::open(&tmp_dir.path().join("dedupe_untokenized.db")).unwrap();
    let acc = GoogleAccount {
        id: "acc_du".into(),
        name: "DedupeUntok".into(),
        email: "du@example.com".into(),
        auth_type: GoogleAuthType::OAuth,
        client_id: "cid".into(),
        client_secret: "csec".into(),
        refresh_token: "rt".into(),
        sa_private_key: String::new(),
        sa_project_id: String::new(),
        sa_token_uri: String::new(),
        oauth_scopes: String::new(),
        qps_limit: None,
        enabled: true,
        read_only_lock: false,
        created_at: Utc::now(),
    };
    db.upsert_account(&acc).await.unwrap();

    let drive = DriveRecord {
        drive_id: "drv_du".into(),
        account_id: acc.id.clone(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        drive_name: "UntokDrive".into(),
        remark: String::new(),
        is_team_drive: true,
        start_page_token: String::new(),
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        total_nodes: 2,
        last_full_sync_at: None,
        last_inc_sync_at: None,
    };
    db.upsert_drive(&drive).await.unwrap();

    let strm_dir = tmp_dir.path().join("strm_du");
    std::fs::create_dir_all(&strm_dir).unwrap();
    let stale_strm = strm_dir.join("ZeroDup.strm");
    std::fs::write(&stale_strm, "/mnt/UntokDrive/ZeroDup.mkv").unwrap();

    let task_du = SyncTask {
        id: "task_du".into(),
        name: "UntokDedupeTask".into(),
        enabled: true,
        drive_id: "drv_du".into(),
        cloud_monitor_path: "/UntokDrive".into(),
        cloud_monitor_folder_id: String::new(),
        local_mount_root: "/mnt".into(),
        strm_output_dir: strm_dir.to_string_lossy().to_string(),
        folder_mappings: vec![],
        mount_check_group_id: String::new(),
        realtime_webhook_enabled: false,
        poll_interval_seconds: 300,
        full_sync_interval_hours: 0,
        num_threads: 0,
        meta_download_cap: 0,
        meta_upload_streams: 0,
        meta_upload_cap: 0,
        strm_mode: StrmMode::Local,
        cloud_link_type: CloudLinkType::Alist,
        cloud_base_url: String::new(),
        cloud_url_suffix: String::new(),
        strm_strip_prefix: String::new(),
        strm_exts: ".mkv".into(),
        min_video_size_mb: 0,
        exclude_keywords: String::new(),
        skip_bdmv_fragments: true,
        force_overwrite_strm: false,
        download_missing_meta: false,
        meta_download_source: MetaDownloadSource::DriveApi,
        meta_exts: ".nfo".into(),
        max_meta_size_mb: 100,
        oversized_meta_approval_enabled: true,
        conflict_policy: MetaConflictPolicy::KeepLocal,
        local_only_policy: MetaLocalOnlyPolicy::KeepLocal,
        upload_meta_whitelist: String::new(),
        enable_paired_orphan_gc: true,
        protect_subtitles_on_delete: true,
        clean_empty_folders: true,
        direct_folder_delete_fastpath: true,
        circuit_breaker_enabled: false,
        max_delete_count: 50,
        max_delete_ratio: 0.3,
        last_run_at: None,
        last_status: String::new(),
    };
    db.upsert_task(&task_du).await.unwrap();

    let mk_file = |id: &str, name: &str, size: i64, mt: i64| CloudNode {
        id: id.into(),
        drive_id: "drv_du".into(),
        parent_id: "drv_du".into(),
        name: name.into(),
        mime_type: "video/x-matroska".into(),
        is_dir: false,
        size,
        md5_checksum: "md5_du".into(),
        modified_time: mt,
        shortcut_target_id: String::new(),
        shortcut_target_mime: String::new(),
        trashed: false,
    };
    db.upsert_nodes_batch(&[
        mk_file("du_keep", "Same.mkv", 1024, 10),
        mk_file("du_trash", "Same.mkv", 1024, 20),
        mk_file("du_zero_1", "ZeroDup.mkv", 0, 10),
        mk_file("du_zero_2", "ZeroDup.mkv", 0, 20),
    ])
    .await
    .unwrap();

    let tree_list_hits = Arc::new(AtomicUsize::new(0));
    let tree_list_hits_c = Arc::clone(&tree_list_hits);

    let app = Router::new()
        .route(
            "/drive/v3/files/:id",
            patch(|Path(id): Path<String>| async move {
                Json(serde_json::json!({ "id": id, "trashed": true }))
            }),
        )
        .route(
            "/drive/v3/changes/startPageToken",
            get(|| async { Json(serde_json::json!({ "startPageToken": "tok_fresh" })) }),
        )
        .route(
            "/drive/v3/files",
            get(move || {
                let hits = Arc::clone(&tree_list_hits_c);
                async move {
                    hits.fetch_add(1, Ordering::SeqCst);
                    Json(serde_json::json!({
                        "files": [{
                            "id": "du_keep",
                            "name": "Same.mkv",
                            "mimeType": "video/x-matroska",
                            "parents": ["drv_du"],
                            "size": "1024",
                            "md5Checksum": "md5_du",
                            "modifiedTime": "2026-01-01T00:00:00Z",
                            "trashed": false
                        }]
                    }))
                }
            }),
        )
        .route(
            "/drive/v3/changes",
            get(|| async {
                Json(serde_json::json!({
                    "newStartPageToken": "tok_fresh",
                    "changes": []
                }))
            }),
        );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base_url = format!("http://{}", listener.local_addr().unwrap());
    let srv = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let gdrive = GoogleDriveHub::new_with_base_urls("", 1000.0, &base_url, &base_url).unwrap();
    gdrive.seed_test_access_token(&acc.id, "tok_du");
    let coord = SyncCoordinator::new(db.clone(), gdrive, IntegrationDispatcher::new().unwrap());

    let rep = coord
        .reconcile_drive_duplicates(
            "drv_du",
            &DriveDedupeOptions {
                dry_run: false,
                concurrency: 1,
                ..Default::default()
            },
        )
        .await
        .unwrap();
    srv.abort();

    assert_eq!(rep.identical_files_trashed, 1);
    assert!(
        tree_list_hits.load(Ordering::SeqCst) >= 1,
        "untokenized drive must run full-tree refresh after dedupe mutations"
    );
    assert_eq!(
        db.get_drive("drv_du")
            .await
            .unwrap()
            .unwrap()
            .start_page_token,
        "tok_fresh"
    );
    assert!(db.get_node("du_keep").await.unwrap().is_some());
    assert!(db.get_node("du_trash").await.unwrap().is_none());
    assert!(
        !stale_strm.exists(),
        "untokenized dedupe catchup must reconcile enabled tasks and remove trashed duplicate STRM"
    );
    assert!(
        strm_dir.join("Same.strm").exists(),
        "untokenized dedupe catchup must generate STRM for surviving node"
    );

    coord.shutdown_log_writer().await;
}

#[tokio::test]
async fn test_dedupe_skips_catchup_when_server_is_shutting_down() {
    use axum::{
        extract::Path,
        routing::{get, patch},
        Json, Router,
    };
    use std::sync::atomic::{AtomicUsize, Ordering};

    let tmp_dir = tempfile::TempDir::new().unwrap();
    let db = Database::open(&tmp_dir.path().join("dedupe_shutdown_skip.db")).unwrap();
    let acc = GoogleAccount {
        id: "acc_ds".into(),
        name: "DedupeShutdown".into(),
        email: "ds@example.com".into(),
        auth_type: GoogleAuthType::OAuth,
        client_id: "cid".into(),
        client_secret: "csec".into(),
        refresh_token: "rt".into(),
        sa_private_key: String::new(),
        sa_project_id: String::new(),
        sa_token_uri: String::new(),
        oauth_scopes: String::new(),
        qps_limit: None,
        enabled: true,
        read_only_lock: false,
        created_at: Utc::now(),
    };
    db.upsert_account(&acc).await.unwrap();

    let drive = DriveRecord {
        drive_id: "drv_ds".into(),
        account_id: acc.id.clone(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        drive_name: "ShutdownDrive".into(),
        remark: String::new(),
        is_team_drive: true,
        start_page_token: "tok_1".into(),
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        total_nodes: 2,
        last_full_sync_at: None,
        last_inc_sync_at: None,
    };
    db.upsert_drive(&drive).await.unwrap();

    let mk_file = |id: &str, mt: i64| CloudNode {
        id: id.into(),
        drive_id: "drv_ds".into(),
        parent_id: "drv_ds".into(),
        name: "Movie.mkv".into(),
        mime_type: "video/x-matroska".into(),
        is_dir: false,
        size: 1024,
        md5_checksum: "md5_ds".into(),
        modified_time: mt,
        shortcut_target_id: String::new(),
        shortcut_target_mime: String::new(),
        trashed: false,
    };
    db.upsert_nodes_batch(&[mk_file("ds_keep", 10), mk_file("ds_trash", 20)])
        .await
        .unwrap();

    let (shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
    let shutdown_tx = Arc::new(shutdown_tx);
    let shutdown_tx_c = Arc::clone(&shutdown_tx);
    let changes_hits = Arc::new(AtomicUsize::new(0));
    let changes_hits_c = Arc::clone(&changes_hits);

    let app = Router::new()
        .route(
            "/drive/v3/files/:id",
            patch(move |Path(id): Path<String>| {
                let tx = Arc::clone(&shutdown_tx_c);
                async move {
                    let _ = tx.send(true);
                    Json(serde_json::json!({ "id": id, "trashed": true }))
                }
            }),
        )
        .route(
            "/drive/v3/changes",
            get(move || {
                let hits = Arc::clone(&changes_hits_c);
                async move {
                    hits.fetch_add(1, Ordering::SeqCst);
                    Json(serde_json::json!({
                        "newStartPageToken": "tok_2",
                        "changes": []
                    }))
                }
            }),
        );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base_url = format!("http://{}", listener.local_addr().unwrap());
    let srv = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let gdrive = GoogleDriveHub::new_with_base_urls("", 1000.0, &base_url, &base_url).unwrap();
    gdrive.seed_test_access_token(&acc.id, "tok_ds");
    let coord = SyncCoordinator::new(db.clone(), gdrive, IntegrationDispatcher::new().unwrap())
        .with_shutdown_rx(shutdown_rx);

    let rep = coord
        .reconcile_drive_duplicates(
            "drv_ds",
            &DriveDedupeOptions {
                dry_run: false,
                concurrency: 1,
                ..Default::default()
            },
        )
        .await
        .unwrap();
    srv.abort();

    assert_eq!(rep.identical_files_trashed, 1);
    assert_eq!(
        changes_hits.load(Ordering::SeqCst),
        0,
        "DedupeCatchup must be skipped during graceful server shutdown"
    );

    coord.shutdown_log_writer().await;
}
