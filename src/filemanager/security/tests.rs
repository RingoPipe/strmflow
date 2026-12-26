use super::super::*;
use super::*;
use crate::db::Database;
use crate::models::*;
use crate::path_confinement::{
    is_ancestor_of_data_dir_path, is_in_data_dir_lexical, join_rel_path, overlaps_data_dir_path,
    resolve_operator_allowed_local_bases_for_policy,
};

#[test]
fn test_protected_system_path_guard() {
    assert!(is_protected_system_path(Path::new("/")));
    assert!(is_protected_system_path(Path::new("/etc")));
    assert!(is_protected_system_path(Path::new("/etc/passwd")));
    assert!(is_protected_system_path(Path::new("/var/log/syslog")));
    assert!(is_protected_system_path(Path::new("/Media/../etc/passwd")));
    assert!(is_protected_system_path(Path::new("C:\\")));
    assert!(is_protected_system_path(Path::new(r"\\?\C:\")));
    assert!(is_protected_system_path(Path::new("//?/C:/")));
    assert!(is_protected_system_path(Path::new(r"\\?\D:")));
    assert!(!is_protected_system_path(Path::new("/Media/strm")));
    assert!(!is_protected_system_path(Path::new(r"\\?\C:\Media\strm")));

    // Cross-platform Windows system directories, UNC roots, and drive-relative paths
    for blocked in [
        r"C:\Windows",
        r"C:\Windows\System32",
        r"c:/windows/win.ini",
        r"\\?\C:\Windows\System32",
        r"\\.\C:\Windows\System32",
        "//./C:/Windows/System32",
        r"C:\Windows.\System32",
        r"C:\Windows \System32",
        r"C:\Program Files . \App",
        r"D:\Program Files",
        r"D:\Program Files\App",
        r"C:\Program Files (x86)\Legacy",
        r"C:\ProgramData\StrmFlow",
        r"E:\System Volume Information",
        r"F:\$Recycle.Bin\S-1-5-21",
        r"C:\Media\..\Windows\System32",
        r"\\server",
        r"\\server\share",
        r"\\server\share\",
        r"\\?\UNC\server\share",
        r"\\.\UNC\server\share",
        "//./UNC/server/share",
        "//nas/media",
        r"\\nas\media\strm\..",
        "C:foo",
        r"C:Media\strm",
        "d:relative",
    ] {
        assert!(
            is_protected_system_path(Path::new(blocked)),
            "is_protected_system_path must block '{}'",
            blocked
        );
        assert!(
            is_protected_system_path_lexical(Path::new(blocked)),
            "is_protected_system_path_lexical must block '{}'",
            blocked
        );
    }

    // Normal Windows media subdirectories remain allowed
    for allowed in [
        r"C:\Media\strm",
        r"D:\WindowsMedia\movies",
        r"\\?\C:\Media\strm\Anime",
        r"\\.\C:\Media\strm\Anime",
    ] {
        assert!(
            !is_protected_system_path(Path::new(allowed)),
            "is_protected_system_path must allow '{}'",
            allowed
        );
        assert!(
            !is_protected_system_path_lexical(Path::new(allowed)),
            "is_protected_system_path_lexical must allow '{}'",
            allowed
        );
    }

    // Test fake UNC allowed paths lexically so Windows CI does not trigger live SMB/DNS lookups
    for allowed_unc in [
        r"\\nas\media\strm\movies",
        r"\\?\UNC\nas\media\strm\movies",
        r"\\.\UNC\nas\media\strm\movies",
        "//nas/media/strm/movies",
    ] {
        assert!(
            !is_protected_system_path_lexical(Path::new(allowed_unc)),
            "is_protected_system_path_lexical must allow '{}'",
            allowed_unc
        );
        #[cfg(not(windows))]
        assert!(
            !is_protected_system_path(Path::new(allowed_unc)),
            "is_protected_system_path must allow '{}'",
            allowed_unc
        );
    }

    // Windows verbatim and Win32 device prefix stripping & breadcrumbs normalization
    assert_eq!(
        strip_windows_verbatim_prefix_str(r"\\?\C:\Media\strm"),
        r"C:\Media\strm"
    );
    assert_eq!(
        strip_windows_verbatim_prefix_str(r"\\.\C:\Media\strm"),
        r"C:\Media\strm"
    );
    assert_eq!(
        strip_windows_verbatim_prefix_str(r"\\?\UNC\nas\media\strm"),
        r"\\nas\media\strm"
    );
    assert_eq!(
        strip_windows_verbatim_prefix_str(r"\\.\UNC\nas\media\strm"),
        r"\\nas\media\strm"
    );
    assert_eq!(
        strip_windows_verbatim_prefix_str("//?/C:/Media/strm"),
        "C:/Media/strm"
    );
    assert_eq!(
        strip_windows_verbatim_prefix_str("//./C:/Media/strm"),
        "C:/Media/strm"
    );
    let crumbs = super::super::browse::build_local_breadcrumbs(Path::new(r"\\?\C:\Media\strm"));
    let crumb_paths: Vec<&str> = crumbs.iter().map(|c| c.path.as_str()).collect();
    assert_eq!(crumb_paths, vec!["C:/", "C:/Media", "C:/Media/strm"]);

    let unc_crumbs =
        super::super::browse::build_local_breadcrumbs(Path::new(r"\\server\share\Movies\Anime"));
    let unc_paths: Vec<&str> = unc_crumbs.iter().map(|c| c.path.as_str()).collect();
    let unc_names: Vec<&str> = unc_crumbs.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(
        unc_paths,
        vec![
            "//server/share",
            "//server/share/Movies",
            "//server/share/Movies/Anime"
        ]
    );
    assert_eq!(unc_names, vec!["//server/share", "Movies", "Anime"]);

    let verbatim_unc =
        super::super::browse::build_local_breadcrumbs(Path::new(r"\\?\UNC\server\share"));
    let verbatim_unc_paths: Vec<&str> = verbatim_unc.iter().map(|c| c.path.as_str()).collect();
    assert_eq!(verbatim_unc_paths, vec!["//server/share"]);
}

#[test]
fn test_is_in_data_dir_path_normalizes_dot_and_parent_segments() {
    let tmp = tempfile::tempdir().unwrap();
    let data_dir = tmp.path().join("data");
    std::fs::create_dir_all(&data_dir).unwrap();

    let unnorm_data_dir = tmp.path().join("foo").join("..").join("data").join(".");
    let unnorm_inside = tmp
        .path()
        .join("allowed")
        .join("..")
        .join("data")
        .join(".")
        .join("strmflow.db");
    let unnorm_exact = tmp.path().join("allowed").join("..").join("data");
    let outside = tmp.path().join("data_other").join("file.txt");

    assert!(is_in_data_dir_path(Some(&data_dir), &unnorm_inside));
    assert!(is_in_data_dir_path(Some(&data_dir), &unnorm_exact));
    assert!(is_in_data_dir_path(Some(&unnorm_data_dir), &unnorm_inside));
    assert!(!is_in_data_dir_path(Some(&data_dir), &outside));
}

#[tokio::test]
async fn test_local_confinement_helpers_symlink_escapes_and_strm_preview() {
    let tmp = tempfile::tempdir().unwrap();
    let data_dir = tmp.path().join("data");
    let allowed_root = tmp.path().join("allowed");
    let outside_dir = tmp.path().join("outside");
    std::fs::create_dir_all(&data_dir).unwrap();
    std::fs::create_dir_all(allowed_root.join("sub")).unwrap();
    std::fs::create_dir_all(&outside_dir).unwrap();

    let outside_secret = outside_dir.join("secret.txt");
    std::fs::write(&outside_secret, "TOP_SECRET").unwrap();
    let allowed_file = allowed_root.join("sub").join("movie.mkv");
    std::fs::write(&allowed_file, "fake-video").unwrap();
    let strm_outside = allowed_root.join("probe_outside.strm");
    std::fs::write(&strm_outside, outside_secret.to_string_lossy().as_bytes()).unwrap();
    let strm_inside = allowed_root.join("probe_inside.strm");
    std::fs::write(&strm_inside, allowed_file.to_string_lossy().as_bytes()).unwrap();

    let db_path = data_dir.join("strmflow.db");
    let db = Database::open(&db_path).unwrap();
    let mut cfg = db.load_config().unwrap();
    cfg.file_manager_roots.push(FileManagerRoot {
        id: "r1".into(),
        name: "Allowed".into(),
        path: allowed_root.to_string_lossy().to_string(),
    });
    // Attempting to smuggle data_dir or /etc into config must still be filtered out
    cfg.file_manager_roots.push(FileManagerRoot {
        id: "r-bad-data".into(),
        name: "Data".into(),
        path: data_dir.to_string_lossy().to_string(),
    });
    cfg.file_manager_roots.push(FileManagerRoot {
        id: "r-bad-sys".into(),
        name: "Etc".into(),
        path: "/etc".into(),
    });
    db.save_config(&cfg).await.unwrap();

    let gdrive = crate::gdrive::GoogleDriveHub::new("", 4.0).unwrap();
    let dispatcher = crate::integrations::IntegrationDispatcher::new().unwrap();
    let coord = SyncCoordinator::new(db, gdrive, dispatcher);

    let roots = collect_allowed_local_roots(&coord).await.unwrap();
    let canon_allowed = canonicalize_clean(&allowed_root).unwrap();
    let canon_data = canonicalize_clean(&data_dir).unwrap();
    assert!(roots.contains(&canon_allowed));
    assert!(!roots.contains(&canon_data));
    assert!(!roots.iter().any(|r| is_protected_system_path(r)));

    // Valid existing and non-existent target paths succeed
    assert!(
        resolve_allowed_existing_path(&coord, &allowed_file.to_string_lossy())
            .await
            .is_ok()
    );
    assert!(resolve_allowed_target_path(
        &coord,
        &allowed_root.join("new_dir/a.txt").to_string_lossy()
    )
    .await
    .is_ok());

    // Outside path, data_dir, and `..` traversal are rejected
    assert!(
        resolve_allowed_existing_path(&coord, &outside_secret.to_string_lossy())
            .await
            .is_err()
    );
    assert!(
        resolve_allowed_existing_path(&coord, &db_path.to_string_lossy())
            .await
            .is_err()
    );
    let traversal = format!("{}/../outside/secret.txt", allowed_root.display());
    assert!(resolve_allowed_existing_path(&coord, &traversal)
        .await
        .is_err());
    let non_exist_traversal = format!(
        "{}/nonexistent/../../outside/new.txt",
        allowed_root.display()
    );
    assert!(resolve_allowed_target_path(&coord, &non_exist_traversal)
        .await
        .is_err());

    // `.strm` preview must NOT probe files outside allowed roots
    let prev_out = preview_file(
        &coord,
        &FmPreviewQuery {
            medium: "local".into(),
            drive_id: String::new(),
            item_id: strm_outside.to_string_lossy().to_string(),
        },
    )
    .await
    .unwrap();
    assert_eq!(prev_out.strm_target_exists, None);

    // `.strm` preview DOES check existence for targets inside allowed roots
    let prev_in = preview_file(
        &coord,
        &FmPreviewQuery {
            medium: "local".into(),
            drive_id: String::new(),
            item_id: strm_inside.to_string_lossy().to_string(),
        },
    )
    .await
    .unwrap();
    assert_eq!(prev_in.strm_target_exists, Some(true));

    #[cfg(unix)]
    {
        use std::os::unix::fs::symlink;
        let evil_file_link = allowed_root.join("evil_secret.txt");
        symlink(&outside_secret, &evil_file_link).unwrap();
        let evil_dir_link = allowed_root.join("sub").join("evil_dir");
        symlink(&outside_dir, &evil_dir_link).unwrap();
        let dangling_link = allowed_root.join("dangling.txt");
        symlink(outside_dir.join("will_be_created.txt"), &dangling_link).unwrap();

        // Direct symlink escapes and dangling symlinks rejected
        assert!(
            resolve_allowed_existing_path(&coord, &evil_file_link.to_string_lossy())
                .await
                .is_err()
        );
        assert!(
            resolve_allowed_target_path(&coord, &dangling_link.to_string_lossy())
                .await
                .is_err()
        );

        // search_files skips escaping symlinks
        let search = search_files(
            &coord,
            &FmSearchQuery {
                medium: "local".into(),
                drive_id: String::new(),
                root_path: allowed_root.to_string_lossy().to_string(),
                q: "secret".into(),
                kind: "all".into(),
                limit: 50,
            },
        )
        .await
        .unwrap();
        assert!(search.entries.is_empty());

        // copy_local_recursive rejects directory containing escaping symlink
        let copy_dst = allowed_root.join("copy_dst");
        std::fs::create_dir_all(&copy_dst).unwrap();
        let copy_res = transfer_items(
            &coord,
            &FmTransferReq {
                src_medium: "local".into(),
                src_drive_id: String::new(),
                item_ids: vec![allowed_root.join("sub").to_string_lossy().to_string()],
                dst_medium: "local".into(),
                dst_drive_id: String::new(),
                dst_folder_id: String::new(),
                dst_path: copy_dst.to_string_lossy().to_string(),
                delete_source: false,
            },
            false,
        )
        .await;
        assert!(copy_res.is_err());

        // delete_items rejects deleting escaping symlink or directory containing escaping symlink
        let del_link = delete_items(
            &coord,
            &FmDeleteReq {
                medium: "local".into(),
                drive_id: String::new(),
                item_ids: vec![evil_file_link.to_string_lossy().to_string()],
            },
        )
        .await;
        assert!(del_link.is_err());
        assert!(outside_secret.exists());

        let del_dir = delete_items(
            &coord,
            &FmDeleteReq {
                medium: "local".into(),
                drive_id: String::new(),
                item_ids: vec![allowed_root.join("sub").to_string_lossy().to_string()],
            },
        )
        .await;
        assert!(del_dir.is_err());
        assert!(outside_secret.exists());

        // organize_local_dir refuses to follow or delete escaping symlinks
        let org_res = organize_local_dir(
            &coord,
            &FmLocalOrganizeReq {
                root_path: allowed_root.to_string_lossy().to_string(),
                dry_run: false,
                clean_empty_dirs: true,
                clean_orphan_metas: true,
                clean_zero_files: true,
            },
        )
        .await
        .unwrap();
        assert!(!org_res.errors.is_empty());
        assert!(outside_secret.exists());
    }
}

#[tokio::test]
async fn test_operator_allowlist_and_nonexistent_configured_roots() {
    let tmp = tempfile::tempdir().unwrap();
    let data_dir = tmp.path().join("data");
    let allow_base = tmp.path().join("allowed_base");
    let outside_dir = tmp.path().join("outside");
    std::fs::create_dir_all(&data_dir).unwrap();
    std::fs::create_dir_all(&allow_base).unwrap();
    std::fs::create_dir_all(&outside_dir).unwrap();

    // Configured task STRM output directory does not yet exist on disk
    let new_task_strm = allow_base.join("strm_not_created_yet").join("Anime");
    let new_default_strm = allow_base.join("default_not_created_yet");

    let db = Database::open(&data_dir.join("strmflow.db")).unwrap();
    let mut cfg = db.load_config().unwrap();
    cfg.file_manager_roots.push(FileManagerRoot {
        id: "r-outside".into(),
        name: "SmuggledOutside".into(),
        path: outside_dir.to_string_lossy().to_string(),
    });
    cfg.strm_defaults.default_strm_output_root = new_default_strm.to_string_lossy().to_string();
    db.save_config(&cfg).await.unwrap();

    let task = SyncTask {
        id: "task-initial".into(),
        name: "InitialSync".into(),
        enabled: true,
        drive_id: "drv-1".into(),
        cloud_monitor_path: "/Movies".into(),
        cloud_monitor_folder_id: "drv-1".into(),
        local_mount_root: outside_dir.to_string_lossy().to_string(),
        strm_output_dir: new_task_strm.to_string_lossy().to_string(),
        folder_mappings: vec![],
        mount_check_group_id: String::new(),
        realtime_webhook_enabled: false,
        poll_interval_seconds: 0,
        full_sync_interval_hours: 0,
        num_threads: 0,
        meta_download_cap: 0,
        meta_upload_streams: 0,
        meta_upload_cap: 0,
        strm_mode: StrmMode::Cloud,
        cloud_link_type: CloudLinkType::Custom,
        cloud_base_url: "https://example.com".into(),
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
        protect_subtitles_on_delete: false,
        clean_empty_folders: true,
        direct_folder_delete_fastpath: true,
        circuit_breaker_enabled: true,
        max_delete_count: 200,
        max_delete_ratio: 0.15,
        last_run_at: None,
        last_status: String::new(),
    };
    db.upsert_task(&task).await.unwrap();

    let gdrive = crate::gdrive::GoogleDriveHub::new("", 4.0).unwrap();
    let dispatcher = crate::integrations::IntegrationDispatcher::new().unwrap();
    let coord = SyncCoordinator::new(db, gdrive, dispatcher)
        .with_allowed_local_roots(vec![allow_base.clone()]);

    let roots = collect_allowed_local_roots(&coord).await.unwrap();
    let canon_outside = canonicalize_clean(&outside_dir).unwrap();
    let canon_base = canonicalize_clean(&allow_base).unwrap();
    let expected_task_strm = canon_base.join("strm_not_created_yet").join("Anime");
    let expected_default_strm = canon_base.join("default_not_created_yet");

    // Smuggled outside roots (from file_manager_roots and task.local_mount_root) MUST be excluded
    assert!(!roots.contains(&canon_outside));
    // Non-existent configured strm_output_dir and default_strm_output_root under allow_base MUST be preserved
    assert!(roots.contains(&expected_task_strm));
    assert!(roots.contains(&expected_default_strm));

    // Target resolution for initial sync / compare-strm inside non-existent configured root MUST succeed
    assert!(
        resolve_allowed_target_path(&coord, &new_task_strm.to_string_lossy())
            .await
            .is_ok()
    );
    assert!(resolve_allowed_target_path(
        &coord,
        &new_task_strm.join("Show/S01E01.strm").to_string_lossy()
    )
    .await
    .is_ok());
    // Sibling outside the configured non-existent root is still rejected
    assert!(resolve_allowed_target_path(
        &coord,
        &allow_base
            .join("unconfigured_other/a.strm")
            .to_string_lossy()
    )
    .await
    .is_err());
    // Outside dir is rejected
    assert!(
        resolve_allowed_existing_path(&coord, &outside_dir.to_string_lossy())
            .await
            .is_err()
    );
}

#[test]
fn test_join_rel_path_rejects_traversal_and_enforces_containment() {
    let tmp = tempfile::tempdir().unwrap();
    let base = tmp.path().join("out");
    std::fs::create_dir_all(&base).unwrap();

    for bad in [
        r"..\canary.mkv",
        "../canary.mkv",
        "..",
        ".",
        "a/../../b.mkv",
        "/etc/passwd",
        "bad\0.nfo",
    ] {
        assert!(
            join_rel_path(&base, bad).is_err(),
            "join_rel_path must reject '{}'",
            bad
        );
    }

    let ok = join_rel_path(&base, "ShowA/Season 1/E01.nfo").unwrap();
    assert_eq!(ok, base.join("ShowA").join("Season 1").join("E01.nfo"));
}

#[test]
fn test_validate_single_name_rejects_separators_traversal_and_empty() {
    assert_eq!(validate_single_name("Movie.mkv").unwrap(), "Movie.mkv");
    assert_eq!(validate_single_name("  Season 1  ").unwrap(), "Season 1");
    for bad in ["", "   ", ".", "..", "a/b", "a\\b", "../etc", "bad\0name"] {
        assert!(
            validate_single_name(bad).is_err(),
            "validate_single_name must reject '{}'",
            bad
        );
    }
}

#[test]
fn test_strip_trailing_separators_preserves_roots_and_detects_trailing_slash_symlinks() {
    assert_eq!(
        strip_trailing_separators(Path::new("/")),
        PathBuf::from("/")
    );
    assert_eq!(
        strip_trailing_separators(Path::new("///")),
        PathBuf::from("/")
    );
    assert_eq!(
        strip_trailing_separators(Path::new(r"C:\")),
        PathBuf::from(r"C:\")
    );
    assert_eq!(
        strip_trailing_separators(Path::new(r"C:\\\")),
        PathBuf::from(r"C:\")
    );
    assert_eq!(
        strip_trailing_separators(Path::new("C:/")),
        PathBuf::from("C:/")
    );
    assert_eq!(
        strip_trailing_separators(Path::new(r"\\?\C:\")),
        PathBuf::from(r"\\?\C:\")
    );
    assert_eq!(
        strip_trailing_separators(Path::new("/allowed/link_in/")),
        PathBuf::from("/allowed/link_in")
    );
    assert_eq!(
        strip_trailing_separators(Path::new("/allowed/link_in///")),
        PathBuf::from("/allowed/link_in")
    );
    assert_eq!(
        strip_trailing_separators(Path::new("/allowed/link_in/.")),
        PathBuf::from("/allowed/link_in")
    );
    assert_eq!(
        strip_trailing_separators(Path::new("./logs/")),
        PathBuf::from("./logs")
    );
    assert_eq!(
        strip_trailing_separators(Path::new(".")),
        PathBuf::from(".")
    );
    assert_eq!(strip_trailing_separators(Path::new("")), PathBuf::from(""));

    #[cfg(unix)]
    {
        let tmp = tempfile::tempdir().unwrap();
        let real_dir = tmp.path().join("real_dir");
        let link_dir = tmp.path().join("link_in");
        std::fs::create_dir_all(&real_dir).unwrap();
        std::os::unix::fs::symlink(&real_dir, &link_dir).unwrap();

        let with_slash = PathBuf::from(format!("{}/", link_dir.display()));
        let with_dot = PathBuf::from(format!("{}/.", link_dir.display()));
        assert!(is_direct_symlink(&link_dir));
        assert!(
            is_direct_symlink(&with_slash),
            "trailing slash must not bypass symlink detection on POSIX"
        );
        assert!(
            is_direct_symlink(&with_dot),
            "trailing /. must not bypass symlink detection on POSIX"
        );
        assert!(!is_direct_symlink(&real_dir));
    }
}

#[test]
fn test_validate_mount_sign_file_policy_and_trailing_slash_symlinks() {
    let tmp = tempfile::tempdir().unwrap();
    let data_dir = tmp.path().join("data");
    let allowed_dir = tmp.path().join("allowed");
    let rclone_dir = tmp.path().join("rclone");
    let outside_dir = tmp.path().join("outside");
    std::fs::create_dir_all(&data_dir).unwrap();
    std::fs::create_dir_all(&allowed_dir).unwrap();
    std::fs::create_dir_all(&rclone_dir).unwrap();
    std::fs::create_dir_all(&outside_dir).unwrap();

    let data_db = data_dir.join("strmflow.db");
    let outside_secret = outside_dir.join("secret.txt");
    let outside_missing = outside_dir.join("missing.txt");
    let allowed_ok = allowed_dir.join(".mount_ok");
    let rclone_ok = rclone_dir.join(".mount_ok");
    let rclone_missing = rclone_dir.join(".mount_missing");
    std::fs::write(&data_db, b"db").unwrap();
    std::fs::write(&outside_secret, b"secret").unwrap();
    std::fs::write(&allowed_ok, b"ok").unwrap();
    std::fs::write(&rclone_ok, b"ok").unwrap();

    // Operator-restricted policy (STRMFLOW_ALLOWED_LOCAL_ROOTS = allowed_dir, rclone_dir)
    let restricted = MountSignFilePolicy {
        data_dir: Some(data_dir.clone()),
        raw_data_dir: None,
        allowed_local_roots: vec![allowed_dir.clone(), rclone_dir.clone()],
    };
    assert!(
        validate_mount_sign_file_with_policy(&restricted, &rclone_ok.to_string_lossy()).is_ok()
    );
    assert!(
        validate_mount_sign_file_with_policy(&restricted, &rclone_missing.to_string_lossy())
            .is_ok()
    );
    for bad in [
        outside_secret.to_string_lossy().to_string(),
        outside_missing.to_string_lossy().to_string(),
        data_db.to_string_lossy().to_string(),
        format!("{}/../outside/secret.txt", allowed_dir.to_string_lossy()),
    ] {
        let err = validate_mount_sign_file_with_policy(&restricted, &bad).unwrap_err();
        assert!(
            is_access_denied_error(&err.to_string()),
            "expected access denied for '{}', got: {}",
            bad,
            err
        );
    }

    // Unrestricted self-hosted policy (STRMFLOW_ALLOWED_LOCAL_ROOTS unset)
    let unrestricted = MountSignFilePolicy {
        data_dir: Some(data_dir.clone()),
        raw_data_dir: None,
        allowed_local_roots: Vec::new(),
    };
    assert!(
        validate_mount_sign_file_with_policy(&unrestricted, &outside_secret.to_string_lossy())
            .is_ok()
    );
    assert!(validate_mount_sign_file_with_policy(
        &unrestricted,
        &outside_missing.to_string_lossy()
    )
    .is_ok());
    // Missing sign_file directly under filesystem root or a non-existent top-level dir
    // (e.g. unmounted Docker `/Media/.mount_ok` or Windows `X:\.mount_ok` whose nearest
    // existing ancestor is `/` or `X:\`) must be allowed in unrestricted mode so downstream
    // mount probes report dropped-mount (HTTP 400) instead of HTTP 403, while restricted mode,
    // the root itself, and protected subtrees remain denied.
    let fs_root = tmp.path().ancestors().last().unwrap();
    let unmounted_top_level = fs_root
        .join("strmflow_nonexistent_mount_dir_test")
        .join(".mount_ok");
    let root_direct_missing = fs_root.join(".strmflow_nonexistent_mount_ok");
    for allowed_missing in [&unmounted_top_level, &root_direct_missing] {
        let s = allowed_missing.to_string_lossy();
        assert!(
            validate_mount_sign_file_with_policy(&unrestricted, &s).is_ok(),
            "unrestricted mode should allow missing sign_file under root: {}",
            s
        );
        let err = validate_mount_sign_file_with_policy(&restricted, &s).unwrap_err();
        assert!(
            is_access_denied_error(&err.to_string()),
            "restricted mode must deny '{}', got: {}",
            s,
            err
        );
    }
    let err_root = validate_mount_sign_file_with_policy(&unrestricted, &fs_root.to_string_lossy())
        .unwrap_err();
    assert!(
        is_access_denied_error(&err_root.to_string()),
        "root path '{}' itself must remain denied, got: {}",
        fs_root.display(),
        err_root
    );

    // Still blocks --data-dir and `..` traversal
    for bad in [
        data_db.to_string_lossy().to_string(),
        data_dir.join("missing.db").to_string_lossy().to_string(),
        format!("{}/../outside/secret.txt", allowed_dir.to_string_lossy()),
    ] {
        let err = validate_mount_sign_file_with_policy(&unrestricted, &bad).unwrap_err();
        assert!(
            is_access_denied_error(&err.to_string()),
            "expected access denied in unrestricted mode for '{}', got: {}",
            bad,
            err
        );
    }

    // Unix trailing-slash symlink confinement bypass regressions
    #[cfg(unix)]
    {
        let escape_link = allowed_dir.join("escape_link");
        let escape_data = allowed_dir.join("escape_data");
        let dangling = allowed_dir.join("dangling");
        std::os::unix::fs::symlink(&outside_secret, &escape_link).unwrap();
        std::os::unix::fs::symlink(&data_db, &escape_data).unwrap();
        std::os::unix::fs::symlink(&outside_missing, &dangling).unwrap();

        let canon_allowed = canonicalize_clean(&allowed_dir).unwrap();
        let allowed_roots = vec![canon_allowed];

        let trailing_cases = [
            format!("{}/", escape_link.to_string_lossy()),
            format!("{}///", escape_link.to_string_lossy()),
            format!("{}/.", escape_link.to_string_lossy()),
            format!("{}/sub", escape_link.to_string_lossy()),
            format!("{}/", escape_data.to_string_lossy()),
            format!("{}/", dangling.to_string_lossy()),
        ];

        for case in &trailing_cases {
            let err_target = resolve_allowed_target_path_with_roots_for_data_dir(
                Some(&data_dir),
                case,
                &allowed_roots,
            )
            .unwrap_err();
            assert!(
                is_access_denied_error(&err_target.to_string()),
                "resolve_allowed_target_path must deny '{}', got: {}",
                case,
                err_target
            );

            let err_sign = validate_mount_sign_file_with_policy(&restricted, case).unwrap_err();
            assert!(
                is_access_denied_error(&err_sign.to_string()),
                "validate_mount_sign_file (restricted) must deny '{}', got: {}",
                case,
                err_sign
            );
        }

        // Unrestricted mode must still deny trailing-slash symlinks to --data-dir, /etc/passwd, /etc/<missing>, and dangling symlinks
        for case in [
            "/etc/passwd".to_string(),
            "/etc/strmflow_nonexistent_mount_ok".to_string(),
            format!("{}/", escape_data.to_string_lossy()),
            format!("{}/", dangling.to_string_lossy()),
        ] {
            let err = validate_mount_sign_file_with_policy(&unrestricted, &case).unwrap_err();
            assert!(
                is_access_denied_error(&err.to_string()),
                "validate_mount_sign_file (unrestricted) must deny '{}', got: {}",
                case,
                err
            );
        }
    }
}

#[test]
fn test_scoped_root_validator_enforces_allowed_roots_and_data_dir_exclusion() {
    let tmp = tempfile::tempdir().unwrap();
    let allowed_root = tmp.path().join("allowed_media");
    let outside_root = tmp.path().join("outside_media");
    let nested_data_dir = allowed_root.join("app_data");
    std::fs::create_dir_all(&nested_data_dir).unwrap();
    std::fs::create_dir_all(&outside_root).unwrap();

    let canon_allowed = canonicalize_clean(&allowed_root).unwrap();
    let canon_data = canonicalize_clean(&nested_data_dir).unwrap();

    // Root outside allowed_roots must be denied at creation.
    let err_outside = crate::strm::ScopedRootValidator::with_guards(
        &outside_root,
        Some(vec![canon_allowed.clone()]),
        Some(canon_data.clone()),
    )
    .unwrap_err();
    assert!(is_access_denied_error(&err_outside.to_string()));

    // Root inside data_dir must be denied at creation even when data_dir is nested under allowed_root.
    let err_data_root = crate::strm::ScopedRootValidator::with_guards(
        &nested_data_dir,
        Some(vec![canon_allowed.clone()]),
        Some(canon_data.clone()),
    )
    .unwrap_err();
    assert!(is_access_denied_error(&err_data_root.to_string()));

    // Valid allowed root accepts normal media paths and rejects paths descending into nested data_dir.
    let mut validator = crate::strm::ScopedRootValidator::with_guards(
        &allowed_root,
        Some(vec![canon_allowed.clone()]),
        Some(canon_data.clone()),
    )
    .unwrap();
    let ok = validator.target_strm_path("Anime/S01E01.mkv").unwrap();
    assert_eq!(ok, allowed_root.join("Anime").join("S01E01.strm"));

    let err_nested_data = validator.safe_join("app_data/strmflow.db").unwrap_err();
    assert!(is_access_denied_error(&err_nested_data.to_string()));

    #[cfg(unix)]
    {
        use std::os::unix::fs::symlink;
        let link_to_data = allowed_root.join("sneaky_data_link");
        symlink(&nested_data_dir, &link_to_data).unwrap();
        let err_symlink_data = validator
            .safe_join("sneaky_data_link/strmflow.db")
            .unwrap_err();
        assert!(is_access_denied_error(&err_symlink_data.to_string()));
    }
}

#[test]
fn test_data_dir_ancestor_helpers_lexical_canonical_and_symlinks() {
    let tmp = tempfile::tempdir().unwrap();
    let app_dir = tmp.path().join("app");
    let data_dir = app_dir.join("data");
    let disjoint_dir = tmp.path().join("media");
    let sibling_prefix = app_dir.join("data_backup");
    std::fs::create_dir_all(&data_dir).unwrap();
    std::fs::create_dir_all(&disjoint_dir).unwrap();
    std::fs::create_dir_all(&sibling_prefix).unwrap();

    // Direct parent, grandparent, trailing separators, and dot/parent segments
    let app_with_slash = PathBuf::from(format!("{}/", app_dir.display()));
    let app_with_dot = PathBuf::from(format!("{}/.", app_dir.display()));
    let unnorm_app = app_dir.join("data_backup").join("..");
    for anc in [
        tmp.path(),
        app_dir.as_path(),
        app_with_slash.as_path(),
        app_with_dot.as_path(),
        unnorm_app.as_path(),
    ] {
        assert!(
            is_ancestor_of_data_dir_path(Some(&data_dir), anc),
            "expected strict ancestor for '{}'",
            anc.display()
        );
        assert!(
            overlaps_data_dir_path(Some(&data_dir), anc),
            "expected overlap for '{}'",
            anc.display()
        );
    }

    // data_dir itself and its children overlap, but are not strict ancestors
    let inside = data_dir.join("strmflow.db");
    assert!(!is_ancestor_of_data_dir_path(Some(&data_dir), &data_dir));
    assert!(!is_ancestor_of_data_dir_path(Some(&data_dir), &inside));
    assert!(overlaps_data_dir_path(Some(&data_dir), &data_dir));
    assert!(overlaps_data_dir_path(Some(&data_dir), &inside));

    // Disjoint directories and sibling prefixes remain unaffected
    for ok in [disjoint_dir.as_path(), sibling_prefix.as_path()] {
        assert!(!is_ancestor_of_data_dir_path(Some(&data_dir), ok));
        assert!(!overlaps_data_dir_path(Some(&data_dir), ok));
    }

    #[cfg(unix)]
    {
        use std::os::unix::fs::symlink;
        let link_to_app = tmp.path().join("app_link");
        symlink(&app_dir, &link_to_app).unwrap();
        let link_with_slash = PathBuf::from(format!("{}/", link_to_app.display()));
        let link_to_data = tmp.path().join("data_link");
        symlink(&data_dir, &link_to_data).unwrap();

        assert!(is_ancestor_of_data_dir_path(Some(&data_dir), &link_to_app));
        assert!(is_ancestor_of_data_dir_path(
            Some(&data_dir),
            &link_with_slash
        ));
        assert!(overlaps_data_dir_path(Some(&data_dir), &link_to_app));
        assert!(overlaps_data_dir_path(Some(&data_dir), &link_with_slash));
        assert!(overlaps_data_dir_path(Some(&data_dir), &link_to_data));

        // Also verify when data_dir itself is referenced through a symlinked ancestor
        let symlinked_data_dir = link_to_app.join("data");
        assert!(is_ancestor_of_data_dir_path(
            Some(&symlinked_data_dir),
            &app_dir
        ));
        assert!(is_ancestor_of_data_dir_path(
            Some(&symlinked_data_dir),
            &link_to_app
        ));
    }
}

#[tokio::test]
async fn test_data_dir_ancestors_blocked_in_root_validation_operator_bases_and_mutations() {
    let tmp = tempfile::tempdir().unwrap();
    let app_dir = tmp.path().join("app");
    let data_dir = app_dir.join("data");
    let disjoint_dir = tmp.path().join("media");
    let disjoint_sub = disjoint_dir.join("movies");
    let non_existent_sibling = tmp.path().join("new_media");
    std::fs::create_dir_all(&data_dir).unwrap();
    std::fs::create_dir_all(&disjoint_sub).unwrap();

    let db = Database::open(&data_dir.join("strmflow.db")).unwrap();
    let gdrive = crate::gdrive::GoogleDriveHub::new("", 4.0).unwrap();
    let dispatcher = crate::integrations::IntegrationDispatcher::new().unwrap();
    let coord = SyncCoordinator::new(db, gdrive, dispatcher);

    // Root validation rejects grandparent, parent, trailing separators, and data_dir itself
    let parent_slash = format!("{}/", app_dir.display());
    let parent_dot = format!("{}/.", app_dir.display());
    for bad in [
        tmp.path().to_string_lossy().to_string(),
        app_dir.to_string_lossy().to_string(),
        parent_slash.clone(),
        parent_dot.clone(),
        data_dir.to_string_lossy().to_string(),
    ] {
        let err_existing = validate_configured_local_root(&coord, &bad, true).unwrap_err();
        assert!(
            is_access_denied_error(&err_existing.to_string()),
            "expected ACCESS_DENIED for existing root '{}', got: {}",
            bad,
            err_existing
        );
        let err_any = validate_configured_local_root(&coord, &bad, false).unwrap_err();
        assert!(
            is_access_denied_error(&err_any.to_string()),
            "expected ACCESS_DENIED for root '{}', got: {}",
            bad,
            err_any
        );
    }

    // Disjoint existing and non-existent sibling roots continue to work
    assert!(validate_configured_local_root(&coord, &disjoint_dir.to_string_lossy(), true).is_ok());
    assert!(
        validate_configured_local_root(&coord, &non_existent_sibling.to_string_lossy(), false)
            .is_ok()
    );

    // Operator allowlist skips ancestors of data_dir while keeping disjoint bases
    let bases = resolve_operator_allowed_local_bases_for_policy(
        Some(&data_dir),
        &[
            tmp.path().to_path_buf(),
            app_dir.clone(),
            data_dir.clone(),
            disjoint_dir.clone(),
        ],
    );
    let canon_disjoint = canonicalize_clean(&disjoint_dir).unwrap();
    assert_eq!(bases, vec![canon_disjoint.clone()]);

    // Defense in depth: even if legacy config includes an enclosing ancestor root,
    // strict-descendant mutation checks reject ancestors of data_dir with ACCESS_DENIED
    let canon_run = canonicalize_clean(tmp.path()).unwrap();
    let legacy_roots = vec![canon_run];
    for bad in [
        app_dir.to_string_lossy().to_string(),
        parent_slash.clone(),
        parent_dot.clone(),
    ] {
        let err = resolve_allowed_existing_strict_descendant_with_roots_for_data_dir(
            Some(&data_dir),
            &bad,
            &legacy_roots,
        )
        .unwrap_err();
        assert!(
            is_access_denied_error(&err.to_string()),
            "expected ACCESS_DENIED for strict descendant '{}', got: {}",
            bad,
            err
        );
    }

    // Disjoint child under the same enclosing root remains mutable
    let ok_child = resolve_allowed_existing_strict_descendant_with_roots_for_data_dir(
        Some(&data_dir),
        &disjoint_sub.to_string_lossy(),
        &legacy_roots,
    )
    .unwrap();
    assert_eq!(ok_child, canonicalize_clean(&disjoint_sub).unwrap());

    #[cfg(unix)]
    {
        use std::os::unix::fs::symlink;
        let app_link = tmp.path().join("app_symlink");
        symlink(&app_dir, &app_link).unwrap();
        let app_link_slash = format!("{}/", app_link.display());

        for bad in [app_link.to_string_lossy().to_string(), app_link_slash] {
            let err_root = validate_configured_local_root(&coord, &bad, true).unwrap_err();
            assert!(
                is_access_denied_error(&err_root.to_string()),
                "expected ACCESS_DENIED for symlinked ancestor root '{}', got: {}",
                bad,
                err_root
            );
            let err_mut = resolve_allowed_existing_strict_descendant_with_roots_for_data_dir(
                Some(&data_dir),
                &bad,
                &legacy_roots,
            )
            .unwrap_err();
            assert!(
                is_access_denied_error(&err_mut.to_string()),
                "expected ACCESS_DENIED for symlinked ancestor mutation '{}', got: {}",
                bad,
                err_mut
            );
        }

        let bases_with_symlink = resolve_operator_allowed_local_bases_for_policy(
            Some(&data_dir),
            &[app_link, disjoint_dir],
        );
        assert_eq!(bases_with_symlink, vec![canon_disjoint]);
    }
}

#[test]
fn test_local_confinement_context_rules_and_symlinks() {
    let tmp = tempfile::tempdir().unwrap();
    let allowed_root = tmp.path().join("allowed");
    let nested_data_dir = allowed_root.join("internal_data");
    let outside_dir = tmp.path().join("outside");
    std::fs::create_dir_all(&nested_data_dir).unwrap();
    std::fs::create_dir_all(&outside_dir).unwrap();

    let allowed_file = allowed_root.join("movie.mkv");
    let data_file = nested_data_dir.join("strmflow.db");
    let outside_file = outside_dir.join("secret.txt");
    std::fs::write(&allowed_file, "ok").unwrap();
    std::fs::write(&data_file, "db").unwrap();
    std::fs::write(&outside_file, "secret").unwrap();

    let canon_allowed = canonicalize_clean(&allowed_root).unwrap();
    let canon_allowed_file = canonicalize_clean(&allowed_file).unwrap();
    let canon_data_dir = canonicalize_clean(&nested_data_dir).unwrap();
    let canon_data_file = canonicalize_clean(&data_file).unwrap();
    let canon_outside_file = canonicalize_clean(&outside_file).unwrap();

    let ctx = LocalConfinementContext::new(Some(&nested_data_dir), vec![canon_allowed.clone()]);

    assert!(ctx.is_canonical_path_allowed(&canon_allowed));
    assert!(ctx.is_canonical_path_allowed(&canon_allowed_file));
    assert!(!ctx.is_canonical_path_allowed(&canon_data_dir));
    assert!(!ctx.is_canonical_path_allowed(&canon_data_file));
    assert!(!ctx.is_canonical_path_allowed(&canon_outside_file));

    for protected in [
        Path::new("/"),
        Path::new("/etc/passwd"),
        Path::new("/var/log/syslog"),
        Path::new(r"C:\Windows\System32"),
        Path::new(r"\\?\C:\"),
        Path::new(r"\\server\share"),
    ] {
        assert!(
            !ctx.is_canonical_path_allowed(protected),
            "expected protected path {:?} to be rejected",
            protected
        );
    }

    #[cfg(unix)]
    {
        use std::os::unix::fs::symlink;

        let good_link = allowed_root.join("good_link.mkv");
        let escape_link = allowed_root.join("escape_link.txt");
        let data_link = allowed_root.join("data_link.db");
        let dangling_link = allowed_root.join("dangling_link.txt");

        symlink(&allowed_file, &good_link).unwrap();
        symlink(&outside_file, &escape_link).unwrap();
        symlink(&data_file, &data_link).unwrap();
        symlink(outside_dir.join("missing.txt"), &dangling_link).unwrap();

        assert_eq!(
            ctx.check_symlink_target(&good_link).unwrap(),
            canon_allowed_file
        );
        assert!(ctx.check_symlink_target(&escape_link).is_err());
        assert!(ctx.check_symlink_target(&data_link).is_err());
        assert!(ctx.check_symlink_target(&dangling_link).is_err());
    }
}

#[test]
fn test_confinement_helpers_handle_verbatim_prefixes_and_platform_casing() {
    let tmp = tempfile::tempdir().unwrap();
    let allowed_root = tmp.path().join("MediaRoot");
    let nested_data_dir = allowed_root.join("AppData");
    let allowed_show = allowed_root.join("NewShow");
    std::fs::create_dir_all(&nested_data_dir).unwrap();
    std::fs::create_dir_all(&allowed_show).unwrap();

    let canon_allowed = canonicalize_clean(&allowed_root).unwrap();
    let canon_data = canonicalize_clean(&nested_data_dir).unwrap();
    let canon_show = canonicalize_clean(&allowed_show).unwrap();
    let data_db = canon_data.join("strmflow.db");

    // Verbatim-prefixed paths must still be blocked when inside data_dir and allowed when under allowed_root.
    let verbatim_data_db = PathBuf::from(format!(r"\\?\{}", data_db.to_string_lossy()));
    let verbatim_show = PathBuf::from(format!(r"\\?\{}", canon_show.to_string_lossy()));

    assert!(is_in_data_dir_lexical(Some(&canon_data), &verbatim_data_db));
    assert!(is_in_data_dir_path(Some(&canon_data), &verbatim_data_db));
    assert!(overlaps_data_dir_path(Some(&canon_data), &verbatim_data_db));
    assert!(is_ancestor_of_data_dir_path(
        Some(&canon_data),
        &PathBuf::from(format!(r"\\?\{}", canon_allowed.to_string_lossy()))
    ));

    let ctx = LocalConfinementContext::new(Some(&canon_data), vec![canon_allowed.clone()]);
    assert!(!ctx.is_canonical_path_allowed(&verbatim_data_db));
    assert!(ctx.is_canonical_path_allowed(&verbatim_show));
    assert!(!is_path_within_allowed_roots_for_data_dir(
        Some(&canon_data),
        &verbatim_data_db,
        std::slice::from_ref(&canon_allowed),
    ));
    assert!(is_path_within_allowed_roots_for_data_dir(
        Some(&canon_data),
        &verbatim_show,
        std::slice::from_ref(&canon_allowed),
    ));

    // On Linux, path comparisons remain strictly case-sensitive.
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        let upper_data = Path::new("/App/Data");
        let lower_db = Path::new("/app/data/strmflow.db");
        assert!(!is_in_data_dir_lexical(Some(upper_data), lower_db));
        assert!(!is_in_data_dir_path(Some(upper_data), lower_db));
        assert!(!is_ancestor_of_data_dir_path(
            Some(upper_data),
            Path::new("/app")
        ));
        assert!(!overlaps_data_dir_path(Some(upper_data), lower_db));
    }

    // On Windows, case-variant paths must enforce data-dir isolation and allow mixed-case roots.
    #[cfg(windows)]
    {
        let data_dir = Path::new(r"C:\App\data");
        let case_variant_db = Path::new(r"c:\app\data\strmflow.db");
        let case_variant_ancestor = Path::new(r"c:\app");
        let allowed_media_root = PathBuf::from(r"C:\Media\strm");
        let mixed_case_child = Path::new(r"c:\media\strm\NewShow");

        assert!(is_in_data_dir_lexical(Some(data_dir), case_variant_db));
        assert!(is_in_data_dir_path(Some(data_dir), case_variant_db));
        assert!(is_ancestor_of_data_dir_path(
            Some(data_dir),
            case_variant_ancestor
        ));
        assert!(overlaps_data_dir_path(Some(data_dir), case_variant_db));
        assert!(overlaps_data_dir_path(
            Some(data_dir),
            case_variant_ancestor
        ));

        let win_ctx = LocalConfinementContext::new(
            Some(data_dir),
            vec![PathBuf::from(r"C:\App"), allowed_media_root.clone()],
        );
        assert!(!win_ctx.is_canonical_path_allowed(case_variant_db));
        assert!(!win_ctx.is_canonical_path_allowed(Path::new(r"c:\app\data")));
        assert!(win_ctx.is_canonical_path_allowed(mixed_case_child));

        assert!(!is_path_within_allowed_roots_for_data_dir(
            Some(data_dir),
            case_variant_db,
            &[PathBuf::from(r"C:\App")],
        ));
        assert!(is_path_within_allowed_roots_for_data_dir(
            Some(data_dir),
            mixed_case_child,
            std::slice::from_ref(&allowed_media_root),
        ));
    }

    // On macOS, case-variant APFS paths must enforce data-dir isolation and allow mixed-case roots.
    #[cfg(target_os = "macos")]
    {
        let data_dir = Path::new("/Users/Test/AppData");
        let case_variant_db = Path::new("/users/test/appdata/strmflow.db");
        let case_variant_ancestor = Path::new("/users/test");
        let allowed_media_root = PathBuf::from("/Users/Test/Media");
        let mixed_case_root = Path::new("/users/test/media");
        let mixed_case_child = Path::new("/users/test/media/NewShow");

        assert!(is_in_data_dir_lexical(Some(data_dir), case_variant_db));
        assert!(is_in_data_dir_path(Some(data_dir), case_variant_db));
        assert!(is_ancestor_of_data_dir_path(
            Some(data_dir),
            case_variant_ancestor
        ));
        assert!(overlaps_data_dir_path(Some(data_dir), case_variant_db));
        assert!(overlaps_data_dir_path(
            Some(data_dir),
            case_variant_ancestor
        ));

        let mac_ctx = LocalConfinementContext::new(
            Some(data_dir),
            vec![PathBuf::from("/Users/Test"), allowed_media_root.clone()],
        );
        assert!(!mac_ctx.is_canonical_path_allowed(case_variant_db));
        assert!(!mac_ctx.is_canonical_path_allowed(Path::new("/users/test/appdata")));
        assert!(mac_ctx.is_canonical_path_allowed(mixed_case_root));
        assert!(mac_ctx.is_canonical_path_allowed(mixed_case_child));

        assert!(!is_path_within_allowed_roots_for_data_dir(
            Some(data_dir),
            case_variant_db,
            &[PathBuf::from("/Users/Test")],
        ));
        assert!(is_path_within_allowed_roots_for_data_dir(
            Some(data_dir),
            mixed_case_child,
            std::slice::from_ref(&allowed_media_root),
        ));
    }
}

#[tokio::test]
async fn test_init_local_root_and_collect_allowed_local_roots_dedup() {
    use crate::models::{FileManagerRoot, SyncTask};

    let tmp = tempfile::tempdir().unwrap();
    let data_dir = tmp.path().join("data");
    let root_a = tmp.path().join("root_a");
    let root_missing = tmp.path().join("root_missing");
    let root_unconfigured = tmp.path().join("root_unconfigured");
    std::fs::create_dir_all(&data_dir).unwrap();
    std::fs::create_dir_all(&root_a).unwrap();

    let db = crate::db::Database::open(&data_dir.join("test.db")).unwrap();
    let mut cfg = db.load_config().unwrap();
    cfg.file_manager_roots = vec![
        FileManagerRoot {
            id: "r1".into(),
            name: "RootA".into(),
            path: root_a.to_string_lossy().to_string(),
        },
        FileManagerRoot {
            id: "r2".into(),
            name: "RootMissing".into(),
            path: root_missing.to_string_lossy().to_string(),
        },
        FileManagerRoot {
            id: "r_blank".into(),
            name: "Blank".into(),
            path: "   ".into(),
        },
        FileManagerRoot {
            id: "r_data".into(),
            name: "DataDir".into(),
            path: data_dir.to_string_lossy().to_string(),
        },
    ];
    cfg.strm_defaults.default_strm_output_root = root_a.to_string_lossy().to_string();
    db.save_config(&cfg).await.unwrap();

    let task = SyncTask {
        id: "t_roots".into(),
        name: "RootsTask".into(),
        drive_id: "drv1".into(),
        cloud_monitor_path: "/Drive".into(),
        cloud_monitor_folder_id: "drv1".into(),
        local_mount_root: root_a.to_string_lossy().to_string(),
        strm_output_dir: root_a.to_string_lossy().to_string(),
        ..SyncTask::default()
    };
    db.upsert_task(&task).await.unwrap();

    let gdrive = crate::gdrive::GoogleDriveHub::new("", 4.0).unwrap();
    let dispatcher = crate::integrations::IntegrationDispatcher::new().unwrap();
    let coord = crate::engine::SyncCoordinator::new(db, gdrive, dispatcher);

    let roots = collect_allowed_local_roots(&coord).await.unwrap();
    let canon_a = canonicalize_clean(&root_a).unwrap();
    let count_a = roots
        .iter()
        .filter(|r| crate::path_utils::path_eq(r, &canon_a))
        .count();
    assert_eq!(
        count_a, 1,
        "duplicate configured roots must be deduplicated"
    );
    assert!(!roots.iter().any(|r| is_in_data_dir(&coord, r)));

    let empty_err = init_local_root(&coord, "   ").await.unwrap_err();
    assert!(empty_err.to_string().contains("不能为空"));

    let unconfigured_err = init_local_root(&coord, &root_unconfigured.to_string_lossy())
        .await
        .unwrap_err();
    assert!(is_access_denied_error(&unconfigured_err.to_string()));
    assert!(!root_unconfigured.exists());

    assert!(!root_missing.exists());
    let created = init_local_root(&coord, &root_missing.to_string_lossy())
        .await
        .unwrap();
    assert!(root_missing.is_dir());
    assert!(!created.contains('\\'));

    coord.shutdown_log_writer().await;
}

#[tokio::test]
async fn test_ensure_tree_symlinks_cancellable_and_validate_log_dir() {
    use std::sync::atomic::AtomicBool;

    let tmp = tempfile::tempdir().unwrap();
    let data_dir = tmp.path().join("data");
    let media_dir = tmp.path().join("media");
    let logs_dir = tmp.path().join("logs");
    let outside_dir = tmp.path().join("outside");
    std::fs::create_dir_all(&data_dir).unwrap();
    std::fs::create_dir_all(&media_dir).unwrap();
    std::fs::create_dir_all(&logs_dir).unwrap();
    std::fs::create_dir_all(&outside_dir).unwrap();
    std::fs::write(media_dir.join("ok.txt"), b"ok").unwrap();
    std::fs::write(outside_dir.join("secret.txt"), b"secret").unwrap();

    let db = crate::db::Database::open(&data_dir.join("test.db")).unwrap();
    let gdrive = crate::gdrive::GoogleDriveHub::new("", 4.0).unwrap();
    let dispatcher = crate::integrations::IntegrationDispatcher::new().unwrap();
    let coord = crate::engine::SyncCoordinator::new(db, gdrive, dispatcher);

    let canon_media = canonicalize_clean(&media_dir).unwrap();
    let allowed = vec![canon_media.clone()];

    let ok_cancel = AtomicBool::new(false);
    ensure_tree_has_no_escaping_symlinks_cancellable(&coord, &canon_media, &allowed, &ok_cancel)
        .unwrap();

    let pre_cancelled = AtomicBool::new(true);
    let cancel_err = ensure_tree_has_no_escaping_symlinks_cancellable(
        &coord,
        &canon_media,
        &allowed,
        &pre_cancelled,
    )
    .unwrap_err();
    assert!(crate::filemanager::blocking::is_blocking_fs_timeout_error(
        &cancel_err.to_string()
    ));

    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(
            outside_dir.join("secret.txt"),
            media_dir.join("escape_link.txt"),
        )
        .unwrap();
        let escape_err = ensure_tree_has_no_escaping_symlinks_cancellable(
            &coord,
            &canon_media,
            &allowed,
            &ok_cancel,
        )
        .unwrap_err();
        assert!(is_access_denied_error(&escape_err.to_string()));
    }

    assert!(validate_log_dir(&coord, &logs_dir.to_string_lossy()).is_ok());
    assert!(validate_log_dir(&coord, &data_dir.to_string_lossy()).is_err());

    coord.shutdown_log_writer().await;
}
