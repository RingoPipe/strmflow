use super::*;
use crate::engine::SyncCoordinator;
use crate::models::*;
use std::collections::HashMap;

#[tokio::test]
async fn test_dedupe_deterministic_primary_tiebreak_and_empty_dir_layer_order() {
    let (_tmp_dir, _db, coord) = open_test_coordinator("test.db");
    let drive = make_drive_record("drv_ord", "acc", "OrderDrive", "1");

    let mk_dir =
        |id: &str, pid: &str, name: &str, mt: i64| make_dir_node("drv_ord", id, pid, name, mt);
    let mk_file =
        |id: &str, pid: &str, name: &str| make_file_node("drv_ord", id, pid, name, 1024, "abc", 10);

    let nodes = vec![
        mk_dir("drv_ord", "", "OrderDrive", 0),
        // Tie-break by child_count: g1_b has 2 children vs g1_a has 1 child even though g1_a is newer
        mk_dir("g1_a", "drv_ord", "GroupCount", 100),
        mk_dir("g1_b", "drv_ord", "GroupCount", 50),
        mk_file("f1", "g1_a", "a.mkv"),
        mk_file("f2", "g1_b", "b1.mkv"),
        mk_file("f3", "g1_b", "b2.mkv"),
        // Tie-break by modified_time: equal child_count (1 each) -> newer modified_time wins (g2_new)
        mk_dir("g2_old", "drv_ord", "GroupMtime", 10),
        mk_dir("g2_new", "drv_ord", "GroupMtime", 99),
        mk_file("f4", "g2_old", "x.mkv"),
        mk_file("f5", "g2_new", "y.mkv"),
        // Tie-break by id: equal child_count (1 each) & modified_time (50) -> smaller id wins (g3_a)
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
        .execute_dedupe_on_nodes(crate::engine::dedupe::DedupeExecutionContext {
            drive: &drive,
            pool: make_dry_run_pool_config(Vec::new(), PoolScheduleStrategy::RoundRobin, 0),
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
    let mk_node = |id: &str, pid: &str, name: &str, is_dir: bool| {
        if is_dir {
            make_dir_node("drv_path", id, pid, name, 10)
        } else {
            make_file_node("drv_path", id, pid, name, 1024, "", 10)
        }
    };

    // Cycle parity: A <-> B, C -> A, and files under A and B.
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

    // 66-deep acyclic chain: n0 (root) -> n1 -> ... -> n65, plus files at depth 64/66.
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

    // Cold cache, deepest-first (must not poison n2..n63 with truncated paths).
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

    // Warm cache, shallow-first (base.1 + chain.len() > 64 fallback path).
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

#[test]
fn test_resolve_path_cached_handles_orphans_missing_ids_and_slash_sanitization() {
    let mut nodes: HashMap<String, CloudNode> = HashMap::new();
    let root = make_dir_node("drv_edge", "root", "", "MediaDrive", 10);
    let slash_dir = make_dir_node("drv_edge", "d_slash", "root", "Fate/Zero", 10);
    let slash_file = make_file_node(
        "drv_edge",
        "f_slash",
        "d_slash",
        "S01/E01.mkv",
        2048,
        "md5_s",
        10,
    );
    let orphan_dir = make_dir_node("drv_edge", "d_orphan", "missing_parent", "OrphanShow", 10);
    let orphan_file = make_file_node(
        "drv_edge", "f_orphan", "d_orphan", "ep1.mkv", 1024, "md5_o", 10,
    );
    for n in [
        root,
        slash_dir,
        slash_file.clone(),
        orphan_dir,
        orphan_file.clone(),
    ] {
        nodes.insert(n.id.clone(), n);
    }

    let mut cache: HashMap<String, (String, usize)> = HashMap::new();

    // Unknown node ID resolves to /_unresolved/<id> with depth 0 and matches direct walk.
    assert_eq!(
        SyncCoordinator::resolve_path_cached(&nodes, &mut cache, "nonexistent"),
        SyncCoordinator::resolve_path_in_map(&nodes, "nonexistent")
    );
    assert_eq!(
        SyncCoordinator::resolve_path_cached(&nodes, &mut cache, "nonexistent"),
        ("/_unresolved/nonexistent".to_string(), 0)
    );
    assert_eq!(
        cache.get("nonexistent"),
        Some(&("/_unresolved/nonexistent".to_string(), 0))
    );

    // Orphan chains resolve relative to the highest reachable ancestor and match direct walk.
    for id in ["d_orphan", "f_orphan", "d_slash", "f_slash", "root"] {
        let cached = SyncCoordinator::resolve_path_cached(&nodes, &mut cache, id);
        let direct = SyncCoordinator::resolve_path_in_map(&nodes, id);
        assert_eq!(cached, direct, "cached vs direct mismatch for {id}");
    }

    // Embedded '/' characters are sanitized consistently with Rclone full-width slash.
    let (slash_path, depth) =
        SyncCoordinator::resolve_node_path_with_dir_cache(&nodes, &mut cache, &slash_file);
    assert_eq!(slash_path, "/MediaDrive/Fate／Zero/S01／E01.mkv");
    assert_eq!(depth, 3);

    let (orphan_path, orphan_depth) =
        SyncCoordinator::resolve_node_path_with_dir_cache(&nodes, &mut cache, &orphan_file);
    assert_eq!(orphan_path, "/OrphanShow/ep1.mkv");
    assert_eq!(orphan_depth, 2);
}
