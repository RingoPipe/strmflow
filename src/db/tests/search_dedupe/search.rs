use crate::db::test_helpers::*;
use crate::db::*;
use anyhow::Result;
use rusqlite::params;
use tempfile::TempDir;

fn reference_baseline_search(
    db: &BlockingReadDb,
    drive_id: &str,
    keyword: &str,
    kind_filter: &str,
    limit: usize,
) -> Result<Vec<(CloudNode, String)>> {
    let kw = keyword.trim();
    if kw.is_empty() {
        return Ok(Vec::new());
    }
    let pattern = format!(
        "%{}%",
        kw.replace('\\', "\\\\")
            .replace('%', "\\%")
            .replace('_', "\\_")
    );
    let cap = limit.clamp(1, 500) as i64;
    let conn = db.read_conn().unwrap();
    let nodes: Vec<CloudNode> = {
        let mut stmt = conn.prepare(
            "SELECT id, drive_id, parent_id, name, mime_type, is_dir, size,
                    md5_checksum, modified_time, shortcut_target_id, shortcut_target_mime, trashed
             FROM gd_nodes
             WHERE drive_id = ?1 AND id != ?1 AND trashed = 0
               AND name LIKE ?2 ESCAPE '\\'
             ORDER BY is_dir DESC, name ASC
             LIMIT ?3",
        )?;
        let fetch_cap = if kind_filter == "all" || kind_filter.is_empty() {
            cap
        } else {
            (cap * 4).min(2000)
        };
        let rows = stmt.query_map(
            params![drive_id, pattern, fetch_cap],
            crate::db::nodes::map_cloud_node_row,
        )?;
        let mut v = Vec::new();
        for r in rows {
            v.push(r?);
        }
        v
    };

    let video_exts = [
        ".mkv", ".mp4", ".avi", ".ts", ".m2ts", ".iso", ".mov", ".wmv", ".flv", ".rmvb", ".webm",
    ];
    let sub_exts = [".ass", ".srt", ".ssa", ".sup", ".sub", ".vtt"];
    let img_exts = [".jpg", ".jpeg", ".png", ".webp", ".tbn", ".svg", ".gif"];
    let meta_exts = [".nfo", ".xml", ".json", ".txt"];

    let mut out = Vec::new();
    for n in nodes {
        let lower = n.name.to_lowercase();
        let keep = match kind_filter {
            "dir" => n.is_dir,
            "video" => !n.is_dir && video_exts.iter().any(|e| lower.ends_with(e)),
            "subtitle" => !n.is_dir && sub_exts.iter().any(|e| lower.ends_with(e)),
            "image" => !n.is_dir && img_exts.iter().any(|e| lower.ends_with(e)),
            "meta" => !n.is_dir && meta_exts.iter().any(|e| lower.ends_with(e)),
            _ => true,
        };
        if !keep {
            continue;
        }
        let full_path = BlockingReadDb::resolve_node_path_on_conn(&conn, &n.id)?
            .unwrap_or_else(|| format!("/{}", n.name));
        out.push((n, full_path));
        if out.len() >= limit.clamp(1, 500) {
            break;
        }
    }
    Ok(out)
}

#[test]
fn test_search_drive_nodes_parity_across_queries_and_filters() {
    let tmp = TempDir::new().unwrap();
    let db = Database::open(&tmp.path().join("search_parity.db"))
        .unwrap()
        .blocking();
    assert!(
        db.inner.fts5_trigram_enabled,
        "bundled SQLite should support FTS5 trigram"
    );

    let drive = sample_drive("drv1", "MediaDrive");
    let other_drive = sample_drive("drv2", "OtherDrive");
    db.upsert_drive(&drive).unwrap();
    db.upsert_drive(&other_drive).unwrap();

    let mut trashed_dir = sample_node("d_trashed", "drv1", "drv1", "TrashedSeason", true);
    trashed_dir.trashed = true;
    let mut trashed_file =
        sample_node("f_trashed", "drv1", "d_shows", "Episode_Trashed.mkv", false);
    trashed_file.trashed = true;

    let nodes = vec![
        sample_node("d_shows", "drv1", "drv1", "Shows", true),
        sample_node("d_ep_dir", "drv1", "d_shows", "Episode Specials", true),
        sample_node("d_slash", "drv1", "d_shows", "AC/DC Live", true),
        sample_node("d_cjk", "drv1", "drv1", "流浪地球合集", true),
        trashed_dir,
        // Under trashed ancestor (node itself is not trashed -> fallback /{name})
        sample_node(
            "f_under_trashed",
            "drv1",
            "d_trashed",
            "Episode_OrphanTrashed.mkv",
            false,
        ),
        // Under missing ancestor -> fallback /{name}
        sample_node(
            "f_missing_parent",
            "drv1",
            "nonexistent_dir",
            "Episode_MissingParent.mkv",
            false,
        ),
        // Cycle: cyc_a <-> cyc_b -> fallback /{name}
        sample_node("cyc_a", "drv1", "cyc_b", "CycleDirA", true),
        sample_node("cyc_b", "drv1", "cyc_a", "CycleDirB", true),
        sample_node("f_in_cycle", "drv1", "cyc_a", "Episode_Cycle.mkv", false),
        // Regular files covering all kinds, CJK, wildcards, special FTS5 chars, slash in name
        sample_node("f_ep1", "drv1", "d_ep_dir", "Episode 01 - Pilot.mkv", false),
        sample_node(
            "f_ep2",
            "drv1",
            "d_ep_dir",
            "episode 02 - sequel.MP4",
            false,
        ),
        sample_node("f_ep_sub", "drv1", "d_ep_dir", "Episode 01.zh.srt", false),
        sample_node(
            "f_ep_img",
            "drv1",
            "d_ep_dir",
            "Episode 01-thumb.jpg",
            false,
        ),
        sample_node("f_ep_nfo", "drv1", "d_ep_dir", "Episode 01.nfo", false),
        sample_node(
            "f_slash_file",
            "drv1",
            "d_slash",
            "Part 1/2 Episode.mkv",
            false,
        ),
        sample_node("f_cjk_vid", "drv1", "d_cjk", "流浪地球2.2023.mkv", false),
        sample_node(
            "f_cjk_sub",
            "drv1",
            "d_cjk",
            "流浪地球2.中文字幕.ass",
            false,
        ),
        sample_node(
            "f_wild_pct",
            "drv1",
            "d_shows",
            "100% Pure Episode.mkv",
            false,
        ),
        sample_node("f_wild_und", "drv1", "d_shows", "foo_bar_baz.mkv", false),
        sample_node(
            "f_wild_both",
            "drv1",
            "d_shows",
            "100%_test_file.txt",
            false,
        ),
        sample_node(
            "f_wild_bs",
            "drv1",
            "d_shows",
            r"path\with\slash.txt",
            false,
        ),
        sample_node(
            "f_quote",
            "drv1",
            "d_shows",
            "Director\"Cut\" (2024) [S01-E02].mkv",
            false,
        ),
        sample_node("f_star", "drv1", "d_shows", "Star*Wars Re:Zero.mp4", false),
        sample_node("f_short_a", "drv1", "d_shows", "A.mkv", false),
        sample_node("f_short_ab", "drv1", "d_shows", "AB.srt", false),
        trashed_file,
    ];
    db.replace_drive_tree(&drive, &nodes).unwrap();
    db.replace_drive_tree(
        &other_drive,
        &[sample_node(
            "other_ep",
            "drv2",
            "drv2",
            "Episode 99 Other.mkv",
            false,
        )],
    )
    .unwrap();

    let queries = [
        "e",             // 1-char ASCII
        "A",             // 1-char ASCII
        "Ep",            // 2-char ASCII
        "AB",            // 2-char ASCII
        "Episode",       // 3+ char ASCII
        "episode",       // case-insensitive ASCII
        "流",            // 1-char CJK (3 UTF-8 bytes!)
        "流浪",          // 2-char CJK (6 UTF-8 bytes!)
        "流浪地",        // 3-char CJK
        "中文字幕",      // 4-char CJK
        "%",             // 1-char wildcard
        "_",             // 1-char wildcard
        "100%",          // 3+ char with %
        "foo_bar",       // 3+ char with _
        "100%_test",     // 3+ char with % and _
        r"a\b",          // backslash non-match
        r"with\slash",   // 3+ char with literal backslash
        "Director\"Cut", // FTS5 double quote
        "S01-E02",       // FTS5 hyphen
        "(2024)",        // FTS5 parens
        "Star*Wars",     // FTS5 asterisk
        "Re:Zero",       // FTS5 colon
        "AC/DC",         // literal slash in folder name
        "Cycle",         // cycle fallback
        "MediaDrive",    // drive root name must be excluded (id != drive_id)
    ];
    let kinds = ["all", "", "dir", "video", "subtitle", "image", "meta"];
    let limits = [2usize, 5, 50];

    for &q in &queries {
        for &kind in &kinds {
            for &lim in &limits {
                let expected = reference_baseline_search(&db, "drv1", q, kind, lim).unwrap();
                let actual = db.search_drive_nodes("drv1", q, kind, lim).unwrap();
                let exp_pairs: Vec<(&str, &str)> = expected
                    .iter()
                    .map(|(n, p)| (n.id.as_str(), p.as_str()))
                    .collect();
                let act_pairs: Vec<(&str, &str)> = actual
                    .iter()
                    .map(|(n, p)| (n.id.as_str(), p.as_str()))
                    .collect();
                assert_eq!(
                    act_pairs, exp_pairs,
                    "mismatch for query={:?}, kind={:?}, limit={}",
                    q, kind, lim
                );
            }
        }
    }

    // Verify specific edge-case path expectations directly.
    let slash_res = db
        .search_drive_nodes("drv1", "Part 1/2", "all", 10)
        .unwrap();
    assert_eq!(slash_res.len(), 1);
    assert_eq!(
        slash_res[0].1,
        "/MediaDrive/Shows/AC\u{FF0F}DC Live/Part 1\u{FF0F}2 Episode.mkv"
    );

    let orphan_res = db
        .search_drive_nodes("drv1", "OrphanTrashed", "all", 10)
        .unwrap();
    assert_eq!(orphan_res.len(), 1);
    assert_eq!(orphan_res[0].1, "/Episode_OrphanTrashed.mkv");

    let cycle_res = db
        .search_drive_nodes("drv1", "Episode_Cycle", "all", 10)
        .unwrap();
    assert_eq!(cycle_res.len(), 1);
    assert_eq!(cycle_res[0].1, "/Episode_Cycle.mkv");

    // Verify truncation behavior (limit + 1 pattern used by filemanager::search_files).
    let trunc_check = db.search_drive_nodes("drv1", "Episode", "all", 4).unwrap();
    assert_eq!(trunc_check.len(), 4);
    assert_fts5_integrity(&db);
}

fn build_50k_search_fixture(db: &BlockingWriteDb) {
    let drive = sample_drive("bench_drive", "BenchDrive");
    db.upsert_drive(&drive).unwrap();

    // Build a 50,000-node tree: 50 shows x 5 seasons = 250 season folders, ~199 files per season.
    let mut nodes = Vec::with_capacity(50_000);
    let mut idx = 0usize;
    for s in 0..50 {
        let show_id = format!("show_{:03}", s);
        nodes.push(sample_node(
            &show_id,
            "bench_drive",
            "bench_drive",
            &format!("Series {:03}", s),
            true,
        ));
        idx += 1;
        for sea in 0..5 {
            let sea_id = format!("show_{:03}_s{:02}", s, sea);
            nodes.push(sample_node(
                &sea_id,
                "bench_drive",
                &show_id,
                &format!("Season {:02}", sea + 1),
                true,
            ));
            idx += 1;
            for f in 0..199 {
                if idx >= 50_000 {
                    break;
                }
                // ~1% (~500 files) match "Episode", rest are non-matching media/meta files.
                let name = if f % 100 == 0 || (s < 10 && f == 50) {
                    format!("Show{:03}.S{:02}.Episode.{:03}.1080p.mkv", s, sea + 1, f)
                } else {
                    format!("Clip_{:03}_{:02}_{:03}.mkv", s, sea + 1, f)
                };
                nodes.push(sample_node(
                    &format!("f_{:05}", idx),
                    "bench_drive",
                    &sea_id,
                    &name,
                    false,
                ));
                idx += 1;
            }
        }
    }
    assert!(nodes.len() >= 49_500);
    db.replace_drive_tree(&drive, &nodes).unwrap();
}

#[test]
fn test_search_drive_nodes_50k_parity() {
    let tmp = TempDir::new().unwrap();
    let db = Database::open(&tmp.path().join("parity_50k.db"))
        .unwrap()
        .blocking();
    build_50k_search_fixture(&db);

    let baseline_res =
        reference_baseline_search(&db, "bench_drive", "Episode", "all", 201).unwrap();
    let optimized_res = db
        .search_drive_nodes("bench_drive", "Episode", "all", 201)
        .unwrap();
    assert_eq!(optimized_res.len(), 201);
    let base_pairs: Vec<(&str, &str)> = baseline_res
        .iter()
        .map(|(n, p)| (n.id.as_str(), p.as_str()))
        .collect();
    let opt_pairs: Vec<(&str, &str)> = optimized_res
        .iter()
        .map(|(n, p)| (n.id.as_str(), p.as_str()))
        .collect();
    assert_eq!(opt_pairs, base_pairs);
}

#[test]
#[ignore = "wall-clock 50k search latency benchmark; run with cargo test --release -- --ignored"]
fn test_search_drive_nodes_50k_benchmark() {
    let tmp = TempDir::new().unwrap();
    let db = Database::open(&tmp.path().join("bench_50k.db"))
        .unwrap()
        .blocking();
    build_50k_search_fixture(&db);

    // Warmup
    let baseline_res =
        reference_baseline_search(&db, "bench_drive", "Episode", "all", 201).unwrap();
    let optimized_res = db
        .search_drive_nodes("bench_drive", "Episode", "all", 201)
        .unwrap();
    assert_eq!(baseline_res.len(), 201);
    assert_eq!(optimized_res.len(), 201);

    let rounds = 11usize;
    let mut baseline_us = Vec::with_capacity(rounds);
    let mut optimized_us = Vec::with_capacity(rounds);
    for _ in 0..rounds {
        let t0 = std::time::Instant::now();
        let r = reference_baseline_search(&db, "bench_drive", "Episode", "all", 201).unwrap();
        assert_eq!(r.len(), 201);
        baseline_us.push(t0.elapsed().as_micros());

        let t1 = std::time::Instant::now();
        let r2 = db
            .search_drive_nodes("bench_drive", "Episode", "all", 201)
            .unwrap();
        assert_eq!(r2.len(), 201);
        optimized_us.push(t1.elapsed().as_micros());
    }
    baseline_us.sort_unstable();
    optimized_us.sort_unstable();
    let base_med_ms = baseline_us[rounds / 2] as f64 / 1000.0;
    let opt_med_ms = optimized_us[rounds / 2] as f64 / 1000.0;
    eprintln!(
        "[50k search bench] baseline LIKE+uncached median = {:.2} ms | FTS5+cached median = {:.2} ms ({:.1}x faster)",
        base_med_ms,
        opt_med_ms,
        base_med_ms / opt_med_ms.max(0.001)
    );
    assert!(
        optimized_us[rounds / 2] < baseline_us[rounds / 2],
        "FTS5 + cached batch path resolution ({:.2} ms) should beat baseline ({:.2} ms)",
        opt_med_ms,
        base_med_ms
    );
}

fn build_50k_broad_search_fixture(db: &BlockingWriteDb) {
    let drive = sample_drive("bench_broad_drive", "BenchBroadDrive");
    db.upsert_drive(&drive).unwrap();

    // Build a 50,000+ node tree where ~50,000 files match "Episode" (broad match).
    let mut nodes = Vec::with_capacity(50_300);
    let mut idx = 0usize;
    for s in 0..50 {
        let show_id = format!("show_{:03}", s);
        nodes.push(sample_node(
            &show_id,
            "bench_broad_drive",
            "bench_broad_drive",
            &format!("Series {:03}", s),
            true,
        ));
        for sea in 0..5 {
            let sea_id = format!("show_{:03}_s{:02}", s, sea);
            nodes.push(sample_node(
                &sea_id,
                "bench_broad_drive",
                &show_id,
                &format!("Season {:02}", sea + 1),
                true,
            ));
            for f in 0..200 {
                let name = format!("Show{:03}.S{:02}.Episode.{:03}.1080p.mkv", s, sea + 1, f);
                nodes.push(sample_node(
                    &format!("f_{:05}", idx),
                    "bench_broad_drive",
                    &sea_id,
                    &name,
                    false,
                ));
                idx += 1;
            }
        }
    }
    assert!(nodes.len() >= 50_000);
    db.replace_drive_tree(&drive, &nodes).unwrap();

    // Also add a second small drive to verify multi-drive selectivity fallback parity.
    let small_drive = sample_drive("small_drive", "SmallDrive");
    db.upsert_drive(&small_drive).unwrap();
    db.replace_drive_tree(
        &small_drive,
        &[
            sample_node("sd_dir", "small_drive", "small_drive", "Episodes", true),
            sample_node(
                "sd_f1",
                "small_drive",
                "sd_dir",
                "Pilot.Episode.01.mkv",
                false,
            ),
            sample_node("sd_f2", "small_drive", "sd_dir", "Bonus.mkv", false),
        ],
    )
    .unwrap();
}

#[test]
fn test_search_drive_nodes_50k_broad_match_parity() {
    let tmp = TempDir::new().unwrap();
    let db = Database::open(&tmp.path().join("parity_50k_broad.db"))
        .unwrap()
        .blocking();
    build_50k_broad_search_fixture(&db);

    // Exact parity check against reference_baseline_search on broad drive.
    for kind in ["all", "video", "dir"] {
        let baseline_res =
            reference_baseline_search(&db, "bench_broad_drive", "Episode", kind, 201).unwrap();
        let optimized_res = db
            .search_drive_nodes("bench_broad_drive", "Episode", kind, 201)
            .unwrap();
        let base_pairs: Vec<(&str, &str)> = baseline_res
            .iter()
            .map(|(n, p)| (n.id.as_str(), p.as_str()))
            .collect();
        let opt_pairs: Vec<(&str, &str)> = optimized_res
            .iter()
            .map(|(n, p)| (n.id.as_str(), p.as_str()))
            .collect();
        assert_eq!(
            opt_pairs, base_pairs,
            "broad-match parity mismatch for kind={}",
            kind
        );
    }

    // Verify parity on the second small drive even when global FTS5 matches exceed threshold.
    let small_base = reference_baseline_search(&db, "small_drive", "Episode", "all", 50).unwrap();
    let small_opt = db
        .search_drive_nodes("small_drive", "Episode", "all", 50)
        .unwrap();
    let small_base_pairs: Vec<(&str, &str)> = small_base
        .iter()
        .map(|(n, p)| (n.id.as_str(), p.as_str()))
        .collect();
    let small_opt_pairs: Vec<(&str, &str)> = small_opt
        .iter()
        .map(|(n, p)| (n.id.as_str(), p.as_str()))
        .collect();
    assert_eq!(small_opt_pairs, small_base_pairs);
    assert_eq!(small_opt.len(), 2);
}

#[test]
#[ignore = "wall-clock 50k broad search latency benchmark; run with cargo test --release -- --ignored"]
fn test_search_drive_nodes_50k_broad_match_latency_benchmark() {
    let tmp = TempDir::new().unwrap();
    let db = Database::open(&tmp.path().join("bench_50k_broad.db"))
        .unwrap()
        .blocking();
    build_50k_broad_search_fixture(&db);

    // Warmup
    let warmup = db
        .search_drive_nodes("bench_broad_drive", "Episode", "all", 201)
        .unwrap();
    assert_eq!(warmup.len(), 201);

    let rounds = 11usize;
    let mut optimized_us = Vec::with_capacity(rounds);
    for _ in 0..rounds {
        let t0 = std::time::Instant::now();
        let r = db
            .search_drive_nodes("bench_broad_drive", "Episode", "all", 201)
            .unwrap();
        assert_eq!(r.len(), 201);
        optimized_us.push(t0.elapsed().as_micros());
    }
    optimized_us.sort_unstable();
    let opt_med_ms = optimized_us[rounds / 2] as f64 / 1000.0;
    eprintln!(
        "[50k broad search bench] selectivity-gated median = {:.2} ms",
        opt_med_ms
    );
    assert!(
        opt_med_ms < 20.0,
        "broad 50k search median ({:.2} ms) should stay below 20 ms target",
        opt_med_ms
    );
}

#[test]
fn test_search_drive_nodes_unicode_special_chars_and_empty_sets() {
    let tmp = TempDir::new().unwrap();
    let db = Database::open(&tmp.path().join("search_unicode_edges.db"))
        .unwrap()
        .blocking();

    // Nonexistent drive and empty drive return empty results across all filters.
    for kind in ["all", "dir", "video", "subtitle", "image", "meta"] {
        assert!(db
            .search_drive_nodes("missing_drv", "anything", kind, 10)
            .unwrap()
            .is_empty());
    }

    let empty_drive = sample_drive("drv_empty", "EmptyDrive");
    db.upsert_drive(&empty_drive).unwrap();
    db.replace_drive_tree(&empty_drive, &[]).unwrap();
    assert!(db
        .search_drive_nodes("drv_empty", "EmptyDrive", "all", 10)
        .unwrap()
        .is_empty());

    // Trashed-only drive returns empty results.
    let mut only_trashed = sample_node("f_tr_only", "drv_empty", "drv_empty", "Ghost.mkv", false);
    only_trashed.trashed = true;
    db.upsert_node(&only_trashed).unwrap();
    assert!(db
        .search_drive_nodes("drv_empty", "Ghost", "all", 10)
        .unwrap()
        .is_empty());

    // Populate Unicode (emoji, CJK, Japanese, Korean, accented Latin), SQL/FTS5 special chars.
    let drive = sample_drive("drv_u_search", "ユニコード🎬");
    db.upsert_drive(&drive).unwrap();
    db.replace_drive_tree(
        &drive,
        &[
            sample_node(
                "d_uni",
                "drv_u_search",
                "drv_u_search",
                "日本語フォルダ",
                true,
            ),
            sample_node(
                "f_emoji",
                "drv_u_search",
                "d_uni",
                "🎬🎥🎞️ TripleEmoji.mkv",
                false,
            ),
            sample_node("f_kr", "drv_u_search", "d_uni", "기생충.2019.mkv", false),
            sample_node(
                "f_accent",
                "drv_u_search",
                "d_uni",
                "Café naïve résumé.srt",
                false,
            ),
            sample_node(
                "f_sqli",
                "drv_u_search",
                "d_uni",
                "'; DROP TABLE gd_nodes; --.nfo",
                false,
            ),
            sample_node(
                "f_fts_ops",
                "drv_u_search",
                "d_uni",
                "Alpha AND Beta OR NOT NEAR {braces} [brackets] ^caret.mkv",
                false,
            ),
            sample_node(
                "f_apostrophe",
                "drv_u_search",
                "d_uni",
                "O'Connor's Cut.mp4",
                false,
            ),
        ],
    )
    .unwrap();

    // Empty and whitespace-only keywords return empty immediately.
    for blank in ["", "   ", "\t\r\n"] {
        assert!(db
            .search_drive_nodes("drv_u_search", blank, "all", 10)
            .unwrap()
            .is_empty());
    }

    // NUL byte bypasses FTS5 cleanly without SQLite errors.
    assert!(db
        .search_drive_nodes("drv_u_search", "Triple\0Emoji", "all", 10)
        .unwrap()
        .is_empty());

    let edge_queries = [
        "🎬",
        "🎬🎥",
        "🎬🎥🎞️",
        "기생충",
        "日本語",
        "Café",
        "naïve",
        "DROP TABLE",
        "'; DROP",
        "AND Beta OR NOT",
        "{braces}",
        "[brackets]",
        "^caret",
        "O'Connor's",
    ];
    for q in edge_queries {
        let expected = reference_baseline_search(&db, "drv_u_search", q, "all", 20).unwrap();
        let actual = db.search_drive_nodes("drv_u_search", q, "all", 20).unwrap();
        let exp_pairs: Vec<(&str, &str)> = expected
            .iter()
            .map(|(n, p)| (n.id.as_str(), p.as_str()))
            .collect();
        let act_pairs: Vec<(&str, &str)> = actual
            .iter()
            .map(|(n, p)| (n.id.as_str(), p.as_str()))
            .collect();
        assert_eq!(
            act_pairs, exp_pairs,
            "parity mismatch for edge query {:?}",
            q
        );
        assert!(
            !actual.is_empty(),
            "expected at least one match for edge query {:?}",
            q
        );
    }

    // Limit bounds: 0 clamps to 1; usize::MAX clamps cleanly to 500 without overflow.
    assert_eq!(
        db.search_drive_nodes("drv_u_search", "a", "all", 0)
            .unwrap()
            .len(),
        1
    );
    assert!(
        db.search_drive_nodes("drv_u_search", "a", "all", usize::MAX)
            .unwrap()
            .len()
            >= 2
    );
    assert_fts5_integrity(&db);
}

#[test]
fn test_search_drive_nodes_cjk_fullwidth_quotes_and_like_fallback_parity() {
    let tmp = TempDir::new().unwrap();
    let fts_path = tmp.path().join("search_cjk_fts.db");
    let like_path = tmp.path().join("search_cjk_like.db");

    let drive = sample_drive("drv_cjk_fw", "中文媒体库");
    let nodes = vec![
        sample_node("d_cjk", "drv_cjk_fw", "drv_cjk_fw", "【字幕组】合集", true),
        sample_node(
            "f_fw_cn",
            "drv_cjk_fw",
            "d_cjk",
            "【字幕组】《流浪地球》（2026）100％版.mkv",
            false,
        ),
        sample_node(
            "f_hw_pct",
            "drv_cjk_fw",
            "d_cjk",
            "【字幕组】《流浪地球》100%版.mkv",
            false,
        ),
        sample_node(
            "f_jp_dot",
            "drv_cjk_fw",
            "d_cjk",
            "Re：ゼロから始める異世界生活・第01話～序章.mp4",
            false,
        ),
        sample_node(
            "f_trad",
            "drv_cjk_fw",
            "d_cjk",
            "進擊的巨人 最終季.zh-Hant.ass",
            false,
        ),
        sample_node(
            "f_quotes",
            "drv_cjk_fw",
            "d_cjk",
            "a\"b\"\"c \"\"\"Quoted\"\"\".nfo",
            false,
        ),
    ];

    // Seed FTS5-enabled DB.
    let fts_db = Database::open(&fts_path).unwrap().blocking();
    assert!(fts_db.inner.fts5_trigram_enabled);
    fts_db.upsert_drive(&drive).unwrap();
    fts_db.replace_drive_tree(&drive, &nodes).unwrap();

    // Seed an identical DB forced into LIKE-fallback mode (plain non-FTS5 gd_nodes_fts table
    // with a pre-existing gd_nodes row so init_gd_nodes_fts5 attempts rebuild and falls back).
    {
        let raw = Connection::open(&like_path).unwrap();
        raw.execute_batch(
            "CREATE TABLE gd_nodes (
                id TEXT PRIMARY KEY,
                drive_id TEXT NOT NULL,
                parent_id TEXT NOT NULL,
                name TEXT NOT NULL,
                mime_type TEXT NOT NULL,
                is_dir INTEGER NOT NULL,
                size INTEGER NOT NULL DEFAULT 0,
                md5_checksum TEXT NOT NULL DEFAULT '',
                modified_time INTEGER NOT NULL DEFAULT 0,
                shortcut_target_id TEXT NOT NULL DEFAULT '',
                shortcut_target_mime TEXT NOT NULL DEFAULT '',
                trashed INTEGER NOT NULL DEFAULT 0
            );
            INSERT INTO gd_nodes VALUES
                ('seed_row', 'drv_cjk_fw', '', 'Seed', 'application/vnd.google-apps.folder', 1, 0, '', 0, '', '', 0);
            CREATE TABLE gd_nodes_fts (name TEXT);",
        )
        .unwrap();
    }
    let like_db = Database::open(&like_path).unwrap().blocking();
    assert!(
        !like_db.inner.fts5_trigram_enabled,
        "fallback DB must run with fts5_trigram_enabled = false"
    );
    like_db.upsert_drive(&drive).unwrap();
    like_db.replace_drive_tree(&drive, &nodes).unwrap();

    let queries = [
        "【字幕组】",
        "《流浪地球》",
        "（2026）",
        "100％",
        "100%",
        " 流浪 ",   // trims to 2-char CJK -> LIKE path
        " 流浪地 ", // trims to 3-char CJK -> FTS5 trigram path
        "ゼロから",
        "第01話～序章",
        "進擊的巨人",
        "\"",
        "\"\"",
        "\"\"\"",
        "a\"b\"\"c",
    ];
    let kinds = ["all", "dir", "video", "subtitle", "meta"];

    for q in queries {
        for kind in kinds {
            let expected = reference_baseline_search(&fts_db, "drv_cjk_fw", q, kind, 50).unwrap();
            let fts_actual = fts_db
                .search_drive_nodes("drv_cjk_fw", q, kind, 50)
                .unwrap();
            let like_actual = like_db
                .search_drive_nodes("drv_cjk_fw", q, kind, 50)
                .unwrap();

            fn to_pairs(rows: &[(CloudNode, String)]) -> Vec<(&str, &str)> {
                rows.iter()
                    .map(|(n, p)| (n.id.as_str(), p.as_str()))
                    .collect()
            }
            assert_eq!(
                to_pairs(&fts_actual),
                to_pairs(&expected),
                "FTS5 mismatch for query={:?}, kind={:?}",
                q,
                kind
            );
            assert_eq!(
                to_pairs(&like_actual),
                to_pairs(&expected),
                "LIKE fallback mismatch for query={:?}, kind={:?}",
                q,
                kind
            );
        }
    }

    // Confirm full-width percent and half-width percent remain distinct.
    let fw_hits = fts_db
        .search_drive_nodes("drv_cjk_fw", "100％", "video", 10)
        .unwrap();
    assert_eq!(fw_hits.len(), 1);
    assert_eq!(fw_hits[0].0.id, "f_fw_cn");

    let hw_hits = fts_db
        .search_drive_nodes("drv_cjk_fw", "100%", "video", 10)
        .unwrap();
    assert_eq!(hw_hits.len(), 1);
    assert_eq!(hw_hits[0].0.id, "f_hw_pct");

    assert_fts5_integrity(&fts_db);
}
