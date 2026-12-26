use axum::body::to_bytes;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;
use strmflow::db::Database;
use strmflow::engine::SyncCoordinator;
use strmflow::filemanager::{
    classify_media_kind, compute_batch_rename_preview, is_protected_system_path_lexical,
    prepare_archive_plan, stream_prepared_archive, strip_trailing_separators,
    strip_windows_verbatim_prefix_str, validate_single_name, FmArchiveFormat,
    FmBatchRenameItemInput, FmBatchRenameRule, FmDownloadArchiveReq, FmRenameTemplateToken,
};
use strmflow::gdrive::GoogleDriveHub;
use strmflow::integrations::IntegrationDispatcher;
use strmflow::models::FileManagerRoot;
use strmflow::updater::binary::{
    cleanup_stale_update_artifacts_in, release_asset_spec_for, verify_sha256_sums,
    SELF_UPDATE_TEMP_DIR_PREFIX,
};
use strmflow::updater::{
    build_target_image_for_channel, compose_drift_warning_for_channel,
    infer_channel_from_image_tag, is_newer_semver, is_pinned_version_tag, parse_semver,
    pinned_tag_warning_for_image, resolve_effective_channel, split_image_repo_and_tag,
};

fn base_rename_rule(mode: &str) -> FmBatchRenameRule {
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
        field_overrides: HashMap::new(),
    }
}

async fn build_coordinator(data_dir: &Path, media_dir: &Path) -> SyncCoordinator {
    let db = Database::open(&data_dir.join("edge_cases.db")).expect("open test db");
    let mut cfg = db.load_config().expect("load default config");
    cfg.logging.log_save_enabled = false;
    cfg.file_manager_roots.push(FileManagerRoot {
        id: "fmroot-edge".to_string(),
        name: "Edge Media".to_string(),
        path: media_dir.to_string_lossy().to_string(),
    });
    db.save_config(&cfg).await.expect("save config");
    let gdrive = GoogleDriveHub::new("", 4.0).expect("create gdrive hub");
    let dispatcher = IntegrationDispatcher::new().expect("create dispatcher");
    SyncCoordinator::new(db, gdrive, dispatcher)
        .with_disk_logging_disabled()
        .with_allowed_local_roots(vec![media_dir.to_path_buf()])
}

#[test]
fn test_updater_public_version_channel_checksum_and_cleanup_contracts() {
    assert_eq!(parse_semver("V1.2"), Some((1, 2, 0)));
    assert_eq!(parse_semver("v0.3.4-rc.1+sha.deadbeef"), Some((0, 3, 4)));
    assert_eq!(parse_semver("invalid"), None);
    assert!(is_newer_semver("v0.3.4", "0.3.3"));
    assert!(!is_newer_semver("0.3.3", "0.3.3"));
    assert!(!is_newer_semver("dev-abc1234", "0.3.3"));

    assert_eq!(
        split_image_repo_and_tag("registry.local:5000/team/strmflow"),
        ("registry.local:5000/team/strmflow".into(), "latest".into())
    );
    assert_eq!(
        infer_channel_from_image_tag("ghcr.io/ringopipe/strmflow:dev-9999999").as_deref(),
        Some("dev")
    );
    assert_eq!(resolve_effective_channel("auto", "dev"), "dev");
    assert_eq!(resolve_effective_channel("stable", "dev"), "stable");
    assert_eq!(
        build_target_image_for_channel("registry.local:5000/team/strmflow:v0.3.3", "dev"),
        "registry.local:5000/team/strmflow:dev"
    );
    assert!(is_pinned_version_tag("v0.3.3"));
    assert!(!is_pinned_version_tag("latest"));
    assert!(
        compose_drift_warning_for_channel("ghcr.io/ringopipe/strmflow:latest", "dev").is_some()
    );
    assert!(pinned_tag_warning_for_image("ghcr.io/ringopipe/strmflow:v0.3.3", "stable").is_some());

    assert!(release_asset_spec_for("linux", "x86_64").is_some());
    assert!(release_asset_spec_for("solaris", "sparc").is_none());

    let payload = b"integration-release-archive-bytes";
    let hex = format!("{:x}", Sha256::digest(payload));
    let sums = format!(
        "# generated checksums\n{}  *./strmflow-v0.3.4-linux-amd64.tar.gz\n",
        hex.to_ascii_uppercase()
    );
    verify_sha256_sums(&sums, "strmflow-v0.3.4-linux-amd64.tar.gz", payload)
        .expect("uppercase checksum with *./ prefix must pass");
    assert!(verify_sha256_sums(&sums, "strmflow-v0.3.4-linux-amd64.tar.gz", b"tampered").is_err());

    let tmp = tempfile::tempdir().expect("create tempdir");
    let temp_root = tmp.path().join("tmp");
    let exe = tmp.path().join("strmflow");
    std::fs::create_dir_all(&temp_root).expect("create temp_root");
    std::fs::write(&exe, b"exe").expect("write exe");
    std::fs::write(tmp.path().join(".strmflow.update.tmp"), b"tmp").expect("write tmp");
    std::fs::write(tmp.path().join("strmflow.bak"), b"bak").expect("write bak");
    let stale_dir = temp_root.join(format!("{}123", SELF_UPDATE_TEMP_DIR_PREFIX));
    let keep_dir = temp_root.join("unrelated-dir");
    std::fs::create_dir_all(&stale_dir).expect("create stale_dir");
    std::fs::create_dir_all(&keep_dir).expect("create keep_dir");

    let report = cleanup_stale_update_artifacts_in(Some(&exe), &temp_root);
    assert_eq!(report.removed_files, 2);
    assert_eq!(report.removed_dirs, 1);
    assert!(exe.exists());
    assert!(!stale_dir.exists());
    assert!(keep_dir.exists());
}

#[test]
fn test_filemanager_public_rename_security_and_format_contracts() {
    assert_eq!(
        classify_media_kind("Folder", true),
        ("".into(), "dir".into())
    );
    assert_eq!(
        classify_media_kind("movie.MKV", false),
        (".mkv".into(), "video".into())
    );
    assert_eq!(
        classify_media_kind("subs.ass", false),
        (".ass".into(), "subtitle".into())
    );
    assert_eq!(
        classify_media_kind("poster.jpg", false),
        (".jpg".into(), "image".into())
    );
    assert_eq!(
        classify_media_kind("movie.nfo", false),
        (".nfo".into(), "text".into())
    );
    assert_eq!(
        classify_media_kind("movie.strm", false),
        (".strm".into(), "strm".into())
    );
    assert_eq!(
        classify_media_kind("archive.bin", false),
        (".bin".into(), "other".into())
    );

    assert_eq!(
        validate_single_name("  Episode 01.mkv  ").unwrap(),
        "Episode 01.mkv"
    );
    assert!(validate_single_name("../escape").is_err());
    assert!(validate_single_name("bad/name").is_err());
    assert!(validate_single_name("bad\0name").is_err());

    assert!(is_protected_system_path_lexical(Path::new("/etc/passwd")));
    assert!(is_protected_system_path_lexical(Path::new(
        r"C:\Windows\System32"
    )));
    assert!(!is_protected_system_path_lexical(Path::new(
        "/Media/Movies"
    )));
    assert_eq!(
        strip_windows_verbatim_prefix_str(r"\\?\C:\Media\Movies"),
        r"C:\Media\Movies"
    );
    assert_eq!(
        strip_trailing_separators(Path::new("/Media/Movies///")),
        Path::new("/Media/Movies")
    );

    assert_eq!(FmArchiveFormat::parse("zip").unwrap().ext(), "zip");
    assert_eq!(FmArchiveFormat::parse("zip_store").unwrap().ext(), "zip");
    assert_eq!(FmArchiveFormat::parse("tar").unwrap().ext(), "tar");
    assert_eq!(FmArchiveFormat::parse("tar.gz").unwrap().ext(), "tar.gz");
    assert!(FmArchiveFormat::parse("7z").is_err());

    // Batch rename preview detects intra-batch target collisions and sibling collisions.
    let items = vec![
        FmBatchRenameItemInput {
            id: "1".into(),
            name: "ep_a.mkv".into(),
            is_dir: false,
            parent_id: "dir1".into(),
        },
        FmBatchRenameItemInput {
            id: "2".into(),
            name: "ep_b.mkv".into(),
            is_dir: false,
            parent_id: "dir1".into(),
        },
    ];
    let mut collide_rule = base_rename_rule("template");
    collide_rule.template_tokens = vec![
        FmRenameTemplateToken {
            kind: "text".into(),
            value: "same_target".into(),
            prefix: String::new(),
            suffix: String::new(),
            optional: false,
        },
        FmRenameTemplateToken {
            kind: "field".into(),
            value: "ext".into(),
            prefix: String::new(),
            suffix: String::new(),
            optional: false,
        },
    ];
    let rows = compute_batch_rename_preview(&items, &collide_rule, &HashMap::new())
        .expect("preview should succeed");
    assert_eq!(rows.len(), 2);
    assert!(rows.iter().all(|r| r.conflict.is_some()));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn test_filemanager_local_archive_streaming_handles_duplicate_leaf_names_and_ranges() {
    let tmp = tempfile::tempdir().expect("create tempdir");
    let data_dir = tmp.path().join("data");
    let media_dir = tmp.path().join("media");
    let dir_a = media_dir.join("a");
    let dir_b = media_dir.join("b");
    std::fs::create_dir_all(&data_dir).expect("create data_dir");
    std::fs::create_dir_all(&dir_a).expect("create dir_a");
    std::fs::create_dir_all(&dir_b).expect("create dir_b");

    let file_a = dir_a.join("dup.txt");
    let file_b = dir_b.join("dup.txt");
    std::fs::write(&file_a, b"alpha-content").expect("write file_a");
    std::fs::write(&file_b, b"beta-content").expect("write file_b");

    let coord = build_coordinator(&data_dir, &media_dir).await;
    let req = FmDownloadArchiveReq {
        medium: "local".into(),
        drive_id: String::new(),
        item_ids: vec![
            file_a.to_string_lossy().to_string(),
            file_b.to_string_lossy().to_string(),
        ],
        format: "tar".into(),
        archive_name: Some("  bad:name?  ".into()),
    };
    let plan = Arc::new(
        prepare_archive_plan(&coord, &req)
            .await
            .expect("prepare tar plan"),
    );
    assert_eq!(plan.filename, "bad_name_.tar");
    assert_eq!(plan.file_count, 2);

    let full = stream_prepared_archive(coord.clone(), Arc::clone(&plan), None, false, None)
        .expect("stream full tar");
    let total_len = full.content_length.expect("tar exact content_length");
    let full_bytes = to_bytes(full.body, 1024 * 1024)
        .await
        .expect("read full tar");
    assert_eq!(full_bytes.len() as u64, total_len);
    assert!(full_bytes.windows(13).any(|w| w == b"alpha-content"));
    assert!(full_bytes.windows(12).any(|w| w == b"beta-content"));

    // Suffix byte range returns the exact trailing bytes of the full archive.
    let suffix = stream_prepared_archive(
        coord.clone(),
        Arc::clone(&plan),
        Some("bytes=-512"),
        false,
        None,
    )
    .expect("stream suffix range");
    let suffix_bytes = to_bytes(suffix.body, 1024 * 1024)
        .await
        .expect("read suffix bytes");
    assert_eq!(suffix_bytes.len(), 512);
    assert_eq!(&suffix_bytes[..], &full_bytes[full_bytes.len() - 512..]);
}
