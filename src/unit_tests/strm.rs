use super::*;
use crate::models::*;
use crate::path_confinement::ACCESS_DENIED_PREFIX;
use anyhow::bail;

fn sample_task(mode: StrmMode, link_type: CloudLinkType) -> SyncTask {
    SyncTask {
        id: "t1".into(),
        name: "Anime".into(),
        enabled: true,
        drive_id: "d1".into(),
        cloud_monitor_path: "/pilipili".into(),
        cloud_monitor_folder_id: "d1".into(),
        local_mount_root: "/mnt/rclone/pilipili".into(),
        strm_output_dir: "/Media/Anime".into(),
        folder_mappings: Vec::new(),
        mount_check_group_id: String::new(),
        realtime_webhook_enabled: true,
        poll_interval_seconds: 0,
        full_sync_interval_hours: 0,
        num_threads: 4,
        meta_download_cap: 0,
        meta_upload_streams: 0,
        meta_upload_cap: 0,
        strm_mode: mode,
        cloud_link_type: link_type,
        cloud_base_url: "http://192.168.1.10:5244".into(),
        cloud_url_suffix: "/d/".into(),
        strm_strip_prefix: "".into(),
        strm_exts: ".mkv;.mp4".into(),
        min_video_size_mb: 15,
        exclude_keywords: "sample;预告".into(),
        skip_bdmv_fragments: true,
        force_overwrite_strm: false,
        download_missing_meta: true,
        meta_download_source: MetaDownloadSource::DriveApi,
        meta_exts: ".nfo;.jpg;.ass".into(),
        max_meta_size_mb: 100,
        oversized_meta_approval_enabled: true,
        conflict_policy: MetaConflictPolicy::KeepLocal,
        local_only_policy: MetaLocalOnlyPolicy::KeepUnlessCloudDeleted,
        upload_meta_whitelist: ".nfo;.jpg;.ass".into(),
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

#[test]
fn test_alist_safe_url_encoding_handles_hash_and_question() {
    let task = sample_task(StrmMode::Cloud, CloudLinkType::Alist);
    let url = build_strm_content(
        &task,
        "/pilipili/工作细胞 #01?特别篇 100%/S01E01 [2160p].mkv",
        "工作细胞 #01?特别篇 100%/S01E01 [2160p].mkv",
    );
    assert_eq!(
        url,
        "http://192.168.1.10:5244/d/pilipili/%E5%B7%A5%E4%BD%9C%E7%BB%86%E8%83%9E%20%2301%3F%E7%89%B9%E5%88%AB%E7%AF%87%20100%25/S01E01%20%5B2160p%5D.mkv"
    );
}

#[test]
fn test_cd2_full_percent_encoding_encodes_leading_slash() {
    let mut task = sample_task(StrmMode::Cloud, CloudLinkType::Cd2);
    task.cloud_base_url = "http://192.168.1.10:19798".into();
    task.cloud_url_suffix = String::new();
    let url = build_strm_content(&task, "/pilipili/凡人/E01.mkv", "凡人/E01.mkv");
    assert_eq!(
        url,
        "http://192.168.1.10:19798/static/http/192.168.1.10:19798/False/%2Fpilipili%2F%E5%87%A1%E4%BA%BA%2FE01.mkv"
    );
}

#[test]
fn test_bdmv_fragment_detection() {
    assert!(is_bdmv_or_dvd_fragment(
        "孤独摇滚 Vol.1/BDMV/STREAM/00001.m2ts"
    ));
    assert!(is_bdmv_or_dvd_fragment(
        "Concert Disc/bdmv/PLAYLIST/00000.mpls"
    ));
    assert!(is_bdmv_or_dvd_fragment("Old DVD/VIDEO_TS/VTS_01_1.VOB"));
    assert!(!is_bdmv_or_dvd_fragment("孤独摇滚/Season 1/S01E01.mkv"));
    assert!(!is_bdmv_or_dvd_fragment("My BDMV Collection/Movie.mkv"));
}

#[test]
fn test_build_strm_content_strip_prefix_and_fastemby_custom_links() {
    let mut alist_strip = sample_task(StrmMode::Cloud, CloudLinkType::Alist);
    alist_strip.strm_strip_prefix = "/pilipili".into();
    assert_eq!(
        build_strm_content(
            &alist_strip,
            "/pilipili/Anime/S01E01.mkv",
            "Anime/S01E01.mkv"
        ),
        "http://192.168.1.10:5244/d/Anime/S01E01.mkv"
    );

    let mut fastemby = sample_task(StrmMode::Cloud, CloudLinkType::FastembyRedia);
    fastemby.cloud_base_url = "http://10.0.0.2:9025/".into();
    fastemby.cloud_url_suffix = "/api/v1/drive/gd/".into();
    assert_eq!(
        build_strm_content(&fastemby, "/pilipili/Show #1/E01.mkv", "Show #1/E01.mkv"),
        "http://10.0.0.2:9025/api/v1/drive/gd/pilipili/Show%20%231/E01.mkv"
    );

    let mut custom = sample_task(StrmMode::Cloud, CloudLinkType::Custom);
    custom.cloud_base_url = "https://cdn.example.com/".into();
    custom.cloud_url_suffix = String::new();
    assert_eq!(
        build_strm_content(&custom, "/Movies/Dune (2024).mkv", "Dune (2024).mkv"),
        "https://cdn.example.com/Movies/Dune%20(2024).mkv"
    );
}

#[test]
fn test_safe_join_under_root_and_target_strm_reject_traversal_inputs() {
    let tmp = tempfile::tempdir().unwrap();
    let base = tmp.path().join("strm_out").join("sub");
    std::fs::create_dir_all(&base).unwrap();

    let bad_inputs = [
        r"..\canary.mkv",
        "../canary.mkv",
        "..",
        ".",
        "a/../../b.mkv",
        "a/./b.mkv",
        "/etc/passwd",
        r"\windows\system32",
        "//server/share/a.mkv",
        "good/bad\0name.mkv",
        "good/line\nbreak.mkv",
        "",
    ];
    for bad in bad_inputs {
        assert!(
            safe_join_under_root(&base, bad).is_err(),
            "safe_join_under_root must reject '{}'",
            bad
        );
        assert!(
            target_strm_file_path(&base, bad).is_err(),
            "target_strm_file_path must reject '{}'",
            bad
        );
    }

    // Valid nested Unicode path stays strictly contained
    let valid = target_strm_file_path(&base, "孤独摇滚/Season 1/S01E01.mkv").unwrap();
    assert_eq!(
        valid,
        base.join("孤独摇滚").join("Season 1").join("S01E01.strm")
    );
    assert!(valid.starts_with(&base));
}

#[cfg(unix)]
#[test]
fn test_safe_join_under_root_blocks_symlink_escapes() {
    use std::os::unix::fs::symlink;

    let tmp = tempfile::tempdir().unwrap();
    let base = tmp.path().join("strm_out").join("sub");
    let outside = tmp.path().join("outside");
    std::fs::create_dir_all(&base).unwrap();
    std::fs::create_dir_all(&outside).unwrap();

    // Directory symlink pointing outside root
    let evil_dir = base.join("escape_dir");
    symlink(&outside, &evil_dir).unwrap();
    assert!(safe_join_under_root(&base, "escape_dir/canary.mkv").is_err());
    assert!(target_strm_file_path(&base, "escape_dir/canary.mkv").is_err());

    // Dangling symlink pointing outside root
    let dangling = base.join("dangling_link");
    symlink(outside.join("nonexistent"), &dangling).unwrap();
    assert!(safe_join_under_root(&base, "dangling_link/canary.mkv").is_err());

    // Pre-existing .strm file symlink pointing outside root
    let outside_file = outside.join("target.strm");
    std::fs::write(&outside_file, "secret").unwrap();
    let evil_strm = base.join("movie.strm");
    symlink(&outside_file, &evil_strm).unwrap();
    assert!(target_strm_file_path(&base, "movie.mkv").is_err());
}

#[tokio::test]
async fn test_write_strm_if_changed_async_matches_sync_behavior() {
    let tmp = tempfile::tempdir().unwrap();
    let strm_path = tmp.path().join("Show").join("S01E01.strm");

    // Dry run create does not touch disk
    let dry = write_strm_if_changed_async(
        strm_path.clone(),
        "http://example.com/e01.mkv".to_string(),
        false,
        true,
    )
    .await
    .unwrap();
    assert_eq!(dry, StrmWriteOutcome::Created);
    assert!(!strm_path.exists());

    // Real create writes file
    let created = write_strm_if_changed_async(
        strm_path.clone(),
        "http://example.com/e01.mkv".to_string(),
        false,
        false,
    )
    .await
    .unwrap();
    assert_eq!(created, StrmWriteOutcome::Created);
    assert_eq!(
        std::fs::read_to_string(&strm_path).unwrap(),
        "http://example.com/e01.mkv"
    );

    // Identical content without force_overwrite -> Unchanged
    let unchanged = write_strm_if_changed_async(
        strm_path.clone(),
        "http://example.com/e01.mkv".to_string(),
        false,
        false,
    )
    .await
    .unwrap();
    assert_eq!(unchanged, StrmWriteOutcome::Unchanged);

    // Identical content with force_overwrite -> Updated
    let forced = write_strm_if_changed_async(
        strm_path.clone(),
        "http://example.com/e01.mkv".to_string(),
        true,
        false,
    )
    .await
    .unwrap();
    assert_eq!(forced, StrmWriteOutcome::Updated);

    // Changed content -> Updated
    let updated = write_strm_if_changed_async(
        strm_path.clone(),
        "http://example.com/e01-v2.mkv".to_string(),
        false,
        false,
    )
    .await
    .unwrap();
    assert_eq!(updated, StrmWriteOutcome::Updated);
    assert_eq!(
        std::fs::read_to_string(&strm_path).unwrap(),
        "http://example.com/e01-v2.mkv"
    );
}

#[test]
fn test_scoped_root_validator_rejects_traversal_and_caches_verified_parents() {
    let tmp = tempfile::tempdir().unwrap();
    let base = tmp.path().join("strm_out").join("sub");
    let season_dir = base.join("ShowA").join("Season 1");
    std::fs::create_dir_all(&season_dir).unwrap();

    let mut validator = ScopedRootValidator::new(&base).unwrap();
    assert_eq!(validator.verified_dir_count(), 0);

    let bad_inputs = [
        r"..\canary.mkv",
        "../canary.mkv",
        "..",
        ".",
        "a/../../b.mkv",
        "a/./b.mkv",
        "/etc/passwd",
        r"\windows\system32",
        "good/bad\0name.mkv",
        "",
    ];
    for bad in bad_inputs {
        assert!(
            validator.safe_join(bad).is_err(),
            "ScopedRootValidator::safe_join must reject '{}'",
            bad
        );
        assert!(
            validator.target_strm_path(bad).is_err(),
            "ScopedRootValidator::target_strm_path must reject '{}'",
            bad
        );
    }

    let first = validator
        .target_strm_path("ShowA/Season 1/S01E01.mkv")
        .unwrap();
    assert_eq!(first, season_dir.join("S01E01.strm"));
    // Both ShowA and ShowA/Season 1 are verified non-symlink directories.
    assert_eq!(validator.verified_dir_count(), 2);

    // Subsequent files in the same directory reuse the cached parent without growing cache.
    let second = validator
        .target_strm_path("ShowA/Season 1/S01E02.mkv")
        .unwrap();
    assert_eq!(second, season_dir.join("S01E02.strm"));
    assert_eq!(validator.verified_dir_count(), 2);

    // Nonexistent parent directories stop at NotFound and are never cached.
    let missing = validator
        .target_strm_path("ShowB/Season 2/S02E01.mkv")
        .unwrap();
    assert_eq!(
        missing,
        base.join("ShowB").join("Season 2").join("S02E01.strm")
    );
    assert_eq!(validator.verified_dir_count(), 2);
}

#[cfg(unix)]
#[test]
fn test_scoped_root_validator_blocks_symlink_escapes_and_never_caches_symlinks() {
    use std::os::unix::fs::symlink;

    let tmp = tempfile::tempdir().unwrap();
    let base = tmp.path().join("strm_out").join("sub");
    let outside = tmp.path().join("outside");
    let real_inside = base.join("real_inside");
    std::fs::create_dir_all(&real_inside).unwrap();
    std::fs::create_dir_all(&outside).unwrap();

    // Directory symlink pointing outside root must be rejected.
    let evil_dir = base.join("escape_dir");
    symlink(&outside, &evil_dir).unwrap();

    // Dangling symlink pointing outside root must be rejected.
    let dangling = base.join("dangling_link");
    symlink(outside.join("nonexistent"), &dangling).unwrap();

    // Pre-existing .strm file symlink pointing outside root must be rejected even when cached parent exists.
    let outside_file = outside.join("target.strm");
    std::fs::write(&outside_file, "secret").unwrap();
    let evil_strm = real_inside.join("movie.strm");
    symlink(&outside_file, &evil_strm).unwrap();

    // In-root directory symlink is allowed but must never be cached as a regular directory.
    let in_root_link = base.join("alias_inside");
    symlink(&real_inside, &in_root_link).unwrap();

    let mut validator = ScopedRootValidator::new(&base).unwrap();
    assert!(validator.safe_join("escape_dir/canary.mkv").is_err());
    assert!(validator.target_strm_path("escape_dir/canary.mkv").is_err());
    assert!(validator.safe_join("dangling_link/canary.mkv").is_err());
    assert!(validator
        .target_strm_path("dangling_link/canary.mkv")
        .is_err());

    // Prime cache with a valid sibling in real_inside, then verify leaf symlink is still caught.
    let ok = validator.target_strm_path("real_inside/legit.mkv").unwrap();
    assert_eq!(ok, real_inside.join("legit.strm"));
    assert_eq!(validator.verified_dir_count(), 1);
    assert!(validator.target_strm_path("real_inside/movie.mkv").is_err());

    // Traversing through an in-root symlink must succeed for valid leaves and not cache the symlink.
    let aliased_ok = validator
        .target_strm_path("alias_inside/legit.mkv")
        .unwrap();
    assert_eq!(aliased_ok, in_root_link.join("legit.strm"));
    assert_eq!(validator.verified_dir_count(), 1);
    assert!(validator
        .target_strm_path("alias_inside/movie.mkv")
        .is_err());
}

#[test]
fn test_windows_verbatim_prefix_matches_filemanager_security_containment() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("media_root");
    std::fs::create_dir_all(&root).unwrap();

    let canon_root = crate::path_utils::canonicalize_clean(&root).unwrap();
    let sec_canon_root = crate::filemanager::canonicalize_clean(&root).unwrap();
    assert_eq!(canon_root, sec_canon_root);

    let verbatim_backslash = PathBuf::from(format!(r"\\?\{}", canon_root.to_string_lossy()));
    let verbatim_slash = PathBuf::from(format!("//?/{}", canon_root.to_string_lossy()));

    let mut v_bs = ScopedRootValidator::with_guards(
        &verbatim_backslash,
        Some(vec![verbatim_slash.clone()]),
        None,
    )
    .unwrap();
    let mut v_sl = ScopedRootValidator::with_guards(
        &verbatim_slash,
        Some(vec![verbatim_backslash.clone()]),
        None,
    )
    .unwrap();

    assert_eq!(v_bs.resolved_base(), canon_root.as_path());
    assert_eq!(v_sl.resolved_base(), canon_root.as_path());

    let p_bs = v_bs.target_strm_path("Anime/S01E01.mkv").unwrap();
    let p_sl = v_sl.target_strm_path("Anime/S01E01.mkv").unwrap();
    assert_eq!(p_bs, canon_root.join("Anime").join("S01E01.strm"));
    assert_eq!(p_bs, p_sl);
}

#[tokio::test]
async fn test_async_path_validation_wrappers_and_batch() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("strm_async");
    std::fs::create_dir_all(root.join("ShowA").join("Season 1")).unwrap();

    let joined = safe_join_under_root_async(root.clone(), "ShowA/Season 1/poster.jpg".into())
        .await
        .unwrap();
    assert_eq!(
        joined,
        root.join("ShowA").join("Season 1").join("poster.jpg")
    );

    let strm = target_strm_file_path_async(root.clone(), "ShowA/Season 1/S01E01.mkv".into())
        .await
        .unwrap();
    assert_eq!(
        strm,
        root.join("ShowA").join("Season 1").join("S01E01.strm")
    );

    let batch = validate_target_strm_paths_batch_async(vec![
        (root.clone(), "ShowA/Season 1/S01E01.mkv".into()),
        (root.clone(), "../escape.mkv".into()),
        (root.clone(), "ShowA/Season 1/S01E02.mkv".into()),
    ])
    .await
    .unwrap();
    assert_eq!(batch.len(), 3);
    assert!(batch[0].is_ok());
    assert!(batch[1].is_err());
    assert!(batch[2].is_ok());
}

#[test]
fn test_scoped_root_validator_does_not_pollute_verified_dirs_for_data_dir_and_case_insensitive_match(
) {
    let tmp = tempfile::tempdir().unwrap();
    let allowed = tmp.path().join("media");
    let data_dir = allowed.join("app_data");
    std::fs::create_dir_all(&data_dir).unwrap();
    let canon_allowed = crate::path_utils::canonicalize_clean(&allowed).unwrap();

    let mut validator =
        ScopedRootValidator::with_guards(&allowed, Some(vec![canon_allowed]), Some(data_dir))
            .unwrap();
    assert_eq!(validator.verified_dir_count(), 0);

    let err = validator
        .safe_join("app_data/strmflow.db")
        .unwrap_err()
        .to_string();
    assert!(
        err.starts_with(ACCESS_DENIED_PREFIX),
        "expected access denied for data_dir, got: {}",
        err
    );
    assert_eq!(
        validator.verified_dir_count(),
        0,
        "rejected data_dir parent must never pollute verified_dirs"
    );

    // Case-insensitive prefix helper matches differing case and rejects sibling prefix.
    assert!(crate::path_utils::path_eq_or_starts_with_case_insensitive(
        Path::new("/Media/app_data/strmflow.db"),
        Path::new("/Media/App_Data"),
        false,
    ));
    assert!(crate::path_utils::path_eq_or_starts_with_case_insensitive(
        Path::new("/Media/app_data"),
        Path::new("/Media/App_Data"),
        false,
    ));
    assert!(!crate::path_utils::path_eq_or_starts_with_case_insensitive(
        Path::new("/Media/app_data_other/file.mkv"),
        Path::new("/Media/App_Data"),
        true,
    ));

    // Windows trailing dots and spaces alias the underlying segment; macOS treats them as distinct.
    for win_alias in [
        "/Media/app_data./strmflow.db",
        "/Media/app_data /strmflow.db",
        "/Media/APP_DATA. ./strmflow.db",
    ] {
        assert!(
            crate::path_utils::path_eq_or_starts_with_case_insensitive(
                Path::new(win_alias),
                Path::new("/Media/App_Data"),
                true,
            ),
            "Windows comparator must match trailing dot/space alias '{}'",
            win_alias
        );
        assert!(
            !crate::path_utils::path_eq_or_starts_with_case_insensitive(
                Path::new(win_alias),
                Path::new("/Media/App_Data"),
                false,
            ),
            "macOS comparator must not strip trailing dot/space on '{}'",
            win_alias
        );
    }
}

#[cfg(unix)]
#[test]
fn test_scoped_root_validator_blocks_data_dir_via_in_root_symlink_and_nonexistent_subpath() {
    use std::os::unix::fs::symlink;

    let tmp = tempfile::tempdir().unwrap();
    let allowed = tmp.path().join("allowed");
    let sub = allowed.join("sub");
    std::fs::create_dir_all(&sub).unwrap();

    // data_dir does not yet exist on disk under /allowed/sub/app_data
    let data_dir = sub.join("app_data");
    let alias = allowed.join("alias");
    symlink(&sub, &alias).unwrap();

    let canon_allowed = crate::path_utils::canonicalize_clean(&allowed).unwrap();
    let mut validator =
        ScopedRootValidator::with_guards(&allowed, Some(vec![canon_allowed]), Some(data_dir))
            .unwrap();

    let err_nested = validator
        .safe_join("alias/app_data/strmflow.db")
        .unwrap_err()
        .to_string();
    assert!(
        err_nested.starts_with(ACCESS_DENIED_PREFIX),
        "in-root symlink + nonexistent data_dir subpath must be denied, got: {}",
        err_nested
    );

    let err_direct = validator
        .safe_join("alias/app_data")
        .unwrap_err()
        .to_string();
    assert!(
        err_direct.starts_with(ACCESS_DENIED_PREFIX),
        "in-root symlink + nonexistent data_dir leaf must be denied, got: {}",
        err_direct
    );

    // Non-data_dir subpath through the same in-root symlink remains allowed.
    let ok = validator.safe_join("alias/safe_dir/ok.mkv").unwrap();
    assert_eq!(ok, alias.join("safe_dir").join("ok.mkv"));
}

#[test]
fn test_scoped_root_validator_with_guards_blocks_protected_system_paths_and_dotdot_traversal() {
    let tmp = tempfile::tempdir().unwrap();
    let allowed = tmp.path().join("allowed");
    std::fs::create_dir_all(&allowed).unwrap();
    let canon_allowed = crate::path_utils::canonicalize_clean(&allowed).unwrap();

    // Protected system paths must be rejected even if passed in allowed_roots.
    for protected in ["/etc", "C:/Windows/System32", "C:/", "//server/share"] {
        let p = PathBuf::from(protected);
        let err = ScopedRootValidator::with_guards(&p, Some(vec![p.clone()]), None)
            .unwrap_err()
            .to_string();
        assert!(
            err.starts_with(ACCESS_DENIED_PREFIX),
            "protected system path '{}' must be denied, got: {}",
            protected,
            err
        );
    }

    // `..` traversal in nonexistent base must normalize and fail allowed_roots containment.
    let traversal_base = allowed
        .join("nonexistent")
        .join("..")
        .join("..")
        .join("outside");
    let err = ScopedRootValidator::with_guards(&traversal_base, Some(vec![canon_allowed]), None)
        .unwrap_err()
        .to_string();
    assert!(
        err.starts_with(ACCESS_DENIED_PREFIX),
        "base with '..' traversal outside allowed_roots must be denied, got: {}",
        err
    );
}

#[cfg(unix)]
#[test]
fn test_scoped_root_validator_with_guards_rejects_dangling_symlink_base() {
    use std::os::unix::fs::symlink;

    let tmp = tempfile::tempdir().unwrap();
    let allowed = tmp.path().join("allowed");
    let outside = tmp.path().join("outside");
    std::fs::create_dir_all(&allowed).unwrap();
    std::fs::create_dir_all(&outside).unwrap();
    let canon_allowed = crate::path_utils::canonicalize_clean(&allowed).unwrap();

    let dangling = allowed.join("dangling");
    symlink(outside.join("missing"), &dangling).unwrap();

    assert!(
        ScopedRootValidator::with_guards(&dangling, Some(vec![canon_allowed.clone()]), None)
            .is_err(),
        "dangling symlink base must be rejected"
    );
    assert!(
        ScopedRootValidator::with_guards(&dangling.join("sub"), Some(vec![canon_allowed]), None)
            .is_err(),
        "descendant of dangling symlink base must be rejected"
    );
}

#[test]
fn test_scoped_root_validator_with_guards_rejects_regular_file_parent() {
    let tmp = tempfile::tempdir().unwrap();
    let allowed = tmp.path().join("allowed");
    std::fs::create_dir_all(&allowed).unwrap();
    let blocker = allowed.join("blocker");
    std::fs::write(&blocker, "not a directory").unwrap();

    let canon_allowed = crate::path_utils::canonicalize_clean(&allowed).unwrap();
    let mut validator =
        ScopedRootValidator::with_guards(&allowed, Some(vec![canon_allowed]), None).unwrap();

    assert!(
        validator.safe_join("blocker/child.mkv").is_err(),
        "guarded validator must reject existing regular-file parent"
    );

    #[cfg(unix)]
    {
        use std::os::unix::fs::symlink;
        let file_link = allowed.join("file_link");
        symlink(&blocker, &file_link).unwrap();
        assert!(
            validator.safe_join("file_link/child.mkv").is_err(),
            "guarded validator must reject symlink-to-file parent"
        );
    }
}

#[test]
#[ignore = "Performance benchmark for 10,000 3-segment paths across 200 directories"]
fn bench_scoped_root_validator_10k_paths() {
    let tmp = tempfile::tempdir().unwrap();
    let base = tmp.path().join("strm_bench");
    std::fs::create_dir_all(&base).unwrap();

    let mut rel_paths = Vec::with_capacity(10_000);
    for dir_idx in 0..200 {
        let dir_rel = format!("Show_{:03}/Season_01", dir_idx);
        std::fs::create_dir_all(base.join(&dir_rel)).unwrap();
        for ep_idx in 0..50 {
            rel_paths.push(format!("{}/S01E{:02}.mkv", dir_rel, ep_idx + 1));
        }
    }

    let t0 = std::time::Instant::now();
    let mut validator = ScopedRootValidator::new(&base).unwrap();
    let mut ok_count = 0usize;
    for rel in &rel_paths {
        let p = validator.target_strm_path(rel).unwrap();
        if p.extension().and_then(|e| e.to_str()) == Some("strm") {
            ok_count += 1;
        }
    }
    let elapsed = t0.elapsed();
    assert_eq!(ok_count, 10_000);
    assert_eq!(validator.verified_dir_count(), 400);
    println!(
        "[bench_scoped_root_validator_10k_paths] validated {} paths in {:?} ({:.2} us/path)",
        ok_count,
        elapsed,
        elapsed.as_secs_f64() * 1_000_000.0 / ok_count as f64
    );
}

#[test]
#[ignore = "Legacy double-pass baseline benchmark for 10,000 3-segment paths across 200 directories"]
fn bench_legacy_double_pass_10k_paths() {
    fn legacy_resolve(path: &Path) -> Result<PathBuf> {
        let abs = if path.is_absolute() {
            path.to_path_buf()
        } else {
            std::env::current_dir()?.join(path)
        };
        let mut suffix = Vec::new();
        let mut cur = abs.as_path();
        loop {
            if cur.exists() {
                let mut resolved = crate::path_utils::canonicalize_clean(cur)?;
                for comp in suffix.into_iter().rev() {
                    resolved.push(comp);
                }
                return Ok(resolved);
            }
            match (cur.parent(), cur.file_name()) {
                (Some(parent), Some(name)) => {
                    suffix.push(name.to_os_string());
                    cur = parent;
                }
                _ => return Ok(abs),
            }
        }
    }

    fn legacy_verify(base: &Path, resolved_base: &Path, candidate: &Path) -> Result<()> {
        if !candidate.starts_with(base) || candidate == base {
            bail!("escapes root");
        }
        if let Ok(meta) = std::fs::symlink_metadata(candidate) {
            if meta.file_type().is_symlink() {
                let canon = crate::path_utils::canonicalize_clean(candidate)?;
                if !canon.starts_with(resolved_base) || canon == resolved_base {
                    bail!("symlink escapes root");
                }
            }
        }
        let resolved_candidate = legacy_resolve(candidate)?;
        if !resolved_candidate.starts_with(resolved_base) || resolved_candidate == resolved_base {
            bail!("resolved escapes root");
        }
        Ok(())
    }

    fn legacy_target_strm(base: &Path, rel: &str) -> Result<PathBuf> {
        let resolved_base = legacy_resolve(base)?;
        let mut out = base.to_path_buf();
        for seg in rel.split('/').filter(|s| !s.is_empty()) {
            out.push(seg);
            if let Ok(meta) = std::fs::symlink_metadata(&out) {
                let canon = crate::path_utils::canonicalize_clean(&out)?;
                if !canon.starts_with(&resolved_base) || canon == resolved_base {
                    bail!("escapes root");
                }
                let _ = meta;
            }
        }
        legacy_verify(base, &resolved_base, &out)?;
        out.set_extension("strm");
        let resolved_base2 = legacy_resolve(base)?;
        legacy_verify(base, &resolved_base2, &out)?;
        Ok(out)
    }

    let tmp = tempfile::tempdir().unwrap();
    let base = tmp.path().join("strm_bench_legacy");
    std::fs::create_dir_all(&base).unwrap();

    let mut rel_paths = Vec::with_capacity(10_000);
    for dir_idx in 0..200 {
        let dir_rel = format!("Show_{:03}/Season_01", dir_idx);
        std::fs::create_dir_all(base.join(&dir_rel)).unwrap();
        for ep_idx in 0..50 {
            rel_paths.push(format!("{}/S01E{:02}.mkv", dir_rel, ep_idx + 1));
        }
    }

    let t0 = std::time::Instant::now();
    let mut ok_count = 0usize;
    for rel in &rel_paths {
        let p = legacy_target_strm(&base, rel).unwrap();
        if p.extension().and_then(|e| e.to_str()) == Some("strm") {
            ok_count += 1;
        }
    }
    let elapsed = t0.elapsed();
    assert_eq!(ok_count, 10_000);
    println!(
        "[bench_legacy_double_pass_10k_paths] validated {} paths in {:?} ({:.2} us/path)",
        ok_count,
        elapsed,
        elapsed.as_secs_f64() * 1_000_000.0 / ok_count as f64
    );
}

#[test]
fn test_scoped_root_validator_in_root_symlink_and_case_variant_base() {
    let tmp = tempfile::tempdir().unwrap();
    let base = tmp.path().join("MediaRoot");
    let target_dir = base.join("RealShow");
    std::fs::create_dir_all(&target_dir).unwrap();
    let target_file = target_dir.join("ep1.strm");
    std::fs::write(&target_file, "http://example.com/1").unwrap();

    #[cfg(unix)]
    let symlink_created = {
        use std::os::unix::fs::symlink;
        symlink(&target_dir, base.join("LinkShow")).is_ok()
            && symlink(&base, base.join("SelfLink")).is_ok()
    };

    #[cfg(windows)]
    let symlink_created = {
        use std::os::windows::fs::symlink_dir;
        symlink_dir(&target_dir, base.join("LinkShow")).is_ok()
            && symlink_dir(&base, base.join("SelfLink")).is_ok()
    };

    if !symlink_created {
        return;
    }

    let mut validator = ScopedRootValidator::new(&base).unwrap();

    // In-root directory symlink must be accepted while a symlink pointing to the root itself is rejected.
    let joined = validator.safe_join("LinkShow/ep1.strm").unwrap();
    assert_eq!(joined, base.join("LinkShow").join("ep1.strm"));
    assert!(validator.safe_join("SelfLink/ep1.strm").is_err());

    // On case-insensitive platforms (Windows and macOS), differing casing between resolved_base
    // and canonicalized symlink target must still be accepted as in-root.
    #[cfg(any(windows, target_os = "macos"))]
    {
        let mut case_validator = ScopedRootValidator::new(&base).unwrap();
        let lower_base = case_validator
            .resolved_base()
            .to_string_lossy()
            .to_lowercase();
        case_validator.set_resolved_base_for_test(PathBuf::from(lower_base));

        let ok = case_validator.safe_join("LinkShow/ep1.strm").unwrap();
        assert_eq!(ok, base.join("LinkShow").join("ep1.strm"));
        assert!(case_validator.safe_join("SelfLink/ep1.strm").is_err());
    }
}

#[test]
fn test_cloud_url_codec_round_trip_all_link_types_and_boundaries() {
    let sample_path = "/pilipili/工作细胞 #01?特别篇 100%/S01E01 [2160p].mkv";

    let cases = [
        (
            CloudLinkType::Cd2,
            "http://192.168.1.10:19798/",
            "",
            "/static/http/192.168.1.10:19798/False/",
        ),
        (
            CloudLinkType::Cd2,
            "http://192.168.1.10:19798",
            "custom/cd2",
            "/custom/cd2/",
        ),
        (CloudLinkType::Alist, "https://alist.example.com/", "", "/d"),
        (
            CloudLinkType::Alist,
            "https://alist.example.com",
            "/p/openlist/",
            "/p/openlist",
        ),
        (
            CloudLinkType::FastembyRedia,
            "http://10.0.0.2:9025/",
            "api/v1/drive/gd_helper/",
            "/api/v1/drive/gd_helper",
        ),
        (CloudLinkType::Custom, "https://cdn.example.com/", "", ""),
        (
            CloudLinkType::Custom,
            "https://cdn.example.com",
            "/stream/v2/",
            "/stream/v2",
        ),
    ];

    for (link_type, base, suffix, expected_prefix) in cases {
        let codec = CloudUrlCodec::new(link_type, base, suffix);
        assert_eq!(codec.intermediate_prefix, expected_prefix);

        let url = codec.format_url(sample_path);
        assert_eq!(
            codec.parse_cloud_path(&url).as_deref(),
            Some(sample_path),
            "round-trip failed for {:?} suffix={}",
            link_type,
            suffix
        );

        let with_query_and_fragment = format!("{}?sign=xyz&exp=123#t=30", url);
        assert_eq!(
            codec.parse_cloud_path(&with_query_and_fragment).as_deref(),
            Some(sample_path),
            "query/fragment stripping failed for {:?} suffix={}",
            link_type,
            suffix
        );
    }

    // Segment boundary check: /d must not match /downloads.
    let alist_codec = CloudUrlCodec::new(CloudLinkType::Alist, "https://alist.example.com", "");
    assert_eq!(
        alist_codec.parse_cloud_path("https://alist.example.com/downloads/Movie.mkv"),
        None
    );
    // Base URL boundary check: port 5244 must not match port 52440.
    let port_codec = CloudUrlCodec::new(CloudLinkType::Alist, "http://127.0.0.1:5244", "/d");
    assert_eq!(
        port_codec.parse_cloud_path("http://127.0.0.1:52440/d/Movie.mkv"),
        None
    );
}

#[test]
fn test_write_strm_if_changed_atomic_overwrite_and_no_leftover_tmp_files() {
    let tmp = tempfile::tempdir().unwrap();
    let strm_dir = tmp.path().join("Movies");
    let strm_path = strm_dir.join("Inception.strm");

    assert_eq!(
        write_strm_if_changed(&strm_path, "http://example.com/v1.mkv", false, true).unwrap(),
        StrmWriteOutcome::Created
    );
    assert!(!strm_path.exists());

    assert_eq!(
        write_strm_if_changed(&strm_path, "http://example.com/v1.mkv", false, false).unwrap(),
        StrmWriteOutcome::Created
    );
    assert_eq!(
        std::fs::read_to_string(&strm_path).unwrap(),
        "http://example.com/v1.mkv"
    );

    assert_eq!(
        write_strm_if_changed(&strm_path, "http://example.com/v1.mkv\n", false, false).unwrap(),
        StrmWriteOutcome::Unchanged
    );

    assert_eq!(
        write_strm_if_changed(&strm_path, "http://example.com/v2.mkv", false, false).unwrap(),
        StrmWriteOutcome::Updated
    );
    assert_eq!(
        std::fs::read_to_string(&strm_path).unwrap(),
        "http://example.com/v2.mkv"
    );

    let leftover_tmps: Vec<_> = std::fs::read_dir(&strm_dir)
        .unwrap()
        .flatten()
        .filter(|e| {
            let n = e.file_name().to_string_lossy().to_string();
            n.starts_with(crate::path_utils::ATOMIC_TMP_FILE_PREFIX)
                && n.ends_with(crate::path_utils::ATOMIC_TMP_FILE_SUFFIX)
        })
        .collect();
    assert!(
        leftover_tmps.is_empty(),
        "atomic STRM writes must not leave sibling temp files behind: {:?}",
        leftover_tmps
    );
}

#[test]
fn test_windows_local_sanitization_before_validation_and_url_separation() {
    let tmp = tempfile::tempdir().unwrap();
    let base = tmp.path().join("strm_win");
    std::fs::create_dir_all(&base).unwrap();

    let mut validator = ScopedRootValidator::new(&base).unwrap();

    // Windows mode transforms prefix-like colons, NTFS-illegal chars, trailing dots/spaces, and DOS names.
    let strm_path = validator
        .target_strm_path_with_mode("A: Movie/Who?/Mr./Title /CON.mkv", true)
        .unwrap();
    assert_eq!(
        strm_path,
        base.join("A\u{FF1A} Movie")
            .join("Who\u{FF1F}")
            .join("Mr\u{FF0E}")
            .join("Title\u{2420}")
            .join("_CON.strm")
    );

    let meta_path = validator
        .safe_join_with_mode(r#"Mission: Impossible/NUL.txt"#, true)
        .unwrap();
    assert_eq!(
        meta_path,
        base.join("Mission\u{FF1A} Impossible").join("_NUL.txt")
    );

    let lpt_strm = validator
        .target_strm_path_with_mode("Show/lpt1.mkv", true)
        .unwrap();
    assert_eq!(lpt_strm, base.join("Show").join("_lpt1.strm"));

    // Traversal, absolute, NUL, and empty paths remain rejected in Windows mode.
    for bad in [
        r"..\canary.mkv",
        "../canary.mkv",
        "..",
        ".",
        "a/../../b.mkv",
        "a/./b.mkv",
        "/etc/passwd",
        r"\windows\system32",
        "//server/share/a.mkv",
        "C:",
        "C:/foo.mkv",
        r"C:\foo.mkv",
        "good/bad\0name.mkv",
        "good/line\nbreak.mkv",
        "",
    ] {
        assert!(
            validator.safe_join_with_mode(bad, true).is_err(),
            "Windows safe_join must reject '{}'",
            bad
        );
        assert!(
            validator.target_strm_path_with_mode(bad, true).is_err(),
            "Windows target_strm_path must reject '{}'",
            bad
        );
    }

    // Cloud mode keeps canonical Drive paths untouched even when Windows local sanitization is enabled.
    let cloud_task = sample_task(StrmMode::Cloud, CloudLinkType::Alist);
    let cloud_url = build_strm_content_with_windows_local(
        &cloud_task,
        "/pilipili/Mission: Impossible/Who?/Mr./CON.mkv",
        "Mission: Impossible/Who?/Mr./CON.mkv",
        true,
    );
    assert_eq!(
        cloud_url,
        "http://192.168.1.10:5244/d/pilipili/Mission:%20Impossible/Who%3F/Mr./CON.mkv"
    );

    // Local mode on Windows aligns local mount segments with Rclone Windows encoding.
    let mut local_task = sample_task(StrmMode::Local, CloudLinkType::Alist);
    local_task.local_mount_root = r"Z:\rclone\pilipili".into();
    let local_win = build_strm_content_with_windows_local(
        &local_task,
        "/pilipili/Mission: Impossible/Who?/Mr./CON.mkv",
        "Mission: Impossible/Who?/Mr./CON.mkv",
        true,
    );
    assert_eq!(
        local_win,
        r"Z:\rclone\pilipili\Mission： Impossible\Who？\Mr．\_CON.mkv"
    );

    // Unix mode leaves local mount segments untouched.
    let mut unix_local_task = sample_task(StrmMode::Local, CloudLinkType::Alist);
    unix_local_task.local_mount_root = "/mnt/rclone/pilipili".into();
    let local_unix = build_strm_content_with_windows_local(
        &unix_local_task,
        "/pilipili/Mission: Impossible/CON.mkv",
        "Mission: Impossible/CON.mkv",
        false,
    );
    assert_eq!(
        local_unix,
        "/mnt/rclone/pilipili/Mission: Impossible/CON.mkv"
    );
}

#[cfg(windows)]
#[test]
fn test_windows_long_path_write_strm_if_changed() {
    let tmp = tempfile::tempdir().unwrap();
    let mut deep = tmp.path().to_path_buf();
    for i in 0..6 {
        deep.push(format!("anime_season_{}_{}", i, "s".repeat(42)));
    }
    let strm_path = deep.join("episode_01_long_path.strm");
    assert!(
        strm_path.to_string_lossy().encode_utf16().count() > 260,
        "target STRM path must exceed MAX_PATH: {}",
        strm_path.display()
    );

    assert_eq!(
        write_strm_if_changed(&strm_path, "http://example.com/ep01.mkv", false, false).unwrap(),
        StrmWriteOutcome::Created
    );
    assert_eq!(
        write_strm_if_changed(&strm_path, "http://example.com/ep01.mkv", false, false).unwrap(),
        StrmWriteOutcome::Unchanged
    );
    assert_eq!(
        write_strm_if_changed(&strm_path, "http://example.com/ep01_v2.mkv", false, false).unwrap(),
        StrmWriteOutcome::Updated
    );
    assert_eq!(
        std::fs::read_to_string(crate::path_utils::to_windows_io_path(&strm_path)).unwrap(),
        "http://example.com/ep01_v2.mkv"
    );
}

#[test]
fn test_strm_strip_prefix_boundaries_and_multidot_or_extensionless_filenames() {
    // Prefix stripping must respect path segment boundaries.
    let mut task = sample_task(StrmMode::Cloud, CloudLinkType::Alist);
    task.strm_strip_prefix = "/pilipili".into();
    assert_eq!(
        build_strm_content(
            &task,
            "/pilipili_backup/Anime/S01E01.mkv",
            "Anime/S01E01.mkv"
        ),
        "http://192.168.1.10:5244/d/pilipili_backup/Anime/S01E01.mkv"
    );

    // Trailing slash and backslash prefixes normalize and strip cleanly.
    task.strm_strip_prefix = "/pilipili/".into();
    assert_eq!(
        build_strm_content(&task, "/pilipili/Anime/S01E01.mkv", "Anime/S01E01.mkv"),
        "http://192.168.1.10:5244/d/Anime/S01E01.mkv"
    );
    task.strm_strip_prefix = r"\pilipili".into();
    assert_eq!(
        build_strm_content(&task, r"\pilipili\Anime\S01E01.mkv", "Anime/S01E01.mkv"),
        "http://192.168.1.10:5244/d/Anime/S01E01.mkv"
    );

    // Multi-dot and extensionless filenames map cleanly to `.strm` targets inside root.
    let tmp = tempfile::tempdir().unwrap();
    let base = tmp.path().join("strm_names");
    std::fs::create_dir_all(&base).unwrap();

    let multi_dot = target_strm_file_path(&base, "Movies/Dune.2024.2160p.HDR.mkv").unwrap();
    assert_eq!(
        multi_dot,
        base.join("Movies").join("Dune.2024.2160p.HDR.strm")
    );
    let no_ext = target_strm_file_path(&base, "Movies/Episode01").unwrap();
    assert_eq!(no_ext, base.join("Movies").join("Episode01.strm"));
}
