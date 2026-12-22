use super::artifact_cleanup::{cleanup_orphaned_strm_artifacts, collect_task_strm_roots};
#[cfg(windows)]
use super::meta_stage::remove_stage_dir_with_retry;
use super::meta_stage::{
    compact_meta_stage_dir_name, move_staged_file, StageDirGuard, StagedMoveOutcome,
    META_STAGE_DIR_PREFIX,
};
use crate::engine::SyncCoordinator;
use crate::models::*;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::Duration;

#[test]
fn test_cleanup_orphaned_strm_artifacts_removes_stage_dirs_and_meta_tmps() {
    let tmp = tempfile::tempdir().unwrap();
    let strm_root = tmp.path().join("strm");
    let movie_dir = strm_root.join("Movies");
    let stage_dir = strm_root.join(format!("{}deadbeef", META_STAGE_DIR_PREFIX));
    std::fs::create_dir_all(&movie_dir).unwrap();
    std::fs::create_dir_all(stage_dir.join("nested")).unwrap();

    let keep_strm = movie_dir.join("Inception.strm");
    let keep_nfo = movie_dir.join("Inception.nfo");
    let orphan_tmp = movie_dir.join(format!(
        "{}123456{}",
        crate::path_utils::ATOMIC_TMP_FILE_PREFIX,
        crate::path_utils::ATOMIC_TMP_FILE_SUFFIX
    ));
    let keep_other_tmp = movie_dir.join("notes.tmp");
    std::fs::write(&keep_strm, "http://example.com/inception.mkv").unwrap();
    std::fs::write(&keep_nfo, "<movie/>").unwrap();
    std::fs::write(&orphan_tmp, "partial").unwrap();
    std::fs::write(&keep_other_tmp, "user").unwrap();
    std::fs::write(stage_dir.join("nested/poster.jpg"), "partial").unwrap();

    let report = cleanup_orphaned_strm_artifacts(&[strm_root.clone(), strm_root]);
    assert_eq!(report.removed_stage_dirs, 1);
    assert_eq!(report.removed_tmp_files, 1);

    assert!(!stage_dir.exists());
    assert!(!orphan_tmp.exists());
    assert!(keep_strm.exists());
    assert!(keep_nfo.exists());
    assert!(keep_other_tmp.exists());
}

#[test]
fn test_collect_task_strm_roots_includes_mapping_overrides_and_prunes_nested() {
    let tmp = tempfile::tempdir().unwrap();
    let root_a = tmp.path().join("strm_a");
    let root_b = tmp.path().join("strm_b");
    let nested_b = root_b.join("Anime");
    std::fs::create_dir_all(&root_a).unwrap();
    std::fs::create_dir_all(&nested_b).unwrap();

    let make_task = |id: &str, out_dir: &Path, mappings: Vec<TaskFolderMapping>| SyncTask {
        id: id.into(),
        name: id.into(),
        enabled: true,
        drive_id: String::new(),
        cloud_monitor_path: String::new(),
        cloud_monitor_folder_id: String::new(),
        local_mount_root: String::new(),
        strm_output_dir: out_dir.to_string_lossy().to_string(),
        folder_mappings: mappings,
        mount_check_group_id: String::new(),
        realtime_webhook_enabled: false,
        poll_interval_seconds: 0,
        full_sync_interval_hours: 0,
        num_threads: 2,
        meta_download_cap: 0,
        meta_upload_streams: 0,
        meta_upload_cap: 0,
        strm_mode: StrmMode::Local,
        cloud_link_type: CloudLinkType::Cd2,
        cloud_base_url: String::new(),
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
        max_meta_size_mb: 10,
        oversized_meta_approval_enabled: false,
        conflict_policy: MetaConflictPolicy::KeepLocal,
        local_only_policy: MetaLocalOnlyPolicy::KeepLocal,
        upload_meta_whitelist: String::new(),
        enable_paired_orphan_gc: false,
        protect_subtitles_on_delete: false,
        clean_empty_folders: false,
        direct_folder_delete_fastpath: false,
        circuit_breaker_enabled: false,
        max_delete_count: 100,
        max_delete_ratio: 0.5,
        last_run_at: None,
        last_status: String::new(),
    };

    let task1 = make_task(
        "t1",
        &root_a,
        vec![
            TaskFolderMapping {
                cloud_path: "/Movies".into(),
                strm_sub_dir: "Movies".into(),
                ..Default::default()
            },
            TaskFolderMapping {
                cloud_path: "/Override".into(),
                strm_sub_dir: root_b.to_string_lossy().to_string(),
                ..Default::default()
            },
        ],
    );
    let task2 = make_task("t2", &nested_b, vec![]);

    let roots = collect_task_strm_roots(&[task1, task2]);
    let canon_roots: HashSet<PathBuf> = roots
        .iter()
        .map(|p| crate::path_utils::canonicalize_clean(p).unwrap())
        .collect();
    assert_eq!(canon_roots.len(), 2);
    assert!(canon_roots.contains(&crate::path_utils::canonicalize_clean(&root_a).unwrap()));
    assert!(canon_roots.contains(&crate::path_utils::canonicalize_clean(&root_b).unwrap()));
}

#[cfg(unix)]
#[test]
fn test_cleanup_orphaned_strm_artifacts_traverses_symlinked_root_without_following_inner_symlinks()
{
    let tmp = tempfile::tempdir().unwrap();
    let real_strm = tmp.path().join("real_strm");
    let outside_dir = tmp.path().join("outside");
    let stage_dir = real_strm.join(format!("{}abc123", META_STAGE_DIR_PREFIX));
    std::fs::create_dir_all(&stage_dir).unwrap();
    std::fs::create_dir_all(&outside_dir).unwrap();

    let inner_tmp = real_strm.join(format!(
        "{}inside{}",
        crate::path_utils::ATOMIC_TMP_FILE_PREFIX,
        crate::path_utils::ATOMIC_TMP_FILE_SUFFIX
    ));
    let outside_tmp = outside_dir.join(format!(
        "{}outside{}",
        crate::path_utils::ATOMIC_TMP_FILE_PREFIX,
        crate::path_utils::ATOMIC_TMP_FILE_SUFFIX
    ));
    std::fs::write(&inner_tmp, b"orphan").unwrap();
    std::fs::write(&outside_tmp, b"keep").unwrap();

    let inner_link = real_strm.join("ext_link");
    std::os::unix::fs::symlink(&outside_dir, &inner_link).unwrap();
    let symlinked_root = tmp.path().join("strm_mount_link");
    std::os::unix::fs::symlink(&real_strm, &symlinked_root).unwrap();

    let report = cleanup_orphaned_strm_artifacts(&[symlinked_root]);
    assert_eq!(report.removed_stage_dirs, 1);
    assert_eq!(report.removed_tmp_files, 1);
    assert!(!stage_dir.exists());
    assert!(!inner_tmp.exists());
    assert!(outside_tmp.exists());
}

#[tokio::test]
async fn test_spawn_startup_strm_artifact_cleanup_waits_for_strm_dir_lock() {
    let tmp = tempfile::tempdir().unwrap();
    let strm_root = tmp.path().join("strm");
    std::fs::create_dir_all(&strm_root).unwrap();
    let orphan_tmp = strm_root.join(format!(
        "{}locked_test{}",
        crate::path_utils::ATOMIC_TMP_FILE_PREFIX,
        crate::path_utils::ATOMIC_TMP_FILE_SUFFIX
    ));
    std::fs::write(&orphan_tmp, b"partial").unwrap();

    let db = crate::db::Database::open(&tmp.path().join("test.db")).unwrap();
    let coord = SyncCoordinator::new(
        db,
        crate::gdrive::GoogleDriveHub::new("", 4.0).unwrap(),
        crate::integrations::IntegrationDispatcher::new().unwrap(),
    );
    let task = SyncTask {
        id: "t_lock".into(),
        name: "t_lock".into(),
        enabled: true,
        drive_id: String::new(),
        cloud_monitor_path: String::new(),
        cloud_monitor_folder_id: String::new(),
        local_mount_root: String::new(),
        strm_output_dir: strm_root.to_string_lossy().to_string(),
        folder_mappings: vec![],
        mount_check_group_id: String::new(),
        realtime_webhook_enabled: false,
        poll_interval_seconds: 0,
        full_sync_interval_hours: 0,
        num_threads: 2,
        meta_download_cap: 0,
        meta_upload_streams: 0,
        meta_upload_cap: 0,
        strm_mode: StrmMode::Local,
        cloud_link_type: CloudLinkType::Cd2,
        cloud_base_url: String::new(),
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
        max_meta_size_mb: 10,
        oversized_meta_approval_enabled: false,
        conflict_policy: MetaConflictPolicy::KeepLocal,
        local_only_policy: MetaLocalOnlyPolicy::KeepLocal,
        upload_meta_whitelist: String::new(),
        enable_paired_orphan_gc: false,
        protect_subtitles_on_delete: false,
        clean_empty_folders: false,
        direct_folder_delete_fastpath: false,
        circuit_breaker_enabled: false,
        max_delete_count: 100,
        max_delete_ratio: 0.5,
        last_run_at: None,
        last_status: String::new(),
    };

    let guard = coord.try_lock_strm_dir(&strm_root).unwrap();
    assert!(coord.spawn_startup_strm_artifact_cleanup(vec![task]));
    tokio::task::yield_now().await;
    assert!(
        orphan_tmp.exists(),
        "background cleanup must wait for strm_dir_locks before removing temp files"
    );

    drop(guard);
    assert!(coord.drain_background_tasks(Duration::from_secs(5)).await);
    assert!(!orphan_tmp.exists());
    coord.shutdown_log_writer().await;
}

#[test]
fn test_compact_meta_stage_dir_name_preserves_prefix_and_short_suffix() {
    let name = compact_meta_stage_dir_name();
    assert!(name.starts_with(META_STAGE_DIR_PREFIX));
    assert_eq!(
        name.len(),
        META_STAGE_DIR_PREFIX.len() + 10,
        "stage dir name should use compact 10-hex suffix"
    );
    let hex = &name[META_STAGE_DIR_PREFIX.len()..];
    assert!(hex.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')));
}

#[test]
fn test_move_staged_file_skips_deleted_parent_without_recreating() {
    let tmp = tempfile::tempdir().unwrap();
    let stage_dir = tmp.path().join(".strmflow_stage_test");
    std::fs::create_dir_all(&stage_dir).unwrap();
    let staged_src = stage_dir.join("000000.stage");
    std::fs::write(&staged_src, b"<nfo/>").unwrap();

    let missing_parent = tmp.path().join("DeletedShow");
    let final_dst = missing_parent.join("show.nfo");

    let outcome = move_staged_file(&staged_src, &final_dst, true, None).unwrap();
    assert_eq!(outcome, StagedMoveOutcome::SkippedDeletedParent);
    assert!(!missing_parent.exists());
    assert!(!final_dst.exists());

    // When `require_existing_parent == false`, missing parents are created and the file moves.
    let outcome = move_staged_file(&staged_src, &final_dst, false, None).unwrap();
    assert_eq!(outcome, StagedMoveOutcome::Moved);
    assert_eq!(std::fs::read(&final_dst).unwrap(), b"<nfo/>");
}

#[cfg(windows)]
#[test]
fn test_windows_long_path_move_staged_file() {
    let tmp = tempfile::tempdir().unwrap();
    let mut deep = tmp.path().to_path_buf();
    for i in 0..6 {
        deep.push(format!("stage_dir_{}_{}", i, "m".repeat(42)));
    }
    let stage_dir = deep.join(compact_meta_stage_dir_name());
    std::fs::create_dir_all(crate::path_utils::to_windows_io_path(&stage_dir)).unwrap();

    let staged_src = stage_dir.join("000000.stage");
    let final_dst = deep.join("final_long_metadata_poster.nfo");
    assert!(final_dst.to_string_lossy().encode_utf16().count() > 260);
    std::fs::write(
        crate::path_utils::to_windows_io_path(&staged_src),
        b"<nfo/>",
    )
    .unwrap();

    move_staged_file(&staged_src, &final_dst, false, None).unwrap();
    assert_eq!(
        std::fs::read(crate::path_utils::to_windows_io_path(&final_dst)).unwrap(),
        b"<nfo/>"
    );
    remove_stage_dir_with_retry(&stage_dir);
    assert!(!crate::path_utils::to_windows_io_path(&stage_dir).exists());
}

#[tokio::test]
async fn test_stage_dir_guard_drop_inside_tokio_runtime_cleans_dir_async() {
    let tmp = tempfile::tempdir().unwrap();
    let stage_dir = tmp.path().join(compact_meta_stage_dir_name());
    std::fs::create_dir_all(&stage_dir).unwrap();
    std::fs::write(stage_dir.join("000001.stage"), b"staged-payload").unwrap();

    {
        let _guard = StageDirGuard::new(stage_dir.clone());
    }

    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(3);
    while stage_dir.exists() && tokio::time::Instant::now() < deadline {
        tokio::time::sleep(std::time::Duration::from_millis(15)).await;
    }
    assert!(
        !stage_dir.exists(),
        "StageDirGuard drop inside Tokio runtime must offload and remove staging dir"
    );
}
