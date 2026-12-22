use parking_lot::Mutex;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use strmflow::db::Database;
use strmflow::engine::SyncCoordinator;
use strmflow::filemanager::{
    canonicalize_clean, classify_media_kind, collect_allowed_local_roots,
    compute_batch_rename_preview, execute_batch_rename, init_local_root, is_access_denied_error,
    is_protected_system_path, is_protected_system_path_lexical, list_directory, list_storage_media,
    open_raw_stream, preview_batch_rename, preview_file, rename_item,
    resolve_allowed_existing_path, resolve_allowed_target_path, save_file_content, search_files,
    strip_trailing_separators, strip_windows_verbatim_prefix_str, validate_configured_local_root,
    validate_log_dir, validate_mount_sign_file_lexical, validate_mount_sign_file_with_policy,
    validate_single_name, FmBatchRenameExecuteReq, FmBatchRenameItemInput, FmBatchRenamePreviewReq,
    FmBatchRenamePreviewRow, FmBatchRenameRule, FmListQuery, FmPreviewQuery, FmRenameReq,
    FmSaveContentReq, FmSearchQuery, MountSignFilePolicy,
};
use strmflow::gdrive::GoogleDriveHub;
use strmflow::integrations::IntegrationDispatcher;
use strmflow::job_control::JobControl;
use strmflow::metadata::{
    compute_file_md5, compute_file_md5_async, evaluate_alive_metadata,
    extract_shared_episode_or_base_prefix, gc_after_strm_deleted,
    gc_after_strms_deleted_batch_async, has_surviving_main_strm, is_paired_to_stem,
    is_stream_tech_cache, smart_delete_local_folder_subtree_async, AliveMetaDecision,
    AliveMetaInput,
};
use strmflow::metadata_transfer::{
    MetaDownloadItem, MetaDownloadOptions, MetaReadPool, MetadataTransferPipeline,
};
use strmflow::models::{
    CloudLinkType, CloudNode, FileManagerRoot, MetaConflictPolicy, MetaDownloadSource,
    MetaLocalOnlyPolicy, PoolScheduleStrategy, StrmMode, SyncTask,
};
use strmflow::path_confinement::join_rel_path;
use strmflow::path_utils::{is_strict_descendant_path, norm_slash_path, parent_slash_path};
use strmflow::strm::{
    is_bdmv_or_dvd_fragment, is_excluded_by_keywords, parse_ext_set, parse_keywords,
};
use tempfile::TempDir;

struct LocalFmEnv {
    data_dir: PathBuf,
    allowed_root: PathBuf,
    outside_dir: PathBuf,
    coord: SyncCoordinator,
    // Declare TempDir last (struct fields drop in declaration order) so SyncCoordinator closes
    // SQLite WAL/SHM handles before temp dir cleanup on Windows.
    _tmp: TempDir,
}

impl LocalFmEnv {
    async fn new(operator_allowlist: bool) -> Self {
        let tmp = TempDir::new().expect("create temp dir");
        let data_dir = tmp.path().join("data");
        let allowed_root = tmp.path().join("allowed");
        let outside_dir = tmp.path().join("outside");
        std::fs::create_dir_all(&data_dir).expect("create data_dir");
        std::fs::create_dir_all(&allowed_root).expect("create allowed_root");
        std::fs::create_dir_all(&outside_dir).expect("create outside_dir");

        let db = Database::open(&data_dir.join("strmflow.db")).expect("open db");
        let mut cfg = db.load_config().expect("load config");
        cfg.file_manager_roots.push(FileManagerRoot {
            id: "root-allowed".into(),
            name: "AllowedRoot".into(),
            path: allowed_root.to_string_lossy().to_string(),
        });
        db.save_config(&cfg).await.expect("save config");

        let gdrive = GoogleDriveHub::new("", 20.0).expect("create gdrive hub");
        let dispatcher = IntegrationDispatcher::new().expect("create dispatcher");
        let mut coord = SyncCoordinator::new(db, gdrive, dispatcher).with_disk_logging_disabled();
        if operator_allowlist {
            coord = coord.with_allowed_local_roots(vec![allowed_root.clone()]);
        }

        Self {
            data_dir,
            allowed_root,
            outside_dir,
            coord,
            _tmp: tmp,
        }
    }
}

fn default_rename_rule(mode: &str) -> FmBatchRenameRule {
    FmBatchRenameRule {
        mode: mode.into(),
        find: String::new(),
        replace: String::new(),
        use_regex: false,
        case_sensitive: false,
        include_ext: false,
        prefix: String::new(),
        suffix: String::new(),
        trim_start: 0,
        trim_end: 0,
        title: String::new(),
        season: None,
        ep_offset: 0,
        ep_pad: 2,
        keep_tags: false,
        start_num: 1,
        step: 1,
        template: String::new(),
        template_tokens: Vec::new(),
        field_overrides: Default::default(),
    }
}

fn sample_sync_task() -> SyncTask {
    SyncTask {
        id: "task-meta-1".into(),
        name: "MetaRuleTask".into(),
        enabled: true,
        drive_id: "drv-meta".into(),
        cloud_monitor_path: "/Drive/Anime".into(),
        cloud_monitor_folder_id: "fld-1".into(),
        local_mount_root: "/mnt/rclone/Anime".into(),
        strm_output_dir: "/Media/Anime".into(),
        folder_mappings: Vec::new(),
        mount_check_group_id: String::new(),
        realtime_webhook_enabled: false,
        poll_interval_seconds: 0,
        full_sync_interval_hours: 0,
        num_threads: 2,
        meta_download_cap: 0,
        meta_upload_streams: 0,
        meta_upload_cap: 0,
        strm_mode: StrmMode::Cloud,
        cloud_link_type: CloudLinkType::Alist,
        cloud_base_url: "http://127.0.0.1:5244".into(),
        cloud_url_suffix: "/d".into(),
        strm_strip_prefix: String::new(),
        strm_exts: ".mkv;.mp4".into(),
        min_video_size_mb: 0,
        exclude_keywords: String::new(),
        skip_bdmv_fragments: true,
        force_overwrite_strm: false,
        download_missing_meta: true,
        meta_download_source: MetaDownloadSource::DriveApi,
        meta_exts: ".nfo;.jpg;.ass".into(),
        max_meta_size_mb: 100,
        oversized_meta_approval_enabled: true,
        conflict_policy: MetaConflictPolicy::KeepLocal,
        local_only_policy: MetaLocalOnlyPolicy::KeepLocal,
        upload_meta_whitelist: ".nfo;.jpg".into(),
        enable_paired_orphan_gc: true,
        protect_subtitles_on_delete: false,
        clean_empty_folders: true,
        direct_folder_delete_fastpath: true,
        circuit_breaker_enabled: true,
        max_delete_count: 200,
        max_delete_ratio: 0.15,
        last_run_at: None,
        last_status: String::new(),
    }
}

fn sample_cloud_node(id: &str, name: &str, size: i64) -> CloudNode {
    CloudNode {
        id: id.into(),
        drive_id: "drv-meta".into(),
        parent_id: "parent-1".into(),
        name: name.into(),
        mime_type: "application/octet-stream".into(),
        is_dir: false,
        size,
        md5_checksum: String::new(),
        modified_time: 1_700_000_000,
        trashed: false,
        shortcut_target_id: String::new(),
        shortcut_target_mime: String::new(),
    }
}

// ============================================================================
// 1. Local Root Confinement, Path Traversal & Symlink Escape Rejection
// ============================================================================

#[tokio::test]
async fn local_root_confinement_blocks_system_paths_data_dir_and_outside_allowlist() {
    // Protected system paths & verbatim prefix helpers
    for protected in [
        "/",
        "/etc",
        "/etc/passwd",
        "/var/log/syslog",
        "/Media/../etc/passwd",
        r"C:\",
        r"\\?\C:\",
        "//?/D:/",
    ] {
        assert!(
            is_protected_system_path(Path::new(protected)),
            "expected protected system path: {protected}"
        );
        assert!(
            is_protected_system_path_lexical(Path::new(protected)),
            "expected lexical protected system path: {protected}"
        );
    }
    assert!(!is_protected_system_path(Path::new("/Media/Library")));
    assert_eq!(
        strip_windows_verbatim_prefix_str(r"\\?\C:\Media\Anime"),
        r"C:\Media\Anime"
    );
    assert_eq!(
        strip_windows_verbatim_prefix_str(r"\\?\UNC\nas\share\Anime"),
        r"\\nas\share\Anime"
    );
    assert_eq!(
        strip_trailing_separators(Path::new("/Media/Anime///")),
        PathBuf::from("/Media/Anime")
    );
    assert_eq!(
        strip_trailing_separators(Path::new("/Media/Anime/.")),
        PathBuf::from("/Media/Anime")
    );
    assert_eq!(
        strip_trailing_separators(Path::new("/")),
        PathBuf::from("/")
    );

    // Single-name validation
    assert_eq!(
        validate_single_name("  Episode 01.mkv ").unwrap(),
        "Episode 01.mkv"
    );
    for bad_name in ["", "   ", ".", "..", "a/b", r"a\b", "bad\0name"] {
        assert!(
            validate_single_name(bad_name).is_err(),
            "validate_single_name must reject {bad_name:?}"
        );
    }

    // Coordinator with operator allowlist enabled
    let env = LocalFmEnv::new(true).await;
    let missing_allowed = env.allowed_root.join("fresh_sub");
    let mut cfg = env.coord.db.load_config().unwrap();
    cfg.strm_defaults.default_strm_output_root = missing_allowed.to_string_lossy().to_string();
    // Smuggling data_dir, outside_dir, and /etc into config must be filtered out
    cfg.file_manager_roots.push(FileManagerRoot {
        id: "bad-data".into(),
        name: "DataDir".into(),
        path: env.data_dir.to_string_lossy().to_string(),
    });
    cfg.file_manager_roots.push(FileManagerRoot {
        id: "bad-outside".into(),
        name: "OutsideDir".into(),
        path: env.outside_dir.to_string_lossy().to_string(),
    });
    cfg.file_manager_roots.push(FileManagerRoot {
        id: "bad-etc".into(),
        name: "Etc".into(),
        path: "/etc".into(),
    });
    env.coord.db.save_config(&cfg).await.unwrap();

    let roots = collect_allowed_local_roots(&env.coord).await.unwrap();
    let canon_allowed = canonicalize_clean(&env.allowed_root).unwrap();
    let canon_data = canonicalize_clean(&env.data_dir).unwrap();
    let canon_outside = canonicalize_clean(&env.outside_dir).unwrap();
    assert!(roots.contains(&canon_allowed));
    assert!(roots.contains(&canon_allowed.join("fresh_sub")));
    assert!(!roots.contains(&canon_data));
    assert!(!roots.contains(&canon_outside));
    assert!(!roots.iter().any(|r| is_protected_system_path(r)));

    // validate_configured_local_root & validate_log_dir enforcement
    assert!(
        validate_configured_local_root(&env.coord, &missing_allowed.to_string_lossy(), false)
            .is_ok()
    );
    assert!(
        validate_configured_local_root(&env.coord, &missing_allowed.to_string_lossy(), true)
            .is_err()
    );

    for denied in [
        "/etc".to_string(),
        env.data_dir.to_string_lossy().to_string(),
        env.outside_dir.to_string_lossy().to_string(),
        format!("{}/../outside", env.allowed_root.display()),
    ] {
        let err = validate_configured_local_root(&env.coord, &denied, false).unwrap_err();
        assert!(
            is_access_denied_error(&err.to_string()),
            "expected access denied for configured root {denied:?}, got: {err}"
        );
        let log_err = validate_log_dir(&env.coord, &denied).unwrap_err();
        assert!(
            is_access_denied_error(&log_err.to_string()),
            "expected access denied for log dir {denied:?}, got: {log_err}"
        );
    }

    // init_local_root creates configured missing root and denies unconfigured paths
    let created = init_local_root(&env.coord, &missing_allowed.to_string_lossy())
        .await
        .unwrap();
    assert!(!created.is_empty());
    assert!(missing_allowed.is_dir());

    let unconfigured = env.allowed_root.join("unconfigured_new_dir");
    let init_err = init_local_root(&env.coord, &unconfigured.to_string_lossy())
        .await
        .unwrap_err();
    assert!(is_access_denied_error(&init_err.to_string()));
    assert!(!unconfigured.exists());

    // Mount sign_file policy checks (lexical + filesystem)
    let restricted_policy = MountSignFilePolicy::from_coordinator(&env.coord);
    assert!(validate_mount_sign_file_lexical(&restricted_policy, "").is_err());
    assert!(validate_mount_sign_file_lexical(&restricted_policy, "/Media/a\nb").is_err());
    assert!(
        validate_mount_sign_file_lexical(&restricted_policy, "/Media/../outside/.mount_ok")
            .is_err()
    );
    assert!(validate_mount_sign_file_lexical(&restricted_policy, "/etc/passwd").is_err());
    assert!(validate_mount_sign_file_lexical(
        &restricted_policy,
        &env.data_dir.join("strmflow.db").to_string_lossy()
    )
    .is_err());

    let allowed_sign = env.allowed_root.join(".mount_missing");
    assert!(validate_mount_sign_file_with_policy(
        &restricted_policy,
        &allowed_sign.to_string_lossy()
    )
    .is_ok());
    let outside_sign = env.outside_dir.join(".mount_ok");
    std::fs::write(&outside_sign, b"ok").unwrap();
    let sign_err =
        validate_mount_sign_file_with_policy(&restricted_policy, &outside_sign.to_string_lossy())
            .unwrap_err();
    assert!(is_access_denied_error(&sign_err.to_string()));

    // Unrestricted policy permits non-system, non-data-dir mount sign_file
    let unrestricted_policy = MountSignFilePolicy {
        data_dir: Some(env.data_dir.clone()),
        raw_data_dir: None,
        allowed_local_roots: Vec::new(),
    };
    assert!(validate_mount_sign_file_with_policy(
        &unrestricted_policy,
        &outside_sign.to_string_lossy()
    )
    .is_ok());
}

#[tokio::test]
async fn path_traversal_and_symlink_escape_rejected_across_resolvers_and_path_utils() {
    let env = LocalFmEnv::new(true).await;
    let sub_dir = env.allowed_root.join("Shows");
    std::fs::create_dir_all(&sub_dir).unwrap();
    let inside_file = sub_dir.join("ep01.nfo");
    std::fs::write(&inside_file, b"<episode/>").unwrap();
    let outside_secret = env.outside_dir.join("secret.txt");
    std::fs::write(&outside_secret, b"TOP_SECRET").unwrap();

    // path_utils normalization & strict descendant checks
    assert_eq!(norm_slash_path(r"\Media\Anime\S01\"), "/Media/Anime/S01");
    assert_eq!(parent_slash_path("/Media/Anime/S01"), "/Media/Anime");
    assert_eq!(parent_slash_path("/Media"), "/");
    assert!(is_strict_descendant_path("/Media/Anime/E01.strm", "/Media"));
    assert!(!is_strict_descendant_path("/Media2/Anime", "/Media"));
    assert!(!is_strict_descendant_path("/Media", "/Media"));

    // join_rel_path containment
    let joined = join_rel_path(&env.allowed_root, "Shows/Season 1/poster.jpg").unwrap();
    assert_eq!(
        joined,
        env.allowed_root
            .join("Shows")
            .join("Season 1")
            .join("poster.jpg")
    );
    for bad_rel in [
        "",
        "/",
        ".",
        "..",
        "../outside/secret.txt",
        r"..\outside\secret.txt",
        "Shows/../../outside/secret.txt",
        "Shows/bad\0.nfo",
    ] {
        assert!(
            join_rel_path(&env.allowed_root, bad_rel).is_err(),
            "join_rel_path must reject {bad_rel:?}"
        );
    }

    // Traversal and outside probes rejected with ACCESS_DENIED_PREFIX
    for bad_existing in [
        "".to_string(),
        "bad\0path".to_string(),
        outside_secret.to_string_lossy().to_string(),
        env.data_dir
            .join("strmflow.db")
            .to_string_lossy()
            .to_string(),
        format!("{}/../outside/secret.txt", env.allowed_root.display()),
    ] {
        let err = resolve_allowed_existing_path(&env.coord, &bad_existing)
            .await
            .unwrap_err();
        assert!(
            is_access_denied_error(&err.to_string()),
            "expected access denied for existing path {bad_existing:?}, got: {err}"
        );
    }

    let non_existent_traversal = format!(
        "{}/nonexistent/../../outside/created.txt",
        env.allowed_root.display()
    );
    let target_err = resolve_allowed_target_path(&env.coord, &non_existent_traversal)
        .await
        .unwrap_err();
    assert!(is_access_denied_error(&target_err.to_string()));

    #[cfg(unix)]
    {
        use std::os::unix::fs::symlink;
        use strmflow::filemanager::{
            delete_items, is_direct_symlink, FmDeleteReq, ACCESS_DENIED_PREFIX,
        };

        let link_to_secret = env.allowed_root.join("escape_file.txt");
        symlink(&outside_secret, &link_to_secret).unwrap();

        let link_to_outside_dir = env.allowed_root.join("escape_dir");
        symlink(&env.outside_dir, &link_to_outside_dir).unwrap();

        let dangling_outside = env.allowed_root.join("dangling_out.txt");
        symlink(env.outside_dir.join("future.txt"), &dangling_outside).unwrap();

        let internal_link = env.allowed_root.join("internal_link.nfo");
        symlink(&inside_file, &internal_link).unwrap();

        // Valid internal symlink resolves inside allowed root
        let resolved_internal =
            resolve_allowed_existing_path(&env.coord, &internal_link.to_string_lossy())
                .await
                .unwrap();
        assert_eq!(resolved_internal, canonicalize_clean(&inside_file).unwrap());

        // Trailing slash / /. on symlinked dir must still be detected as direct symlink
        assert!(is_direct_symlink(&link_to_outside_dir));
        assert!(is_direct_symlink(Path::new(&format!(
            "{}/",
            link_to_outside_dir.display()
        ))));
        assert!(is_direct_symlink(Path::new(&format!(
            "{}/.",
            link_to_outside_dir.display()
        ))));
        assert!(is_access_denied_error(
            &validate_log_dir(&env.coord, &format!("{}/", link_to_outside_dir.display()))
                .unwrap_err()
                .to_string()
        ));

        // join_rel_path rejects symlink escape inside base
        assert!(join_rel_path(&env.allowed_root, "escape_dir/secret.txt").is_err());

        // Escaping & dangling symlinks rejected by resolvers, preview, save, raw stream, and delete
        assert!(is_access_denied_error(
            &resolve_allowed_existing_path(&env.coord, &link_to_secret.to_string_lossy())
                .await
                .unwrap_err()
                .to_string()
        ));
        assert!(is_access_denied_error(
            &resolve_allowed_target_path(&env.coord, &dangling_outside.to_string_lossy())
                .await
                .unwrap_err()
                .to_string()
        ));

        let prev_err = preview_file(
            &env.coord,
            &FmPreviewQuery {
                medium: "local".into(),
                drive_id: String::new(),
                item_id: link_to_secret.to_string_lossy().to_string(),
            },
        )
        .await
        .unwrap_err();
        assert!(prev_err.to_string().contains(ACCESS_DENIED_PREFIX));

        let raw_err = open_raw_stream(
            &env.coord,
            &FmPreviewQuery {
                medium: "local".into(),
                drive_id: String::new(),
                item_id: link_to_secret.to_string_lossy().to_string(),
            },
        )
        .await
        .unwrap_err();
        assert!(raw_err.to_string().contains(ACCESS_DENIED_PREFIX));

        let save_err = save_file_content(
            &env.coord,
            &FmSaveContentReq {
                medium: "local".into(),
                drive_id: String::new(),
                item_id: dangling_outside.to_string_lossy().to_string(),
                content: "overwrite".into(),
            },
        )
        .await
        .unwrap_err();
        assert!(save_err.to_string().contains(ACCESS_DENIED_PREFIX));
        assert!(!env.outside_dir.join("future.txt").exists());

        let del_err = delete_items(
            &env.coord,
            &FmDeleteReq {
                medium: "local".into(),
                drive_id: String::new(),
                item_ids: vec![link_to_secret.to_string_lossy().to_string()],
            },
        )
        .await
        .unwrap_err();
        assert!(del_err.to_string().contains(ACCESS_DENIED_PREFIX));
        assert_eq!(
            std::fs::read_to_string(&outside_secret).unwrap(),
            "TOP_SECRET"
        );
    }
}

// ============================================================================
// 2. Directory Browsing, Sorting, Filtering & Preview / Raw File Safety Checks
// ============================================================================

#[tokio::test]
async fn local_directory_browsing_sorting_breadcrumbs_and_strm_preview_target() {
    let env = LocalFmEnv::new(true).await;
    std::fs::create_dir_all(env.allowed_root.join("z_Folder")).unwrap();
    std::fs::create_dir_all(env.allowed_root.join("Alpha")).unwrap();
    std::fs::write(env.allowed_root.join("b_video.mkv"), b"12345").unwrap();
    std::fs::write(env.allowed_root.join("A_meta.nfo"), b"<nfo/>").unwrap();
    std::fs::write(
        env.allowed_root.join("ep01.strm"),
        b"https://cdn.example.com/d/ep01.mkv\nignored second line",
    )
    .unwrap();
    std::fs::write(env.allowed_root.join("poster.JPG"), b"jpg").unwrap();

    #[cfg(unix)]
    {
        let outside_file = env.outside_dir.join("hidden.txt");
        std::fs::write(&outside_file, b"secret").unwrap();
        std::os::unix::fs::symlink(&outside_file, env.allowed_root.join("escape_entry.txt"))
            .unwrap();
    }

    let media = list_storage_media(&env.coord).await.unwrap();
    let root_medium = media
        .iter()
        .find(|m| m.id == "root-allowed")
        .expect("configured local root should appear in storage media");
    assert!(root_medium.exists);
    assert_eq!(root_medium.medium, "local");

    let listed = list_directory(
        &env.coord,
        &FmListQuery {
            medium: "local".into(),
            drive_id: String::new(),
            path: env.allowed_root.to_string_lossy().to_string(),
            folder_id: String::new(),
            live: false,
        },
    )
    .await
    .unwrap();

    assert_eq!(listed.medium, "local");
    assert_eq!(listed.source, "local");
    assert!(!listed.breadcrumbs.is_empty());
    assert_eq!(listed.breadcrumbs.last().unwrap().path, listed.current_path);

    // Directories first (case-insensitive), then files (case-insensitive), escaping symlink excluded
    let names: Vec<&str> = listed.entries.iter().map(|e| e.name.as_str()).collect();
    assert_eq!(
        names,
        vec![
            "Alpha",
            "z_Folder",
            "A_meta.nfo",
            "b_video.mkv",
            "ep01.strm",
            "poster.JPG",
        ]
    );

    let dir_entry = &listed.entries[0];
    assert!(dir_entry.is_dir);
    assert_eq!(dir_entry.size, 0);
    assert_eq!(dir_entry.media_kind, "dir");

    let strm_entry = listed
        .entries
        .iter()
        .find(|e| e.name == "ep01.strm")
        .unwrap();
    assert_eq!(strm_entry.media_kind, "strm");
    assert_eq!(
        strm_entry.strm_target.as_deref(),
        Some("https://cdn.example.com/d/ep01.mkv")
    );

    let img_entry = listed
        .entries
        .iter()
        .find(|e| e.name == "poster.JPG")
        .unwrap();
    assert_eq!(img_entry.ext, ".jpg");
    assert_eq!(img_entry.media_kind, "image");

    // Listing a regular file or outside directory fails
    let file_err = list_directory(
        &env.coord,
        &FmListQuery {
            medium: "local".into(),
            drive_id: String::new(),
            path: env
                .allowed_root
                .join("b_video.mkv")
                .to_string_lossy()
                .to_string(),
            folder_id: String::new(),
            live: false,
        },
    )
    .await
    .unwrap_err();
    assert!(!file_err.to_string().is_empty());

    let out_err = list_directory(
        &env.coord,
        &FmListQuery {
            medium: "local".into(),
            drive_id: String::new(),
            path: env.outside_dir.to_string_lossy().to_string(),
            folder_id: String::new(),
            live: false,
        },
    )
    .await
    .unwrap_err();
    assert!(is_access_denied_error(&out_err.to_string()));
}

#[tokio::test]
async fn local_search_files_filtering_by_kind_and_limit_truncation() {
    let env = LocalFmEnv::new(true).await;
    let show_dir = env.allowed_root.join("AnimeShow");
    std::fs::create_dir_all(&show_dir).unwrap();
    std::fs::write(show_dir.join("AnimeShow_ep01.mkv"), b"vid").unwrap();
    std::fs::write(
        show_dir.join("AnimeShow_ep01.strm"),
        b"https://example.com/1",
    )
    .unwrap();
    std::fs::write(show_dir.join("AnimeShow_ep01.ass"), b"[Script Info]").unwrap();
    std::fs::write(show_dir.join("AnimeShow_poster.jpg"), b"img").unwrap();
    std::fs::write(show_dir.join("AnimeShow_ep01.nfo"), b"<nfo/>").unwrap();
    std::fs::write(show_dir.join("AnimeShow_info.json"), b"{}").unwrap();

    let root_s = env.allowed_root.to_string_lossy().to_string();

    // Empty query returns empty result without scanning
    let empty_resp = search_files(
        &env.coord,
        &FmSearchQuery {
            medium: "local".into(),
            drive_id: String::new(),
            root_path: root_s.clone(),
            q: "   ".into(),
            kind: "all".into(),
            limit: 50,
        },
    )
    .await
    .unwrap();
    assert!(empty_resp.entries.is_empty());
    assert!(!empty_resp.truncated);

    // Filter by kind
    for (kind, expected_count) in [
        ("dir", 1usize),
        ("video", 1),
        ("strm", 1),
        ("subtitle", 1),
        ("image", 1),
        ("meta", 2),
        ("all", 7),
    ] {
        let resp = search_files(
            &env.coord,
            &FmSearchQuery {
                medium: "local".into(),
                drive_id: String::new(),
                root_path: root_s.clone(),
                q: "animeshow".into(),
                kind: kind.into(),
                limit: 50,
            },
        )
        .await
        .unwrap();
        assert_eq!(
            resp.entries.len(),
            expected_count,
            "unexpected search count for kind={kind:?}: {:?}",
            resp.entries.iter().map(|e| &e.name).collect::<Vec<_>>()
        );
        assert!(!resp.truncated);
    }

    // Limit truncation
    let limited = search_files(
        &env.coord,
        &FmSearchQuery {
            medium: "local".into(),
            drive_id: String::new(),
            root_path: root_s,
            q: "animeshow".into(),
            kind: "all".into(),
            limit: 2,
        },
    )
    .await
    .unwrap();
    assert_eq!(limited.entries.len(), 2);
    assert!(limited.truncated);

    // Outside root_path rejected
    let outside_err = search_files(
        &env.coord,
        &FmSearchQuery {
            medium: "local".into(),
            drive_id: String::new(),
            root_path: env.outside_dir.to_string_lossy().to_string(),
            q: "secret".into(),
            kind: "all".into(),
            limit: 10,
        },
    )
    .await
    .unwrap_err();
    assert!(is_access_denied_error(&outside_err.to_string()));
}

#[tokio::test]
async fn local_preview_save_and_raw_stream_safety_boundaries() {
    const MAX_TEXT_BYTES: usize = 2 * 1024 * 1024;
    let env = LocalFmEnv::new(true).await;

    let nfo_path = env.allowed_root.join("movie.nfo");
    std::fs::write(&nfo_path, "<movie><title>Initial</title></movie>").unwrap();

    let big_log = env.allowed_root.join("big.log");
    let mut big_bytes = vec![b'X'; MAX_TEXT_BYTES];
    big_bytes.extend_from_slice(&[b'Y'; 1024]);
    std::fs::write(&big_log, &big_bytes).unwrap();

    let png_path = env.allowed_root.join("cover.png");
    let png_payload: Vec<u8> = (0..(96 * 1024)).map(|i| (i % 251) as u8).collect();
    std::fs::write(&png_path, &png_payload).unwrap();

    let svg_path = env.allowed_root.join("logo.svg");
    std::fs::write(&svg_path, "<svg xmlns=\"http://www.w3.org/2000/svg\"/>").unwrap();

    let mkv_path = env.allowed_root.join("clip.mkv");
    std::fs::write(&mkv_path, b"\x1a\x45\xdf\xa3fake-mkv").unwrap();

    let outside_target = env.outside_dir.join("outside.mkv");
    std::fs::write(&outside_target, b"outside").unwrap();

    let strm_http = env.allowed_root.join("cloud.strm");
    std::fs::write(&strm_http, "https://example.com/video.mkv").unwrap();
    let strm_in_ok = env.allowed_root.join("local_ok.strm");
    std::fs::write(&strm_in_ok, mkv_path.to_string_lossy().as_bytes()).unwrap();
    let strm_in_missing = env.allowed_root.join("local_missing.strm");
    std::fs::write(
        &strm_in_missing,
        env.allowed_root
            .join("does_not_exist.mkv")
            .to_string_lossy()
            .as_bytes(),
    )
    .unwrap();
    let strm_outside = env.allowed_root.join("local_outside.strm");
    std::fs::write(&strm_outside, outside_target.to_string_lossy().as_bytes()).unwrap();
    let strm_empty = env.allowed_root.join("empty.strm");
    std::fs::write(&strm_empty, "   \n").unwrap();

    // Text preview & editable flag
    let nfo_prev = preview_file(
        &env.coord,
        &FmPreviewQuery {
            medium: "local".into(),
            drive_id: String::new(),
            item_id: nfo_path.to_string_lossy().to_string(),
        },
    )
    .await
    .unwrap();
    assert_eq!(nfo_prev.preview_kind, "text");
    assert!(nfo_prev.editable);
    assert_eq!(nfo_prev.content, "<movie><title>Initial</title></movie>");

    // Oversized text preview is bounded at 2 MiB and marked read-only
    let big_prev = preview_file(
        &env.coord,
        &FmPreviewQuery {
            medium: "local".into(),
            drive_id: String::new(),
            item_id: big_log.to_string_lossy().to_string(),
        },
    )
    .await
    .unwrap();
    assert_eq!(big_prev.preview_kind, "text");
    assert_eq!(big_prev.content.len(), MAX_TEXT_BYTES);
    assert!(!big_prev.editable);
    assert!(big_prev.content.bytes().all(|b| b == b'X'));

    // Raster image vs SVG text vs binary video
    let png_prev = preview_file(
        &env.coord,
        &FmPreviewQuery {
            medium: "local".into(),
            drive_id: String::new(),
            item_id: png_path.to_string_lossy().to_string(),
        },
    )
    .await
    .unwrap();
    assert_eq!(png_prev.preview_kind, "image");
    assert!(!png_prev.editable);
    assert!(png_prev.content.is_empty());

    let svg_prev = preview_file(
        &env.coord,
        &FmPreviewQuery {
            medium: "local".into(),
            drive_id: String::new(),
            item_id: svg_path.to_string_lossy().to_string(),
        },
    )
    .await
    .unwrap();
    assert_eq!(svg_prev.preview_kind, "text");
    assert!(svg_prev.editable);

    let mkv_prev = preview_file(
        &env.coord,
        &FmPreviewQuery {
            medium: "local".into(),
            drive_id: String::new(),
            item_id: mkv_path.to_string_lossy().to_string(),
        },
    )
    .await
    .unwrap();
    assert_eq!(mkv_prev.preview_kind, "binary");
    assert!(!mkv_prev.editable);

    // .strm target existence checks & outside oracle confinement
    for (path, expected_exists) in [
        (&strm_http, None),
        (&strm_in_ok, Some(true)),
        (&strm_in_missing, Some(false)),
        (&strm_outside, None),
        (&strm_empty, Some(false)),
    ] {
        let resp = preview_file(
            &env.coord,
            &FmPreviewQuery {
                medium: "local".into(),
                drive_id: String::new(),
                item_id: path.to_string_lossy().to_string(),
            },
        )
        .await
        .unwrap();
        assert_eq!(
            resp.strm_target_exists,
            expected_exists,
            "unexpected strm_target_exists for {}",
            path.display()
        );
    }

    // save_file_content writes valid allowed file and rejects directory or outside path
    save_file_content(
        &env.coord,
        &FmSaveContentReq {
            medium: "local".into(),
            drive_id: String::new(),
            item_id: nfo_path.to_string_lossy().to_string(),
            content: "<movie><title>Updated</title></movie>".into(),
        },
    )
    .await
    .unwrap();
    assert_eq!(
        std::fs::read_to_string(&nfo_path).unwrap(),
        "<movie><title>Updated</title></movie>"
    );

    assert!(save_file_content(
        &env.coord,
        &FmSaveContentReq {
            medium: "local".into(),
            drive_id: String::new(),
            item_id: env.allowed_root.to_string_lossy().to_string(),
            content: "nope".into(),
        },
    )
    .await
    .is_err());

    // open_raw_stream verifies MIME types, payload bytes, and 32 MiB cap
    let (body, ct) = open_raw_stream(
        &env.coord,
        &FmPreviewQuery {
            medium: "local".into(),
            drive_id: String::new(),
            item_id: png_path.to_string_lossy().to_string(),
        },
    )
    .await
    .unwrap();
    assert_eq!(ct, "image/png");
    let streamed = axum::body::to_bytes(body, 256 * 1024).await.unwrap();
    assert_eq!(streamed.as_ref(), png_payload.as_slice());

    let (_mkv_body, mkv_ct) = open_raw_stream(
        &env.coord,
        &FmPreviewQuery {
            medium: "local".into(),
            drive_id: String::new(),
            item_id: mkv_path.to_string_lossy().to_string(),
        },
    )
    .await
    .unwrap();
    assert_eq!(mkv_ct, "application/octet-stream");

    let oversized_img = env.allowed_root.join("too_big.jpg");
    let sparse = std::fs::File::create(&oversized_img).unwrap();
    sparse.set_len(32 * 1024 * 1024 + 1).unwrap();
    let size_err = open_raw_stream(
        &env.coord,
        &FmPreviewQuery {
            medium: "local".into(),
            drive_id: String::new(),
            item_id: oversized_img.to_string_lossy().to_string(),
        },
    )
    .await
    .expect_err("files larger than 32MB must be rejected");
    assert!(size_err.to_string().contains("32MB"));
}

// ============================================================================
// 3. Media Classification & Batch Rename Rules / Edge Cases
// ============================================================================

#[test]
fn classify_media_kind_covers_all_categories_and_case_insensitivity() {
    assert_eq!(
        classify_media_kind("Season 1.mkv", true),
        (String::new(), "dir".to_string())
    );
    assert_eq!(
        classify_media_kind("Episode01.STRM", false),
        (".strm".to_string(), "strm".to_string())
    );
    assert_eq!(
        classify_media_kind("Movie.M2TS", false),
        (".m2ts".to_string(), "video".to_string())
    );
    assert_eq!(
        classify_media_kind("Movie.WEBM", false),
        (".webm".to_string(), "video".to_string())
    );
    assert_eq!(
        classify_media_kind("Track.zh-Hans.ASS", false),
        (".ass".to_string(), "subtitle".to_string())
    );
    assert_eq!(
        classify_media_kind("Subs.VTT", false),
        (".vtt".to_string(), "subtitle".to_string())
    );
    assert_eq!(
        classify_media_kind("fanart.WEBP", false),
        (".webp".to_string(), "image".to_string())
    );
    assert_eq!(
        classify_media_kind("logo.SVG", false),
        (".svg".to_string(), "image".to_string())
    );
    assert_eq!(
        classify_media_kind("tvshow.NFO", false),
        (".nfo".to_string(), "text".to_string())
    );
    assert_eq!(
        classify_media_kind("config.YAML", false),
        (".yaml".to_string(), "text".to_string())
    );
    assert_eq!(
        classify_media_kind("archive.bin", false),
        (".bin".to_string(), "other".to_string())
    );
    assert_eq!(
        classify_media_kind("README", false),
        (String::new(), "other".to_string())
    );
}

#[test]
fn batch_rename_preview_rules_and_conflict_edge_cases() {
    let items = [
        FmBatchRenameItemInput {
            id: "1".into(),
            name: "Frieren.S01E01.1080p.mkv".into(),
            is_dir: false,
            parent_id: "p1".into(),
        },
        FmBatchRenameItemInput {
            id: "2".into(),
            name: "葬送的芙莉莲 第02集 [WebRip].mkv".into(),
            is_dir: false,
            parent_id: "p1".into(),
        },
        FmBatchRenameItemInput {
            id: "3".into(),
            name: "Frieren [03] HEVC.mkv".into(),
            is_dir: false,
            parent_id: "p1".into(),
        },
    ];
    let mut siblings = HashMap::new();
    let mut sib_set: HashSet<String> = items.iter().map(|i| i.name.clone()).collect();
    sib_set.insert("ExistingSibling.mkv".into());
    siblings.insert("p1".to_string(), sib_set);

    // 1. Episode mode with season override, positive/negative offset clamping, padding, keep_tags
    let mut ep_rule = default_rename_rule("episode");
    ep_rule.title = "Frieren".into();
    ep_rule.season = Some(2);
    ep_rule.ep_offset = -2;
    ep_rule.ep_pad = 3;
    ep_rule.keep_tags = true;
    let ep_rows = compute_batch_rename_preview(&items, &ep_rule, &siblings).unwrap();
    assert_eq!(ep_rows[0].new_name, "Frieren S02E000.1080p.mkv");
    assert_eq!(ep_rows[1].new_name, "Frieren S02E000 [WebRip].mkv");
    assert_eq!(ep_rows[2].new_name, "Frieren S02E001 HEVC.mkv");
    // Two rows both clamped to E000 with different tags -> no collision
    assert!(ep_rows.iter().all(|r| r.conflict.is_none()));

    // 2. Replace mode: case-insensitive literal vs include_ext vs invalid regex
    let mut rep_rule = default_rename_rule("replace");
    rep_rule.find = "frieren".into();
    rep_rule.replace = "Sousou".into();
    rep_rule.case_sensitive = false;
    let rep_rows = compute_batch_rename_preview(&items[..1], &rep_rule, &siblings).unwrap();
    assert_eq!(rep_rows[0].new_name, "Sousou.S01E01.1080p.mkv");

    rep_rule.include_ext = true;
    rep_rule.find = ".mkv".into();
    rep_rule.replace = ".mp4".into();
    let ext_rows = compute_batch_rename_preview(&items[..1], &rep_rule, &siblings).unwrap();
    assert_eq!(ext_rows[0].new_name, "Frieren.S01E01.1080p.mp4");

    rep_rule.use_regex = true;
    rep_rule.find = "[unclosed".into();
    assert!(compute_batch_rename_preview(&items[..1], &rep_rule, &siblings).is_err());

    // 3. Affix mode with Unicode characters & over-trim clamping
    let unicode_item = [FmBatchRenameItemInput {
        id: "u1".into(),
        name: "一二三四五.mkv".into(),
        is_dir: false,
        parent_id: "p1".into(),
    }];
    let mut affix_rule = default_rename_rule("affix");
    affix_rule.prefix = "[HD] ".into();
    affix_rule.suffix = " [Sub]".into();
    affix_rule.trim_start = 1;
    affix_rule.trim_end = 1;
    let affix_rows = compute_batch_rename_preview(&unicode_item, &affix_rule, &siblings).unwrap();
    assert_eq!(affix_rows[0].new_name, "[HD] 二三四 [Sub].mkv");

    affix_rule.trim_start = 100;
    affix_rule.trim_end = 100;
    let over_trim = compute_batch_rename_preview(&unicode_item, &affix_rule, &siblings).unwrap();
    assert_eq!(over_trim[0].new_name, "[HD]  [Sub].mkv");

    // 4. Sequence mode with step=0 clamped to 1 & conflict against existing outside sibling
    let mut seq_rule = default_rename_rule("sequence");
    seq_rule.title = "Clip".into();
    seq_rule.start_num = 10;
    seq_rule.step = 0;
    seq_rule.ep_pad = 2;
    let seq_rows = compute_batch_rename_preview(&items[..2], &seq_rule, &siblings).unwrap();
    assert_eq!(seq_rows[0].new_name, "Clip 10.mkv");
    assert_eq!(seq_rows[1].new_name, "Clip 11.mkv");

    let mut sib_conflict_rule = default_rename_rule("sequence");
    sib_conflict_rule.template = "ExistingSibling{ext}".into();
    let sib_rows =
        compute_batch_rename_preview(&items[..1], &sib_conflict_rule, &siblings).unwrap();
    assert!(sib_rows[0].conflict.is_some());

    // 5. Invalid target filename (contains path separator) flagged as conflict
    let mut bad_target_rule = default_rename_rule("sequence");
    bad_target_rule.template = "sub/escape{ext}".into();
    let bad_rows = compute_batch_rename_preview(&items[..1], &bad_target_rule, &siblings).unwrap();
    assert!(bad_rows[0].conflict.is_some());

    // 6. Cyclic swap inside batch is allowed (existing sibling is part of batch)
    let swap_items = [
        FmBatchRenameItemInput {
            id: "s1".into(),
            name: "E01.mkv".into(),
            is_dir: false,
            parent_id: "p2".into(),
        },
        FmBatchRenameItemInput {
            id: "s2".into(),
            name: "E02.mkv".into(),
            is_dir: false,
            parent_id: "p2".into(),
        },
    ];
    let mut swap_sibs = HashMap::new();
    swap_sibs.insert(
        "p2".to_string(),
        ["E01.mkv", "E02.mkv"]
            .into_iter()
            .map(String::from)
            .collect(),
    );
    let mut shift_rule = default_rename_rule("episode");
    shift_rule.title = "E".into();
    shift_rule.ep_offset = 1;
    shift_rule.template = "E{ep}{ext}".into();
    let shift_rows = compute_batch_rename_preview(&swap_items, &shift_rule, &swap_sibs).unwrap();
    assert_eq!(shift_rows[0].new_name, "E02.mkv");
    assert_eq!(shift_rows[1].new_name, "E03.mkv");
    assert!(
        shift_rows.iter().all(|r| r.conflict.is_none()),
        "cyclic shift within batch must not be flagged as sibling conflict: {:?}",
        shift_rows
    );
}

#[tokio::test]
async fn local_rename_and_batch_rename_execution_cyclic_shift_and_rollback() {
    let env = LocalFmEnv::new(true).await;
    let ep1 = env.allowed_root.join("ep1.mkv");
    let ep2 = env.allowed_root.join("ep2.mkv");
    let ep3 = env.allowed_root.join("ep3.mkv");
    std::fs::write(&ep1, b"ONE").unwrap();
    std::fs::write(&ep2, b"TWO").unwrap();
    std::fs::write(&ep3, b"THREE").unwrap();

    // Single rename: invalid name, existing collision, and valid rename
    assert!(rename_item(
        &env.coord,
        &FmRenameReq {
            medium: "local".into(),
            drive_id: String::new(),
            item_id: ep1.to_string_lossy().to_string(),
            new_name: "../escape.mkv".into(),
        },
    )
    .await
    .is_err());

    assert!(rename_item(
        &env.coord,
        &FmRenameReq {
            medium: "local".into(),
            drive_id: String::new(),
            item_id: ep1.to_string_lossy().to_string(),
            new_name: "ep2.mkv".into(),
        },
    )
    .await
    .is_err());

    // Local preview_batch_rename + execute_batch_rename cyclic rotation: ep1->ep2->ep3->ep1
    let preview = preview_batch_rename(
        &env.coord,
        &FmBatchRenamePreviewReq {
            medium: "local".into(),
            drive_id: String::new(),
            items: vec![
                FmBatchRenameItemInput {
                    id: ep1.to_string_lossy().to_string(),
                    name: "ep1.mkv".into(),
                    is_dir: false,
                    parent_id: env.allowed_root.to_string_lossy().to_string(),
                },
                FmBatchRenameItemInput {
                    id: ep2.to_string_lossy().to_string(),
                    name: "ep2.mkv".into(),
                    is_dir: false,
                    parent_id: env.allowed_root.to_string_lossy().to_string(),
                },
            ],
            rule: {
                let mut r = default_rename_rule("sequence");
                r.start_num = 2;
                r.ep_pad = 1;
                r.template = "ep{num}{ext}".into();
                r
            },
        },
    )
    .await
    .unwrap();
    // ep2 -> ep3 conflicts because ep3 is an existing sibling outside this 2-item batch
    assert!(preview[0].conflict.is_none());
    assert!(preview[1].conflict.is_some());

    // Full 3-way cyclic rotation via execute_batch_rename
    let rot = execute_batch_rename(
        &env.coord,
        &FmBatchRenameExecuteReq {
            medium: "local".into(),
            drive_id: String::new(),
            items: vec![
                FmBatchRenamePreviewRow {
                    id: ep1.to_string_lossy().to_string(),
                    old_name: "ep1.mkv".into(),
                    new_name: "ep2.mkv".into(),
                    changed: true,
                    conflict: None,
                },
                FmBatchRenamePreviewRow {
                    id: ep2.to_string_lossy().to_string(),
                    old_name: "ep2.mkv".into(),
                    new_name: "ep3.mkv".into(),
                    changed: true,
                    conflict: None,
                },
                FmBatchRenamePreviewRow {
                    id: ep3.to_string_lossy().to_string(),
                    old_name: "ep3.mkv".into(),
                    new_name: "ep1.mkv".into(),
                    changed: true,
                    conflict: None,
                },
            ],
        },
    )
    .await
    .unwrap();
    assert_eq!(rot.succeeded, 3);
    assert_eq!(rot.failed, 0);
    assert_eq!(std::fs::read_to_string(&ep1).unwrap(), "THREE");
    assert_eq!(std::fs::read_to_string(&ep2).unwrap(), "ONE");
    assert_eq!(std::fs::read_to_string(&ep3).unwrap(), "TWO");

    // Phase-2 collision rolls back cleanly and leaves no .__sf_tmp_* files
    let rb = execute_batch_rename(
        &env.coord,
        &FmBatchRenameExecuteReq {
            medium: "local".into(),
            drive_id: String::new(),
            items: vec![FmBatchRenamePreviewRow {
                id: ep1.to_string_lossy().to_string(),
                old_name: "ep1.mkv".into(),
                new_name: "ep2.mkv".into(),
                changed: true,
                conflict: None,
            }],
        },
    )
    .await
    .unwrap();
    assert_eq!(rb.succeeded, 0);
    assert_eq!(rb.failed, 1);
    assert_eq!(std::fs::read_to_string(&ep1).unwrap(), "THREE");
    assert_eq!(std::fs::read_to_string(&ep2).unwrap(), "ONE");
    let tmps: Vec<String> = std::fs::read_dir(&env.allowed_root)
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().to_string())
        .filter(|n| n.starts_with(".__sf_tmp_"))
        .collect();
    assert!(tmps.is_empty(), "leftover temp files found: {tmps:?}");
}

// ============================================================================
// 4. Metadata Rule Evaluation & Local Metadata Transfer Behavior
// ============================================================================

#[test]
fn metadata_extension_keyword_and_bdmv_rule_evaluation() {
    // Mixed delimiters (;, ,, space, full-width ；) and case/dot normalization
    let exts = parse_ext_set("NFO； .JPG, .ass  SRT ;");
    assert!(exts.contains(".nfo"));
    assert!(exts.contains(".jpg"));
    assert!(exts.contains(".ass"));
    assert!(exts.contains(".srt"));
    assert_eq!(exts.len(), 4);

    // Exclude keyword patterns
    let kws = parse_keywords("sample；预告; NCOP ; ");
    assert!(is_excluded_by_keywords("Show/Season 1/Sample_01.mkv", &kws));
    assert!(is_excluded_by_keywords("Movies/预告片.mkv", &kws));
    assert!(is_excluded_by_keywords("Anime/ncop01.mkv", &kws));
    assert!(!is_excluded_by_keywords("Show/Season 1/S01E01.mkv", &kws));
    assert!(!is_excluded_by_keywords("Show/Sample.mkv", &[]));

    // Blu-ray BDMV / DVD VIDEO_TS fragment detection
    assert!(is_bdmv_or_dvd_fragment("Movie/BDMV/STREAM/00001.m2ts"));
    assert!(is_bdmv_or_dvd_fragment(r"Movie\BDMV\PLAYLIST\00000.mpls"));
    assert!(is_bdmv_or_dvd_fragment("BDMV/STREAM/00002.m2ts"));
    assert!(is_bdmv_or_dvd_fragment("DVD/VIDEO_TS/VTS_01_1.VOB"));
    assert!(!is_bdmv_or_dvd_fragment("Movie/Movie (2024).mkv"));

    // Strict stem pairing, tech cache detection, and multi-version shared prefix extraction
    assert!(is_paired_to_stem("Show S01E01.nfo", "Show S01E01"));
    assert!(is_paired_to_stem("Show S01E01.zh.ass", "Show S01E01"));
    assert!(is_paired_to_stem("Show S01E01-thumb.jpg", "Show S01E01"));
    assert!(is_paired_to_stem("Show S01E01-320-10.bif", "Show S01E01"));
    assert!(!is_paired_to_stem("Show S01E01.strm", "Show S01E01"));
    assert!(!is_paired_to_stem("Show S01E010.nfo", "Show S01E01"));

    assert!(is_stream_tech_cache("Show S01E01-mediainfo.json"));
    assert!(is_stream_tech_cache("Show S01E01.bif"));
    assert!(is_stream_tech_cache("Show S01E01.trickplay"));
    assert!(!is_stream_tech_cache("Show S01E01.nfo"));

    assert_eq!(
        extract_shared_episode_or_base_prefix("Show - S01E01 - 2160p.WEB-DL").as_deref(),
        Some("Show - S01E01")
    );
    assert_eq!(
        extract_shared_episode_or_base_prefix("Inception (2010) - 4K Remux").as_deref(),
        Some("Inception (2010)")
    );
}

#[test]
fn metadata_alive_truth_table_exhaustive_policies() {
    let mut task = sample_sync_task();
    let eval = |task: &SyncTask,
                cloud_exists,
                local_exists,
                same_content,
                cloud_mtime,
                local_mtime,
                cloud_explicitly_deleted_event,
                allowed_for_upload| {
        evaluate_alive_metadata(
            task,
            AliveMetaInput {
                cloud_exists,
                local_exists,
                same_content,
                cloud_mtime,
                local_mtime,
                cloud_explicitly_deleted_event,
                allowed_for_upload,
            },
        )
    };

    // State 1: Cloud=No, Local=No -> NoOp
    assert_eq!(
        eval(&task, false, false, false, 0, 0, false, true),
        AliveMetaDecision::NoOp
    );

    // State 2: Cloud=Yes, Local=No -> depends on download_missing_meta
    task.download_missing_meta = true;
    assert_eq!(
        eval(&task, true, false, false, 100, 0, false, true),
        AliveMetaDecision::DownloadFromCloud
    );
    task.download_missing_meta = false;
    assert_eq!(
        eval(&task, true, false, false, 100, 0, false, true),
        AliveMetaDecision::NoOp
    );

    // State 3: Cloud=Yes, Local=Yes, same_content=true -> always NoOp
    task.conflict_policy = MetaConflictPolicy::CloudOverwrite;
    assert_eq!(
        eval(&task, true, true, true, 200, 100, false, true),
        AliveMetaDecision::NoOp
    );

    // State 4: Cloud=Yes, Local=Yes, different content -> Conflict Policies
    task.conflict_policy = MetaConflictPolicy::CloudOverwrite;
    assert_eq!(
        eval(&task, true, true, false, 100, 200, false, true),
        AliveMetaDecision::OverwriteLocalFromCloud
    );

    task.conflict_policy = MetaConflictPolicy::KeepLocal;
    assert_eq!(
        eval(&task, true, true, false, 200, 100, false, true),
        AliveMetaDecision::NoOp
    );

    task.conflict_policy = MetaConflictPolicy::LocalUpload;
    assert_eq!(
        eval(&task, true, true, false, 200, 100, false, true),
        AliveMetaDecision::UploadOverwriteToCloud
    );
    assert_eq!(
        eval(&task, true, true, false, 200, 100, false, false),
        AliveMetaDecision::NoOp
    );

    task.conflict_policy = MetaConflictPolicy::NewerWins;
    assert_eq!(
        eval(&task, true, true, false, 100, 200, false, true),
        AliveMetaDecision::UploadOverwriteToCloud
    );
    assert_eq!(
        eval(&task, true, true, false, 100, 200, false, false),
        AliveMetaDecision::NoOp
    );
    assert_eq!(
        eval(&task, true, true, false, 200, 100, false, true),
        AliveMetaDecision::OverwriteLocalFromCloud
    );
    assert_eq!(
        eval(&task, true, true, false, 150, 150, false, true),
        AliveMetaDecision::NoOp
    );

    // State 5: Cloud=No, Local=Yes -> Local-Only Policies
    task.local_only_policy = MetaLocalOnlyPolicy::DeleteLocal;
    assert_eq!(
        eval(&task, false, true, false, 0, 100, false, true),
        AliveMetaDecision::DeleteLocal
    );

    task.local_only_policy = MetaLocalOnlyPolicy::KeepLocal;
    assert_eq!(
        eval(&task, false, true, false, 0, 100, true, true),
        AliveMetaDecision::NoOp
    );

    task.local_only_policy = MetaLocalOnlyPolicy::KeepUnlessCloudDeleted;
    assert_eq!(
        eval(&task, false, true, false, 0, 100, false, true),
        AliveMetaDecision::NoOp
    );
    assert_eq!(
        eval(&task, false, true, false, 0, 100, true, true),
        AliveMetaDecision::DeleteLocal
    );

    task.local_only_policy = MetaLocalOnlyPolicy::UploadToCloud;
    assert_eq!(
        eval(&task, false, true, false, 0, 100, true, true),
        AliveMetaDecision::DeleteLocal
    );
    assert_eq!(
        eval(&task, false, true, false, 0, 100, false, true),
        AliveMetaDecision::UploadNewToCloud
    );
    assert_eq!(
        eval(&task, false, true, false, 0, 100, false, false),
        AliveMetaDecision::NoOp
    );
}

#[tokio::test]
async fn metadata_transfer_pipeline_local_mount_copy_dedup_resolver_and_cancellation() {
    let tmp = TempDir::new().unwrap();
    let db = Database::open(&tmp.path().join("meta_transfer.db")).unwrap();
    let hub = GoogleDriveHub::new("", 20.0).unwrap();
    let pipeline = MetadataTransferPipeline::new(hub, db);

    let mount_root = tmp.path().join("mount");
    let dst_root = tmp.path().join("dst");
    std::fs::create_dir_all(mount_root.join("ShowA/Season 1")).unwrap();
    std::fs::write(mount_root.join("ShowA/Season 1/ep1.nfo"), b"<ep>new</ep>").unwrap();
    std::fs::write(mount_root.join("ShowA/poster.jpg"), b"JPEG_BYTES").unwrap();
    std::fs::write(mount_root.join("ShowA/blocked.nfo"), b"<blocked/>").unwrap();
    std::fs::write(tmp.path().join("outside_secret.nfo"), b"SECRET").unwrap();

    // Pre-existing destination file to test overwrite event action (`update_meta`)
    let dst_ep1 = dst_root.join("ShowA/Season 1/ep1.nfo");
    std::fs::create_dir_all(dst_ep1.parent().unwrap()).unwrap();
    std::fs::write(&dst_ep1, b"<ep>old</ep>").unwrap();

    let dst_poster = dst_root.join("ShowA/poster.jpg");
    let dst_blocked = dst_root.join("ShowA/blocked.nfo");
    let dst_traversal = dst_root.join("ShowA/escape.nfo");

    let mk_item = |id: &str, rel: &str, dst: &Path, is_overwrite: bool| MetaDownloadItem {
        node: sample_cloud_node(id, rel, 12),
        full_cp: format!("/Drive/{rel}"),
        rel_path: rel.to_string(),
        dst: dst.to_path_buf(),
        dst_display: dst.to_string_lossy().to_string(),
        local_mount_root: mount_root.to_string_lossy().to_string(),
        use_local_mount: true,
        is_overwrite,
    };

    let items = vec![
        mk_item("n1", "ShowA/Season 1/ep1.nfo", &dst_ep1, true),
        // Duplicate dst must be deduplicated
        mk_item("n1_dup", "ShowA/Season 1/ep1.nfo", &dst_ep1, true),
        mk_item("n2", "ShowA/poster.jpg", &dst_poster, false),
        // Denied by local_mount_resolver
        mk_item("n3", "ShowA/blocked.nfo", &dst_blocked, false),
        // Rejected by join_rel_path traversal check
        mk_item("n4", "../outside_secret.nfo", &dst_traversal, false),
    ];

    let read_pool = MetaReadPool {
        accounts: Arc::new(Vec::new()),
        pool_key: "pool_local".into(),
        strategy: PoolScheduleStrategy::RoundRobin,
        cooldown_base_secs: 5,
    };

    let progress_log: Arc<Mutex<Vec<(usize, usize)>>> = Arc::new(Mutex::new(Vec::new()));
    let progress_cb = Arc::clone(&progress_log);

    let outcome = pipeline
        .download_batch(
            items,
            &read_pool,
            MetaDownloadOptions {
                drive_id: "drv-meta".into(),
                concurrency: 2,
                control: None,
                stream_to_path: false,
                local_mount_resolver: Some(Arc::new(|p: &Path| {
                    if p.file_name().and_then(|n| n.to_str()) == Some("blocked.nfo") {
                        anyhow::bail!("resolver blocked file");
                    }
                    Ok(p.to_path_buf())
                })),
                on_rate_limit_backoff: None,
                on_progress: Some(Arc::new(move |done, total, _cap| {
                    progress_cb.lock().push((done, total));
                })),
            },
        )
        .await;

    assert!(!outcome.was_cancelled);
    assert_eq!(outcome.downloaded, 2);
    assert_eq!(outcome.errors.len(), 2);
    assert_eq!(outcome.events.len(), 5);
    assert_eq!(
        outcome.events[0].as_ref().map(|e| e.action.as_str()),
        Some("update_meta")
    );
    assert!(outcome.events[1].is_none(), "duplicate dst must be skipped");
    assert_eq!(
        outcome.events[2].as_ref().map(|e| e.action.as_str()),
        Some("create")
    );
    assert!(outcome.events[3].is_none());
    assert!(outcome.events[4].is_none());

    assert_eq!(std::fs::read_to_string(&dst_ep1).unwrap(), "<ep>new</ep>");
    assert_eq!(std::fs::read(&dst_poster).unwrap(), b"JPEG_BYTES");
    assert!(!dst_blocked.exists());
    assert!(!dst_traversal.exists());

    // Progress total reflects 4 unique destinations (5 inputs minus 1 duplicate)
    let recorded = progress_log.lock().clone();
    assert_eq!(recorded.len(), 4);
    assert!(recorded.iter().all(|&(_, total)| total == 4));

    // No atomic temp files left behind
    let leftover_tmp: Vec<String> = std::fs::read_dir(dst_root.join("ShowA/Season 1"))
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().to_string())
        .filter(|n| n.starts_with(".strmflow_meta_"))
        .collect();
    assert!(leftover_tmp.is_empty());

    // Empty batch returns cleanly
    let empty_outcome = pipeline
        .download_batch(
            Vec::new(),
            &read_pool,
            MetaDownloadOptions {
                drive_id: "drv-meta".into(),
                concurrency: 2,
                control: None,
                stream_to_path: false,
                local_mount_resolver: None,
                on_rate_limit_backoff: None,
                on_progress: None,
            },
        )
        .await;
    assert!(!empty_outcome.was_cancelled);
    assert_eq!(empty_outcome.downloaded, 0);
    assert!(empty_outcome.errors.is_empty());

    // Cancelled JobControl prevents writing destination
    let ctrl = Arc::new(JobControl::new());
    ctrl.cancel();
    let dst_cancel = dst_root.join("ShowA/cancelled.jpg");
    let cancel_outcome = pipeline
        .download_batch(
            vec![mk_item("nc", "ShowA/poster.jpg", &dst_cancel, false)],
            &read_pool,
            MetaDownloadOptions {
                drive_id: "drv-meta".into(),
                concurrency: 2,
                control: Some(ctrl),
                stream_to_path: false,
                local_mount_resolver: None,
                on_rate_limit_backoff: None,
                on_progress: None,
            },
        )
        .await;
    assert!(cancel_outcome.was_cancelled);
    assert_eq!(cancel_outcome.downloaded, 0);
    assert!(!dst_cancel.exists());
}

#[tokio::test]
async fn metadata_orphan_gc_and_smart_folder_delete_policies() {
    let tmp = TempDir::new().unwrap();
    let root = tmp.path();

    // compute_file_md5 & async wrapper parity
    let sample = root.join("hash_me.nfo");
    std::fs::write(&sample, b"<movie>strmflow</movie>").unwrap();
    let sync_hash = compute_file_md5(&sample).unwrap();
    let async_hash = compute_file_md5_async(sample).await.unwrap();
    assert_eq!(sync_hash, async_hash);

    // Multi-version episode GC with dry_run, subtitle protection, and auxiliary trailers/ dir
    let show = root.join("ShowGC");
    let s1 = show.join("Season 1");
    let trailers = show.join("trailers");
    std::fs::create_dir_all(&s1).unwrap();
    std::fs::create_dir_all(&trailers).unwrap();

    std::fs::write(show.join("tvshow.nfo"), b"<tvshow/>").unwrap();
    std::fs::write(show.join("season01-poster.jpg"), b"s1p").unwrap();
    std::fs::write(s1.join("season.nfo"), b"<season/>").unwrap();
    std::fs::write(trailers.join("pv.strm"), b"https://example.com/pv").unwrap();

    let v1080 = s1.join("ShowGC - S01E01 - 1080p.strm");
    let v2160 = s1.join("ShowGC - S01E01 - 2160p.strm");
    std::fs::write(&v1080, b"u1").unwrap();
    std::fs::write(&v2160, b"u2").unwrap();
    std::fs::write(s1.join("ShowGC - S01E01 - 1080p.nfo"), b"n1").unwrap();
    std::fs::write(s1.join("ShowGC - S01E01 - 1080p.zh.ass"), b"sub1").unwrap();
    std::fs::write(s1.join("ShowGC - S01E01 - 2160p.nfo"), b"n2").unwrap();
    std::fs::write(s1.join("ShowGC - S01E01-thumb.jpg"), b"shared").unwrap();

    assert!(has_surviving_main_strm(&show));

    // Dry-run does not delete anything
    let dry = gc_after_strm_deleted(root, &v1080, true, true, true).unwrap();
    assert!(dry
        .iter()
        .any(|p| p.ends_with("ShowGC - S01E01 - 1080p.nfo")));
    assert!(!dry
        .iter()
        .any(|p| p.ends_with("ShowGC - S01E01 - 1080p.zh.ass")));
    assert!(s1.join("ShowGC - S01E01 - 1080p.nfo").exists());

    // Batch async GC deletes both versions, preserves protected subtitle, cleans season/show metadata
    std::fs::remove_file(&v1080).unwrap();
    std::fs::remove_file(&v2160).unwrap();
    let removed = gc_after_strms_deleted_batch_async(
        root.to_path_buf(),
        vec![v1080, v2160],
        true,
        true,
        false,
    )
    .await
    .unwrap();
    assert!(!removed.is_empty());
    assert!(!s1.join("ShowGC - S01E01 - 1080p.nfo").exists());
    assert!(!s1.join("ShowGC - S01E01 - 2160p.nfo").exists());
    assert!(!s1.join("ShowGC - S01E01-thumb.jpg").exists());
    assert!(!s1.join("season.nfo").exists());
    assert!(!show.join("season01-poster.jpg").exists());
    assert!(!show.join("tvshow.nfo").exists());
    assert!(s1.join("ShowGC - S01E01 - 1080p.zh.ass").exists());
    // trailers/pv.strm is ignored as auxiliary
    assert!(!has_surviving_main_strm(&show));

    // smart_delete_local_folder_subtree_async: fastpath vs selective sweep
    let managed_exts: HashSet<String> = [".nfo", ".jpg", ".ass"]
        .into_iter()
        .map(String::from)
        .collect();

    let fast_dir = root.join("FastShow");
    std::fs::create_dir_all(&fast_dir).unwrap();
    std::fs::write(fast_dir.join("ep1.strm"), b"u").unwrap();
    std::fs::write(fast_dir.join("ep1.nfo"), b"n").unwrap();
    let fast_res = smart_delete_local_folder_subtree_async(
        root.to_path_buf(),
        fast_dir.clone(),
        managed_exts.clone(),
        false,
        true,
        false,
    )
    .await
    .unwrap();
    assert!(fast_res.used_direct_fastpath);
    assert_eq!(fast_res.deleted_strm_count, 1);
    assert!(!fast_dir.exists());

    let mixed_dir = root.join("MixedShow");
    std::fs::create_dir_all(&mixed_dir).unwrap();
    std::fs::write(mixed_dir.join("ep1.strm"), b"u").unwrap();
    std::fs::write(mixed_dir.join("ep1.nfo"), b"n").unwrap();
    std::fs::write(mixed_dir.join("local_only.mkv"), b"keep-me").unwrap();
    let mixed_res = smart_delete_local_folder_subtree_async(
        root.to_path_buf(),
        mixed_dir.clone(),
        managed_exts,
        false,
        true,
        false,
    )
    .await
    .unwrap();
    assert!(!mixed_res.used_direct_fastpath);
    assert_eq!(mixed_res.spared_unmanaged_count, 1);
    assert!(!mixed_dir.join("ep1.strm").exists());
    assert!(!mixed_dir.join("ep1.nfo").exists());
    assert!(mixed_dir.join("local_only.mkv").exists());
}
