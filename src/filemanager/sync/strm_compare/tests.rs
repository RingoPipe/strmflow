use super::scan::scan_orphan_local_strms;
use crate::path_utils::{PathLookupMode, PathLookupSet};
use std::collections::HashSet;
use std::sync::atomic::AtomicBool;

#[test]
fn test_scan_orphan_local_strms_case_modes_and_display_preservation() {
    let tmp = tempfile::tempdir().unwrap();
    let strm_root = crate::path_utils::canonicalize_clean(tmp.path()).unwrap();
    let show_dir = strm_root.join("movies").join("sci-fi");
    std::fs::create_dir_all(&show_dir).unwrap();

    let live_strm = show_dir.join("Dune.strm");
    let trailing_strm = show_dir.join("Arrival.strm");
    let orphan_strm = show_dir.join("TrueOrphan_DisplayCase.strm");
    std::fs::write(&live_strm, b"/mnt/Dune.mkv").unwrap();
    std::fs::write(&trailing_strm, b"/mnt/Arrival.mkv").unwrap();
    std::fs::write(&orphan_strm, b"/mnt/TrueOrphan.mkv").unwrap();

    let allowed_roots = vec![strm_root.clone()];
    let cancel = AtomicBool::new(false);

    // Windows mode matches case mismatches, verbatim-prefixed keys, and trailing dots/spaces.
    let mut win_expected = PathLookupSet::with_mode(PathLookupMode::WindowsCaseInsensitive);
    win_expected.insert(r"\\?\Movies\Sci-Fi\dune.strm");
    win_expected.insert("Movies. /Sci-Fi/arrival.strm ");
    let win_orphans =
        scan_orphan_local_strms(&strm_root, None, &allowed_roots, &win_expected, &cancel).unwrap();
    assert_eq!(win_orphans.len(), 1);
    assert_eq!(
        win_orphans[0].rel_path,
        "movies/sci-fi/TrueOrphan_DisplayCase.strm"
    );
    assert_eq!(
        win_orphans[0].local_path,
        orphan_strm.to_string_lossy().replace('\\', "/")
    );

    // macOS mode matches case mismatches and verbatim prefixes, but not trailing dots/spaces.
    let mut mac_expected = PathLookupSet::with_mode(PathLookupMode::CaseInsensitive);
    mac_expected.insert("Movies/Sci-Fi/dune.strm");
    mac_expected.insert("Movies. /Sci-Fi/arrival.strm ");
    let mac_orphans =
        scan_orphan_local_strms(&strm_root, None, &allowed_roots, &mac_expected, &cancel).unwrap();
    let mac_rel_paths: HashSet<&str> = mac_orphans.iter().map(|i| i.rel_path.as_str()).collect();
    assert_eq!(
        mac_rel_paths,
        [
            "movies/sci-fi/Arrival.strm",
            "movies/sci-fi/TrueOrphan_DisplayCase.strm",
        ]
        .into_iter()
        .collect()
    );

    // Linux/Unix mode keeps strict case sensitivity so case-mismatched paths are reported.
    let mut unix_expected = PathLookupSet::with_mode(PathLookupMode::CaseSensitive);
    unix_expected.insert("Movies/Sci-Fi/dune.strm");
    unix_expected.insert("Movies. /Sci-Fi/arrival.strm ");
    let unix_orphans =
        scan_orphan_local_strms(&strm_root, None, &allowed_roots, &unix_expected, &cancel).unwrap();
    assert_eq!(unix_orphans.len(), 3);
}

#[test]
fn test_scan_expected_and_orphan_local_strms_boundaries_and_cancel() {
    use super::scan::scan_expected_cloud_strms;
    use crate::models::CloudNode;

    let tmp = tempfile::tempdir().unwrap();
    let strm_root = crate::path_utils::canonicalize_clean(tmp.path()).unwrap();
    let existing = strm_root.join("Movies").join("Matched.strm");
    std::fs::create_dir_all(existing.parent().unwrap()).unwrap();
    std::fs::write(&existing, b"/mnt/Movies/Matched.mkv").unwrap();
    std::fs::write(strm_root.join("Movies").join("notes.nfo"), b"<movie/>").unwrap();

    let allowed_roots = vec![strm_root.clone()];
    let strm_exts: HashSet<String> = [".mkv".to_string(), ".mp4".to_string()]
        .into_iter()
        .collect();
    let mk_node = |id: &str, name: &str, is_dir: bool, size: i64| CloudNode {
        id: id.into(),
        drive_id: "drv1".into(),
        parent_id: "drv1".into(),
        name: name.into(),
        is_dir,
        size,
        md5_checksum: String::new(),
        modified_time: 0,
        mime_type: String::new(),
        trashed: false,
        shortcut_target_id: String::new(),
        shortcut_target_mime: String::new(),
    };
    let sub = vec![
        (mk_node("d1", "Movies", true, 0), "Movies".into()),
        (
            mk_node("n1", "poster.jpg", false, 5000),
            "Movies/poster.jpg".into(),
        ),
        (
            mk_node("s1", "TooSmall.mkv", false, 100),
            "Movies/TooSmall.mkv".into(),
        ),
        (
            mk_node("z1", "ZeroSizeAllowed.mkv", false, 0),
            "Movies/ZeroSizeAllowed.mkv".into(),
        ),
        (
            mk_node("m1", "Matched.mkv", false, 2048),
            "Movies/Matched.mkv".into(),
        ),
        (
            mk_node("m2", "Matched.mp4", false, 2048),
            "Movies/Matched.mp4".into(),
        ),
    ];

    let no_cancel = AtomicBool::new(false);
    let (expected, missing, matched) = scan_expected_cloud_strms(
        &strm_root,
        None,
        &allowed_roots,
        sub.clone(),
        &strm_exts,
        1024,
        &no_cancel,
    )
    .unwrap();
    assert_eq!(matched, 1);
    assert_eq!(missing.len(), 1);
    assert_eq!(missing[0].node_id, "z1");
    assert!(expected.contains("Movies/Matched.strm"));
    assert!(expected.contains("Movies/ZeroSizeAllowed.strm"));

    // Nonexistent directory yields empty orphan list without error.
    let missing_dir = strm_root.join("does_not_exist");
    let no_orphans =
        scan_orphan_local_strms(&missing_dir, None, &allowed_roots, &expected, &no_cancel).unwrap();
    assert!(no_orphans.is_empty());

    // Pre-cancelled flag aborts both scanners.
    let cancelled = AtomicBool::new(true);
    assert!(scan_expected_cloud_strms(
        &strm_root,
        None,
        &allowed_roots,
        sub,
        &strm_exts,
        1024,
        &cancelled,
    )
    .is_err());
    assert!(
        scan_orphan_local_strms(&strm_root, None, &allowed_roots, &expected, &cancelled).is_err()
    );
}

async fn seed_compare_fixture(
    data_dir: &std::path::Path,
    strm_base: &std::path::Path,
) -> crate::engine::SyncCoordinator {
    use crate::db::Database;
    use crate::engine::SyncCoordinator;
    use crate::gdrive::GoogleDriveHub;
    use crate::integrations::IntegrationDispatcher;
    use crate::models::{CloudNode, DriveRecord, FileManagerRoot, SyncTask};

    let db = Database::open(&data_dir.join("compare.db")).unwrap();
    let mut cfg = db.load_config().unwrap();
    cfg.file_manager_roots.push(FileManagerRoot {
        id: "r1".into(),
        name: "STRM".into(),
        path: strm_base.to_string_lossy().to_string(),
    });
    db.save_config(&cfg).await.unwrap();

    let drive = DriveRecord {
        drive_id: "drv_cmp".into(),
        drive_name: "CmpDrive".into(),
        account_id: "acc1".into(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        remark: String::new(),
        is_team_drive: true,
        start_page_token: "tok".into(),
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        last_full_sync_at: None,
        last_inc_sync_at: None,
        total_nodes: 3,
        provider_type: Default::default(),
        provider_config_json: "{}".into(),
    };
    db.upsert_drive(&drive).await.unwrap();
    let mk_node =
        |id: &str, parent_id: &str, name: &str, is_dir: bool, size: i64, mime: &str| CloudNode {
            id: id.into(),
            drive_id: "drv_cmp".into(),
            parent_id: parent_id.into(),
            name: name.into(),
            is_dir,
            size,
            md5_checksum: String::new(),
            modified_time: 100,
            mime_type: mime.into(),
            trashed: false,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
        };
    db.upsert_nodes_batch(&[
        mk_node(
            "f_movies",
            "drv_cmp",
            "Movies",
            true,
            0,
            "application/vnd.google-apps.folder",
        ),
        mk_node(
            "v_dune",
            "f_movies",
            "Dune.mkv",
            false,
            4096,
            "video/x-matroska",
        ),
        mk_node(
            "v_missing",
            "f_movies",
            "Arrival.mkv",
            false,
            4096,
            "video/x-matroska",
        ),
    ])
    .await
    .unwrap();

    let task = SyncTask {
        id: "t_cmp".into(),
        name: "CompareTask".into(),
        drive_id: "drv_cmp".into(),
        cloud_monitor_path: "/CmpDrive".into(),
        cloud_monitor_folder_id: "drv_cmp".into(),
        strm_output_dir: strm_base.to_string_lossy().to_string(),
        strm_exts: ".mkv".into(),
        min_video_size_mb: 0,
        ..SyncTask::default()
    };
    db.upsert_task(&task).await.unwrap();

    SyncCoordinator::new(
        db,
        GoogleDriveHub::new("", 4.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    )
}

#[tokio::test]
async fn test_compare_cloud_vs_local_strm_validation_and_task_sub_dir() {
    use super::compare_cloud_vs_local_strm;
    use crate::filemanager::types::FmCompareStrmReq;

    let tmp = tempfile::tempdir().unwrap();
    let data_dir = tmp.path().join("data");
    let strm_base = tmp.path().join("strm");
    let sub_strm = strm_base.join("Movies");
    std::fs::create_dir_all(&data_dir).unwrap();
    std::fs::create_dir_all(&sub_strm).unwrap();
    std::fs::write(sub_strm.join("Dune.strm"), b"/mnt/Dune.mkv").unwrap();
    std::fs::write(sub_strm.join("Stale.strm"), b"/mnt/Stale.mkv").unwrap();

    let coord = seed_compare_fixture(&data_dir, &strm_base).await;

    assert!(compare_cloud_vs_local_strm(
        &coord,
        &FmCompareStrmReq {
            drive_id: "missing_drv".into(),
            folder_id: String::new(),
            task_id: String::new(),
            local_strm_dir: strm_base.to_string_lossy().to_string(),
        },
    )
    .await
    .is_err());

    assert!(compare_cloud_vs_local_strm(
        &coord,
        &FmCompareStrmReq {
            drive_id: "drv_cmp".into(),
            folder_id: String::new(),
            task_id: "missing_task".into(),
            local_strm_dir: String::new(),
        },
    )
    .await
    .is_err());

    let adhoc_err = compare_cloud_vs_local_strm(
        &coord,
        &FmCompareStrmReq {
            drive_id: "drv_cmp".into(),
            folder_id: String::new(),
            task_id: String::new(),
            local_strm_dir: "   ".into(),
        },
    )
    .await
    .unwrap_err();
    assert!(adhoc_err.to_string().contains("本地 STRM 目录"));

    let resp = compare_cloud_vs_local_strm(
        &coord,
        &FmCompareStrmReq {
            drive_id: "drv_cmp".into(),
            folder_id: "f_movies".into(),
            task_id: "t_cmp".into(),
            local_strm_dir: String::new(),
        },
    )
    .await
    .unwrap();
    assert_eq!(resp.cloud_path, "/CmpDrive/Movies");
    assert_eq!(resp.matched_count, 1);
    assert_eq!(resp.missing_local.len(), 1);
    assert_eq!(resp.missing_local[0].node_id, "v_missing");
    assert_eq!(resp.orphan_local.len(), 1);
    assert_eq!(resp.orphan_local[0].rel_path, "Stale.strm");

    coord.shutdown_log_writer().await;
}

#[test]
fn test_scan_orphan_local_strms_skips_nested_data_dir() {
    let tmp = tempfile::tempdir().unwrap();
    let strm_root = crate::path_utils::canonicalize_clean(tmp.path()).unwrap();
    let nested_data_dir = strm_root.join(".strmflow-data");
    std::fs::create_dir_all(&nested_data_dir).unwrap();
    std::fs::write(nested_data_dir.join("internal.strm"), b"/secret").unwrap();
    std::fs::write(strm_root.join("visible_orphan.strm"), b"/mnt/a.mkv").unwrap();

    let allowed_roots = vec![strm_root.clone()];
    let expected = PathLookupSet::new();
    let cancel = AtomicBool::new(false);

    let orphans = scan_orphan_local_strms(
        &strm_root,
        Some(&nested_data_dir),
        &allowed_roots,
        &expected,
        &cancel,
    )
    .unwrap();
    assert_eq!(orphans.len(), 1);
    assert_eq!(orphans[0].rel_path, "visible_orphan.strm");
}

#[tokio::test]
async fn test_compare_cloud_vs_local_strm_rejects_cross_drive_and_non_folder_ids() {
    use super::compare_cloud_vs_local_strm;
    use crate::filemanager::security::is_access_denied_error;
    use crate::filemanager::types::FmCompareStrmReq;
    use crate::models::CloudNode;

    let tmp = tempfile::tempdir().unwrap();
    let data_dir = tmp.path().join("data");
    let strm_base = tmp.path().join("strm");
    std::fs::create_dir_all(&data_dir).unwrap();
    std::fs::create_dir_all(&strm_base).unwrap();

    let coord = seed_compare_fixture(&data_dir, &strm_base).await;
    coord
        .db
        .upsert_nodes_batch(&[CloudNode {
            id: "f_other_drv".into(),
            drive_id: "drv_other".into(),
            parent_id: "drv_other".into(),
            name: "OtherMovies".into(),
            is_dir: true,
            size: 0,
            md5_checksum: String::new(),
            modified_time: 100,
            mime_type: "application/vnd.google-apps.folder".into(),
            trashed: false,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
        }])
        .await
        .unwrap();

    let cross_drive_err = compare_cloud_vs_local_strm(
        &coord,
        &FmCompareStrmReq {
            drive_id: "drv_cmp".into(),
            folder_id: "f_other_drv".into(),
            task_id: "t_cmp".into(),
            local_strm_dir: String::new(),
        },
    )
    .await
    .unwrap_err();
    assert!(is_access_denied_error(&cross_drive_err.to_string()));

    let non_folder_err = compare_cloud_vs_local_strm(
        &coord,
        &FmCompareStrmReq {
            drive_id: "drv_cmp".into(),
            folder_id: "v_dune".into(),
            task_id: "t_cmp".into(),
            local_strm_dir: String::new(),
        },
    )
    .await
    .unwrap_err();
    assert!(is_access_denied_error(&non_folder_err.to_string()));

    coord.shutdown_log_writer().await;
}
