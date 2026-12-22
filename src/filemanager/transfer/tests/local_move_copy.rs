use super::super::super::*;
use super::super::*;
use super::cloud_failover::setup_failover_pool_coord;
use crate::db::Database;
use crate::engine::SyncCoordinator;
use crate::models::*;

#[tokio::test]
async fn test_execute_local_move_item_cross_fs_fallback_file_dir_and_symlink() {
    use super::super::super::security::collect_allowed_local_roots;
    use super::super::local::{execute_local_move_item_with_rename, LocalTransferItem};
    use std::ffi::OsString;

    let tmp = tempfile::tempdir().unwrap();
    let data_dir = tmp.path().join("data");
    let root = tmp.path().join("media");
    let src_dir = root.join("src");
    let dst_dir = root.join("dst");
    std::fs::create_dir_all(&data_dir).unwrap();
    std::fs::create_dir_all(&src_dir).unwrap();
    std::fs::create_dir_all(&dst_dir).unwrap();

    let db = Database::open(&data_dir.join("cross_fs_move.db")).unwrap();
    let mut cfg = db.load_config().unwrap();
    cfg.logging.log_save_enabled = false;
    cfg.file_manager_roots.push(FileManagerRoot {
        id: "r-media".into(),
        name: "Media".into(),
        path: root.to_string_lossy().to_string(),
    });
    db.save_config(&cfg).await.unwrap();
    let gdrive = crate::gdrive::GoogleDriveHub::new("", 4.0).unwrap();
    let dispatcher = crate::integrations::IntegrationDispatcher::new().unwrap();
    let coord = SyncCoordinator::new(db, gdrive, dispatcher);
    coord.update_logging_config(cfg.logging.clone());
    let allowed_roots = collect_allowed_local_roots(&coord).await.unwrap();

    // Regular file fallback when std::fs::rename returns a cross-device error
    let src_file = src_dir.join("movie.strm");
    let dst_file = dst_dir.join("movie.strm");
    std::fs::write(&src_file, "http://127.0.0.1/movie.mkv").unwrap();
    let file_item = LocalTransferItem {
        raw: src_file.to_string_lossy().to_string(),
        src: src_file.clone(),
        dst: dst_file.clone(),
        fname: OsString::from("movie.strm"),
    };
    let mut out = FmOpResult {
        succeeded: 0,
        failed: 0,
        messages: Vec::new(),
        errors: Vec::new(),
    };
    execute_local_move_item_with_rename(
        &coord,
        &file_item,
        false,
        &allowed_roots,
        &mut out,
        |_, _| Err(std::io::Error::other("simulated EXDEV")),
    );
    assert_eq!(out.succeeded, 1, "errors: {:?}", out.errors);
    assert_eq!(out.failed, 0);
    assert!(
        !src_file.exists(),
        "source file must be removed after fallback copy"
    );
    assert_eq!(
        std::fs::read_to_string(&dst_file).unwrap(),
        "http://127.0.0.1/movie.mkv"
    );

    // Nested directory fallback
    let src_nested = src_dir.join("Season01");
    std::fs::create_dir_all(src_nested.join("extras")).unwrap();
    std::fs::write(src_nested.join("ep01.nfo"), "<episodedetails/>").unwrap();
    std::fs::write(src_nested.join("extras").join("note.txt"), "bonus").unwrap();
    let dst_nested = dst_dir.join("Season01");
    let dir_item = LocalTransferItem {
        raw: src_nested.to_string_lossy().to_string(),
        src: src_nested.clone(),
        dst: dst_nested.clone(),
        fname: OsString::from("Season01"),
    };
    execute_local_move_item_with_rename(
        &coord,
        &dir_item,
        true,
        &allowed_roots,
        &mut out,
        |_, _| Err(std::io::Error::other("simulated EXDEV")),
    );
    assert_eq!(out.succeeded, 2, "errors: {:?}", out.errors);
    assert_eq!(out.failed, 0);
    assert!(
        !src_nested.exists(),
        "source directory must be removed after fallback copy"
    );
    assert_eq!(
        std::fs::read_to_string(dst_nested.join("ep01.nfo")).unwrap(),
        "<episodedetails/>"
    );
    assert_eq!(
        std::fs::read_to_string(dst_nested.join("extras").join("note.txt")).unwrap(),
        "bonus"
    );

    // Confined symlink fallback must unlink only the symlink and preserve its target
    #[cfg(unix)]
    {
        use std::os::unix::fs::symlink;
        let target_file = root.join("real_target.txt");
        std::fs::write(&target_file, "KEEP_ME_INTACT").unwrap();
        let src_link = src_dir.join("linked_copy.txt");
        symlink(&target_file, &src_link).unwrap();
        let dst_link = dst_dir.join("linked_copy.txt");
        let link_item = LocalTransferItem {
            raw: src_link.to_string_lossy().to_string(),
            src: src_link.clone(),
            dst: dst_link.clone(),
            fname: OsString::from("linked_copy.txt"),
        };
        execute_local_move_item_with_rename(
            &coord,
            &link_item,
            false,
            &allowed_roots,
            &mut out,
            |_, _| Err(std::io::Error::other("simulated EXDEV")),
        );
        assert_eq!(out.succeeded, 3, "errors: {:?}", out.errors);
        assert_eq!(out.failed, 0);
        assert!(
            std::fs::symlink_metadata(&src_link).is_err(),
            "symlink entry must be removed after fallback move"
        );
        assert_eq!(
            std::fs::read_to_string(&target_file).unwrap(),
            "KEEP_ME_INTACT",
            "underlying target file must remain intact"
        );
        assert_eq!(
            std::fs::read_to_string(&dst_link).unwrap(),
            "KEEP_ME_INTACT"
        );
    }
}

#[tokio::test]
async fn test_local_to_cloud_move_reports_unlink_failure_and_preserves_uploaded_node() {
    use axum::{
        http::{header, StatusCode},
        routing::{post, put},
        Json, Router,
    };
    use std::sync::Arc;

    let tmp = tempfile::tempdir().unwrap();
    let data_dir = tmp.path().join("data");
    let local_root = tmp.path().join("media");
    std::fs::create_dir_all(&data_dir).unwrap();
    std::fs::create_dir_all(&local_root).unwrap();

    let local_file = local_root.join("locked.mkv");
    std::fs::write(&local_file, b"sample-data").unwrap();

    #[cfg(windows)]
    {
        let mut perms = std::fs::metadata(&local_file).unwrap().permissions();
        perms.set_readonly(true);
        std::fs::set_permissions(&local_file, perms).unwrap();
    }

    let db = Database::open(&data_dir.join("local_move_unlink_err.db")).unwrap();
    let mut cfg = db.load_config().unwrap();
    cfg.file_manager_roots.push(FileManagerRoot {
        id: "r-media".into(),
        name: "Media".into(),
        path: local_root.to_string_lossy().to_string(),
    });
    db.save_config(&cfg).await.unwrap();

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let base_url = format!("http://{}", addr);
    let session_url = format!("{}/upload/session/1", base_url);
    let local_file_for_srv = Arc::new(local_file.clone());

    let app = Router::new()
        .route(
            "/upload/drive/v3/files",
            post({
                let session_url = session_url.clone();
                move || {
                    let session_url = session_url.clone();
                    async move {
                        (
                            StatusCode::OK,
                            [(header::LOCATION, session_url)],
                            String::new(),
                        )
                    }
                }
            }),
        )
        .route(
            "/upload/session/1",
            put({
                let local_file_for_srv = local_file_for_srv.clone();
                move || {
                    let local_file_for_srv = local_file_for_srv.clone();
                    async move {
                        // Remove the source file on Unix after bytes are uploaded so
                        // tokio::fs::remove_file fails deterministically even as root.
                        #[cfg(not(windows))]
                        {
                            let _ = std::fs::remove_file(&*local_file_for_srv);
                        }
                        let _ = &local_file_for_srv;
                        (
                            StatusCode::OK,
                            Json(serde_json::json!({
                                "id": "uploaded_node_1",
                                "name": "locked.mkv",
                                "parents": ["drv_up"],
                                "mimeType": "video/x-matroska",
                                "size": "11",
                                "modifiedTime": "2026-01-01T00:00:00Z"
                            })),
                        )
                    }
                }
            }),
        );

    let srv = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let (coord, _, _) = setup_failover_pool_coord(&db, "drv_up", &base_url).await;
    let res = transfer_items(
        &coord,
        &FmTransferReq {
            src_medium: "local".into(),
            src_drive_id: String::new(),
            item_ids: vec![local_file.to_string_lossy().to_string()],
            dst_medium: "gdrive".into(),
            dst_drive_id: "drv_up".into(),
            dst_folder_id: "drv_up".into(),
            dst_path: String::new(),
            delete_source: false,
        },
        true,
    )
    .await
    .unwrap();
    srv.abort();

    #[cfg(windows)]
    {
        if local_file.exists() {
            let mut perms = std::fs::metadata(&local_file).unwrap().permissions();
            #[allow(clippy::permissions_set_readonly_false)]
            perms.set_readonly(false);
            let _ = std::fs::set_permissions(&local_file, perms);
        }
    }

    assert_eq!(res.succeeded, 0);
    assert_eq!(res.failed, 1);
    assert_eq!(res.errors.len(), 1);
    assert!(
        res.errors[0].contains("已上传")
            && res.errors[0].contains("删除本地源文件")
            && res.errors[0].contains("失败"),
        "expected explicit local unlink failure message, got: {:?}",
        res.errors
    );
    let saved = db.get_node("uploaded_node_1").await.unwrap();
    assert!(
        saved.is_some(),
        "uploaded cloud node must still be persisted in SQLite"
    );
}

#[test]
fn test_atomic_copy_file_no_clobber_preserves_existing_and_cleans_tmp_on_error() {
    let tmp = tempfile::tempdir().unwrap();
    let src_dir = tmp.path().join("src");
    let dst_dir = tmp.path().join("dst");
    std::fs::create_dir_all(&src_dir).unwrap();
    std::fs::create_dir_all(&dst_dir).unwrap();

    let src_file = src_dir.join("movie.mkv");
    let dst_file = dst_dir.join("movie.mkv");
    std::fs::write(&src_file, b"SOURCE_PAYLOAD").unwrap();

    crate::path_utils::atomic_copy_file_no_clobber(&src_file, &dst_file).unwrap();
    assert_eq!(std::fs::read(&dst_file).unwrap(), b"SOURCE_PAYLOAD");

    std::fs::write(&src_file, b"NEW_PAYLOAD").unwrap();
    let collision_err = crate::path_utils::atomic_copy_file_no_clobber(&src_file, &dst_file)
        .expect_err("existing destination must not be overwritten");
    assert_eq!(collision_err.kind(), std::io::ErrorKind::AlreadyExists);
    assert_eq!(std::fs::read(&dst_file).unwrap(), b"SOURCE_PAYLOAD");

    let missing_src = src_dir.join("missing.mkv");
    let failed_dst = dst_dir.join("failed.mkv");
    let missing_err = crate::path_utils::atomic_copy_file_no_clobber(&missing_src, &failed_dst)
        .expect_err("missing source must fail");
    assert_eq!(missing_err.kind(), std::io::ErrorKind::NotFound);
    assert!(!failed_dst.exists());

    let leftover_tmps: Vec<_> = std::fs::read_dir(&dst_dir)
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
        "no-clobber atomic copy must clean up sibling temp files on collision or error: {:?}",
        leftover_tmps
    );
}

#[test]
fn test_atomic_copy_file_no_clobber_cancellable_aborts_mid_copy_and_cleans_tmp() {
    let tmp = tempfile::tempdir().unwrap();
    let src_dir = tmp.path().join("src");
    let dst_dir = tmp.path().join("dst");
    std::fs::create_dir_all(&src_dir).unwrap();
    std::fs::create_dir_all(&dst_dir).unwrap();

    let src_file = src_dir.join("large.mkv");
    let dst_file = dst_dir.join("large.mkv");
    let payload = vec![0xABu8; crate::path_utils::ATOMIC_COPY_CHUNK_BYTES * 2 + 123];
    std::fs::write(&src_file, &payload).unwrap();

    // Check 1 is upfront before open; check 2 is before chunk 1; check 3 cancels before chunk 2.
    let mut checks = 0usize;
    let err =
        crate::path_utils::atomic_copy_file_no_clobber_cancellable(&src_file, &dst_file, || {
            checks += 1;
            checks >= 3
        })
        .expect_err("mid-copy cancellation must abort copy");
    assert_eq!(err.kind(), std::io::ErrorKind::Interrupted);
    assert_eq!(checks, 3);
    assert!(
        !dst_file.exists(),
        "cancelled copy must not leave partial destination file"
    );

    let leftover_tmps: Vec<_> = std::fs::read_dir(&dst_dir)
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
        "cancelled copy must clean up sibling temp file: {:?}",
        leftover_tmps
    );
}

#[tokio::test]
async fn test_cross_fs_move_cancellation_preserves_source() {
    use std::sync::atomic::{AtomicBool, Ordering};

    let tmp = tempfile::tempdir().unwrap();
    let data_dir = tmp.path().join("data");
    let root = tmp.path().join("media");
    let src_dir = root.join("src");
    let dst_dir = root.join("dst");
    let nested_dir = src_dir.join("folder");
    std::fs::create_dir_all(&data_dir).unwrap();
    std::fs::create_dir_all(&nested_dir).unwrap();
    std::fs::create_dir_all(&dst_dir).unwrap();

    let src_file = src_dir.join("ep01.mkv");
    std::fs::write(&src_file, b"KEEP_ME").unwrap();
    let nested_file = nested_dir.join("ep02.mkv");
    std::fs::write(&nested_file, b"KEEP_DIR").unwrap();

    // Post-copy source removal must abort when cancelled, preserving both files and directories.
    let cancelled = AtomicBool::new(true);
    let file_err = local::remove_moved_local_source_cancellable(&src_file, false, &cancelled)
        .expect_err("cancelled move must not delete source file");
    assert!(
        is_blocking_fs_timeout_error(&file_err.to_string()),
        "expected timeout error, got: {}",
        file_err
    );
    assert!(src_file.exists(), "source file must remain intact");

    let dir_err = local::remove_moved_local_source_cancellable(&nested_dir, true, &cancelled)
        .expect_err("cancelled move must not delete source directory");
    assert!(
        is_blocking_fs_timeout_error(&dir_err.to_string()),
        "expected timeout error, got: {}",
        dir_err
    );
    assert!(
        nested_file.exists(),
        "source directory contents must remain intact"
    );

    // Cross-FS fallback triggered when rename fails while cancel flips true must preserve source.
    let db = Database::open(&data_dir.join("move_cancel.db")).unwrap();
    let mut cfg = db.load_config().unwrap();
    cfg.file_manager_roots.push(FileManagerRoot {
        id: "r-media".into(),
        name: "Media".into(),
        path: root.to_string_lossy().to_string(),
    });
    db.save_config(&cfg).await.unwrap();
    let gdrive = crate::gdrive::GoogleDriveHub::new("", 4.0).unwrap();
    let dispatcher = crate::integrations::IntegrationDispatcher::new().unwrap();
    let coord = SyncCoordinator::new(db, gdrive, dispatcher);
    let allowed_roots = vec![crate::path_utils::canonicalize_clean(&root).unwrap()];

    let dst_file = dst_dir.join("ep01.mkv");
    let item = local::LocalTransferItem {
        raw: src_file.to_string_lossy().to_string(),
        src: src_file.clone(),
        dst: dst_file.clone(),
        fname: std::ffi::OsString::from("ep01.mkv"),
    };
    let cancel_flag = AtomicBool::new(false);
    let mut out = FmOpResult {
        succeeded: 0,
        failed: 0,
        messages: Vec::new(),
        errors: Vec::new(),
    };
    local::execute_local_move_item_with_rename_cancellable(
        &coord,
        &item,
        false,
        &allowed_roots,
        &mut out,
        &cancel_flag,
        |_src, _dst| {
            cancel_flag.store(true, Ordering::Release);
            Err(std::io::Error::other("simulated EXDEV"))
        },
    );
    assert_eq!(out.succeeded, 0);
    assert_eq!(out.failed, 1);
    assert!(
        out.errors
            .iter()
            .any(|e| e.contains(BLOCKING_FS_TIMEOUT_PREFIX)),
        "expected timeout cancellation error in out.errors, got: {:?}",
        out.errors
    );
    assert!(
        src_file.exists(),
        "source file must remain after cancelled fallback"
    );
    assert!(
        !dst_file.exists(),
        "destination file must not exist after cancelled fallback"
    );
}
