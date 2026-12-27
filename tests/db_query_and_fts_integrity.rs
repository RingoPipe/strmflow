use chrono::Utc;
use std::collections::{HashMap, HashSet};
use strmflow::db::Database;
use strmflow::models::{
    AccountDriveRole, AccountPool, CloudNode, DriveRecord, GoogleAccount, GoogleAuthType,
    PoolScheduleStrategy,
};
use tempfile::TempDir;

fn open_temp_db() -> (TempDir, std::path::PathBuf, Database) {
    let dir = TempDir::new().expect("create temp dir");
    let db_path = dir.path().join("strmflow_db_integrity.db");
    let db = Database::open(&db_path).expect("open sqlite database");
    (dir, db_path, db)
}

fn make_account(id: &str, name: &str) -> GoogleAccount {
    GoogleAccount {
        id: id.to_string(),
        name: name.to_string(),
        email: format!("{id}@example.com"),
        auth_type: GoogleAuthType::OAuth,
        client_id: "cid".to_string(),
        client_secret: "csec".to_string(),
        refresh_token: "rtok".to_string(),
        sa_private_key: String::new(),
        sa_project_id: String::new(),
        sa_token_uri: String::new(),
        qps_limit: Some(50.0),
        enabled: true,
        read_only_lock: true,
        oauth_scopes: String::new(),
        created_at: Utc::now(),
    }
}

fn make_drive(drive_id: &str, account_id: &str, drive_name: &str) -> DriveRecord {
    DriveRecord {
        drive_id: drive_id.to_string(),
        account_id: account_id.to_string(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "auto".to_string(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        drive_name: drive_name.to_string(),
        remark: String::new(),
        is_team_drive: true,
        start_page_token: "tok_init".to_string(),
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        total_nodes: 0,
        last_full_sync_at: None,
        last_inc_sync_at: None,
        provider_type: Default::default(),
        provider_config_json: "{}".to_string(),
    }
}

fn make_dir(id: &str, drive_id: &str, parent_id: &str, name: &str) -> CloudNode {
    CloudNode {
        id: id.to_string(),
        drive_id: drive_id.to_string(),
        parent_id: parent_id.to_string(),
        name: name.to_string(),
        mime_type: "application/vnd.google-apps.folder".to_string(),
        is_dir: true,
        size: 0,
        md5_checksum: String::new(),
        modified_time: 1_700_000_000,
        shortcut_target_id: String::new(),
        shortcut_target_mime: String::new(),
        trashed: false,
    }
}

fn make_file(
    id: &str,
    drive_id: &str,
    parent_id: &str,
    name: &str,
    mime_type: &str,
    size: i64,
    md5_checksum: &str,
) -> CloudNode {
    CloudNode {
        id: id.to_string(),
        drive_id: drive_id.to_string(),
        parent_id: parent_id.to_string(),
        name: name.to_string(),
        mime_type: mime_type.to_string(),
        is_dir: false,
        size,
        md5_checksum: md5_checksum.to_string(),
        modified_time: 1_700_000_000,
        shortcut_target_id: String::new(),
        shortcut_target_mime: String::new(),
        trashed: false,
    }
}

fn with_mtime(mut node: CloudNode, modified_time: i64) -> CloudNode {
    node.modified_time = modified_time;
    node
}

#[tokio::test]
async fn test_database_open_schema_init_and_idempotent_migrations() {
    let (dir, db_path, db) = open_temp_db();

    db.health_check()
        .await
        .expect("health_check on freshly opened db");
    assert!(
        db.data_dir().is_some(),
        "data_dir should resolve for a temp file database"
    );

    // First-run initialization must seed the persisted AppConfig row in app_kv.
    let raw_cfg = db
        .get_kv("config")
        .await
        .expect("get_kv(config)")
        .expect("initial config must be persisted on first open");
    assert!(!raw_cfg.is_empty());

    // Seed data across multiple tables before reopening to confirm idempotent migrations.
    let acc = make_account("acc_mig", "MigrationAccount");
    db.upsert_account(&acc).await.expect("upsert account");

    let drv = make_drive("drv_mig", "acc_mig", "MigrationDrive");
    db.upsert_drive(&drv).await.expect("upsert drive");
    db.replace_drive_tree(
        &drv,
        &[
            make_dir("fld_mig", "drv_mig", "drv_mig", "Library"),
            make_file(
                "vid_mig",
                "drv_mig",
                "fld_mig",
                "PersistenceCheck.mkv",
                "video/x-matroska",
                4096,
                "md5_mig",
            ),
        ],
    )
    .await
    .expect("replace_drive_tree");

    let (busy, _, _) = db.checkpoint_wal().await.expect("checkpoint_wal");
    assert_eq!(busy, 0, "WAL checkpoint should complete without contention");
    let _ = db.wal_size_bytes();

    // Drop and reopen the same SQLite database multiple times to verify idempotent migrations.
    drop(db);
    let reopened = Database::open(&db_path).expect("first reopen");
    reopened
        .health_check()
        .await
        .expect("reopened health_check");

    let persisted_drv = reopened
        .get_drive("drv_mig")
        .await
        .expect("get_drive after reopen")
        .expect("drive must survive reopen");
    assert_eq!(persisted_drv.drive_name, "MigrationDrive");
    assert_eq!(persisted_drv.total_nodes, 2);

    let hits = reopened
        .search_drive_nodes("drv_mig", "PersistenceCheck", "video", 10)
        .await
        .expect("FTS5 search after reopen");
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].0.id, "vid_mig");
    assert_eq!(hits[0].1, "/MigrationDrive/Library/PersistenceCheck.mkv");

    // Reopen a second time to ensure repeated migrations remain completely idempotent.
    drop(reopened);
    let reopened_again = Database::open(&db_path).expect("second reopen");
    assert!(reopened_again
        .get_account("acc_mig")
        .await
        .expect("get_account on second reopen")
        .is_some());
    drop(reopened_again);
    drop(dir);
}

#[tokio::test]
async fn test_config_write_through_cache_and_persistence_across_reopen() {
    let (_dir, db_path, db) = open_temp_db();
    let db_clone = db.clone();

    let mut cfg = db.load_config().expect("load initial config");
    cfg.server.public_url = "https://strmflow.example.test".to_string();
    cfg.logging.log_level = "debug".to_string();
    cfg.strm_defaults.default_min_video_size_mb = 42;

    // Write-through save must immediately update both the caller handle, cloned handles,
    // and blocking-reader closures without requiring a reload.
    db.save_config(&cfg).await.expect("save_config");

    let immediate = db
        .load_config()
        .expect("load_config immediately after save");
    assert_eq!(immediate.server.public_url, "https://strmflow.example.test");
    assert_eq!(immediate.logging.log_level, "debug");
    assert_eq!(immediate.strm_defaults.default_min_video_size_mb, 42);

    let from_clone = db_clone
        .load_config()
        .expect("cloned handle should observe write-through cache");
    assert_eq!(
        from_clone.server.public_url,
        "https://strmflow.example.test"
    );
    assert_eq!(from_clone.logging.log_level, "debug");

    let from_blocking = db
        .run_blocking(|rdb| rdb.load_config())
        .await
        .expect("BlockingReadDb::load_config should observe write-through cache");
    assert_eq!(from_blocking.strm_defaults.default_min_video_size_mb, 42);

    // Updating via set_kv("config", ...) must also write through to the cache, while
    // invalid JSON must be rejected without corrupting the cached config.
    cfg.logging.log_level = "warn".to_string();
    let serialized = serde_json::to_string(&cfg).expect("serialize updated config");
    db.set_kv("config", &serialized)
        .await
        .expect("set_kv(config) with valid JSON");
    assert_eq!(db_clone.load_config().unwrap().logging.log_level, "warn");

    let bad_err = db.set_kv("config", "{not-valid-json").await;
    assert!(
        bad_err.is_err(),
        "set_kv(config) with invalid JSON must fail"
    );
    assert_eq!(
        db.load_config().unwrap().logging.log_level,
        "warn",
        "failed set_kv(config) must not clobber cached config"
    );

    // Persisted values must survive dropping and reopening the database.
    drop(db_clone);
    drop(db);
    let reopened = Database::open(&db_path).expect("reopen db");
    let loaded_reopened = reopened.load_config().expect("load_config after reopen");
    assert_eq!(
        loaded_reopened.server.public_url,
        "https://strmflow.example.test"
    );
    assert_eq!(loaded_reopened.logging.log_level, "warn");
    assert_eq!(loaded_reopened.strm_defaults.default_min_video_size_mb, 42);

    let reloaded = reopened
        .reload_config()
        .await
        .expect("reload_config after reopen");
    assert_eq!(reloaded.server.public_url, "https://strmflow.example.test");
    assert_eq!(reloaded.logging.log_level, "warn");
}

#[tokio::test]
async fn test_gd_nodes_folder_browsing_ordering_and_subtree_queries() {
    let (_dir, _db_path, db) = open_temp_db();

    let drv1 = make_drive("drv_browse_1", "acc1", "BrowseDrive");
    let drv2 = make_drive("drv_browse_2", "acc1", "OtherDrive");
    db.upsert_drive(&drv1).await.expect("upsert drv1");
    db.upsert_drive(&drv2).await.expect("upsert drv2");

    let mut trashed_file = make_file(
        "f_trashed",
        "drv_browse_1",
        "drv_browse_1",
        "AAA_Trashed.mkv",
        "video/x-matroska",
        500,
        "md5_t",
    );
    trashed_file.trashed = true;

    let mut trashed_dir = make_dir(
        "d_trashed",
        "drv_browse_1",
        "drv_browse_1",
        "AAA_TrashedDir",
    );
    trashed_dir.trashed = true;

    let mut trashed_child_file = make_file(
        "f_under_trashed_dir",
        "drv_browse_1",
        "d_trashed",
        "Hidden.mkv",
        "video/x-matroska",
        100,
        "md5_h",
    );
    trashed_child_file.trashed = false;

    db.replace_drive_tree(
        &drv1,
        &[
            // Root-level directories (intentionally inserted out of alphabetical order)
            make_dir("d_zeta", "drv_browse_1", "drv_browse_1", "Zeta"),
            make_dir("d_alpha", "drv_browse_1", "drv_browse_1", "Alpha"),
            make_dir("d_empty", "drv_browse_1", "drv_browse_1", "EmptyFolder"),
            make_dir(
                "d_slash",
                "drv_browse_1",
                "drv_browse_1",
                "Action/Adventure",
            ),
            // Root-level files (out of alphabetical order)
            make_file(
                "f_b",
                "drv_browse_1",
                "drv_browse_1",
                "b_root.mkv",
                "video/x-matroska",
                200,
                "md5_b",
            ),
            make_file(
                "f_a",
                "drv_browse_1",
                "drv_browse_1",
                "a_root.mkv",
                "video/x-matroska",
                100,
                "md5_a",
            ),
            trashed_file,
            trashed_dir,
            trashed_child_file,
            // Nested hierarchy under Alpha
            make_dir("d_alpha_sub", "drv_browse_1", "d_alpha", "Season 01"),
            make_file(
                "f_ep1",
                "drv_browse_1",
                "d_alpha_sub",
                "S01E01.mkv",
                "video/x-matroska",
                1024,
                "md5_ep1",
            ),
            make_file(
                "f_ep2",
                "drv_browse_1",
                "d_alpha_sub",
                "S01E02.mkv",
                "video/x-matroska",
                2048,
                "md5_ep2",
            ),
            make_file(
                "f_ep2_dup",
                "drv_browse_1",
                "d_alpha_sub",
                "S01E02.mkv",
                "video/x-matroska",
                2048,
                "md5_ep2",
            ),
            // Nested file under Zeta
            make_file(
                "f_zeta_1",
                "drv_browse_1",
                "d_zeta",
                "ZetaClip.mp4",
                "video/mp4",
                512,
                "md5_z1",
            ),
        ],
    )
    .await
    .expect("seed drv1");

    // Seed another drive to ensure browse_children isolates by drive_id.
    db.replace_drive_tree(
        &drv2,
        &[make_dir("d_other", "drv_browse_2", "drv_browse_2", "Other")],
    )
    .await
    .expect("seed drv2");

    // Empty parent_id defaults to drive root, excludes drive root node itself & trashed nodes,
    // and orders directories before files, alphabetically within each group.
    let root_children = db
        .browse_children("drv_browse_1", "")
        .await
        .expect("browse root children");
    let root_names: Vec<(&str, bool)> = root_children
        .iter()
        .map(|n| (n.name.as_str(), n.is_dir))
        .collect();
    assert_eq!(
        root_names,
        vec![
            ("Action/Adventure", true),
            ("Alpha", true),
            ("EmptyFolder", true),
            ("Zeta", true),
            ("a_root.mkv", false),
            ("b_root.mkv", false),
        ]
    );

    // Explicit drive_id as parent_id returns identical results.
    let explicit_root = db
        .browse_children("drv_browse_1", "drv_browse_1")
        .await
        .expect("browse explicit root");
    assert_eq!(explicit_root.len(), root_children.len());

    // Empty folder returns empty Vec.
    let empty_children = db
        .browse_children("drv_browse_1", "d_empty")
        .await
        .expect("browse empty folder");
    assert!(empty_children.is_empty());

    // find_folder_id_by_path: root, with/without drive prefix, sanitized slash, missing, file, trashed.
    assert_eq!(
        db.find_folder_id_by_path("drv_browse_1", "")
            .await
            .unwrap()
            .as_deref(),
        Some("drv_browse_1")
    );
    assert_eq!(
        db.find_folder_id_by_path("drv_browse_1", "/")
            .await
            .unwrap()
            .as_deref(),
        Some("drv_browse_1")
    );
    assert_eq!(
        db.find_folder_id_by_path("drv_browse_1", "/BrowseDrive/Alpha/Season 01")
            .await
            .unwrap()
            .as_deref(),
        Some("d_alpha_sub")
    );
    assert_eq!(
        db.find_folder_id_by_path("drv_browse_1", "Alpha/Season 01")
            .await
            .unwrap()
            .as_deref(),
        Some("d_alpha_sub")
    );
    assert_eq!(
        db.find_folder_id_by_path("drv_browse_1", "/BrowseDrive/Action／Adventure")
            .await
            .unwrap()
            .as_deref(),
        Some("d_slash")
    );
    assert_eq!(
        db.find_folder_id_by_path("drv_browse_1", "/BrowseDrive/DoesNotExist")
            .await
            .unwrap(),
        None
    );
    assert_eq!(
        db.find_folder_id_by_path("drv_browse_1", "/BrowseDrive/a_root.mkv")
            .await
            .unwrap(),
        None,
        "files must not match find_folder_id_by_path"
    );
    assert_eq!(
        db.find_folder_id_by_path("drv_browse_1", "/BrowseDrive/AAA_TrashedDir")
            .await
            .unwrap(),
        None,
        "trashed folders must not match find_folder_id_by_path"
    );

    // Subtree traversal and relative path computation.
    let alpha_subtree = db
        .list_subtree_files_with_rel_path("drv_browse_1", "d_alpha")
        .await
        .expect("list_subtree_files_with_rel_path");
    let alpha_rel_paths: HashMap<String, String> = alpha_subtree
        .into_iter()
        .map(|(n, rel)| (n.id, rel))
        .collect();
    assert_eq!(alpha_rel_paths.len(), 4);
    assert_eq!(
        alpha_rel_paths.get("d_alpha_sub").map(String::as_str),
        Some("Season 01")
    );
    assert_eq!(
        alpha_rel_paths.get("f_ep1").map(String::as_str),
        Some("Season 01/S01E01.mkv")
    );
    assert_eq!(
        alpha_rel_paths.get("f_ep2").map(String::as_str),
        Some("Season 01/S01E02.mkv")
    );
    assert_eq!(
        alpha_rel_paths.get("f_ep2_dup").map(String::as_str),
        Some("Season 01/S01E02.mkv")
    );

    // Empty folder subtree is empty and has 0 files.
    assert!(db
        .list_subtree_files_with_rel_path("drv_browse_1", "d_empty")
        .await
        .unwrap()
        .is_empty());
    assert_eq!(db.count_subtree_files("d_empty").await.unwrap(), 0);
    assert_eq!(db.count_subtree_files("d_alpha").await.unwrap(), 3);

    // Full path resolution & trashed exclusion.
    assert_eq!(
        db.resolve_node_path("f_ep1").await.unwrap().as_deref(),
        Some("/BrowseDrive/Alpha/Season 01/S01E01.mkv")
    );
    assert_eq!(db.resolve_node_path("f_trashed").await.unwrap(), None);
    assert_eq!(
        db.resolve_node_path("f_under_trashed_dir").await.unwrap(),
        None,
        "node under a trashed ancestor must resolve to None"
    );

    // Sibling queries & surviving sibling lookup.
    let sibs = db
        .list_siblings_by_name("drv_browse_1", "d_alpha_sub", "S01E02.mkv")
        .await
        .unwrap();
    assert_eq!(sibs.len(), 2);

    let survivor = db
        .find_surviving_sibling("drv_browse_1", "d_alpha_sub", "S01E02.mkv", "f_ep2")
        .await
        .unwrap()
        .expect("surviving sibling should be found");
    assert_eq!(survivor.id, "f_ep2_dup");

    let alive_direct = db
        .list_direct_children_alive("drv_browse_1", "d_alpha_sub")
        .await
        .unwrap();
    assert_eq!(alive_direct.len(), 3);

    // delete_node_subtree removes Alpha and its 3 files while leaving Zeta untouched.
    let deleted_files = db
        .delete_node_subtree("d_alpha")
        .await
        .expect("delete_node_subtree");
    assert_eq!(deleted_files, 3);
    assert!(db.get_node("d_alpha").await.unwrap().is_none());
    assert!(db.get_node("f_ep1").await.unwrap().is_none());
    assert!(db.get_node("f_zeta_1").await.unwrap().is_some());
}

#[tokio::test]
async fn test_fts5_search_filters_and_incremental_trigger_sync() {
    let (_dir, _db_path, db) = open_temp_db();

    let drv_a = make_drive("drv_fts_a", "acc1", "CinemaA");
    let drv_b = make_drive("drv_fts_b", "acc1", "CinemaB");
    db.upsert_drive(&drv_a).await.expect("upsert drv_a");
    db.upsert_drive(&drv_b).await.expect("upsert drv_b");

    let mut trashed = make_file(
        "f_trash",
        "drv_fts_a",
        "fld_scifi",
        "Interstellar_Trashed.mkv",
        "video/x-matroska",
        999,
        "md5_tr",
    );
    trashed.trashed = true;

    db.replace_drive_tree(
        &drv_a,
        &[
            make_dir("fld_scifi", "drv_fts_a", "drv_fts_a", "SciFi_Interstellar"),
            make_file(
                "f_vid",
                "drv_fts_a",
                "fld_scifi",
                "Interstellar.2014.mkv",
                "video/x-matroska",
                4_000_000,
                "md5_v",
            ),
            make_file(
                "f_sub",
                "drv_fts_a",
                "fld_scifi",
                "Interstellar.2014.chs.srt",
                "text/plain",
                45_000,
                "md5_s",
            ),
            make_file(
                "f_img",
                "drv_fts_a",
                "fld_scifi",
                "Interstellar-poster.jpg",
                "image/jpeg",
                120_000,
                "md5_i",
            ),
            make_file(
                "f_meta",
                "drv_fts_a",
                "fld_scifi",
                "Interstellar.nfo",
                "application/xml",
                4_096,
                "md5_m",
            ),
            make_file(
                "f_cjk",
                "drv_fts_a",
                "fld_scifi",
                "星际穿越_4K.mkv",
                "video/x-matroska",
                8_000_000,
                "md5_cjk",
            ),
            make_file(
                "f_special",
                "drv_fts_a",
                "fld_scifi",
                "100%_Cut_\"Director\".mkv",
                "video/x-matroska",
                2_000_000,
                "md5_sp",
            ),
            make_file(
                "f_short",
                "drv_fts_a",
                "fld_scifi",
                "Up.mkv",
                "video/x-matroska",
                1_000_000,
                "md5_up",
            ),
            trashed,
        ],
    )
    .await
    .expect("seed drv_a");

    db.replace_drive_tree(
        &drv_b,
        &[make_file(
            "f_other_drv",
            "drv_fts_b",
            "drv_fts_b",
            "Interstellar_OtherDrive.mkv",
            "video/x-matroska",
            1_000,
            "md5_o",
        )],
    )
    .await
    .expect("seed drv_b");

    // Empty / whitespace query returns empty.
    assert!(db
        .search_drive_nodes("drv_fts_a", "   ", "all", 50)
        .await
        .unwrap()
        .is_empty());

    // Trigram FTS5 search with kind_filter="all" matches dir + 4 files, excludes trashed & other drive.
    let all_hits = db
        .search_drive_nodes("drv_fts_a", "interstellar", "all", 50)
        .await
        .expect("FTS5 search all");
    let all_ids: Vec<&str> = all_hits.iter().map(|(n, _)| n.id.as_str()).collect();
    assert_eq!(
        all_ids,
        vec!["fld_scifi", "f_img", "f_sub", "f_vid", "f_meta"],
        "dirs must sort before files, alphabetically within each group"
    );
    assert_eq!(
        all_hits[1].1,
        "/CinemaA/SciFi_Interstellar/Interstellar-poster.jpg"
    );

    // Kind filters: dir, video, subtitle, image, meta.
    let dir_hits = db
        .search_drive_nodes("drv_fts_a", "Interstellar", "dir", 50)
        .await
        .unwrap();
    assert_eq!(dir_hits.len(), 1);
    assert_eq!(dir_hits[0].0.id, "fld_scifi");

    let video_hits = db
        .search_drive_nodes("drv_fts_a", "Interstellar", "video", 50)
        .await
        .unwrap();
    assert_eq!(video_hits.len(), 1);
    assert_eq!(video_hits[0].0.id, "f_vid");

    let sub_hits = db
        .search_drive_nodes("drv_fts_a", "Interstellar", "subtitle", 50)
        .await
        .unwrap();
    assert_eq!(sub_hits.len(), 1);
    assert_eq!(sub_hits[0].0.id, "f_sub");

    let img_hits = db
        .search_drive_nodes("drv_fts_a", "Interstellar", "image", 50)
        .await
        .unwrap();
    assert_eq!(img_hits.len(), 1);
    assert_eq!(img_hits[0].0.id, "f_img");

    let meta_hits = db
        .search_drive_nodes("drv_fts_a", "Interstellar", "meta", 50)
        .await
        .unwrap();
    assert_eq!(meta_hits.len(), 1);
    assert_eq!(meta_hits[0].0.id, "f_meta");

    // Limit enforcement.
    let limited = db
        .search_drive_nodes("drv_fts_a", "Interstellar", "all", 2)
        .await
        .unwrap();
    assert_eq!(limited.len(), 2);

    // CJK trigram search, special character escaping (% and "), and <3 char LIKE fallback.
    let cjk_hits = db
        .search_drive_nodes("drv_fts_a", "星际穿越", "video", 10)
        .await
        .unwrap();
    assert_eq!(cjk_hits.len(), 1);
    assert_eq!(cjk_hits[0].0.id, "f_cjk");

    let special_hits = db
        .search_drive_nodes("drv_fts_a", "100%_Cut_\"Director\"", "video", 10)
        .await
        .unwrap();
    assert_eq!(special_hits.len(), 1);
    assert_eq!(special_hits[0].0.id, "f_special");

    let short_hits = db
        .search_drive_nodes("drv_fts_a", "Up", "video", 10)
        .await
        .unwrap();
    assert_eq!(short_hits.len(), 1);
    assert_eq!(short_hits[0].0.id, "f_short");

    // Incremental trigger sync: upsert, rename, and delete must immediately update FTS5.
    db.upsert_node(&make_file(
        "f_inc",
        "drv_fts_a",
        "fld_scifi",
        "ArrivalOriginal.mkv",
        "video/x-matroska",
        3_000,
        "md5_inc",
    ))
    .await
    .expect("upsert_node");
    assert_eq!(
        db.search_drive_nodes("drv_fts_a", "ArrivalOriginal", "video", 10)
            .await
            .unwrap()
            .len(),
        1
    );

    db.update_node_name("f_inc", "ArrivalRenamed.mkv")
        .await
        .expect("update_node_name");
    assert!(
        db.search_drive_nodes("drv_fts_a", "ArrivalOriginal", "video", 10)
            .await
            .unwrap()
            .is_empty(),
        "old name must disappear from FTS5 after update_node_name"
    );
    assert_eq!(
        db.search_drive_nodes("drv_fts_a", "ArrivalRenamed", "video", 10)
            .await
            .unwrap()
            .len(),
        1
    );

    db.delete_single_node("f_inc")
        .await
        .expect("delete_single_node");
    assert!(
        db.search_drive_nodes("drv_fts_a", "ArrivalRenamed", "video", 10)
            .await
            .unwrap()
            .is_empty(),
        "deleted node must disappear from FTS5"
    );
}

#[tokio::test]
async fn test_transactional_bulk_fts5_rebuild_on_tree_replace_and_drive_delete() {
    let (_dir, _db_path, db) = open_temp_db();

    let drv_bulk = make_drive("drv_bulk", "acc1", "BulkDrive");
    let drv_keep = make_drive("drv_keep", "acc1", "KeepDrive");
    db.upsert_drive(&drv_bulk).await.expect("upsert drv_bulk");
    db.upsert_drive(&drv_keep).await.expect("upsert drv_keep");

    // Seed a smaller sibling drive (40 nodes) so bulk rebuild heuristics on drv_bulk (300 nodes)
    // evaluate to true for both replace_drive_tree and delete_drive (FTS5_BULK_REBUILD_MIN_ROWS = 256).
    let keep_nodes: Vec<CloudNode> = (0..40)
        .map(|i| {
            make_file(
                &format!("keep_{i:03}"),
                "drv_keep",
                "drv_keep",
                &format!("SurvivorSeries_{i:03}.mkv"),
                "video/x-matroska",
                1024 + i as i64,
                &format!("md5_keep_{i}"),
            )
        })
        .collect();
    db.replace_drive_tree(&drv_keep, &keep_nodes)
        .await
        .expect("seed drv_keep");

    // Phase 1: Initial bulk populate (>= 256 rows triggers transactional bulk FTS5 rebuild).
    let mut initial_nodes = Vec::with_capacity(301);
    initial_nodes.push(make_dir("bulk_dir_v1", "drv_bulk", "drv_bulk", "BatchV1"));
    for i in 0..300 {
        initial_nodes.push(make_file(
            &format!("v1_file_{i:03}"),
            "drv_bulk",
            "bulk_dir_v1",
            &format!("AlphaArchive_{i:03}.mkv"),
            "video/x-matroska",
            2048 + i as i64,
            &format!("md5_v1_{i}"),
        ));
    }
    db.replace_drive_tree(&drv_bulk, &initial_nodes)
        .await
        .expect("bulk replace_drive_tree v1");

    assert_eq!(
        db.get_drive("drv_bulk").await.unwrap().unwrap().total_nodes,
        301
    );
    let v1_hits = db
        .search_drive_nodes("drv_bulk", "AlphaArchive_150", "video", 10)
        .await
        .expect("search v1 node");
    assert_eq!(v1_hits.len(), 1);
    assert_eq!(v1_hits[0].0.id, "v1_file_150");
    assert_eq!(v1_hits[0].1, "/BulkDrive/BatchV1/AlphaArchive_150.mkv");

    // Phase 2: Full drive tree replacement with 300 completely new names (triggers bulk FTS5 rebuild).
    let mut replaced_nodes = Vec::with_capacity(301);
    replaced_nodes.push(make_dir("bulk_dir_v2", "drv_bulk", "drv_bulk", "BatchV2"));
    for i in 0..300 {
        replaced_nodes.push(make_file(
            &format!("v2_file_{i:03}"),
            "drv_bulk",
            "bulk_dir_v2",
            &format!("OmegaCatalog_{i:03}.mkv"),
            "video/x-matroska",
            4096 + i as i64,
            &format!("md5_v2_{i}"),
        ));
    }
    db.replace_drive_tree(&drv_bulk, &replaced_nodes)
        .await
        .expect("bulk replace_drive_tree v2");

    // Old names must be completely absent from FTS5 search results.
    assert!(
        db.search_drive_nodes("drv_bulk", "AlphaArchive", "all", 50)
            .await
            .unwrap()
            .is_empty(),
        "stale entries from previous drive tree must disappear from FTS5 after replacement"
    );
    // New names must be indexed and searchable.
    let v2_hits = db
        .search_drive_nodes("drv_bulk", "OmegaCatalog_299", "video", 10)
        .await
        .unwrap();
    assert_eq!(v2_hits.len(), 1);
    assert_eq!(v2_hits[0].0.id, "v2_file_299");
    assert_eq!(v2_hits[0].1, "/BulkDrive/BatchV2/OmegaCatalog_299.mkv");

    // Verify FTS5 triggers were restored after bulk rebuild by performing an incremental upsert.
    db.upsert_node(&make_file(
        "v2_post_rebuild",
        "drv_bulk",
        "bulk_dir_v2",
        "PostRebuildIncremental.mkv",
        "video/x-matroska",
        8192,
        "md5_post",
    ))
    .await
    .expect("incremental upsert after bulk replace");
    assert_eq!(
        db.search_drive_nodes("drv_bulk", "PostRebuildIncremental", "video", 10)
            .await
            .unwrap()
            .len(),
        1,
        "FTS5 triggers must remain active after bulk replace rebuild"
    );

    // Sibling drive must remain intact and searchable.
    assert_eq!(
        db.search_drive_nodes("drv_keep", "SurvivorSeries_025", "video", 10)
            .await
            .unwrap()
            .len(),
        1
    );

    // Phase 3: Delete the 300-node drive (302 nodes vs 41 remaining -> triggers bulk FTS5 rebuild).
    db.delete_drive("drv_bulk")
        .await
        .expect("bulk delete_drive");

    assert!(db.get_drive("drv_bulk").await.unwrap().is_none());
    assert!(db
        .list_all_drive_nodes("drv_bulk")
        .await
        .unwrap()
        .is_empty());
    assert!(
        db.search_drive_nodes("drv_bulk", "OmegaCatalog", "all", 50)
            .await
            .unwrap()
            .is_empty(),
        "deleted drive entries must disappear from FTS5 search"
    );
    assert!(db
        .search_drive_nodes("drv_bulk", "PostRebuildIncremental", "all", 50)
        .await
        .unwrap()
        .is_empty());

    // Remaining drive is still searchable and FTS5 triggers remain active on subsequent writes.
    assert_eq!(
        db.search_drive_nodes("drv_keep", "SurvivorSeries_010", "video", 10)
            .await
            .unwrap()
            .len(),
        1
    );
    db.upsert_node(&make_file(
        "keep_after_delete",
        "drv_keep",
        "drv_keep",
        "AfterBulkDeleteTriggerCheck.mkv",
        "video/x-matroska",
        5000,
        "md5_after_del",
    ))
    .await
    .expect("upsert on surviving drive after bulk delete");
    assert_eq!(
        db.search_drive_nodes("drv_keep", "AfterBulkDeleteTriggerCheck", "video", 10)
            .await
            .unwrap()
            .len(),
        1,
        "FTS5 triggers must remain active after bulk delete rebuild"
    );
}

#[tokio::test]
async fn test_inspect_duplicate_siblings_summary_clean_and_complex_trees() {
    let (_dir, _db_path, db) = open_temp_db();

    // 1. Clean drive with no duplicates, no 0-byte files, and no empty directories.
    let clean_drv = make_drive("drv_clean", "acc1", "CleanDrive");
    db.upsert_drive(&clean_drv).await.expect("upsert clean_drv");
    db.replace_drive_tree(
        &clean_drv,
        &[
            make_dir("c_movies", "drv_clean", "drv_clean", "Movies"),
            make_dir("c_nested", "drv_clean", "c_movies", "2025"),
            make_file(
                "c_f1",
                "drv_clean",
                "c_nested",
                "UniqueFilm.mkv",
                "video/x-matroska",
                10_000,
                "md5_c1",
            ),
            // Same filename in a different parent folder is NOT a duplicate.
            make_file(
                "c_f2",
                "drv_clean",
                "c_movies",
                "UniqueFilm.mkv",
                "video/x-matroska",
                10_000,
                "md5_c1",
            ),
            // A folder and a file sharing the same name in the same parent are NOT duplicates.
            make_file(
                "c_f_same_as_dir",
                "drv_clean",
                "c_movies",
                "2025",
                "text/plain",
                128,
                "md5_txt",
            ),
        ],
    )
    .await
    .expect("seed clean_drv");

    let clean_summary = db
        .inspect_duplicate_siblings_summary("drv_clean", true)
        .await
        .expect("inspect clean drive");
    assert!(clean_summary.account_read_only);
    assert_eq!(clean_summary.total_duplicate_groups, 0);
    assert_eq!(clean_summary.duplicate_dir_groups, 0);
    assert_eq!(clean_summary.duplicate_file_identical_groups, 0);
    assert_eq!(clean_summary.duplicate_file_mismatch_groups, 0);
    assert_eq!(clean_summary.duplicate_file_zero_groups, 0);
    assert_eq!(clean_summary.standalone_zero_byte_files, 0);
    assert_eq!(clean_summary.empty_dirs, 0);
    assert!(clean_summary.groups.is_empty());

    // 2. Complex multi-level tree covering all duplicate categories, 0-byte edge cases,
    //    empty directories, and trashed siblings.
    let dup_drv = make_drive("drv_dup", "acc1", "DupDrive");
    db.upsert_drive(&dup_drv).await.expect("upsert dup_drv");

    let mut trashed_dup = make_file(
        "d_trashed_sib",
        "drv_dup",
        "lvl2",
        "UniqueOnlyBecauseOtherTrashed.mkv",
        "video/x-matroska",
        500,
        "md5_tr",
    );
    trashed_dup.trashed = true;

    let mut shortcut_zero = make_file(
        "f_shortcut_zero",
        "drv_dup",
        "lvl2",
        "ShortcutZero.mkv",
        "application/octet-stream",
        0,
        "",
    );
    shortcut_zero.shortcut_target_id = "target_123".to_string();

    db.replace_drive_tree(
        &dup_drv,
        &[
            make_dir("lvl1", "drv_dup", "drv_dup", "Level1"),
            make_dir("lvl2", "drv_dup", "lvl1", "Level2"),
            // Duplicate folders under /DupDrive/Level1: dir_dup_a has 2 children, dir_dup_b has 0 (empty).
            make_dir("dir_dup_b", "drv_dup", "lvl1", "Season 01"),
            make_dir("dir_dup_a", "drv_dup", "lvl1", "Season 01"),
            make_file(
                "s1_ep1",
                "drv_dup",
                "dir_dup_a",
                "E01.mkv",
                "video/x-matroska",
                1_000,
                "md5_e1",
            ),
            make_file(
                "s1_ep2",
                "drv_dup",
                "dir_dup_a",
                "E02.mkv",
                "video/x-matroska",
                2_000,
                "md5_e2",
            ),
            // Duplicate files with size mismatch under /DupDrive/Level1/Level2 (prio 1).
            make_file(
                "mis_small",
                "drv_dup",
                "lvl2",
                "MovieMismatch.mkv",
                "video/x-matroska",
                1_500,
                "md5_small",
            ),
            make_file(
                "mis_large",
                "drv_dup",
                "lvl2",
                "MovieMismatch.mkv",
                "video/x-matroska",
                9_500,
                "md5_large",
            ),
            // Duplicate files where one is 0-byte under /DupDrive/Level1/Level2 (prio 2).
            make_file(
                "zero_bad",
                "drv_dup",
                "lvl2",
                "EpisodeZero.mkv",
                "video/x-matroska",
                0,
                "",
            ),
            make_file(
                "zero_good",
                "drv_dup",
                "lvl2",
                "EpisodeZero.mkv",
                "video/x-matroska",
                4_096,
                "md5_good",
            ),
            // Identical duplicate files under /DupDrive/Level1/Level2 (prio 3).
            with_mtime(
                make_file(
                    "ident_old",
                    "drv_dup",
                    "lvl2",
                    "Clone.mkv",
                    "video/x-matroska",
                    2_048,
                    "md5_clone",
                ),
                1_700_000_005,
            ),
            with_mtime(
                make_file(
                    "ident_new",
                    "drv_dup",
                    "lvl2",
                    "Clone.mkv",
                    "video/x-matroska",
                    2_048,
                    "md5_clone",
                ),
                1_700_000_050,
            ),
            // Standalone 0-byte regular file (counts toward standalone_zero_byte_files).
            make_file(
                "f_standalone_zero",
                "drv_dup",
                "lvl2",
                "BrokenUpload.mkv",
                "video/x-matroska",
                0,
                "",
            ),
            // 0-byte Google Doc & 0-byte shortcut must NOT count as zero-byte files.
            make_file(
                "f_gdoc",
                "drv_dup",
                "lvl2",
                "Notes",
                "application/vnd.google-apps.document",
                0,
                "",
            ),
            shortcut_zero,
            // One live + one trashed sibling -> NOT a duplicate group.
            make_file(
                "d_alive_sib",
                "drv_dup",
                "lvl2",
                "UniqueOnlyBecauseOtherTrashed.mkv",
                "video/x-matroska",
                500,
                "md5_tr",
            ),
            trashed_dup,
            // Nested empty directory chain (both parent and child are empty dirs -> 2 empty dirs,
            // plus dir_dup_b above = 3 total empty dirs).
            make_dir("empty_outer", "drv_dup", "drv_dup", "EmptyOuter"),
            make_dir("empty_inner", "drv_dup", "empty_outer", "EmptyInner"),
        ],
    )
    .await
    .expect("seed dup_drv");

    let summary = db
        .inspect_duplicate_siblings_summary("drv_dup", false)
        .await
        .expect("inspect dup_drv");

    assert!(!summary.account_read_only);
    assert_eq!(summary.total_duplicate_groups, 4);
    assert_eq!(summary.duplicate_dir_groups, 1);
    assert_eq!(summary.duplicate_file_mismatch_groups, 1);
    assert_eq!(summary.duplicate_file_zero_groups, 1);
    assert_eq!(summary.duplicate_file_identical_groups, 1);
    // zero_bad + f_standalone_zero = 2 truly zero-byte files (Google Doc & shortcut excluded).
    assert_eq!(summary.standalone_zero_byte_files, 2);
    // dir_dup_b, empty_outer, empty_inner = 3 empty dirs (lvl1, lvl2, dir_dup_a all have files).
    assert_eq!(summary.empty_dirs, 3);

    // Verify priority ordering: dir_duplicate -> file_size_mismatch -> file_has_zero_byte -> file_identical.
    let kinds: Vec<&str> = summary
        .groups
        .iter()
        .map(|g| g.conflict_kind.as_str())
        .collect();
    assert_eq!(
        kinds,
        vec![
            "dir_duplicate",
            "file_size_mismatch",
            "file_has_zero_byte",
            "file_identical",
        ]
    );

    // Group 0: dir_duplicate at /DupDrive/Level1, ordered by child_count DESC.
    let dir_group = &summary.groups[0];
    assert_eq!(dir_group.parent_path, "/DupDrive/Level1");
    assert_eq!(dir_group.name, "Season 01");
    assert!(dir_group.is_dir);
    assert_eq!(dir_group.node_ids, vec!["dir_dup_a", "dir_dup_b"]);
    assert_eq!(dir_group.nodes[0].child_count, 2);
    assert_eq!(dir_group.nodes[1].child_count, 0);

    // Group 1: file_size_mismatch at /DupDrive/Level1/Level2, ordered by size DESC.
    let mis_group = &summary.groups[1];
    assert_eq!(mis_group.parent_path, "/DupDrive/Level1/Level2");
    assert_eq!(mis_group.name, "MovieMismatch.mkv");
    assert_eq!(mis_group.node_ids, vec!["mis_large", "mis_small"]);

    // Group 2: file_has_zero_byte, largest non-zero first.
    let zero_group = &summary.groups[2];
    assert_eq!(zero_group.parent_path, "/DupDrive/Level1/Level2");
    assert_eq!(zero_group.name, "EpisodeZero.mkv");
    assert_eq!(zero_group.node_ids, vec!["zero_good", "zero_bad"]);

    // Group 3: file_identical, newest modified_time first when size is tied.
    let ident_group = &summary.groups[3];
    assert_eq!(ident_group.parent_path, "/DupDrive/Level1/Level2");
    assert_eq!(ident_group.name, "Clone.mkv");
    assert_eq!(ident_group.node_ids, vec!["ident_new", "ident_old"]);
}

#[tokio::test]
async fn test_get_drive_and_account_pool_lookup_and_cleanup() {
    let (_dir, _db_path, db) = open_temp_db();

    // Missing lookups return Ok(None).
    assert!(db.get_drive("missing_drv").await.unwrap().is_none());
    assert!(db.get_pool("missing_pool").await.unwrap().is_none());
    assert!(db.get_account("missing_acc").await.unwrap().is_none());
    assert!(db.find_drive_by_channel("").await.unwrap().is_none());
    assert!(db.get_accounts_by_ids(&[]).await.unwrap().is_empty());

    // Seed accounts and verify single, list, and batched lookups.
    let acc1 = make_account("acc_1", "Primary");
    let acc2 = make_account("acc_2", "Watcher");
    let acc3 = make_account("acc_3", "Worker");
    db.upsert_account(&acc1).await.expect("upsert acc1");
    db.upsert_account(&acc2).await.expect("upsert acc2");
    db.upsert_account(&acc3).await.expect("upsert acc3");

    let fetched_acc1 = db
        .get_account("acc_1")
        .await
        .unwrap()
        .expect("acc_1 must exist");
    assert_eq!(fetched_acc1.name, "Primary");

    let all_accounts = db.list_accounts().await.unwrap();
    assert_eq!(all_accounts.len(), 3);

    // get_accounts_by_ids deduplicates input IDs and ignores unknown IDs.
    let batch = db
        .get_accounts_by_ids(&[
            "acc_1".to_string(),
            "acc_1".to_string(),
            "acc_3".to_string(),
            "nonexistent".to_string(),
        ])
        .await
        .expect("get_accounts_by_ids");
    let batch_keys: HashSet<&str> = batch.keys().map(String::as_str).collect();
    assert_eq!(batch_keys, HashSet::from(["acc_1", "acc_3"]));

    // Seed account pool and verify lookup.
    let pool = AccountPool {
        id: "pool_main".to_string(),
        name: "MainPool".to_string(),
        description: "Primary SA pool".to_string(),
        account_ids: vec![
            "acc_1".to_string(),
            "acc_2".to_string(),
            "acc_3".to_string(),
        ],
        strategy: PoolScheduleStrategy::RoundRobin,
        max_concurrency: 8,
        cooldown_base_secs: 30,
        created_at: Utc::now(),
    };
    db.upsert_pool(&pool).await.expect("upsert pool");

    let fetched_pool = db
        .get_pool("pool_main")
        .await
        .unwrap()
        .expect("pool_main must exist");
    assert_eq!(fetched_pool.name, "MainPool");
    assert_eq!(fetched_pool.strategy, PoolScheduleStrategy::RoundRobin);
    assert_eq!(fetched_pool.account_ids, vec!["acc_1", "acc_2", "acc_3"]);
    assert_eq!(db.list_pools().await.unwrap().len(), 1);

    // Seed drives bound to the pool and accounts, and verify drive lookups & updates.
    let mut drv_b = make_drive("drv_2", "acc_1", "BetaDrive");
    drv_b.watch_account_id = "acc_2".to_string();
    drv_b.pool_id = "pool_main".to_string();
    drv_b.remark = "4K library".to_string();
    drv_b.pull_stream_cap = 6;

    let mut drv_a = make_drive("drv_1", "acc_1", "AlphaDrive");
    drv_a.pool_id = "pool_main".to_string();

    db.upsert_drive(&drv_b).await.expect("upsert drv_b");
    db.upsert_drive(&drv_a).await.expect("upsert drv_a");

    // list_drives returns drives sorted by drive_name ASC.
    let drives = db.list_drives().await.unwrap();
    let drive_names: Vec<&str> = drives.iter().map(|d| d.drive_name.as_str()).collect();
    assert_eq!(drive_names, vec!["AlphaDrive", "BetaDrive"]);

    // get_drive returns all persisted fields accurately.
    let got_b = db
        .get_drive("drv_2")
        .await
        .unwrap()
        .expect("drv_2 must exist");
    assert_eq!(got_b.account_id, "acc_1");
    assert_eq!(got_b.watch_account_id, "acc_2");
    assert_eq!(got_b.pool_id, "pool_main");
    assert_eq!(got_b.remark, "4K library");
    assert_eq!(got_b.pull_stream_cap, 6);
    assert_eq!(got_b.pull_concurrency_mode, "auto");

    // Watch channel update & lookup by channel ID without clobbering start_page_token.
    db.update_drive_watch_channel("drv_2", "chan_xyz", "res_xyz", Some(1_800_000_000_000))
        .await
        .expect("update_drive_watch_channel");
    let by_chan = db
        .find_drive_by_channel("chan_xyz")
        .await
        .unwrap()
        .expect("find_drive_by_channel");
    assert_eq!(by_chan.drive_id, "drv_2");
    assert_eq!(by_chan.watch_resource_id, "res_xyz");
    assert_eq!(by_chan.watch_expiration, Some(1_800_000_000_000));
    assert_eq!(by_chan.start_page_token, "tok_init");

    // Auto-calibration persistence & reset.
    db.save_drive_calibrated_concurrency("drv_2", 12, true)
        .await
        .expect("save_drive_calibrated_concurrency");
    let calibrated = db.get_drive("drv_2").await.unwrap().unwrap();
    assert_eq!(calibrated.pull_concurrency, 12);
    assert!(calibrated.pull_calibrated_at.is_some());

    db.reset_drive_calibration("drv_2")
        .await
        .expect("reset_drive_calibration");
    let reset = db.get_drive("drv_2").await.unwrap().unwrap();
    assert_eq!(reset.pull_concurrency, 0);
    assert!(reset.pull_calibrated_at.is_none());

    // Record an account-drive role for acc_2 on drv_2, then delete acc_2 and verify cascading cleanup.
    db.upsert_account_drive_role(&AccountDriveRole {
        account_id: "acc_2".to_string(),
        drive_id: "drv_2".to_string(),
        role: "manager".to_string(),
        can_read: true,
        can_upload: true,
        can_trash_move: true,
        error: String::new(),
        checked_at: Utc::now(),
    })
    .await
    .expect("upsert role");
    assert!(db
        .list_account_drive_roles_for_drive("drv_2")
        .await
        .unwrap()
        .contains_key("acc_2"));

    db.delete_account("acc_2").await.expect("delete_account");
    assert!(db.get_account("acc_2").await.unwrap().is_none());
    assert!(
        !db.list_account_drive_roles_for_drive("drv_2")
            .await
            .unwrap()
            .contains_key("acc_2"),
        "deleting account must clean up its drive roles"
    );
    assert_eq!(
        db.get_drive("drv_2")
            .await
            .unwrap()
            .unwrap()
            .watch_account_id,
        "",
        "deleting account must clear watch_account_id on referencing drives"
    );
    assert_eq!(
        db.get_pool("pool_main").await.unwrap().unwrap().account_ids,
        vec!["acc_1", "acc_3"],
        "deleting account must remove it from referencing pools"
    );

    // Deleting the pool must clear pool_id on referencing drives.
    db.delete_pool("pool_main").await.expect("delete_pool");
    assert!(db.get_pool("pool_main").await.unwrap().is_none());
    assert_eq!(db.get_drive("drv_1").await.unwrap().unwrap().pool_id, "");
    assert_eq!(db.get_drive("drv_2").await.unwrap().unwrap().pool_id, "");
}

#[tokio::test]
async fn test_find_folder_ids_by_paths_matches_single_path_lookup() {
    let (_tmp, _db_path, db) = open_temp_db();
    let drive = make_drive("drv_batch_1", "acc_batch_1", "BatchDrive");
    let nodes = vec![
        make_dir("d_alpha", "drv_batch_1", "drv_batch_1", "Alpha"),
        make_dir("d_s1", "drv_batch_1", "d_alpha", "Season 01"),
        make_dir("d_s2", "drv_batch_1", "d_alpha", "Season 02"),
        make_dir("d_slash", "drv_batch_1", "drv_batch_1", "Action/Adventure"),
        make_file(
            "f_root",
            "drv_batch_1",
            "drv_batch_1",
            "root.mkv",
            "video/x-matroska",
            1024,
            "md5_root",
        ),
        CloudNode {
            trashed: true,
            ..make_dir("d_trashed", "drv_batch_1", "drv_batch_1", "TrashedDir")
        },
    ];
    db.replace_drive_tree(&drive, &nodes)
        .await
        .expect("replace_drive_tree");

    let paths: Vec<String> = vec![
        "".to_string(),
        "/".to_string(),
        "  /  ".to_string(),
        "/BatchDrive".to_string(),
        "/BatchDrive/Alpha".to_string(),
        "/BatchDrive/Alpha/Season 01".to_string(),
        "/BatchDrive/Alpha/Season 02".to_string(),
        "Alpha/Season 01".to_string(),
        "/BatchDrive/Alpha/Season 01".to_string(), // duplicate input
        "/BatchDrive/Action\u{FF0F}Adventure".to_string(),
        "/BatchDrive/DoesNotExist".to_string(),
        "/BatchDrive/DoesNotExist/Child".to_string(),
        "/BatchDrive/root.mkv".to_string(),
        "/BatchDrive/TrashedDir".to_string(),
    ];

    let paths_for_batch = paths.clone();
    let batch = db
        .run_blocking(move |bdb| bdb.find_folder_ids_by_paths("drv_batch_1", &paths_for_batch))
        .await
        .expect("find_folder_ids_by_paths");

    for path in &paths {
        let single = db
            .find_folder_id_by_path("drv_batch_1", path)
            .await
            .expect("find_folder_id_by_path");
        assert_eq!(
            batch.get(path).cloned().flatten(),
            single,
            "batch result must match single lookup for path {:?}",
            path
        );
    }

    assert_eq!(
        batch
            .get("/BatchDrive/Alpha/Season 01")
            .and_then(|v| v.as_deref()),
        Some("d_s1")
    );
    assert_eq!(
        batch
            .get("/BatchDrive/Alpha/Season 02")
            .and_then(|v| v.as_deref()),
        Some("d_s2")
    );
    assert_eq!(
        batch
            .get("/BatchDrive/Action\u{FF0F}Adventure")
            .and_then(|v| v.as_deref()),
        Some("d_slash")
    );
    assert_eq!(batch.get("/BatchDrive/DoesNotExist"), Some(&None));
    assert_eq!(batch.get("/BatchDrive/root.mkv"), Some(&None));
    assert_eq!(batch.get("/BatchDrive/TrashedDir"), Some(&None));

    // Empty slice returns empty map.
    let empty = db
        .run_blocking(|bdb| bdb.find_folder_ids_by_paths("drv_batch_1", &[]))
        .await
        .expect("empty batch");
    assert!(empty.is_empty());

    // Unknown drive root still resolves "" and "/" to drive_id, while non-empty paths return None.
    let missing_drive_paths = vec![
        "".to_string(),
        "/".to_string(),
        "/GhostDrive/Sub".to_string(),
    ];
    let missing_drive_batch = db
        .run_blocking(move |bdb| {
            bdb.find_folder_ids_by_paths("drv_nonexistent", &missing_drive_paths)
        })
        .await
        .expect("missing drive batch");
    assert_eq!(
        missing_drive_batch.get("").and_then(|v| v.as_deref()),
        Some("drv_nonexistent")
    );
    assert_eq!(
        missing_drive_batch.get("/").and_then(|v| v.as_deref()),
        Some("drv_nonexistent")
    );
    assert_eq!(missing_drive_batch.get("/GhostDrive/Sub"), Some(&None));
}

#[tokio::test]
async fn test_fts5_special_characters_operators_and_empty_query_boundaries() {
    let (_tmp, _db_path, db) = open_temp_db();
    let drive = make_drive("drv_fts_edge", "acc_fts_edge", "FtsEdgeDrive");
    let nodes = vec![
        make_dir("d_root_movies", "drv_fts_edge", "drv_fts_edge", "Movies"),
        make_file(
            "f_quote",
            "drv_fts_edge",
            "d_root_movies",
            "Ocean's Eleven (2001) [1080p].mkv",
            "video/x-matroska",
            2_000_000,
            "md5_quote",
        ),
        make_file(
            "f_cjk",
            "drv_fts_edge",
            "d_root_movies",
            "千与千寻.Spirited.Away.2001.mkv",
            "video/x-matroska",
            3_000_000,
            "md5_cjk",
        ),
    ];
    db.replace_drive_tree(&drive, &nodes)
        .await
        .expect("seed drive tree for FTS5 edge cases");

    // Malformed FTS5 syntax, quotes, boolean operators, punctuation, and blank queries must never error.
    for query in [
        "",
        "   ",
        "\"",
        "\"\"\"",
        "OR AND NOT NEAR/2",
        "(((",
        "***",
        "---",
        "Ocean's",
        "^foo:bar",
        "name:SELECT * FROM gd_nodes;--",
    ] {
        let res = db
            .search_drive_nodes("drv_fts_edge", query, "all", 50)
            .await;
        assert!(
            res.is_ok(),
            "FTS5 search must handle special query {:?} safely without error, got: {:?}",
            query,
            res.err()
        );
    }

    // Legitimate CJK and ASCII token lookups still return expected rows after special queries.
    let cjk_rows = db
        .search_drive_nodes("drv_fts_edge", "Spirited", "all", 20)
        .await
        .expect("search Spirited");
    assert_eq!(cjk_rows.len(), 1);
    assert_eq!(cjk_rows[0].0.id, "f_cjk");
}
