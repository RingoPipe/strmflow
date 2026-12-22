use serde_json::json;
use std::collections::HashSet;
use strmflow::integrations::IntegrationDispatcher;
use strmflow::metadata::{
    evaluate_alive_metadata, extract_shared_episode_or_base_prefix, is_paired_to_stem,
    is_stream_tech_cache, AliveMetaDecision, AliveMetaInput,
};
use strmflow::models::{
    hash_password, is_password_hashed, is_truly_zero_byte_file, mask_email,
    parse_media_title_and_episode, validate_google_token_uri, verify_password, AccountPool,
    ActiveJob, AlistTarget, AppConfig, AuthConfig, CloudLinkType, CloudNode, CloudStatusRule,
    DriveDedupeOptions, DriveRecord, EmbyServerConfig, GoogleAccount, GoogleAuthType,
    LoggingConfig, MetaConflictPolicy, MetaDownloadSource, MetaLocalOnlyPolicy,
    OutboundWebhookConfig, PathRule, PoolScheduleStrategy, RcloneTarget, RegexMappingRule,
    SizeMismatchPolicy, StrmMode, SyncExecutionStats, SyncTask, TaskFolderMapping, WebhookFormat,
    WorkflowDefinition, WorkflowEdge, WorkflowErrorPolicy, DEFAULT_GOOGLE_TOKEN_URI,
};
use strmflow::path_confinement::join_rel_path;
use strmflow::path_utils::{is_strict_descendant_path, norm_slash_path, parent_slash_path};
use strmflow::strm::{
    build_strm_content, encode_url_path_preserving_slashes, file_ext_lower,
    is_bdmv_or_dvd_fragment, is_excluded_by_keywords, parse_ext_set, parse_keywords,
    safe_join_under_root, target_strm_file_path, write_strm_if_changed,
    write_strm_if_changed_async, StrmWriteOutcome,
};

fn base_sync_task(mode: StrmMode, link_type: CloudLinkType) -> SyncTask {
    SyncTask {
        id: "task-compat-1".to_string(),
        name: "CompatTask".to_string(),
        enabled: true,
        drive_id: "drv-1".to_string(),
        cloud_monitor_path: "/Library/Anime".to_string(),
        cloud_monitor_folder_id: "fld-1".to_string(),
        local_mount_root: "/mnt/rclone/Library/Anime".to_string(),
        strm_output_dir: "/Media/Anime".to_string(),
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
        cloud_base_url: "http://192.168.1.50:5244".to_string(),
        cloud_url_suffix: "/d/".to_string(),
        strm_strip_prefix: String::new(),
        strm_exts: ".mkv;.mp4".to_string(),
        min_video_size_mb: 10,
        exclude_keywords: "sample;预告".to_string(),
        skip_bdmv_fragments: true,
        force_overwrite_strm: false,
        download_missing_meta: true,
        meta_download_source: MetaDownloadSource::DriveApi,
        meta_exts: ".nfo;.jpg;.ass".to_string(),
        max_meta_size_mb: 100,
        oversized_meta_approval_enabled: true,
        conflict_policy: MetaConflictPolicy::KeepLocal,
        local_only_policy: MetaLocalOnlyPolicy::KeepUnlessCloudDeleted,
        upload_meta_whitelist: ".nfo;.jpg;.ass".to_string(),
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

// ============================================================================
// 1. STRM Content / URL Generation & Path Safety
// ============================================================================

#[test]
fn strm_local_mode_unix_and_windows_path_normalization() {
    let mut unix_task = base_sync_task(StrmMode::Local, CloudLinkType::Custom);
    unix_task.local_mount_root = "/mnt/rclone/Anime///".to_string();
    assert_eq!(
        build_strm_content(
            &unix_task,
            "/Library/Anime/孤独摇滚/S01E01.mkv",
            r"/\孤独摇滚\Season 1\S01E01 [1080p].mkv",
        ),
        "/mnt/rclone/Anime/孤独摇滚/Season 1/S01E01 [1080p].mkv"
    );

    let mut win_task = base_sync_task(StrmMode::Local, CloudLinkType::Custom);
    win_task.local_mount_root = r"Z:\CloudDrive\Anime\\".to_string();
    assert_eq!(
        build_strm_content(
            &win_task,
            "/Library/Anime/Frieren/S01E01.mkv",
            "/Frieren/Season 1/S01E01.mkv",
        ),
        r"Z:\CloudDrive\Anime\Frieren\Season 1\S01E01.mkv"
    );
}

#[test]
fn strm_cloud_modes_encoding_and_prefix_stripping() {
    // 1) CloudDrive2 with empty suffix -> auto-derived `/static/{scheme/host}/False/` and full encoding
    let mut cd2_task = base_sync_task(StrmMode::Cloud, CloudLinkType::Cd2);
    cd2_task.cloud_base_url = "https://cd2.example.com:19798/".to_string();
    cd2_task.cloud_url_suffix = String::new();
    cd2_task.strm_strip_prefix = "/strip_me".to_string();
    let cd2_url = build_strm_content(
        &cd2_task,
        r"\strip_me\Anime\A&B = C+D; #1? 100%, 孤独摇滚.mkv",
        "Anime/A&B = C+D; #1? 100%, 孤独摇滚.mkv",
    );
    assert_eq!(
        cd2_url,
        "https://cd2.example.com:19798/static/https/cd2.example.com:19798/False/%2FAnime%2FA%26B%20%3D%20C%2BD%3B%20%231%3F%20100%25%2C%20%E5%AD%A4%E7%8B%AC%E6%91%87%E6%BB%9A.mkv"
    );

    // 2) CloudDrive2 with custom suffix lacking leading/trailing slashes
    cd2_task.cloud_url_suffix = "static/custom/True".to_string();
    cd2_task.strm_strip_prefix = String::new();
    let cd2_custom = build_strm_content(&cd2_task, "Movies/Dune (2021).mkv", "Movies/Dune.mkv");
    assert_eq!(
        cd2_custom,
        "https://cd2.example.com:19798/static/custom/True/%2FMovies%2FDune%20(2021).mkv"
    );

    // 3) Alist with empty suffix, `/d/`, and custom suffix normalization
    let mut alist_task = base_sync_task(StrmMode::Cloud, CloudLinkType::Alist);
    alist_task.cloud_base_url = "http://10.0.0.5:5244/".to_string();
    alist_task.cloud_url_suffix = String::new();
    let alist_default = build_strm_content(
        &alist_task,
        "/GD/Show #1? 50%/S01E01 [4K].mkv",
        "Show #1? 50%/S01E01 [4K].mkv",
    );
    assert_eq!(
        alist_default,
        "http://10.0.0.5:5244/d/GD/Show%20%231%3F%2050%25/S01E01%20%5B4K%5D.mkv"
    );

    alist_task.cloud_url_suffix = "raw/stream/".to_string();
    let alist_custom = build_strm_content(&alist_task, "/GD/Movie.mp4", "Movie.mp4");
    assert_eq!(alist_custom, "http://10.0.0.5:5244/raw/stream/GD/Movie.mp4");

    // 4) FastembyRedia with suffix without leading slash and prefix stripping
    let mut fastemby = base_sync_task(StrmMode::Cloud, CloudLinkType::FastembyRedia);
    fastemby.cloud_base_url = "http://127.0.0.1:9025/".to_string();
    fastemby.cloud_url_suffix = "api/v1/drive/gd_helper/".to_string();
    fastemby.strm_strip_prefix = "/MediaRoot".to_string();
    let fastemby_url = build_strm_content(
        &fastemby,
        "/MediaRoot/Series/S01E02 {HDR}.mkv",
        "Series/S01E02 {HDR}.mkv",
    );
    assert_eq!(
        fastemby_url,
        "http://127.0.0.1:9025/api/v1/drive/gd_helper/Series/S01E02%20%7BHDR%7D.mkv"
    );

    // 5) Custom link type with non-HTTP scheme and empty suffix
    let mut custom_task = base_sync_task(StrmMode::Cloud, CloudLinkType::Custom);
    custom_task.cloud_base_url = "smb://nas.local/media/".to_string();
    custom_task.cloud_url_suffix = "   ".to_string();
    custom_task.strm_strip_prefix = r"\cloud".to_string();
    let custom_url = build_strm_content(
        &custom_task,
        r"\cloud\剧集\第1集 <Cut>.mkv",
        "剧集/第1集 <Cut>.mkv",
    );
    assert_eq!(
        custom_url,
        "smb://nas.local/media/%E5%89%A7%E9%9B%86/%E7%AC%AC1%E9%9B%86%20%3CCut%3E.mkv"
    );
}

#[test]
fn encode_url_path_preserving_slashes_handles_special_chars_and_unicode() {
    assert_eq!(
        encode_url_path_preserving_slashes("/a//b\\c/d \"quoted\" `tick` <x> {y} [z] #?% 100%.mkv"),
        "/a/b/c/d%20%22quoted%22%20%60tick%60%20%3Cx%3E%20%7By%7D%20%5Bz%5D%20%23%3F%25%20100%25.mkv"
    );
    assert_eq!(
        encode_url_path_preserving_slashes("rel/葬送的芙莉莲/S01E01.mkv"),
        "rel/%E8%91%AC%E9%80%81%E7%9A%84%E8%8A%99%E8%8E%89%E8%8E%B2/S01E01.mkv"
    );
    assert_eq!(encode_url_path_preserving_slashes("/"), "/");
    assert_eq!(encode_url_path_preserving_slashes(""), "");
}

#[test]
fn strm_path_safety_rejects_traversal_and_invalid_relative_paths() {
    let tmp = tempfile::tempdir().expect("create tempdir");
    let root = tmp.path().join("strm_root");
    std::fs::create_dir_all(&root).expect("create strm_root");

    let invalid_paths = [
        "",
        "/",
        "///",
        r"\",
        ".",
        "..",
        "../outside.mkv",
        r"..\outside.mkv",
        "nested/../../outside.mkv",
        r"nested\..\..\outside.mkv",
        "nested/./same.mkv",
        "/etc/passwd",
        r"\Windows\System32\cmd.exe",
        "valid/dir/evil\0name.mkv",
    ];
    for bad in invalid_paths {
        assert!(
            safe_join_under_root(&root, bad).is_err(),
            "safe_join_under_root must reject {bad:?}"
        );
        assert!(
            join_rel_path(&root, bad).is_err(),
            "join_rel_path must reject {bad:?}"
        );
        assert!(
            target_strm_file_path(&root, bad).is_err(),
            "target_strm_file_path must reject {bad:?}"
        );
    }

    // Valid nested path with Unicode, spaces, and multiple dots
    let mapped = target_strm_file_path(&root, "动漫/BanG.Dream! (2026)/Season 1/S01E01.1080p.mkv")
        .expect("valid nested path should succeed");
    assert_eq!(
        mapped,
        root.join("动漫")
            .join("BanG.Dream! (2026)")
            .join("Season 1")
            .join("S01E01.1080p.strm")
    );
    assert!(mapped.starts_with(&root));

    // Path normalization helpers
    assert_eq!(norm_slash_path(r" \Media\Anime\ "), "/Media/Anime");
    assert_eq!(parent_slash_path("/Media/Anime/S01"), "/Media/Anime");
    assert!(is_strict_descendant_path("/Media/Anime/Ep1.strm", "/Media"));
    assert!(!is_strict_descendant_path("/Media2/Anime", "/Media"));
}

#[cfg(unix)]
#[test]
fn strm_path_safety_blocks_symlink_escapes_and_allows_in_root_symlinks() {
    use std::os::unix::fs::symlink;

    let tmp = tempfile::tempdir().expect("create tempdir");
    let root = tmp.path().join("strm_root");
    let outside = tmp.path().join("outside");
    let internal = root.join("internal_real");
    std::fs::create_dir_all(&internal).expect("create internal_real");
    std::fs::create_dir_all(&outside).expect("create outside");

    // Escaping directory symlink
    symlink(&outside, root.join("escape_dir")).expect("create escape_dir symlink");
    assert!(safe_join_under_root(&root, "escape_dir/ep1.mkv").is_err());
    assert!(target_strm_file_path(&root, "escape_dir/ep1.mkv").is_err());

    // Dangling symlink pointing outside root
    symlink(outside.join("missing"), root.join("dangling")).expect("create dangling symlink");
    assert!(safe_join_under_root(&root, "dangling/ep1.mkv").is_err());

    // Existing .strm target symlink pointing outside root
    let secret = outside.join("secret.strm");
    std::fs::write(&secret, "do-not-overwrite").expect("write secret file");
    symlink(&secret, root.join("hijack.strm")).expect("create hijack symlink");
    assert!(target_strm_file_path(&root, "hijack.mkv").is_err());

    // In-root symlink remains permitted
    symlink(&internal, root.join("alias_dir")).expect("create in-root symlink");
    let ok = target_strm_file_path(&root, "alias_dir/S01E01.mkv")
        .expect("in-root symlink should be allowed");
    assert_eq!(ok, root.join("alias_dir").join("S01E01.strm"));
}

#[tokio::test]
async fn write_strm_if_changed_sync_and_async_idempotency() {
    let tmp = tempfile::tempdir().expect("create tempdir");
    let strm_path = tmp.path().join("Show").join("Season 1").join("S01E01.strm");

    // Dry-run reports Created without creating parent directories or file
    let dry = write_strm_if_changed(&strm_path, "http://example.com/e01.mkv", false, true)
        .expect("dry run write");
    assert_eq!(dry, StrmWriteOutcome::Created);
    assert!(!strm_path.exists());

    // Real write creates parent directories and file
    let created = write_strm_if_changed(&strm_path, "http://example.com/e01.mkv\n", false, false)
        .expect("real write");
    assert_eq!(created, StrmWriteOutcome::Created);

    // Same content modulo surrounding whitespace -> Unchanged
    let unchanged =
        write_strm_if_changed(&strm_path, "  http://example.com/e01.mkv ", false, false)
            .expect("unchanged check");
    assert_eq!(unchanged, StrmWriteOutcome::Unchanged);

    // force_overwrite -> Updated even when content matches
    let forced = write_strm_if_changed_async(
        strm_path.clone(),
        "http://example.com/e01.mkv".to_string(),
        true,
        false,
    )
    .await
    .expect("forced async write");
    assert_eq!(forced, StrmWriteOutcome::Updated);

    // New content -> Updated and persisted
    let updated = write_strm_if_changed_async(
        strm_path.clone(),
        "http://example.com/e01-v2.mkv".to_string(),
        false,
        false,
    )
    .await
    .expect("updated async write");
    assert_eq!(updated, StrmWriteOutcome::Updated);
    assert_eq!(
        std::fs::read_to_string(&strm_path).expect("read written strm"),
        "http://example.com/e01-v2.mkv"
    );
}

// ============================================================================
// 2. Media / Metadata Classification, Filtering & Regex Path Mapping
// ============================================================================

#[test]
fn parse_ext_set_and_file_ext_lower_handle_delimiters_case_and_edge_filenames() {
    let exts = parse_ext_set(" .MKV ； mp4 , .WebM   AVI ; ; ");
    let expected: HashSet<String> = [".mkv", ".mp4", ".webm", ".avi"]
        .into_iter()
        .map(String::from)
        .collect();
    assert_eq!(exts, expected);
    assert!(parse_ext_set("  ; ； , ").is_empty());

    assert_eq!(file_ext_lower("Movie.2026.2160P.MKV"), ".mkv");
    assert_eq!(file_ext_lower("Show/Season 1/S01E01.zh-CN.ASS"), ".ass");
    assert_eq!(file_ext_lower("archive.tar.gz"), ".gz");
    assert_eq!(file_ext_lower("README"), "");
    assert_eq!(file_ext_lower(".hidden"), "");
    assert_eq!(file_ext_lower(".hidden.NFO"), ".nfo");
}

#[test]
fn keyword_exclusion_and_bdmv_dvd_fragment_detection() {
    let kws = parse_keywords(" Sample ； 预告 ; @eaDir ;  ");
    assert_eq!(kws, vec!["sample", "预告", "@eadir"]);

    assert!(is_excluded_by_keywords(
        "Movies/Dune/Extras/SAMPLE-clip.mkv",
        &kws
    ));
    assert!(is_excluded_by_keywords("动漫/新番/先行预告片.mp4", &kws));
    assert!(is_excluded_by_keywords("Shows/@eaDir/thumb.mkv", &kws));
    assert!(!is_excluded_by_keywords(
        "Movies/Dune (2021)/Dune.2160p.mkv",
        &kws
    ));
    assert!(!is_excluded_by_keywords("Movies/SAMPLE.mkv", &[]));

    // BDMV / DVD fragments (nested, leading, mixed case, Windows backslashes)
    for fragment in [
        "Anime/Vol.1/BDMV/STREAM/00001.m2ts",
        r"Anime\Vol.1\bdmv\clipinf\00001.clpi",
        "Anime/Vol.1/BDMV/PLAYLIST/00000.mpls",
        "Anime/Vol.1/BDMV/BACKUP/index.bdmv",
        "BDMV/STREAM/00002.m2ts",
        "Movies/Classic/VIDEO_TS/VTS_01_1.VOB",
    ] {
        assert!(
            is_bdmv_or_dvd_fragment(fragment),
            "expected BDMV/DVD fragment: {fragment}"
        );
    }

    for normal in [
        "Anime/Vol.1/S01E01.mkv",
        "Movies/BDMV Documentary (2024)/Movie.mkv",
        "Movies/VIDEO_TS_Rip.mkv",
    ] {
        assert!(
            !is_bdmv_or_dvd_fragment(normal),
            "expected normal media path: {normal}"
        );
    }
}

#[test]
fn metadata_pairing_stem_boundary_tech_cache_and_shared_prefix() {
    // Strict stem boundary: E01 must NOT match E010.nfo; 钢铁侠 must NOT match 钢铁侠2.nfo
    assert!(is_paired_to_stem("E01.nfo", "E01"));
    assert!(is_paired_to_stem("E01.zh-CN.ass", "E01"));
    assert!(is_paired_to_stem("E01-thumb.jpg", "E01"));
    assert!(is_paired_to_stem("E01-POSTER.PNG", "E01"));
    assert!(is_paired_to_stem("E01-mediainfo.json", "E01"));
    assert!(is_paired_to_stem("E01-320-10.bif", "E01"));
    assert!(!is_paired_to_stem("E01.strm", "E01"));
    assert!(!is_paired_to_stem("E01.STRM", "E01"));
    assert!(!is_paired_to_stem("E010.nfo", "E01"));
    assert!(!is_paired_to_stem("钢铁侠2.nfo", "钢铁侠"));
    assert!(!is_paired_to_stem("E01", "E01"));
    assert!(!is_paired_to_stem("E01.nfo", ""));

    // Technical stream cache classification
    assert!(is_stream_tech_cache("Show S01E01-mediainfo.json"));
    assert!(is_stream_tech_cache("Show S01E01.MEDIAINFO.JSON"));
    assert!(is_stream_tech_cache("Show S01E01-320-10.BIF"));
    assert!(is_stream_tech_cache("Show S01E01.trickplay"));
    assert!(!is_stream_tech_cache("Show S01E01.nfo"));
    assert!(!is_stream_tech_cache("Show S01E01-poster.jpg"));

    // Multi-version shared prefix extraction
    assert_eq!(
        extract_shared_episode_or_base_prefix("凡人修仙传 - S01E01 - 2160p.WEB-DL"),
        Some("凡人修仙传 - S01E01".to_string())
    );
    assert_eq!(
        extract_shared_episode_or_base_prefix("Movie Name (2024) - 2160p Bluray"),
        Some("Movie Name (2024)".to_string())
    );
    assert_eq!(extract_shared_episode_or_base_prefix("Standalone"), None);

    // Media title & episode parsing
    let (title, badge, fname) = parse_media_title_and_episode(
        r"Anime\葬送的芙莉莲 (2023)\Season 1\葬送的芙莉莲 s01e28 4K.mkv",
    );
    assert_eq!(title, "葬送的芙莉莲");
    assert_eq!(badge, "S01E28 · 2160p");
    assert_eq!(fname, "葬送的芙莉莲 s01e28 4K.mkv");

    // Alive metadata decision truth table spot-checks
    let mut task = base_sync_task(StrmMode::Cloud, CloudLinkType::Alist);
    task.conflict_policy = MetaConflictPolicy::NewerWins;
    assert_eq!(
        evaluate_alive_metadata(
            &task,
            AliveMetaInput {
                cloud_exists: true,
                local_exists: true,
                same_content: false,
                cloud_mtime: 100,
                local_mtime: 200,
                cloud_explicitly_deleted_event: false,
                allowed_for_upload: true,
            },
        ),
        AliveMetaDecision::UploadOverwriteToCloud
    );
    assert_eq!(
        evaluate_alive_metadata(
            &task,
            AliveMetaInput {
                cloud_exists: true,
                local_exists: true,
                same_content: false,
                cloud_mtime: 100,
                local_mtime: 200,
                cloud_explicitly_deleted_event: false,
                allowed_for_upload: false,
            },
        ),
        AliveMetaDecision::NoOp
    );
    assert_eq!(
        evaluate_alive_metadata(
            &task,
            AliveMetaInput {
                cloud_exists: true,
                local_exists: true,
                same_content: false,
                cloud_mtime: 200,
                local_mtime: 100,
                cloud_explicitly_deleted_event: false,
                allowed_for_upload: true,
            },
        ),
        AliveMetaDecision::OverwriteLocalFromCloud
    );

    task.local_only_policy = MetaLocalOnlyPolicy::UploadToCloud;
    assert_eq!(
        evaluate_alive_metadata(
            &task,
            AliveMetaInput {
                cloud_exists: false,
                local_exists: true,
                same_content: false,
                cloud_mtime: 0,
                local_mtime: 100,
                cloud_explicitly_deleted_event: true,
                allowed_for_upload: true,
            },
        ),
        AliveMetaDecision::DeleteLocal
    );
    assert_eq!(
        evaluate_alive_metadata(
            &task,
            AliveMetaInput {
                cloud_exists: false,
                local_exists: true,
                same_content: false,
                cloud_mtime: 0,
                local_mtime: 100,
                cloud_explicitly_deleted_event: false,
                allowed_for_upload: true,
            },
        ),
        AliveMetaDecision::UploadNewToCloud
    );
}

#[test]
fn regex_and_prefix_mapping_rules_combined_and_edge_cases() {
    let shared_regex = [
        // Empty and invalid regex rules must be skipped safely without panicking
        RegexMappingRule {
            regex: "   ".to_string(),
            replacement: "/ignored".to_string(),
        },
        RegexMappingRule {
            regex: "[unclosed".to_string(),
            replacement: "/broken".to_string(),
        },
        RegexMappingRule {
            regex: r"^/GD_Team/([^/]+)/".to_string(),
            replacement: "/Pool/$1/".to_string(),
        },
    ];
    let own_regex = [RegexMappingRule {
        regex: r"(?i)/season\s+(\d+)/".to_string(),
        replacement: "/S$1/".to_string(),
    }];
    let prefix_rules = [PathRule {
        from_prefix: "/Pool/Anime".to_string(),
        to_prefix: "/Media/Anime/".to_string(),
    }];

    // Combined pipeline: shared regex -> own regex -> prefix rule
    let (mapped, matched) = IntegrationDispatcher::apply_combined_mappings(
        r"\GD_Team\Anime\Season 01\Ep01.mkv",
        &shared_regex,
        &own_regex,
        &prefix_rules,
    );
    assert!(matched);
    assert_eq!(mapped, "/Media/Anime/S01/Ep01.mkv");

    // Non-matching input passes through slash-normalized with matched=false
    let (unmatched_out, unmatched_flag) = IntegrationDispatcher::apply_combined_mappings(
        r"\Other\Movies\Dune.mkv",
        &shared_regex,
        &own_regex,
        &prefix_rules,
    );
    assert!(!unmatched_flag);
    assert_eq!(unmatched_out, "/Other/Movies/Dune.mkv");

    // Direct prefix rule preserves unmatched paths
    assert_eq!(
        IntegrationDispatcher::apply_prefix_rules("/Unrelated/Path.mkv", &prefix_rules),
        "/Unrelated/Path.mkv"
    );
}

// ============================================================================
// 3. AppConfig & Model Backward-Compatible Deserialization & Round-Trip
// ============================================================================

#[test]
fn app_config_minimal_and_legacy_json_defaults_and_roundtrip() {
    // 1) Completely empty JSON object `{}` deserializes with all defaults intact
    let empty_cfg: AppConfig =
        serde_json::from_str("{}").expect("empty AppConfig JSON must deserialize");
    assert!(empty_cfg.auth.enabled);
    assert_eq!(empty_cfg.auth.username, "admin");
    assert!(is_password_hashed(&empty_cfg.auth.password));
    assert!(!empty_cfg.auth.api_token.is_empty());

    assert_eq!(empty_cfg.server.gd_webhook_path, "/gd-webhook");
    assert_eq!(empty_cfg.server.debounce_seconds, 5);
    assert_eq!(empty_cfg.server.rclone_wait_seconds, 5);
    assert_eq!(empty_cfg.server.fallback_poll_minutes, 15);
    assert!(empty_cfg.server.metrics_enabled);
    assert!(empty_cfg.server.metrics_loopback_only);
    assert!(!empty_cfg.server.block_private_outbound);
    assert!(empty_cfg.server.outbound_allowlist.is_empty());

    assert!((empty_cfg.google.qps_limit - 4.0).abs() < f64::EPSILON);
    assert_eq!(empty_cfg.google.list_delay_ms, 250);
    assert_eq!(empty_cfg.google.personal_drive_alias, "我的云端硬盘");
    assert_eq!(empty_cfg.oauth_draft.scope_mode, "readonly");
    assert_eq!(
        empty_cfg.oauth_draft.redirect_uri,
        "http://127.0.0.1:8686/api/oauth/callback"
    );
    assert_eq!(empty_cfg.logging.log_level, "info");
    assert_eq!(empty_cfg.logging.retention_days, 7);
    assert_eq!(empty_cfg.strm_defaults.default_strm_mode, StrmMode::Cloud);
    assert_eq!(
        empty_cfg.strm_defaults.default_cloud_link_type,
        CloudLinkType::Cd2
    );
    assert_eq!(empty_cfg.strm_defaults.default_min_video_size_mb, 10);
    assert!(empty_cfg.mount_checks.is_empty());
    assert!(empty_cfg.file_manager_roots.is_empty());

    // 2) Legacy partial nested config JSON (omitting newer fields added in later versions)
    let legacy_json = json!({
        "auth": {
            "username": "legacy-admin"
        },
        "server": {
            "public_url": "https://strm.example.com"
        },
        "google": {
            "proxy_url": "socks5://127.0.0.1:1080"
        },
        "oauth_draft": {
            "client_id": "legacy-cid"
        },
        "logging": {
            "log_level": "debug"
        },
        "mount_checks": [
            {
                "id": "chk-legacy",
                "name": "Legacy Mount"
            }
        ],
        "telegram": {
            "enabled": true,
            "bot_token": "123:ABC"
        },
        "wechat": {
            "enabled": true
        },
        "custom_notify": {
            "enabled": true,
            "url": "https://notify.example.com/push"
        },
        "emby_servers": [
            {
                "id": "emby-legacy",
                "name": "Legacy Emby",
                "enabled": true,
                "host": "http://127.0.0.1:8096"
            }
        ],
        "emby_webhook": {
            "sync_delete_exclude_dirs": "/Protected"
        },
        "outbound_webhooks": [
            {
                "id": "wh-legacy",
                "name": "Legacy Webhook",
                "enabled": true,
                "url": "http://127.0.0.1:9999/hook"
            }
        ],
        "strm_defaults": {
            "default_strm_output_root": "/Media/STRM"
        },
        "file_manager_roots": [
            {
                "path": "/Media/Library"
            }
        ]
    });

    let cfg: AppConfig =
        serde_json::from_value(legacy_json).expect("legacy partial AppConfig must deserialize");
    assert!(cfg.auth.enabled);
    assert_eq!(cfg.auth.username, "legacy-admin");
    assert!(cfg.auth.password.is_empty());
    assert!(cfg.auth.api_token.is_empty());

    assert_eq!(cfg.server.public_url, "https://strm.example.com");
    assert_eq!(cfg.server.gd_webhook_path, "/gd-webhook");
    assert!(cfg.server.gd_webhook_secret.is_empty());
    assert!(!cfg.server.restrict_to_domain);
    assert!(!cfg.server.ssl_enabled);
    assert_eq!(cfg.server.debounce_seconds, 5);
    assert_eq!(cfg.server.rclone_wait_seconds, 5);
    assert_eq!(cfg.server.fallback_poll_minutes, 15);
    assert!(cfg.server.metrics_enabled);
    assert!(cfg.server.metrics_loopback_only);
    assert!(!cfg.server.block_private_outbound);

    assert_eq!(cfg.google.proxy_url, "socks5://127.0.0.1:1080");
    assert!((cfg.google.qps_limit - 4.0).abs() < f64::EPSILON);
    assert_eq!(cfg.google.list_delay_ms, 250);
    assert_eq!(cfg.google.personal_drive_alias, "我的云端硬盘");

    assert_eq!(cfg.oauth_draft.client_id, "legacy-cid");
    assert_eq!(cfg.oauth_draft.scope_mode, "readonly");

    assert_eq!(cfg.logging.log_level, "debug");
    assert!(cfg.logging.log_save_enabled);
    assert_eq!(cfg.logging.log_dir, "./logs");
    assert_eq!(cfg.logging.log_max_size_mb, 10);
    assert!(cfg.logging.cleanup_enabled);
    assert_eq!(cfg.logging.retention_days, 7);
    assert_eq!(cfg.logging.cleanup_cron, "0 3 * * *");

    assert_eq!(cfg.mount_checks.len(), 1);
    assert!(cfg.mount_checks[0].enabled);
    assert!(cfg.mount_checks[0].sign_file.is_empty());

    assert!(cfg.telegram.enabled);
    assert!(cfg.telegram.use_google_proxy);
    assert!(cfg.telegram.notify_circuit_breaker);
    assert_eq!(cfg.wechat.mode, "app");
    assert_eq!(cfg.wechat.touser, "@all");
    assert_eq!(cfg.wechat.proxy_url, "https://qyapi.weixin.qq.com");
    assert_eq!(cfg.custom_notify.method, "POST");

    assert_eq!(cfg.emby_servers.len(), 1);
    assert!(cfg.emby_servers[0].api_key.is_empty());
    assert_eq!(cfg.emby_servers[0].time_delay, 1);

    assert!(cfg.emby_webhook.callback_secret.is_empty());
    assert!(cfg.emby_webhook.push_library_new_to_notify);
    assert!(!cfg.emby_webhook.sync_delete_enabled);
    assert_eq!(cfg.emby_webhook.sync_delete_exclude_dirs, "/Protected");

    assert_eq!(cfg.outbound_webhooks.len(), 1);
    assert_eq!(cfg.outbound_webhooks[0].format, WebhookFormat::NativeJson);
    assert_eq!(WebhookFormat::default(), WebhookFormat::NativeJson);
    assert_eq!(cfg.outbound_webhooks[0].timeout_seconds, 60);

    assert_eq!(cfg.strm_defaults.default_strm_output_root, "/Media/STRM");
    assert_eq!(
        cfg.strm_defaults.default_cloud_link_type,
        CloudLinkType::Cd2
    );

    assert_eq!(cfg.file_manager_roots.len(), 1);
    assert!(cfg.file_manager_roots[0].id.is_empty());
    assert!(cfg.file_manager_roots[0].name.is_empty());
    assert_eq!(cfg.file_manager_roots[0].path, "/Media/Library");

    // Empty nested objects must also deserialize cleanly with per-field defaults
    let empty_nested: AppConfig = serde_json::from_value(json!({
        "auth": {},
        "server": {},
        "logging": {},
        "emby_webhook": {},
        "file_manager_roots": [{}]
    }))
    .expect("empty nested AppConfig sections must deserialize");
    assert!(empty_nested.auth.enabled);
    assert_eq!(empty_nested.auth.username, "admin");
    assert!(empty_nested.auth.password.is_empty());
    assert!(empty_nested.auth.api_token.is_empty());
    assert!(empty_nested.server.public_url.is_empty());
    assert_eq!(empty_nested.server.gd_webhook_path, "/gd-webhook");
    assert!(empty_nested.server.gd_webhook_secret.is_empty());
    assert_eq!(empty_nested.logging.log_level, "info");
    assert!(empty_nested.logging.log_save_enabled);
    assert_eq!(empty_nested.logging.log_dir, "./logs");
    assert_eq!(empty_nested.logging.log_max_size_mb, 10);
    assert!(empty_nested.logging.cleanup_enabled);
    assert_eq!(empty_nested.logging.retention_days, 7);
    assert_eq!(empty_nested.logging.cleanup_cron, "0 3 * * *");
    assert!(empty_nested.emby_webhook.callback_secret.is_empty());
    assert!(empty_nested.emby_webhook.push_library_new_to_notify);
    assert!(!empty_nested.emby_webhook.sync_delete_enabled);
    assert!(empty_nested
        .emby_webhook
        .sync_delete_exclude_dirs
        .is_empty());
    assert_eq!(empty_nested.file_manager_roots.len(), 1);
    assert!(empty_nested.file_manager_roots[0].id.is_empty());
    assert!(empty_nested.file_manager_roots[0].name.is_empty());
    assert!(empty_nested.file_manager_roots[0].path.is_empty());

    // 3) Full round-trip serialization integrity
    let serialized = serde_json::to_string(&cfg).expect("serialize AppConfig");
    let roundtrip: AppConfig =
        serde_json::from_str(&serialized).expect("deserialize round-tripped AppConfig");
    assert_eq!(roundtrip.server.public_url, cfg.server.public_url);
    assert_eq!(
        roundtrip.server.gd_webhook_secret,
        cfg.server.gd_webhook_secret
    );
    assert_eq!(roundtrip.google.proxy_url, cfg.google.proxy_url);
    assert_eq!(roundtrip.auth.api_token, cfg.auth.api_token);
    assert_eq!(roundtrip.logging.cleanup_cron, cfg.logging.cleanup_cron);
    assert_eq!(
        roundtrip.strm_defaults.default_strm_output_root,
        cfg.strm_defaults.default_strm_output_root
    );
}

#[test]
fn auth_and_logging_config_roundtrip_and_password_compat() {
    let hashed = hash_password("S3cur3!Pass");
    let auth = AuthConfig {
        enabled: true,
        username: "operator".to_string(),
        password: hashed,
        api_token: "tok-fixed-123".to_string(),
    };
    let auth_rt: AuthConfig =
        serde_json::from_str(&serde_json::to_string(&auth).expect("serialize AuthConfig"))
            .expect("deserialize AuthConfig");
    assert_eq!(auth_rt.username, "operator");
    assert_eq!(auth_rt.api_token, "tok-fixed-123");
    assert!(verify_password("S3cur3!Pass", &auth_rt.password));
    assert!(!verify_password("wrong", &auth_rt.password));
    // Legacy plaintext password compatibility
    assert!(verify_password("legacy-plain", "legacy-plain"));

    assert_eq!(mask_email("alice.bob@example.com"), "ali***ob@example.com");
    assert_eq!(mask_email("ab@example.com"), "a***@example.com");
    assert_eq!(mask_email("not-an-email"), "not-an-email");

    let logging = LoggingConfig {
        log_level: "debug".to_string(),
        log_save_enabled: false,
        log_dir: "/var/log/strmflow".to_string(),
        log_max_size_mb: 50,
        cleanup_enabled: true,
        retention_days: 30,
        cleanup_cron: "0 4 * * 0".to_string(),
    };
    let log_rt: LoggingConfig =
        serde_json::from_str(&serde_json::to_string(&logging).expect("serialize LoggingConfig"))
            .expect("deserialize LoggingConfig");
    assert_eq!(log_rt.log_level, "debug");
    assert!(!log_rt.log_save_enabled);
    assert_eq!(log_rt.log_dir, "/var/log/strmflow");
    assert_eq!(log_rt.log_max_size_mb, 50);
    assert_eq!(log_rt.retention_days, 30);
    assert_eq!(log_rt.cleanup_cron, "0 4 * * 0");
}

#[test]
fn integration_targets_backward_compat_and_skip_serializing_flags() {
    // RcloneTarget minimal legacy payload
    let rclone: RcloneTarget = serde_json::from_value(json!({
        "id": "rc-1",
        "name": "Local Rclone",
        "enabled": true,
        "host": "http://127.0.0.1:5572"
    }))
    .expect("deserialize legacy RcloneTarget");
    assert_eq!(rclone.endpoint, "/vfs/refresh");
    assert_eq!(rclone.timeout_seconds, 60);
    assert!(rclone.wait_sync);
    assert!(!rclone.clear_password);
    let rclone_val = serde_json::to_value(&rclone).expect("serialize RcloneTarget");
    assert!(
        rclone_val.get("clear_password").is_none(),
        "clear_password=false must be omitted via skip_serializing_if"
    );

    // AlistTarget minimal legacy payload
    let alist: AlistTarget = serde_json::from_value(json!({
        "id": "al-1",
        "name": "Alist",
        "enabled": true,
        "host": "http://127.0.0.1:5244"
    }))
    .expect("deserialize legacy AlistTarget");
    assert_eq!(alist.timeout_seconds, 60);
    assert!(alist.token.is_empty());

    // EmbyServerConfig minimal legacy payload
    let emby: EmbyServerConfig = serde_json::from_value(json!({
        "id": "emby-1",
        "name": "Main Emby",
        "enabled": true,
        "host": "http://127.0.0.1:8096",
        "api_key": "emby-key"
    }))
    .expect("deserialize legacy EmbyServerConfig");
    assert_eq!(emby.time_delay, 1);
    assert!(emby.refresh_on_strm);
    assert!(emby.refresh_on_metadata);
    assert!(emby.refresh_on_wash);

    // OutboundWebhookConfig minimal legacy payload + skip_serializing_if on clear_secret
    let hook: OutboundWebhookConfig = serde_json::from_value(json!({
        "id": "wh-1",
        "name": "CD2 Hook",
        "enabled": true,
        "url": "http://127.0.0.1:9999/hook",
        "format": "clouddrive2_compat"
    }))
    .expect("deserialize legacy OutboundWebhookConfig");
    assert_eq!(hook.format, WebhookFormat::Clouddrive2Compat);
    assert_eq!(hook.timeout_seconds, 60);
    assert!(hook.notify_unmatched);
    assert!(!hook.expand_folder_delete);
    assert!(!hook.clear_secret);
    let hook_val = serde_json::to_value(&hook).expect("serialize OutboundWebhookConfig");
    assert!(hook_val.get("clear_secret").is_none());

    // CloudStatusRule minimal legacy payload
    let rule: CloudStatusRule = serde_json::from_value(json!({
        "id": "chk-1",
        "name": "Mount Check",
        "enabled": true
    }))
    .expect("deserialize legacy CloudStatusRule");
    assert!(rule.sign_file.is_empty());
    assert!(rule.sign_file_url.is_empty());
}

#[test]
fn sync_task_and_related_models_backward_compat_and_roundtrip() {
    // 1) Minimal legacy SyncTask JSON
    let mut task: SyncTask = serde_json::from_value(json!({
        "id": "t-legacy",
        "name": "Legacy Anime",
        "drive_id": "drv-1",
        "cloud_monitor_path": "/Anime",
        "cloud_monitor_folder_id": "fld-anime",
        "strm_output_dir": "/Media/Anime",
        "strm_mode": "cloud",
        "cloud_link_type": "alist",
        "meta_download_source": "drive_api",
        "conflict_policy": "keep_local",
        "local_only_policy": "keep_unless_cloud_deleted",
        "last_run_at": null,
        "last_status": "idle"
    }))
    .expect("deserialize legacy SyncTask");
    assert!(task.enabled);
    assert_eq!(task.num_threads, 0);
    assert!(task.skip_bdmv_fragments);
    assert!(task.download_missing_meta);
    assert!(task.enable_paired_orphan_gc);
    assert!(!task.protect_subtitles_on_delete);
    assert!(task.clean_empty_folders);
    assert!(task.direct_folder_delete_fastpath);
    assert!(task.circuit_breaker_enabled);
    assert_eq!(task.max_delete_count, 200);
    assert!((task.max_delete_ratio - 0.15).abs() < f64::EPSILON);

    // effective_mappings falls back to single-folder fields when folder_mappings is empty or blank
    let fallback = task.effective_mappings();
    assert_eq!(fallback.len(), 1);
    assert_eq!(fallback[0].cloud_path, "/Anime");
    assert_eq!(fallback[0].cloud_folder_id, "fld-anime");

    task.folder_mappings = vec![
        TaskFolderMapping {
            cloud_path: "   ".to_string(),
            cloud_folder_id: String::new(),
            strm_sub_dir: String::new(),
            local_mount_path: String::new(),
        },
        TaskFolderMapping {
            cloud_path: "/Anime/2026".to_string(),
            cloud_folder_id: "fld-2026".to_string(),
            strm_sub_dir: "2026".to_string(),
            local_mount_path: "/mnt/anime/2026".to_string(),
        },
    ];
    let explicit = task.effective_mappings();
    assert_eq!(explicit.len(), 1);
    assert_eq!(explicit[0].cloud_path, "/Anime/2026");
    assert_eq!(explicit[0].strm_sub_dir, "2026");

    // Round-trip SyncTask
    let task_rt: SyncTask =
        serde_json::from_str(&serde_json::to_string(&task).expect("serialize SyncTask"))
            .expect("deserialize SyncTask");
    assert_eq!(task_rt.id, task.id);
    assert_eq!(task_rt.strm_mode, StrmMode::Cloud);
    assert_eq!(task_rt.cloud_link_type, CloudLinkType::Alist);
    assert_eq!(task_rt.folder_mappings.len(), 2);

    // 2) DriveRecord backward compatibility + effective_watch_account_id
    let mut drv: DriveRecord = serde_json::from_value(json!({
        "drive_id": "drv-legacy",
        "account_id": "acc-primary",
        "drive_name": "Shared Media",
        "is_team_drive": true,
        "start_page_token": "42",
        "watch_channel_id": "",
        "watch_resource_id": "",
        "watch_expiration": null,
        "total_nodes": 128,
        "last_full_sync_at": null,
        "last_inc_sync_at": null
    }))
    .expect("deserialize legacy DriveRecord");
    assert_eq!(drv.pull_concurrency_mode, "auto");
    assert_eq!(drv.pull_concurrency, 0);
    assert_eq!(drv.effective_watch_account_id(), "acc-primary");
    drv.watch_account_id = "  acc-watch-sa  ".to_string();
    assert_eq!(drv.effective_watch_account_id(), "acc-watch-sa");

    // 3) GoogleAccount OAuth aliases & token_uri validation
    for alias in ["oauth", "o_auth", "oauth2"] {
        let acc: GoogleAccount = serde_json::from_value(json!({
            "id": "acc-1",
            "name": "Main",
            "email": "user@example.com",
            "auth_type": alias,
            "created_at": "2026-01-01T00:00:00Z"
        }))
        .expect("deserialize GoogleAccount alias");
        assert_eq!(acc.auth_type, GoogleAuthType::OAuth);
        assert!(!acc.is_service_account());
        assert!(acc.enabled);
        assert!(acc.read_only_lock);
        assert_eq!(acc.effective_token_uri(), DEFAULT_GOOGLE_TOKEN_URI);
    }
    assert_eq!(
        validate_google_token_uri("").expect("empty token_uri defaults"),
        DEFAULT_GOOGLE_TOKEN_URI
    );
    assert!(validate_google_token_uri("https://evil.example.com/token").is_err());

    // 4) AccountPool, DriveDedupeOptions, SyncExecutionStats, ActiveJob, Workflow models
    let pool: AccountPool = serde_json::from_value(json!({
        "id": "pool-1",
        "name": "SA Pool",
        "created_at": "2026-01-01T00:00:00Z"
    }))
    .expect("deserialize legacy AccountPool");
    assert_eq!(pool.strategy, PoolScheduleStrategy::LeastInflight);
    assert_eq!(pool.max_concurrency, 4);
    assert_eq!(pool.cooldown_base_secs, 15);

    let dedupe: DriveDedupeOptions =
        serde_json::from_str("{}").expect("deserialize empty DriveDedupeOptions");
    assert!(dedupe.dry_run);
    assert_eq!(dedupe.size_mismatch_policy, SizeMismatchPolicy::KeepLargest);
    assert!(!dedupe.allow_over_cap);

    let stats: SyncExecutionStats = serde_json::from_value(json!({
        "task_id": "t1",
        "task_name": "Anime",
        "mode": "full_tree",
        "dry_run": false,
        "duration_ms": 120,
        "strm_created": 3,
        "strm_updated": 1,
        "strm_deleted": 0,
        "folders_fast_deleted": 0,
        "meta_downloaded": 2,
        "meta_uploaded": 0,
        "meta_deleted_or_gc": 0,
        "duplicate_siblings_spared": 0,
        "wash_upgrades_refreshed": 0,
        "circuit_breaker_triggered": false,
        "pending_approval_id": null
    }))
    .expect("deserialize legacy SyncExecutionStats");
    assert_eq!(stats.duplicate_conflicts_skipped, 0);
    assert!(stats.duplicate_conflicts.is_empty());

    let job: ActiveJob = serde_json::from_value(json!({
        "id": "job-1",
        "kind": "task_sync",
        "target_id": "t1",
        "target_name": "Anime",
        "action_label": "Sync",
        "phase": "scanning",
        "processed": 5,
        "total": 10,
        "started_at": "2026-01-01T00:00:00Z"
    }))
    .expect("deserialize legacy ActiveJob");
    assert_eq!(job.state, "running");
    assert!(!job.can_pause);
    assert!(!job.can_cancel);

    let wf: WorkflowDefinition = serde_json::from_value(json!({
        "nodes": [{
            "id": "n1",
            "kind": "trigger_manual",
            "label": "Start",
            "x": 10.0,
            "y": 20.0
        }],
        "edges": [{
            "id": "e1",
            "source": "n1",
            "target": "n2"
        }]
    }))
    .expect("deserialize legacy WorkflowDefinition");
    assert!(wf.enabled);
    assert_eq!(wf.nodes[0].on_error, WorkflowErrorPolicy::Stop);
    let edge: &WorkflowEdge = &wf.edges[0];
    assert_eq!(edge.source_port, "out");

    // 5) Zero-byte file classification excludes folders, Google Docs MIME types, and shortcuts
    let real_zero = CloudNode {
        id: "n1".into(),
        drive_id: "d1".into(),
        parent_id: "d1".into(),
        name: "broken.mkv".into(),
        mime_type: "video/x-matroska".into(),
        is_dir: false,
        size: 0,
        md5_checksum: String::new(),
        modified_time: 0,
        shortcut_target_id: String::new(),
        shortcut_target_mime: String::new(),
        trashed: false,
    };
    assert!(is_truly_zero_byte_file(&real_zero));

    let mut gdoc = real_zero.clone();
    gdoc.mime_type = "application/vnd.google-apps.document".into();
    assert!(!is_truly_zero_byte_file(&gdoc));

    let mut shortcut = real_zero;
    shortcut.shortcut_target_id = "target-1".into();
    assert!(!is_truly_zero_byte_file(&shortcut));
}
