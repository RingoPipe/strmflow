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

#[test]
fn test_backup_path_and_cleanup_stale_backup_invalid_paths() {
    assert!(backup_path_for(std::path::Path::new("")).is_err());
    assert!(backup_path_for(std::path::Path::new("/")).is_err());
    assert!(!cleanup_stale_backup(std::path::Path::new("")).unwrap());
    assert!(!cleanup_stale_backup(std::path::Path::new("/")).unwrap());

    let tmp = tempfile::tempdir().unwrap();
    let missing_exe = tmp.path().join("strmflow");
    assert!(!cleanup_stale_backup(&missing_exe).unwrap());
    let rb_err =
        restore_backup_executable(&missing_exe).expect_err("restoring without .bak file must fail");
    assert!(rb_err.to_string().contains("未找到可回滚的备份文件"));
}

#[test]
fn test_rollback_rename_with_retry_edge_cases() {
    let tmp = tempfile::tempdir().unwrap();
    let backup = tmp.path().join("strmflow.bak");
    let target = tmp.path().join("strmflow");

    let mut zero_attempt_calls = 0usize;
    rollback_rename_with_retry(&backup, &target, 0, Duration::ZERO, |_, _| {
        zero_attempt_calls += 1;
        Ok(())
    })
    .expect("max_attempts=0 must still perform one attempt");
    assert_eq!(zero_attempt_calls, 1);

    let mut non_transient_calls = 0usize;
    let err = rollback_rename_with_retry(&backup, &target, 5, Duration::ZERO, |_, _| {
        non_transient_calls += 1;
        Err(io::Error::new(io::ErrorKind::NotFound, "missing backup"))
    })
    .expect_err("non-transient error must fail immediately");
    assert_eq!(non_transient_calls, 1);
    assert!(err.to_string().contains("无法将备份文件"));

    let mut transient_calls = 0usize;
    rollback_rename_with_retry(&backup, &target, 4, Duration::ZERO, |_, _| {
        transient_calls += 1;
        match transient_calls {
            1 => Err(io::Error::new(io::ErrorKind::WouldBlock, "busy")),
            2 => Err(io::Error::from_raw_os_error(32)),
            3 => Err(io::Error::from_raw_os_error(33)),
            _ => Ok(()),
        }
    })
    .expect("transient lock errors must retry until success");
    assert_eq!(transient_calls, 4);
}

#[test]
fn test_replace_executable_atomically_error_and_permission_cases() {
    let tmp = tempfile::tempdir().unwrap();
    let target = tmp.path().join("strmflow");
    let missing_new = tmp.path().join("does-not-exist");
    std::fs::write(&target, b"old-binary").unwrap();

    let err = replace_executable_atomically(&target, &missing_new)
        .expect_err("missing new binary must fail");
    assert!(err.to_string().contains("复制并同步新二进制"));
    assert_eq!(std::fs::read(&target).unwrap(), b"old-binary");
    assert!(!tmp.path().join(".strmflow.update.tmp").exists());

    assert!(replace_executable_atomically(std::path::Path::new("/"), &target).is_err());

    let missing_target = tmp.path().join("missing-target");
    let valid_new = tmp.path().join("new-bin");
    std::fs::write(&valid_new, b"new-binary").unwrap();
    let err = replace_executable_atomically(&missing_target, &valid_new)
        .expect_err("missing target executable must fail backup");
    assert!(err.to_string().contains("备份当前"));
    assert!(
        !tmp.path().join(".missing-target.update.tmp").exists(),
        "staging file must be cleaned up when backup fails"
    );

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;

        let non_exec_target = tmp.path().join("non-exec-bin");
        std::fs::write(&non_exec_target, b"old").unwrap();
        std::fs::set_permissions(&non_exec_target, std::fs::Permissions::from_mode(0o644)).unwrap();
        replace_executable_atomically(&non_exec_target, &valid_new)
            .expect("swap should succeed and add executable bits");
        let mode = std::fs::metadata(&non_exec_target)
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o111, 0o111, "replaced binary must be executable");

        let ro_dir = tmp.path().join("readonly-dir");
        std::fs::create_dir_all(&ro_dir).unwrap();
        let ro_target = ro_dir.join("strmflow");
        std::fs::write(&ro_target, b"untouched").unwrap();
        std::fs::set_permissions(&ro_dir, std::fs::Permissions::from_mode(0o555)).unwrap();

        let probe_file = ro_dir.join(".write-probe");
        let dir_is_enforced_readonly = std::fs::File::create(&probe_file).is_err();
        if dir_is_enforced_readonly {
            let err = replace_executable_atomically(&ro_target, &valid_new)
                .expect_err("read-only target directory must reject staging");
            assert!(err.to_string().contains("复制并同步新二进制"));
            assert_eq!(std::fs::read(&ro_target).unwrap(), b"untouched");
        } else {
            let _ = std::fs::remove_file(&probe_file);
        }
        std::fs::set_permissions(&ro_dir, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
}

#[cfg(unix)]
#[test]
fn test_smoke_test_binary_error_output_and_missing_file_cases() {
    let tmp = tempfile::tempdir().unwrap();
    let missing = tmp.path().join("no-such-binary");
    let err = smoke_test_binary_with_timeout(&missing, Duration::from_secs(2))
        .expect_err("missing binary must fail smoke test");
    assert!(err.to_string().contains("设置待验证二进制可执行权限失败"));

    let exit_stderr = tmp.path().join("exit-stderr.sh");
    std::fs::write(&exit_stderr, "#!/bin/sh\necho 'boom-stderr' >&2\nexit 2\n").unwrap();
    let err = smoke_test_binary_with_timeout(&exit_stderr, Duration::from_secs(2))
        .expect_err("non-zero exit with stderr must fail");
    assert!(err.to_string().contains("boom-stderr"));

    let exit_stdout = tmp.path().join("exit-stdout.sh");
    std::fs::write(&exit_stdout, "#!/bin/sh\necho 'boom-stdout'\nexit 3\n").unwrap();
    let err = smoke_test_binary_with_timeout(&exit_stdout, Duration::from_secs(2))
        .expect_err("non-zero exit with stdout-only must surface stdout");
    assert!(err.to_string().contains("boom-stdout"));

    let exit_silent = tmp.path().join("exit-silent.sh");
    std::fs::write(&exit_silent, "#!/bin/sh\nexit 4\n").unwrap();
    let err = smoke_test_binary_with_timeout(&exit_silent, Duration::from_secs(2))
        .expect_err("silent non-zero exit must report no output");
    assert!(err.to_string().contains("无输出"));

    let wrong_banner = tmp.path().join("wrong-banner.sh");
    std::fs::write(&wrong_banner, "#!/bin/sh\necho 'other-tool 1.0.0'\n").unwrap();
    let err = smoke_test_binary_with_timeout(&wrong_banner, Duration::from_secs(2))
        .expect_err("non-strmflow --version output must be rejected");
    assert!(err.to_string().contains("输出异常"));

    let ok_banner = tmp.path().join("ok-banner.sh");
    std::fs::write(&ok_banner, "#!/bin/sh\necho 'StrmFlow 9.9.9'\n").unwrap();
    let out = smoke_test_binary_with_timeout(&ok_banner, Duration::from_secs(2))
        .expect("case-insensitive StrmFlow banner must pass");
    assert_eq!(out, "StrmFlow 9.9.9");
}

#[test]
fn test_verify_sha256_hex_boundary_cases() {
    let short_hex = "a".repeat(63);
    let nonhex = format!("{}z", short_hex);
    let valid_hex = "a".repeat(64);
    let sums = format!(
        "{}  short.tar.gz\n{}  nonhex.tar.gz\n{}  *./good.tar.gz\n",
        short_hex,
        nonhex,
        valid_hex.to_ascii_uppercase(),
    );

    assert!(verify_sha256_hex(&sums, "short.tar.gz", &short_hex).is_err());
    assert!(verify_sha256_hex(&sums, "nonhex.tar.gz", &nonhex).is_err());
    verify_sha256_hex(&sums, "good.tar.gz", &format!("  {} \n", valid_hex))
        .expect("trimmed lowercase hex must match uppercase entry");

    let mismatch = verify_sha256_hex(&sums, "good.tar.gz", &"b".repeat(64))
        .expect_err("mismatched digest must fail");
    assert!(mismatch.to_string().contains("SHA-256 校验失败"));
}

#[test]
fn test_cleanup_stale_update_artifacts_boundary_cases() {
    let tmp = tempfile::tempdir().unwrap();
    let missing_temp = tmp.path().join("does-not-exist");
    let report = cleanup_stale_update_artifacts_in(None, &missing_temp);
    assert_eq!(report, UpdaterCleanupReport::default());

    let temp_root = tmp.path().join("tmp");
    let bin_dir = tmp.path().join("bin");
    std::fs::create_dir_all(&temp_root).unwrap();
    std::fs::create_dir_all(&bin_dir).unwrap();

    // A regular file with the temp-dir prefix and a directory with the .bak suffix must be skipped.
    let prefix_file = temp_root.join(format!("{}not-a-dir", SELF_UPDATE_TEMP_DIR_PREFIX));
    std::fs::write(&prefix_file, b"keep").unwrap();
    let stale_dir = temp_root.join(format!("{}real-dir", SELF_UPDATE_TEMP_DIR_PREFIX));
    std::fs::create_dir_all(&stale_dir).unwrap();

    let exe = bin_dir.join("strmflow");
    std::fs::write(&exe, b"bin").unwrap();
    let bak_dir = bin_dir.join("strmflow.bak");
    std::fs::create_dir_all(&bak_dir).unwrap();

    let report = cleanup_stale_update_artifacts_in(Some(&exe), &temp_root);
    assert_eq!(report.removed_files, 0);
    assert_eq!(report.removed_dirs, 1);
    assert!(prefix_file.exists());
    assert!(bak_dir.exists());
    assert!(!stale_dir.exists());
}

#[tokio::test]
async fn test_apply_native_binary_update_with_cancel_error_paths() {
    use axum::http::StatusCode;
    use axum::routing::get;
    use axum::Router;

    let app = Router::new()
        .route("/sums-500", get(|| async { StatusCode::INTERNAL_SERVER_ERROR }))
        .route(
            "/sums-ok",
            get(|| async {
                "ffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff  strmflow-test.tar.gz\n"
            }),
        )
        .route("/asset-404", get(|| async { StatusCode::NOT_FOUND }))
        .route("/asset-bad-hash", get(|| async { b"not-matching-bytes".as_slice() }));

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let client = reqwest::Client::new();
    let policy = OutboundPolicy::from_options(false, &[]);

    let (_tx, pre_shutdown_rx) = tokio::sync::watch::channel(true);
    let err = apply_native_binary_update_with_cancel(
        &client,
        &policy,
        BinaryUpdateSpec {
            asset_name: "strmflow-test.tar.gz",
            asset_url: &format!("http://{}/asset-bad-hash", addr),
            checksums_url: &format!("http://{}/sums-ok", addr),
            binary_name: "strmflow",
        },
        Some(pre_shutdown_rx),
    )
    .await
    .expect_err("pre-signaled shutdown must abort before network requests");
    assert!(err.to_string().contains("服务正在关闭"));

    let err = apply_native_binary_update_with_cancel(
        &client,
        &policy,
        BinaryUpdateSpec {
            asset_name: "strmflow-test.tar.gz",
            asset_url: &format!("http://{}/asset-bad-hash", addr),
            checksums_url: &format!("http://{}/sums-500", addr),
            binary_name: "strmflow",
        },
        None,
    )
    .await
    .expect_err("non-2xx SHA256SUMS.txt must fail");
    assert!(err.to_string().contains("HTTP 500"));

    let err = apply_native_binary_update_with_cancel(
        &client,
        &policy,
        BinaryUpdateSpec {
            asset_name: "strmflow-test.tar.gz",
            asset_url: &format!("http://{}/asset-404", addr),
            checksums_url: &format!("http://{}/sums-ok", addr),
            binary_name: "strmflow",
        },
        None,
    )
    .await
    .expect_err("non-2xx asset archive must fail");
    assert!(err.to_string().contains("HTTP 404"));

    for bad_name in ["", ".", ".."] {
        let err = apply_native_binary_update_with_cancel(
            &client,
            &policy,
            BinaryUpdateSpec {
                asset_name: bad_name,
                asset_url: &format!("http://{}/asset-bad-hash", addr),
                checksums_url: &format!("http://{}/sums-ok", addr),
                binary_name: "strmflow",
            },
            None,
        )
        .await
        .expect_err("invalid asset filename must be rejected");
        assert!(err.to_string().contains("无效的更新包文件名"));
    }

    let err = apply_native_binary_update_with_cancel(
        &client,
        &policy,
        BinaryUpdateSpec {
            asset_name: "strmflow-test.tar.gz",
            asset_url: &format!("http://{}/asset-bad-hash", addr),
            checksums_url: &format!("http://{}/sums-ok", addr),
            binary_name: "strmflow",
        },
        None,
    )
    .await
    .expect_err("checksum mismatch must fail");
    assert!(err.to_string().contains("SHA-256 校验失败"));
}

#[tokio::test]
async fn test_updater_hardening_asset_name_fail_fast_checksum_and_partial_download_cleanup() {
    use axum::body::Body;
    use axum::routing::get;
    use axum::Router;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    let asset_hits = Arc::new(AtomicUsize::new(0));
    let asset_hits_c = Arc::clone(&asset_hits);
    let app = Router::new()
        .route(
            "/sums-missing",
            get(|| async {
                "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa  other.tar.gz\n"
            }),
        )
        .route(
            "/asset-hit",
            get(move || {
                let hits = Arc::clone(&asset_hits_c);
                async move {
                    hits.fetch_add(1, Ordering::SeqCst);
                    vec![b'x'; 256]
                }
            }),
        )
        .route(
            "/asset-stream",
            get(|| async {
                Body::from_stream(futures::stream::iter(vec![
                    Ok::<_, std::io::Error>(vec![b'x'; 48]),
                    Ok(vec![b'y'; 48]),
                ]))
            }),
        );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let client = reqwest::Client::new();
    let policy = OutboundPolicy::from_options(false, &[]);

    for bad_name in [
        "../evil.tar.gz",
        "dir/evil.tar.gz",
        r"dir\evil.tar.gz",
        "C:evil.tar.gz",
        "D:strmflow-windows-amd64.zip",
        "evil\0.tar.gz",
        "evil\n.tar.gz",
    ] {
        let err = apply_native_binary_update_with_cancel(
            &client,
            &policy,
            BinaryUpdateSpec {
                asset_name: bad_name,
                asset_url: &format!("http://{}/asset-hit", addr),
                checksums_url: &format!("http://{}/sums-missing", addr),
                binary_name: "strmflow",
            },
            None,
        )
        .await
        .expect_err("traversal, drive-prefix, or control-char asset_name must be rejected");
        assert!(err.to_string().contains("无效的更新包文件名"));
    }

    // Missing checksum entry must fail fast before requesting the archive URL.
    let err = apply_native_binary_update_with_cancel(
        &client,
        &policy,
        BinaryUpdateSpec {
            asset_name: "strmflow-test.tar.gz",
            asset_url: &format!("http://{}/asset-hit", addr),
            checksums_url: &format!("http://{}/sums-missing", addr),
            binary_name: "strmflow",
        },
        None,
    )
    .await
    .expect_err("missing checksum entry must fail");
    assert!(err.to_string().contains("SHA256SUMS.txt 中未找到"));
    assert_eq!(
        asset_hits.load(Ordering::SeqCst),
        0,
        "archive endpoint must not be fetched when SHA256SUMS.txt lacks the asset"
    );

    // Partial download file must be removed when streaming size limit is exceeded without Content-Length.
    let tmp = tempfile::tempdir().unwrap();
    let dest = tmp.path().join("partial.tar.gz");
    let resp = client
        .get(format!("http://{}/asset-stream", addr))
        .send()
        .await
        .unwrap();
    assert!(
        resp.content_length().is_none(),
        "chunked response must omit Content-Length to exercise streaming cap"
    );
    let err = download_file_with_sha256(resp, &dest, 64, "test archive")
        .await
        .expect_err("oversized streamed download must fail");
    assert!(err.to_string().contains("超过上限"));
    assert!(!dest.exists(), "partial download file must be cleaned up");
}

#[test]
fn test_updater_hardening_archive_entry_cap_invalid_binary_name_and_symlink_rollback() {
    let tmp = tempfile::tempdir().unwrap();
    let tar_path = tmp.path().join("many.tar.gz");
    {
        let file = std::fs::File::create(&tar_path).unwrap();
        let gz = flate2::write::GzEncoder::new(file, flate2::Compression::fast());
        let mut builder = tar::Builder::new(gz);
        for i in 0..1030 {
            let mut header = tar::Header::new_gnu();
            header.set_size(0);
            header.set_mode(0o644);
            header.set_cksum();
            builder
                .append_data(&mut header, format!("f_{}.txt", i), std::io::empty())
                .unwrap();
        }
        builder.into_inner().unwrap().finish().unwrap();
    }

    let extract_dir = tmp.path().join("extract");
    let err = extract_binary_from_archive_with_limit(&tar_path, &extract_dir, "strmflow", 1024)
        .expect_err("archive exceeding entry cap must be rejected");
    assert!(err.to_string().contains("条目数量超过上限"));

    for bad_bin in [
        "",
        ".",
        "..",
        "../evil",
        "a/b",
        "C:evil.tar.gz",
        "D:strmflow.exe",
        "bad\nbin",
    ] {
        let err = extract_binary_from_archive_with_limit(&tar_path, &extract_dir, bad_bin, 1024)
            .expect_err("invalid binary_name must be rejected");
        assert!(err.to_string().contains("无效的目标可执行文件名"));
    }

    #[cfg(unix)]
    {
        use std::os::unix::fs::symlink;
        let target_exe = tmp.path().join("strmflow");
        let outside = tmp.path().join("outside");
        std::fs::write(&target_exe, b"old").unwrap();
        std::fs::write(&outside, b"external").unwrap();
        let backup = backup_path_for(&target_exe).unwrap();
        symlink(&outside, &backup).unwrap();

        let err = restore_backup_executable(&target_exe)
            .expect_err("symlink .bak must be refused by restore_backup_executable");
        assert!(err.to_string().contains("拒绝回滚"));
        assert_eq!(std::fs::read(&target_exe).unwrap(), b"old");

        // copy_reader_to_synced_file must unlink a pre-existing symlink rather than writing through it.
        let staged = tmp.path().join("staged_link");
        symlink(&outside, &staged).unwrap();
        let mut src = std::io::Cursor::new(b"new-binary");
        copy_reader_to_synced_file(&mut src, &staged).unwrap();
        assert_eq!(std::fs::read(&outside).unwrap(), b"external");
        assert_eq!(std::fs::read(&staged).unwrap(), b"new-binary");
        assert!(!std::fs::symlink_metadata(&staged)
            .unwrap()
            .file_type()
            .is_symlink());
    }
}
