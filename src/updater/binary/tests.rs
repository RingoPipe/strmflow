use super::cleanup::{cleanup_stale_update_artifacts_impl, SyncTempDirGuard, TempDirGuard};
use super::swap::{copy_reader_to_synced_file, is_transient_rename_lock_error};
use super::*;
use crate::outbound::OutboundPolicy;
use std::io::{self, Read};
use std::time::{Duration, Instant};

#[test]
fn test_cleanup_stale_update_artifacts_removes_only_updater_leftovers() {
    let tmp = tempfile::tempdir().unwrap();
    let bin_dir = tmp.path().join("bin");
    let temp_root = tmp.path().join("tmp");
    std::fs::create_dir_all(&bin_dir).unwrap();
    std::fs::create_dir_all(&temp_root).unwrap();

    let exe = bin_dir.join("strmflow");
    let staged = bin_dir.join(".strmflow.update.tmp");
    let backup = bin_dir.join("strmflow.bak");
    let unrelated_bin_file = bin_dir.join("config.toml");
    std::fs::write(&exe, b"bin").unwrap();
    std::fs::write(&staged, b"staged").unwrap();
    std::fs::write(&backup, b"bak").unwrap();
    std::fs::write(&unrelated_bin_file, b"keep").unwrap();

    let stale_dir = temp_root.join(format!("{}abc123", SELF_UPDATE_TEMP_DIR_PREFIX));
    let keep_dir = temp_root.join("other-temp-dir");
    std::fs::create_dir_all(stale_dir.join("extracted")).unwrap();
    std::fs::write(stale_dir.join("extracted/strmflow"), b"old").unwrap();
    std::fs::create_dir_all(&keep_dir).unwrap();
    std::fs::write(keep_dir.join("keep.txt"), b"keep").unwrap();

    let report = cleanup_stale_update_artifacts_in(Some(&exe), &temp_root);
    assert_eq!(report.removed_files, 2);
    assert_eq!(report.removed_dirs, 1);

    assert!(exe.exists());
    assert!(unrelated_bin_file.exists());
    assert!(!staged.exists());
    assert!(!backup.exists());
    assert!(!stale_dir.exists());
    assert!(keep_dir.join("keep.txt").exists());
}

#[test]
fn test_cleanup_stale_update_artifacts_without_backup_preserves_bak_for_retry_path() {
    let tmp = tempfile::tempdir().unwrap();
    let bin_dir = tmp.path().join("bin");
    let temp_root = tmp.path().join("tmp");
    std::fs::create_dir_all(&bin_dir).unwrap();
    std::fs::create_dir_all(&temp_root).unwrap();

    let exe = bin_dir.join("strmflow");
    let staged = bin_dir.join(".strmflow.update.tmp");
    let backup = bin_dir.join("strmflow.bak");
    std::fs::write(&exe, b"bin").unwrap();
    std::fs::write(&staged, b"staged").unwrap();
    std::fs::write(&backup, b"bak").unwrap();

    let stale_dir = temp_root.join(format!("{}def456", SELF_UPDATE_TEMP_DIR_PREFIX));
    std::fs::create_dir_all(&stale_dir).unwrap();

    let report = cleanup_stale_update_artifacts_impl(Some(&exe), &temp_root, false);
    assert_eq!(report.removed_files, 1);
    assert_eq!(report.removed_dirs, 1);
    assert!(!staged.exists());
    assert!(!stale_dir.exists());
    assert!(backup.exists());
}

#[test]
fn test_is_transient_rename_lock_error_recognizes_windows_sharing_and_lock_codes() {
    assert!(is_transient_rename_lock_error(&io::Error::new(
        io::ErrorKind::PermissionDenied,
        "denied",
    )));
    assert!(is_transient_rename_lock_error(&io::Error::new(
        io::ErrorKind::WouldBlock,
        "would block",
    )));
    assert!(is_transient_rename_lock_error(
        &io::Error::from_raw_os_error(5)
    ));
    assert!(is_transient_rename_lock_error(
        &io::Error::from_raw_os_error(32)
    ));
    assert!(is_transient_rename_lock_error(
        &io::Error::from_raw_os_error(33)
    ));
    assert!(!is_transient_rename_lock_error(&io::Error::new(
        io::ErrorKind::NotFound,
        "missing",
    )));
}

#[test]
fn test_copy_reader_to_synced_file_unlinks_partial_dest_on_read_error() {
    struct FailingReader {
        wrote_once: bool,
    }
    impl Read for FailingReader {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            if !self.wrote_once {
                self.wrote_once = true;
                let chunk = b"partial-binary-bytes";
                let n = chunk.len().min(buf.len());
                buf[..n].copy_from_slice(&chunk[..n]);
                return Ok(n);
            }
            Err(io::Error::new(
                io::ErrorKind::BrokenPipe,
                "injected read fault",
            ))
        }
    }

    let tmp = tempfile::tempdir().unwrap();
    let dest = tmp.path().join(".strmflow.update.tmp");
    let mut reader = FailingReader { wrote_once: false };
    let err = copy_reader_to_synced_file(&mut reader, &dest)
        .expect_err("failing reader must return an io error");
    assert_eq!(err.kind(), io::ErrorKind::BrokenPipe);
    assert!(
        !dest.exists(),
        "TempFileGuard must unlink partial destination file on copy failure"
    );
}

#[tokio::test]
async fn test_temp_dir_guard_drop_removes_dir_inside_tokio_runtime() {
    let tmp = tempfile::tempdir().unwrap();
    let work_dir = tmp.path().join("strmflow-self-update-drop-test");
    std::fs::create_dir_all(&work_dir).unwrap();
    std::fs::write(work_dir.join("archive.tar.gz"), b"partial").unwrap();

    {
        let _guard = TempDirGuard::new(work_dir.clone());
    }

    let deadline = tokio::time::Instant::now() + Duration::from_secs(3);
    while work_dir.exists() && tokio::time::Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(15)).await;
    }
    assert!(
        !work_dir.exists(),
        "TempDirGuard drop must asynchronously clean up temp directory"
    );
}

#[test]
fn test_sync_temp_dir_guard_removes_directory_on_drop() {
    let root = tempfile::tempdir().unwrap();
    let work_dir = root.path().join("strmflow-self-update-sync-drop-test");
    std::fs::create_dir_all(&work_dir).unwrap();
    std::fs::write(work_dir.join("archive.tar.gz"), b"payload").unwrap();

    {
        let _guard = SyncTempDirGuard(work_dir.clone());
        assert!(work_dir.exists());
    }

    assert!(
        !work_dir.exists(),
        "SyncTempDirGuard drop must synchronously clean up temp directory"
    );
}

#[tokio::test]
async fn test_apply_native_binary_update_with_cancel_aborts_on_shutdown() {
    use axum::body::Body;
    use axum::routing::get;
    use axum::Router;
    use std::sync::Arc;

    let asset_started = Arc::new(tokio::sync::Notify::new());
    let asset_started_srv = Arc::clone(&asset_started);
    let app = Router::new()
        .route(
            "/SHA256SUMS.txt",
            get(|| async {
                "0000000000000000000000000000000000000000000000000000000000000000  strmflow-test.tar.gz\n"
            }),
        )
        .route(
            "/strmflow-test.tar.gz",
            get(move || {
                let notify = Arc::clone(&asset_started_srv);
                async move {
                    let (tx, rx) = tokio::sync::mpsc::channel::<
                        std::result::Result<axum::body::Bytes, io::Error>,
                    >(2);
                    tokio::spawn(async move {
                        let _ = tx.send(Ok(axum::body::Bytes::from_static(b"chunk-1"))).await;
                        notify.notify_one();
                        tokio::time::sleep(Duration::from_secs(30)).await;
                        let _ = tx.send(Ok(axum::body::Bytes::from_static(b"chunk-2"))).await;
                    });
                    Body::from_stream(tokio_stream::wrappers::ReceiverStream::new(rx))
                }
            }),
        );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let (shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
    let asset_started_c = Arc::clone(&asset_started);
    tokio::spawn(async move {
        asset_started_c.notified().await;
        let _ = shutdown_tx.send(true);
    });

    let client = reqwest::Client::new();
    let policy = OutboundPolicy::from_options(false, &[]);
    let asset_url = format!("http://{}/strmflow-test.tar.gz", addr);
    let checksums_url = format!("http://{}/SHA256SUMS.txt", addr);
    let started = Instant::now();
    let err = apply_native_binary_update_with_cancel(
        &client,
        &policy,
        BinaryUpdateSpec {
            asset_name: "strmflow-test.tar.gz",
            asset_url: &asset_url,
            checksums_url: &checksums_url,
            binary_name: "strmflow",
        },
        Some(shutdown_rx),
    )
    .await
    .expect_err("shutdown signal must abort binary download");

    assert!(
        err.to_string().contains("服务正在关闭"),
        "unexpected error: {}",
        err
    );
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "shutdown must abort stalled binary download promptly (elapsed {:?})",
        started.elapsed()
    );
}
