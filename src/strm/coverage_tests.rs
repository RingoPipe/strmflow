use super::*;
use crate::models::*;

fn fixture_task(mode: StrmMode, link_type: CloudLinkType) -> SyncTask {
    SyncTask {
        id: "t-cov".into(),
        name: "Coverage".into(),
        enabled: true,
        drive_id: "d1".into(),
        cloud_monitor_path: "/media".into(),
        cloud_monitor_folder_id: "d1".into(),
        local_mount_root: "/mnt/rclone/media".into(),
        strm_output_dir: "/strm/media".into(),
        folder_mappings: Vec::new(),
        mount_check_group_id: String::new(),
        realtime_webhook_enabled: true,
        poll_interval_seconds: 0,
        full_sync_interval_hours: 0,
        num_threads: 2,
        meta_download_cap: 0,
        meta_upload_streams: 0,
        meta_upload_cap: 0,
        strm_mode: mode,
        cloud_link_type: link_type,
        cloud_base_url: "https://cloud.example.com".into(),
        cloud_url_suffix: String::new(),
        strm_strip_prefix: String::new(),
        strm_exts: ".mkv;.mp4".into(),
        min_video_size_mb: 15,
        exclude_keywords: String::new(),
        skip_bdmv_fragments: true,
        force_overwrite_strm: false,
        download_missing_meta: false,
        meta_download_source: MetaDownloadSource::DriveApi,
        meta_exts: ".nfo;.jpg".into(),
        max_meta_size_mb: 100,
        oversized_meta_approval_enabled: false,
        conflict_policy: MetaConflictPolicy::KeepLocal,
        local_only_policy: MetaLocalOnlyPolicy::KeepUnlessCloudDeleted,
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
    }
}

#[test]
fn test_encode_url_path_preserving_slashes_edge_cases() {
    assert_eq!(encode_url_path_preserving_slashes(""), "");
    assert_eq!(encode_url_path_preserving_slashes("/"), "/");
    assert_eq!(encode_url_path_preserving_slashes("///"), "/");
    assert_eq!(
        encode_url_path_preserving_slashes(r"Anime\Season 1\Ep 01.mkv"),
        "Anime/Season%201/Ep%2001.mkv"
    );
    assert_eq!(
        encode_url_path_preserving_slashes("//a///b//c.mkv"),
        "/a/b/c.mkv"
    );
    assert_eq!(
        encode_url_path_preserving_slashes("/a \"#%<>?`{}[]\t\x01/b.mkv"),
        "/a%20%22%23%25%3C%3E%3F%60%7B%7D%5B%5D%09%01/b.mkv"
    );
}

#[test]
fn test_cloud_url_codec_prefix_normalization_and_parse_boundaries() {
    // CD2 with https default suffix and backslash custom suffix.
    let cd2_https = CloudUrlCodec::new(CloudLinkType::Cd2, "https://cd2.example.com/", "");
    assert_eq!(
        cd2_https.intermediate_prefix,
        "/static/https/cd2.example.com/False/"
    );
    assert_eq!(cd2_https.encode_mode, CloudUrlEncodeMode::Cd2Full);
    assert_eq!(
        cd2_https.format_url("a:b@c&d=e+f$g,h;i.mkv"),
        "https://cd2.example.com/static/https/cd2.example.com/False/%2Fa%3Ab%40c%26d%3De%2Bf%24g%2Ch%3Bi.mkv"
    );
    assert_eq!(
        cd2_https
            .parse_cloud_path("https://cd2.example.com/static/https/cd2.example.com/False")
            .as_deref(),
        Some("/")
    );

    let cd2_custom = CloudUrlCodec::new(
        CloudLinkType::Cd2,
        "http://127.0.0.1:19798",
        r"  \custom\prefix  ",
    );
    assert_eq!(cd2_custom.intermediate_prefix, "/custom/prefix/");

    // Alist suffix normalization: "/" becomes "", "p/openlist/" becomes "/p/openlist".
    let alist_root = CloudUrlCodec::new(CloudLinkType::Alist, "https://alist.example.com", "/");
    assert_eq!(alist_root.intermediate_prefix, "");
    assert_eq!(
        alist_root
            .parse_cloud_path("https://alist.example.com?sign=abc")
            .as_deref(),
        Some("/")
    );
    assert_eq!(
        alist_root
            .parse_cloud_path("https://alist.example.com#frag")
            .as_deref(),
        Some("/")
    );

    let alist_default =
        CloudUrlCodec::new(CloudLinkType::Alist, "https://alist.example.com", "/d/");
    assert_eq!(alist_default.intermediate_prefix, "/d");
    assert_eq!(
        alist_default
            .parse_cloud_path("https://alist.example.com/d")
            .as_deref(),
        Some("/")
    );
    assert_eq!(
        alist_default
            .parse_cloud_path("https://alist.example.com/d/dir%5Csub/ep.mkv")
            .as_deref(),
        Some("/dir/sub/ep.mkv")
    );
    // Invalid UTF-8 percent sequence decodes lossily without panicking.
    let lossy = alist_default
        .parse_cloud_path("https://alist.example.com/d/%FF%FE.mkv")
        .unwrap();
    assert!(lossy.starts_with('/'));
    assert!(lossy.ends_with(".mkv"));

    // Empty base URL or non-matching base URL returns None.
    let empty_base = CloudUrlCodec::new(CloudLinkType::Custom, "   ", "/v1");
    assert_eq!(
        empty_base.parse_cloud_path("https://example.com/v1/a.mkv"),
        None
    );
    assert_eq!(
        alist_default.parse_cloud_path("https://other.example.com/d/a.mkv"),
        None
    );

    // CloudUrlCodec::from_task picks up task fields.
    let mut task = fixture_task(StrmMode::Cloud, CloudLinkType::FastembyRedia);
    task.cloud_base_url = "https://fast.example.com/".into();
    task.cloud_url_suffix = "api/stream/".into();
    let from_task = CloudUrlCodec::from_task(&task);
    assert_eq!(from_task.base_url, "https://fast.example.com");
    assert_eq!(from_task.intermediate_prefix, "/api/stream");
}

#[test]
fn test_build_strm_content_local_separators_and_cloud_strip_prefix() {
    let mut local_unix = fixture_task(StrmMode::Local, CloudLinkType::Alist);
    local_unix.local_mount_root = "/mnt/rclone/media///".into();
    assert_eq!(
        build_strm_content_with_windows_local(
            &local_unix,
            "/media/Show/S01/E01.mkv",
            r"\\Show\S01\E01.mkv",
            false
        ),
        "/mnt/rclone/media/Show/S01/E01.mkv"
    );

    let mut local_win = fixture_task(StrmMode::Local, CloudLinkType::Alist);
    local_win.local_mount_root = r"Z:\rclone\media\\".into();
    assert_eq!(
        build_strm_content_with_windows_local(
            &local_win,
            "/media/Show/S01/E01.mkv",
            "/Show/S01/E01.mkv",
            false
        ),
        r"Z:\rclone\media\Show\S01\E01.mkv"
    );

    let mut cloud = fixture_task(StrmMode::Cloud, CloudLinkType::Custom);
    cloud.cloud_base_url = "https://cdn.example.com".into();
    cloud.cloud_url_suffix = "/play".into();
    cloud.strm_strip_prefix = r"  \mnt\cloud  ".into();
    assert_eq!(
        build_strm_content(&cloud, r"\mnt\cloud\Movies\A.mkv", "Movies/A.mkv"),
        "https://cdn.example.com/play/Movies/A.mkv"
    );

    // Non-matching strip prefix keeps the full source path intact.
    cloud.strm_strip_prefix = "/other".into();
    assert_eq!(
        build_strm_content(&cloud, "/mnt/cloud/Movies/A.mkv", "Movies/A.mkv"),
        "https://cdn.example.com/play/mnt/cloud/Movies/A.mkv"
    );

    // Strip prefix equal to entire source path normalizes to "/".
    cloud.strm_strip_prefix = "/mnt/cloud".into();
    assert_eq!(
        build_strm_content(&cloud, "/mnt/cloud", ""),
        "https://cdn.example.com/play/"
    );
}

#[test]
fn test_filter_helpers_extensions_keywords_and_disc_fragments() {
    let exts = parse_ext_set(" .MKV ; mp4，; , avi ； .TS  ");
    assert!(exts.contains(".mkv"));
    assert!(exts.contains(".avi"));
    assert!(exts.contains(".ts"));
    assert!(parse_ext_set("   ;; , ").is_empty());

    let clean_exts = parse_ext_set("mkv; .MP4, mov ； webm");
    assert_eq!(clean_exts.len(), 4);
    assert!(clean_exts.contains(".mkv"));
    assert!(clean_exts.contains(".mp4"));
    assert!(clean_exts.contains(".mov"));
    assert!(clean_exts.contains(".webm"));

    let kws = parse_keywords(" Sample ； 预告片 ;  Behind The Scenes ; ");
    assert_eq!(kws, vec!["sample", "预告片", "behind the scenes"]);
    assert!(parse_keywords(" ; ； ").is_empty());

    assert_eq!(file_ext_lower("Movie.2024.1080p.MKV"), ".mkv");
    assert_eq!(file_ext_lower("README"), "");
    assert_eq!(file_ext_lower(".gitignore"), "");
    assert_eq!(file_ext_lower(""), "");

    for frag in [
        "Disc/BDMV/STREAM/00001.m2ts",
        "Disc/bdmv/clipinf/00001.clpi",
        r"Disc\BDMV\PLAYLIST\00000.mpls",
        "Disc/BDMV/BACKUP/index.bdmv",
        "BDMV/STREAM/00000.m2ts",
        r"DVD\VIDEO_TS\VTS_01_1.VOB",
    ] {
        assert!(
            is_bdmv_or_dvd_fragment(frag),
            "expected disc fragment match for {:?}",
            frag
        );
    }
    for non_frag in [
        "BDMV_extra/00001.m2ts",
        "Show/VIDEO_TS_backup/ep01.mkv",
        "Movies/Inception.mkv",
    ] {
        assert!(
            !is_bdmv_or_dvd_fragment(non_frag),
            "unexpected disc fragment match for {:?}",
            non_frag
        );
    }

    assert!(!is_excluded_by_keywords("Show/sample.mkv", &[]));
    assert!(is_excluded_by_keywords("Show/SAMPLE_Clip.mkv", &kws));
    assert!(is_excluded_by_keywords("Show/正式预告片.mp4", &kws));
    assert!(is_excluded_by_keywords("Show/Behind The Scenes.mkv", &kws));
    assert!(!is_excluded_by_keywords("Show/S01E01.mkv", &kws));
}

#[tokio::test]
async fn test_strm_io_dry_run_non_utf8_and_batch_error_caching() {
    let tmp = tempfile::tempdir().unwrap();
    let strm_path = tmp.path().join("Show").join("Ep01.strm");

    // Create initial file, then check dry-run outcomes without mutating disk.
    assert_eq!(
        write_strm_if_changed(&strm_path, "https://example.com/v1.mkv", false, false).unwrap(),
        StrmWriteOutcome::Created
    );
    assert_eq!(
        write_strm_if_changed(&strm_path, "https://example.com/v1.mkv", false, true).unwrap(),
        StrmWriteOutcome::Unchanged
    );
    assert_eq!(
        write_strm_if_changed(&strm_path, "https://example.com/v1.mkv", true, true).unwrap(),
        StrmWriteOutcome::Updated
    );
    assert_eq!(
        write_strm_if_changed(&strm_path, "https://example.com/v2.mkv", false, true).unwrap(),
        StrmWriteOutcome::Updated
    );
    assert_eq!(
        std::fs::read_to_string(&strm_path).unwrap(),
        "https://example.com/v1.mkv"
    );

    // Existing file with invalid UTF-8 bytes falls through to atomic overwrite.
    std::fs::write(&strm_path, [0xFFu8, 0xFE, 0x00]).unwrap();
    assert_eq!(
        write_strm_if_changed(&strm_path, "https://example.com/v3.mkv", false, false).unwrap(),
        StrmWriteOutcome::Updated
    );
    assert_eq!(
        std::fs::read_to_string(&strm_path).unwrap(),
        "https://example.com/v3.mkv"
    );

    // Batch validation: empty input, multiple valid roots, and repeated invalid root caching.
    let empty_batch = validate_target_strm_paths_batch_async(Vec::new())
        .await
        .unwrap();
    assert!(empty_batch.is_empty());

    let root_a = tmp.path().join("root_a");
    let root_b = tmp.path().join("root_b");
    std::fs::create_dir_all(&root_a).unwrap();
    std::fs::create_dir_all(&root_b).unwrap();
    let invalid_root = PathBuf::from("invalid\0root");

    let batch = validate_target_strm_paths_batch_async(vec![
        (root_a.clone(), "ShowA/Ep01.mkv".into()),
        (root_b.clone(), "ShowB/Ep01.mkv".into()),
        (invalid_root.clone(), "ShowC/Ep01.mkv".into()),
        (invalid_root, "ShowC/Ep02.mkv".into()),
    ])
    .await
    .unwrap();
    assert_eq!(batch.len(), 4);
    assert_eq!(
        batch[0].as_ref().unwrap(),
        &root_a.join("ShowA").join("Ep01.strm")
    );
    assert_eq!(
        batch[1].as_ref().unwrap(),
        &root_b.join("ShowB").join("Ep01.strm")
    );
    assert!(batch[2].is_err());
    assert!(batch[3].is_err());
}

#[test]
fn test_cloud_url_codec_and_content_additional_edge_cases() {
    // Backslash-only paths in encode_url_path_preserving_slashes.
    assert_eq!(encode_url_path_preserving_slashes(r"\"), "/");
    assert_eq!(encode_url_path_preserving_slashes(r"\\\"), "/");

    // CD2 non-matching prefix returns None; bare prefix with query/fragment returns "/".
    let cd2 = CloudUrlCodec::new(
        CloudLinkType::Cd2,
        "http://127.0.0.1:19798///",
        "/custom/cd2/",
    );
    assert_eq!(cd2.base_url, "http://127.0.0.1:19798");
    assert_eq!(cd2.intermediate_prefix, "/custom/cd2/");
    assert_eq!(
        cd2.parse_cloud_path("http://127.0.0.1:19798/other/prefix/%2Fa.mkv"),
        None
    );
    assert_eq!(
        cd2.parse_cloud_path("http://127.0.0.1:19798/custom/cd2?token=1#top")
            .as_deref(),
        Some("/")
    );

    // Alist whitespace-only and backslash suffixes.
    let alist_ws = CloudUrlCodec::new(CloudLinkType::Alist, "https://alist.example.com", "   ");
    assert_eq!(alist_ws.intermediate_prefix, "/d");
    let alist_bs = CloudUrlCodec::new(
        CloudLinkType::Alist,
        "https://alist.example.com",
        r"\p\openlist\",
    );
    assert_eq!(alist_bs.intermediate_prefix, "/p/openlist");

    // FastembyRedia empty/root suffix normalization.
    let fast_empty =
        CloudUrlCodec::new(CloudLinkType::FastembyRedia, "https://fast.example.com", "");
    assert_eq!(fast_empty.intermediate_prefix, "");
    let fast_slash = CloudUrlCodec::new(
        CloudLinkType::FastembyRedia,
        "https://fast.example.com",
        "/",
    );
    assert_eq!(fast_slash.intermediate_prefix, "");

    // Custom bare base URL, domain-spoof boundary, prefix segment boundary, and percent-encoded #/? preservation.
    let custom_root = CloudUrlCodec::new(CloudLinkType::Custom, "https://cdn.example.com", "");
    assert_eq!(
        custom_root
            .parse_cloud_path("https://cdn.example.com")
            .as_deref(),
        Some("/")
    );
    assert_eq!(
        custom_root.parse_cloud_path("https://cdn.example.com.evil.com/a.mkv"),
        None
    );
    assert_eq!(
        custom_root
            .parse_cloud_path("https://cdn.example.com/Show/%2301%3FSpecial.mkv?sign=1#t=5")
            .as_deref(),
        Some("/Show/#01?Special.mkv")
    );

    let custom_v1 = CloudUrlCodec::new(CloudLinkType::Custom, "https://cdn.example.com", "/v1");
    assert_eq!(
        custom_v1.parse_cloud_path("https://cdn.example.com/v10/file.mkv"),
        None
    );

    // Local mode with Unix mount root + Windows sanitization enabled.
    let mut local_unix = fixture_task(StrmMode::Local, CloudLinkType::Alist);
    local_unix.local_mount_root = "/mnt/rclone/media/".into();
    assert_eq!(
        build_strm_content_with_windows_local(
            &local_unix,
            "/media/A: B/CON.mkv",
            "A: B/CON.mkv",
            true
        ),
        "/mnt/rclone/media/A\u{FF1A} B/_CON.mkv"
    );

    // Cloud mode without leading slash and with trailing-slash strm_strip_prefix.
    let mut cloud = fixture_task(StrmMode::Cloud, CloudLinkType::Custom);
    cloud.cloud_base_url = "https://cdn.example.com".into();
    cloud.cloud_url_suffix = "/play".into();
    cloud.strm_strip_prefix = String::new();
    assert_eq!(
        build_strm_content(&cloud, "Movies/A.mkv", "Movies/A.mkv"),
        "https://cdn.example.com/play/Movies/A.mkv"
    );
    cloud.strm_strip_prefix = "/mnt/cloud/".into();
    assert_eq!(
        build_strm_content(&cloud, "/mnt/cloud/Movies/A.mkv", "Movies/A.mkv"),
        "https://cdn.example.com/play/Movies/A.mkv"
    );
}

#[test]
fn test_filter_edge_cases_multidot_parent_dir_and_case_variants() {
    assert_eq!(file_ext_lower("Show.S01E01.1080p.HDR.MKV"), ".mkv");
    assert_eq!(file_ext_lower("movie."), ".");
    assert_eq!(file_ext_lower("dir.v1/file"), "");
    assert_eq!(file_ext_lower("孤独摇滚.MP4"), ".mp4");

    assert!(is_bdmv_or_dvd_fragment(r"bdmv\stream\00000.m2ts"));
    assert!(is_bdmv_or_dvd_fragment(r"movie\video_ts\vts_01_0.vob"));
    assert!(!is_bdmv_or_dvd_fragment(""));

    let kws = parse_keywords("sample;预告片");
    assert!(!is_excluded_by_keywords("", &kws));
}

#[tokio::test]
async fn test_strm_io_whitespace_equivalence_directory_error_and_async_rejection() {
    let tmp = tempfile::tempdir().unwrap();
    let strm_path = tmp.path().join("Show").join("Ep02.strm");

    assert_eq!(
        write_strm_if_changed(&strm_path, "https://example.com/v1.mkv\r\n", false, false).unwrap(),
        StrmWriteOutcome::Created
    );
    assert_eq!(
        write_strm_if_changed(&strm_path, "  https://example.com/v1.mkv  ", false, false).unwrap(),
        StrmWriteOutcome::Unchanged
    );
    assert_eq!(
        write_strm_if_changed(&strm_path, "  https://example.com/v1.mkv  ", true, false).unwrap(),
        StrmWriteOutcome::Updated
    );

    // Writing to an existing directory returns an error.
    let dir_target = tmp.path().join("existing_dir");
    std::fs::create_dir(&dir_target).unwrap();
    assert!(
        write_strm_if_changed(&dir_target, "https://example.com/v1.mkv", false, false).is_err()
    );

    // Async path helpers propagate traversal rejection errors.
    let root = tmp.path().join("root");
    std::fs::create_dir_all(&root).unwrap();
    assert!(
        safe_join_under_root_async(root.clone(), "../escape.mkv".into())
            .await
            .is_err()
    );
    assert!(target_strm_file_path_async(root, "../escape.mkv".into())
        .await
        .is_err());
}

#[test]
fn test_strm_hardening_cloud_url_traversal_strip_prefix_boundary_and_oversized_file() {
    let alist = CloudUrlCodec::new(CloudLinkType::Alist, "https://alist.example.com", "/d");
    for malicious in [
        "https://alist.example.com/d/movies/%2e%2e/secret.mkv",
        "https://alist.example.com/d/movies/./secret.mkv",
        "https://alist.example.com/d/movies/file%00.mkv",
        "https://alist.example.com/d/movies/file%0Ainjected.mkv",
        "https://alist.example.com/d/movies/..%5Csecret.mkv",
    ] {
        assert_eq!(
            alist.parse_cloud_path(malicious),
            None,
            "expected parse_cloud_path to reject {:?}",
            malicious
        );
    }

    let mut cloud = fixture_task(StrmMode::Cloud, CloudLinkType::Custom);
    cloud.cloud_base_url = "https://cdn.example.com".into();
    cloud.cloud_url_suffix = "/play".into();
    cloud.strm_strip_prefix = "/media".into();
    assert_eq!(
        build_strm_content(&cloud, "/media/Movies/A.mkv", "Movies/A.mkv"),
        "https://cdn.example.com/play/Movies/A.mkv"
    );
    assert_eq!(
        build_strm_content(&cloud, "/media2/Movies/A.mkv", "Movies/A.mkv"),
        "https://cdn.example.com/play/media2/Movies/A.mkv"
    );

    let tmp = tempfile::tempdir().unwrap();
    let oversized_strm = tmp.path().join("huge.strm");
    std::fs::write(&oversized_strm, "x".repeat(70 * 1024)).unwrap();
    assert_eq!(
        write_strm_if_changed(
            &oversized_strm,
            "https://cdn.example.com/a.mkv",
            false,
            false
        )
        .unwrap(),
        StrmWriteOutcome::Updated
    );
    assert_eq!(
        std::fs::read_to_string(&oversized_strm).unwrap(),
        "https://cdn.example.com/a.mkv"
    );

    #[cfg(unix)]
    {
        use std::os::unix::fs::symlink;
        let real_target = tmp.path().join("outside.txt");
        std::fs::write(&real_target, "keep").unwrap();
        let link_strm = tmp.path().join("link.strm");
        symlink(&real_target, &link_strm).unwrap();
        assert!(
            write_strm_if_changed(&link_strm, "https://cdn.example.com/a.mkv", false, false)
                .is_err()
        );
        assert_eq!(std::fs::read_to_string(&real_target).unwrap(), "keep");
    }
}

#[test]
fn test_strm_filter_and_io_hardening_edge_cases() {
    // Bare dots and fullwidth commas/whitespace in extension sets.
    let exts = parse_ext_set(" . ; ... ; .MKV，mp4\t\n.ts ");
    assert_eq!(exts.len(), 3);
    assert!(exts.contains(".mkv"));
    assert!(exts.contains(".mp4"));
    assert!(exts.contains(".ts"));
    assert!(!exts.contains("."));

    // Root-level BDMV and VIDEO_TS disc fragments without a parent folder.
    for root_frag in [
        "BDMV/CLIPINF/00001.clpi",
        "BDMV/PLAYLIST/00000.mpls",
        "BDMV/BACKUP/index.bdmv",
        "VIDEO_TS/VTS_01_1.VOB",
        r"video_ts\vts_01_0.vob",
    ] {
        assert!(
            is_bdmv_or_dvd_fragment(root_frag),
            "expected root-level disc fragment match for {:?}",
            root_frag
        );
    }

    // Empty keywords must never exclude all files; mixed-case direct keywords match case-insensitively.
    assert!(!is_excluded_by_keywords(
        "Show/S01E01.mkv",
        &[String::new()]
    ));
    assert!(is_excluded_by_keywords(
        "Show/sample_clip.mkv",
        &[String::new(), "SAMPLE".to_string()]
    ));

    // Directory target is rejected even on dry_run and leaves no temp files in parent.
    let tmp = tempfile::tempdir().unwrap();
    let dir_target = tmp.path().join("existing_dir.strm");
    std::fs::create_dir(&dir_target).unwrap();
    assert!(
        write_strm_if_changed(&dir_target, "https://cdn.example.com/a.mkv", false, true).is_err()
    );
    assert!(
        write_strm_if_changed(&dir_target, "https://cdn.example.com/a.mkv", false, false).is_err()
    );
    let entries: Vec<_> = std::fs::read_dir(tmp.path())
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(entries, vec!["existing_dir.strm"]);
}
