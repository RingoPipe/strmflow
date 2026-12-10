use super::*;
use crate::models::*;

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
    assert!(!is_bdmv_or_dvd_fragment("孤独摇滚/Season 1/S01E01.mkv"));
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
        "good/bad\0name.mkv",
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

    // 1) Directory symlink pointing outside root
    let evil_dir = base.join("escape_dir");
    symlink(&outside, &evil_dir).unwrap();
    assert!(safe_join_under_root(&base, "escape_dir/canary.mkv").is_err());
    assert!(target_strm_file_path(&base, "escape_dir/canary.mkv").is_err());

    // 2) Dangling symlink pointing outside root
    let dangling = base.join("dangling_link");
    symlink(outside.join("nonexistent"), &dangling).unwrap();
    assert!(safe_join_under_root(&base, "dangling_link/canary.mkv").is_err());

    // 3) Pre-existing .strm file symlink pointing outside root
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
