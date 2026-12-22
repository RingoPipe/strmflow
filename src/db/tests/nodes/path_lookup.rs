use super::open_blocking_test_db;
use crate::db::nodes::AncestorRow;
use crate::db::test_helpers::*;
use crate::db::READER_POOL_SIZE;
use crate::db::*;
use rusqlite::params;
use std::collections::HashMap;

#[test]
fn test_batch_path_resolver_caches_shared_ancestors_under_single_lock() {
    let (_tmp, db) = open_blocking_test_db("ancestor_cache.db");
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
fn test_find_folder_lookup_uses_four_column_seek_and_slash_fallback_parity() {
    let (_tmp, db) = open_blocking_test_db("folder_lookup_plan.db");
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
fn test_find_folder_id_by_path_windows_sanitized_fallback() {
    let (_tmp, db) = open_blocking_test_db("win_folder_lookup.db");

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
