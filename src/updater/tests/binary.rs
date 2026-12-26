use super::super::*;
use axum::{routing::get, Router};

#[tokio::test]
async fn test_apply_native_binary_update_validates_download_urls() {
    use std::sync::atomic::{AtomicUsize, Ordering};

    let hits = Arc::new(AtomicUsize::new(0));
    let hits_srv = hits.clone();
    let app = Router::new().fallback(get(move || {
        let hits = hits_srv.clone();
        async move {
            hits.fetch_add(1, Ordering::SeqCst);
            "unexpected"
        }
    }));

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let mut strict_cfg = AppConfig::default();
    strict_cfg.server.block_private_outbound = true;
    let policy = OutboundPolicy::from_options(true, &[]);
    let client = build_github_client_with_policy(&strict_cfg, policy.clone())
        .expect("build strict github client");

    let err = binary::apply_native_binary_update(
        &client,
        &policy,
        "strmflow-linux-amd64.tar.gz",
        "https://github.com/RingoPipe/strmflow/releases/download/v9.9.9/strmflow-linux-amd64.tar.gz",
        &format!("http://{}/SHA256SUMS.txt", addr),
        "strmflow",
    )
    .await
    .expect_err("loopback checksums_url must be rejected");
    assert!(
        err.to_string().contains("出站请求已拦截"),
        "unexpected checksums_url error: {}",
        err
    );

    let err = binary::apply_native_binary_update(
        &client,
        &policy,
        "strmflow-linux-amd64.tar.gz",
        "http://169.254.169.254/latest/meta-data/",
        "https://github.com/RingoPipe/strmflow/releases/download/v9.9.9/SHA256SUMS.txt",
        "strmflow",
    )
    .await
    .expect_err("metadata asset_url must be rejected");
    assert!(
        err.to_string().contains("出站请求已拦截"),
        "unexpected asset_url error: {}",
        err
    );

    let err = binary::apply_native_binary_update(
        &client,
        &policy,
        "strmflow-linux-amd64.tar.gz",
        "file:///etc/passwd",
        "https://github.com/RingoPipe/strmflow/releases/download/v9.9.9/SHA256SUMS.txt",
        "strmflow",
    )
    .await
    .expect_err("non-http scheme must be rejected");
    assert!(
        err.to_string().contains("不允许的出站 URL 协议"),
        "unexpected scheme error: {}",
        err
    );

    assert_eq!(
        hits.load(Ordering::SeqCst),
        0,
        "local listener must receive zero requests when download URLs are rejected"
    );

    server.abort();
}

#[tokio::test]
async fn test_binary_download_streaming_sha256_and_size_caps() {
    use axum::body::Body;
    use axum::response::IntoResponse;

    let payload = b"chunk-one-chunk-two-chunk-three-strmflow-binary".to_vec();
    let payload_for_ok = payload.clone();
    let app = Router::new()
        .route("/sums-big", get(|| async { "a".repeat(256) }))
        .route(
            "/archive-stream-ok",
            get(move || {
                let data = payload_for_ok.clone();
                async move {
                    let chunks: Vec<Result<Vec<u8>, std::io::Error>> =
                        data.chunks(7).map(|c| Ok(c.to_vec())).collect();
                    Body::from_stream(futures::stream::iter(chunks)).into_response()
                }
            }),
        )
        .route(
            "/archive-stream-overflow",
            get(|| async {
                let chunks: Vec<Result<Vec<u8>, std::io::Error>> =
                    (0..10).map(|_| Ok(vec![b'x'; 32])).collect();
                Body::from_stream(futures::stream::iter(chunks)).into_response()
            }),
        );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let cfg = AppConfig::default();
    let policy = OutboundPolicy::from_options(false, &[]);
    let client = build_binary_download_client_with_policy(&cfg, policy)
        .expect("build binary download client");

    // SHA256SUMS.txt size cap enforcement.
    let sums_resp = client
        .get(format!("http://{}/sums-big", addr))
        .send()
        .await
        .unwrap();
    let sums_err = binary::download_text_with_limit(sums_resp, 64, "SHA256SUMS.txt")
        .await
        .expect_err("oversized checksums response must fail");
    assert!(sums_err.to_string().contains("超过上限"));

    // Streaming archive download with incremental SHA-256 verification.
    let tmp_dir = tempfile::tempdir().unwrap();
    let ok_path = tmp_dir.path().join("archive.tar.gz");
    let ok_resp = client
        .get(format!("http://{}/archive-stream-ok", addr))
        .send()
        .await
        .unwrap();
    let actual_hex = binary::download_file_with_sha256(ok_resp, &ok_path, 1024, "test archive")
        .await
        .expect("streaming download should succeed");
    assert_eq!(std::fs::read(&ok_path).unwrap(), payload);

    let sums_text = format!("{}  strmflow-test.tar.gz\n", actual_hex);
    binary::verify_sha256_hex(&sums_text, "strmflow-test.tar.gz", &actual_hex)
        .expect("matching streaming SHA-256 must pass");
    assert!(
        binary::verify_sha256_hex(&sums_text, "strmflow-test.tar.gz", &"0".repeat(64)).is_err()
    );

    // Chunked archive exceeding max_bytes mid-stream without Content-Length must fail.
    let overflow_path = tmp_dir.path().join("overflow.tar.gz");
    let overflow_resp = client
        .get(format!("http://{}/archive-stream-overflow", addr))
        .send()
        .await
        .unwrap();
    let overflow_err =
        binary::download_file_with_sha256(overflow_resp, &overflow_path, 100, "test archive")
            .await
            .expect_err("streaming archive over cap must fail");
    assert!(overflow_err.to_string().contains("超过上限"));

    server.abort();
}

#[test]
fn test_extract_binary_from_tar_gz_and_zip_guards_traversal_symlinks_and_size() {
    use std::io::Write;

    let tmp_dir = tempfile::tempdir().unwrap();

    // Valid tar.gz extraction (nested directory).
    let valid_tgz = tmp_dir.path().join("valid.tar.gz");
    {
        let file = std::fs::File::create(&valid_tgz).unwrap();
        let gz = flate2::write::GzEncoder::new(file, flate2::Compression::default());
        let mut builder = tar::Builder::new(gz);
        let data = b"#!/bin/sh\necho strmflow\n";
        let mut header = tar::Header::new_gnu();
        header.set_size(data.len() as u64);
        header.set_mode(0o755);
        header.set_cksum();
        builder
            .append_data(&mut header, "release/strmflow", &data[..])
            .unwrap();
        builder.into_inner().unwrap().finish().unwrap();
    }
    let out_tgz = tmp_dir.path().join("out_tgz");
    let bin_path =
        binary::extract_binary_from_archive_with_limit(&valid_tgz, &out_tgz, "strmflow", 1024)
            .expect("valid tar.gz should extract");
    assert_eq!(
        std::fs::read(&bin_path).unwrap(),
        b"#!/bin/sh\necho strmflow\n"
    );

    // tar.gz with oversized payload must be rejected.
    let out_tgz_small = tmp_dir.path().join("out_tgz_small");
    let size_err =
        binary::extract_binary_from_archive_with_limit(&valid_tgz, &out_tgz_small, "strmflow", 8)
            .expect_err("oversized tar.gz extraction must fail");
    assert!(size_err.to_string().contains("超过上限"));

    // tar.gz with symlink entry must be rejected.
    let symlink_tgz = tmp_dir.path().join("symlink.tar.gz");
    {
        let file = std::fs::File::create(&symlink_tgz).unwrap();
        let gz = flate2::write::GzEncoder::new(file, flate2::Compression::default());
        let mut builder = tar::Builder::new(gz);
        let mut header = tar::Header::new_gnu();
        header.set_entry_type(tar::EntryType::Symlink);
        header.set_size(0);
        header.set_mode(0o777);
        header.set_cksum();
        builder
            .append_link(&mut header, "strmflow", "/etc/passwd")
            .unwrap();
        builder.into_inner().unwrap().finish().unwrap();
    }
    let sym_err = binary::extract_binary_from_archive_with_limit(
        &symlink_tgz,
        &tmp_dir.path().join("out_sym_tgz"),
        "strmflow",
        1024,
    )
    .expect_err("tar.gz symlink must be rejected");
    assert!(sym_err.to_string().contains("符号链接"));

    // tar.gz with hardlink entry must be rejected.
    let hardlink_tgz = tmp_dir.path().join("hardlink.tar.gz");
    {
        let file = std::fs::File::create(&hardlink_tgz).unwrap();
        let gz = flate2::write::GzEncoder::new(file, flate2::Compression::default());
        let mut builder = tar::Builder::new(gz);
        let mut header = tar::Header::new_gnu();
        header.set_entry_type(tar::EntryType::Link);
        header.set_size(0);
        header.set_mode(0o755);
        header.set_cksum();
        builder
            .append_link(&mut header, "strmflow", "/etc/passwd")
            .unwrap();
        builder.into_inner().unwrap().finish().unwrap();
    }
    let hl_err = binary::extract_binary_from_archive_with_limit(
        &hardlink_tgz,
        &tmp_dir.path().join("out_hl_tgz"),
        "strmflow",
        1024,
    )
    .expect_err("tar.gz hardlink must be rejected");
    assert!(hl_err.to_string().contains("硬链接"));

    // tar.gz with raw Zip-Slip `../evil` path (crafted directly in tar header bytes) must fail.
    let traversal_tgz = tmp_dir.path().join("traversal.tar.gz");
    {
        let mut tar_bytes = Vec::new();
        let mut header = tar::Header::new_gnu();
        let raw_name = b"../evil-strmflow";
        header.as_gnu_mut().unwrap().name[..raw_name.len()].copy_from_slice(raw_name);
        header.set_size(4);
        header.set_mode(0o755);
        header.set_entry_type(tar::EntryType::Regular);
        header.set_cksum();
        tar_bytes.extend_from_slice(header.as_bytes());
        let mut block = [0u8; 512];
        block[..4].copy_from_slice(b"evil");
        tar_bytes.extend_from_slice(&block);
        tar_bytes.extend_from_slice(&[0u8; 1024]);

        let file = std::fs::File::create(&traversal_tgz).unwrap();
        let mut gz = flate2::write::GzEncoder::new(file, flate2::Compression::default());
        gz.write_all(&tar_bytes).unwrap();
        gz.finish().unwrap();
    }
    let trav_err = binary::extract_binary_from_archive_with_limit(
        &traversal_tgz,
        &tmp_dir.path().join("out_trav_tgz"),
        "strmflow",
        1024,
    )
    .expect_err("tar.gz path traversal must be rejected");
    assert!(
        trav_err.to_string().contains("路径穿越") || trav_err.to_string().contains(".."),
        "unexpected traversal error: {}",
        trav_err
    );

    // Valid zip extraction.
    let valid_zip = tmp_dir.path().join("valid.zip");
    {
        let file = std::fs::File::create(&valid_zip).unwrap();
        let mut writer = zip::ZipWriter::new(file);
        let opts = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        writer.start_file("nested/strmflow.exe", opts).unwrap();
        writer.write_all(b"MZ-strmflow-binary").unwrap();
        writer.finish().unwrap();
    }
    let out_zip = tmp_dir.path().join("out_zip");
    let zip_bin =
        binary::extract_binary_from_archive_with_limit(&valid_zip, &out_zip, "strmflow.exe", 1024)
            .expect("valid zip should extract");
    assert_eq!(std::fs::read(&zip_bin).unwrap(), b"MZ-strmflow-binary");

    // zip with oversized payload must be rejected.
    let zip_size_err = binary::extract_binary_from_archive_with_limit(
        &valid_zip,
        &tmp_dir.path().join("out_zip_small"),
        "strmflow.exe",
        4,
    )
    .expect_err("oversized zip extraction must fail");
    assert!(zip_size_err.to_string().contains("超过上限"));

    // zip with Zip-Slip `../escape.exe` must be rejected.
    let slip_zip = tmp_dir.path().join("slip.zip");
    {
        let file = std::fs::File::create(&slip_zip).unwrap();
        let mut writer = zip::ZipWriter::new(file);
        let opts = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored);
        writer.start_file("../escape.exe", opts).unwrap();
        writer.write_all(b"evil").unwrap();
        writer.finish().unwrap();
    }
    let slip_err = binary::extract_binary_from_archive_with_limit(
        &slip_zip,
        &tmp_dir.path().join("out_slip_zip"),
        "strmflow.exe",
        1024,
    )
    .expect_err("zip-slip entry must be rejected");
    assert!(
        slip_err.to_string().contains("非法路径") || slip_err.to_string().contains("路径穿越"),
        "unexpected zip-slip error: {}",
        slip_err
    );

    // zip with absolute path `/etc/strmflow` must be rejected.
    let abs_zip = tmp_dir.path().join("abs.zip");
    {
        let file = std::fs::File::create(&abs_zip).unwrap();
        let mut writer = zip::ZipWriter::new(file);
        let opts = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored);
        writer.start_file("/etc/strmflow", opts).unwrap();
        writer.write_all(b"evil").unwrap();
        writer.finish().unwrap();
    }
    assert!(binary::extract_binary_from_archive_with_limit(
        &abs_zip,
        &tmp_dir.path().join("out_abs_zip"),
        "strmflow",
        1024,
    )
    .is_err());

    // zip with Unix symlink entry must be rejected.
    let sym_zip = tmp_dir.path().join("sym.zip");
    {
        let file = std::fs::File::create(&sym_zip).unwrap();
        let mut writer = zip::ZipWriter::new(file);
        let opts = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored);
        writer.add_symlink("strmflow", "/etc/passwd", opts).unwrap();
        writer.finish().unwrap();
    }
    let sym_zip_err = binary::extract_binary_from_archive_with_limit(
        &sym_zip,
        &tmp_dir.path().join("out_sym_zip"),
        "strmflow",
        1024,
    )
    .expect_err("zip symlink must be rejected");
    assert!(sym_zip_err.to_string().contains("符号链接"));
}

#[test]
fn test_replace_executable_atomically_and_rollback_retry_handling() {
    let tmp_dir = tempfile::tempdir().unwrap();
    let target = tmp_dir.path().join("strmflow");
    let new_bin = tmp_dir.path().join("strmflow-new");
    let backup = tmp_dir.path().join("strmflow.bak");

    std::fs::write(&target, b"old-binary-v1").unwrap();
    std::fs::write(&new_bin, b"new-binary-v2").unwrap();

    binary::replace_executable_atomically(&target, &new_bin)
        .expect("atomic replacement should succeed");
    assert_eq!(std::fs::read(&target).unwrap(), b"new-binary-v2");
    assert_eq!(std::fs::read(&backup).unwrap(), b"old-binary-v1");

    // On Unix, backup creation failure (e.g. .bak path blocked by a directory) must fail explicitly
    // instead of silently ignoring backup errors.
    #[cfg(unix)]
    {
        let fail_dir = tempfile::tempdir().unwrap();
        let fail_target = fail_dir.path().join("strmflow");
        let fail_new = fail_dir.path().join("strmflow-new");
        let blocking_bak_dir = fail_dir.path().join("strmflow.bak");
        std::fs::write(&fail_target, b"old-v1").unwrap();
        std::fs::write(&fail_new, b"new-v2").unwrap();
        std::fs::create_dir(&blocking_bak_dir).unwrap();

        let err = binary::replace_executable_atomically(&fail_target, &fail_new)
            .expect_err("Unix backup failure must return explicit error");
        assert!(
            err.to_string().contains("备份当前可执行文件失败"),
            "unexpected backup error: {}",
            err
        );
        assert_eq!(std::fs::read(&fail_target).unwrap(), b"old-v1");
        assert!(!fail_dir.path().join(".strmflow.update.tmp").exists());
    }

    // Transient lock errors during rollback rename should retry and succeed.
    let mut attempts = 0usize;
    binary::rollback_rename_with_retry(&backup, &target, 4, Duration::ZERO, |_, _| {
        attempts += 1;
        if attempts < 3 {
            Err(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                "simulated file lock",
            ))
        } else {
            Ok(())
        }
    })
    .expect("transient lock errors should succeed on retry");
    assert_eq!(attempts, 3);

    // Exhausted rollback retries must return an actionable error containing the .bak path.
    let mut failed_attempts = 0usize;
    let rb_err = binary::rollback_rename_with_retry(&backup, &target, 3, Duration::ZERO, |_, _| {
        failed_attempts += 1;
        Err(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            "persistent file lock",
        ))
    })
    .expect_err("exhausted rollback retries must fail");
    assert_eq!(failed_attempts, 3);
    let msg = rb_err.to_string();
    assert!(
        msg.contains("strmflow.bak") && msg.contains("请手动重命名"),
        "expected actionable .bak recovery message, got: {}",
        msg
    );
}

#[cfg(unix)]
#[test]
fn test_resolve_canonical_exe_follows_symlink() {
    use std::os::unix::fs::symlink;

    let tmp_dir = tempfile::tempdir().unwrap();
    let real_bin = tmp_dir.path().join("strmflow-real");
    let link_bin = tmp_dir.path().join("strmflow-link");
    std::fs::write(&real_bin, b"binary").unwrap();
    symlink(&real_bin, &link_bin).unwrap();

    let resolved = binary::resolve_canonical_exe(&link_bin).expect("resolve symlinked exe");
    let expected = crate::path_utils::canonicalize_clean(&real_bin).unwrap();
    assert_eq!(resolved, expected);
}

#[cfg(unix)]
#[test]
fn test_smoke_test_binary_valid_invalid_and_timeout() {
    let tmp_dir = tempfile::tempdir().unwrap();

    let good = tmp_dir.path().join("strmflow-good");
    std::fs::write(&good, "#!/bin/sh\necho \"strmflow 9.9.9\"\n").unwrap();
    let out = binary::smoke_test_binary(&good).expect("valid --version binary should pass");
    assert_eq!(out, "strmflow 9.9.9");

    let bad_exit = tmp_dir.path().join("strmflow-fail");
    std::fs::write(&bad_exit, "#!/bin/sh\necho \"broken\" >&2\nexit 2\n").unwrap();
    let err = binary::smoke_test_binary(&bad_exit).expect_err("non-zero exit must fail");
    assert!(err.to_string().contains("自检 (--version) 失败"));

    let bad_output = tmp_dir.path().join("strmflow-wrong");
    std::fs::write(&bad_output, "#!/bin/sh\necho \"unrelated-tool 1.0\"\n").unwrap();
    let out_err = binary::smoke_test_binary(&bad_output).expect_err("unexpected output must fail");
    assert!(out_err.to_string().contains("输出异常"));

    let hang = tmp_dir.path().join("strmflow-hang");
    std::fs::write(&hang, "#!/bin/sh\nsleep 5\n").unwrap();
    let timeout_err = binary::smoke_test_binary_with_timeout(&hang, Duration::from_millis(150))
        .expect_err("hanging binary must time out");
    assert!(timeout_err.to_string().contains("超时"));
}

#[test]
fn test_restore_and_cleanup_backup_executable() {
    let tmp_dir = tempfile::tempdir().unwrap();
    let target = tmp_dir.path().join("strmflow");
    let new_bin = tmp_dir.path().join("strmflow-new");
    let backup = binary::backup_path_for(&target).unwrap();

    std::fs::write(&target, b"old-v1").unwrap();
    std::fs::write(&new_bin, b"new-v2").unwrap();
    binary::replace_executable_atomically(&target, &new_bin).unwrap();
    assert_eq!(std::fs::read(&target).unwrap(), b"new-v2");
    assert_eq!(std::fs::read(&backup).unwrap(), b"old-v1");

    binary::restore_backup_executable(&target).expect("restore .bak should succeed");
    assert_eq!(std::fs::read(&target).unwrap(), b"old-v1");
    assert!(!backup.exists());

    std::fs::write(&backup, b"stale-bak").unwrap();
    assert!(binary::cleanup_stale_backup(&target).unwrap());
    assert!(!backup.exists());
    assert!(!binary::cleanup_stale_backup(&target).unwrap());
}

#[test]
fn test_extract_binary_edge_cases_formats_missing_target_special_entries_and_budget() {
    use std::io::Write;

    let tmp_dir = tempfile::tempdir().unwrap();

    // Unsupported archive extension must fail cleanly.
    let unsupported = tmp_dir.path().join("release.rar");
    std::fs::write(&unsupported, b"not-a-supported-archive").unwrap();
    let fmt_err = binary::extract_binary_from_archive_with_limit(
        &unsupported,
        &tmp_dir.path().join("out_rar"),
        "strmflow",
        1024,
    )
    .expect_err("unsupported archive format must fail");
    assert!(fmt_err.to_string().contains("不支持的更新包格式"));

    // tar.gz with leading `.` directory entry and direct root binary succeeds via fast path.
    let root_tgz = tmp_dir.path().join("root.tar.gz");
    {
        let file = std::fs::File::create(&root_tgz).unwrap();
        let gz = flate2::write::GzEncoder::new(file, flate2::Compression::default());
        let mut builder = tar::Builder::new(gz);
        let mut dot_hdr = tar::Header::new_gnu();
        dot_hdr.set_entry_type(tar::EntryType::Directory);
        dot_hdr.set_size(0);
        dot_hdr.set_mode(0o755);
        dot_hdr.set_cksum();
        builder
            .append_data(&mut dot_hdr, ".", std::io::empty())
            .unwrap();

        let data = b"direct-root-binary";
        let mut bin_hdr = tar::Header::new_gnu();
        bin_hdr.set_size(data.len() as u64);
        bin_hdr.set_mode(0o755);
        bin_hdr.set_cksum();
        builder
            .append_data(&mut bin_hdr, "strmflow", &data[..])
            .unwrap();
        builder.into_inner().unwrap().finish().unwrap();
    }
    let out_root = tmp_dir.path().join("out_root");
    let extracted_root =
        binary::extract_binary_from_archive_with_limit(&root_tgz, &out_root, "strmflow", 1024)
            .expect("tar.gz with leading '.' dir and root binary should extract");
    assert_eq!(extracted_root, out_root.join("strmflow"));
    assert_eq!(
        std::fs::read(&extracted_root).unwrap(),
        b"direct-root-binary"
    );

    // Missing expected binary inside valid archive must fail with not-found error.
    let missing_err = binary::extract_binary_from_archive_with_limit(
        &root_tgz,
        &tmp_dir.path().join("out_missing"),
        "other-binary",
        1024,
    )
    .expect_err("missing target binary must fail");
    assert!(missing_err.to_string().contains("未找到可执行文件"));

    // tar.gz with FIFO special entry must be rejected.
    let fifo_tgz = tmp_dir.path().join("fifo.tar.gz");
    {
        let file = std::fs::File::create(&fifo_tgz).unwrap();
        let gz = flate2::write::GzEncoder::new(file, flate2::Compression::default());
        let mut builder = tar::Builder::new(gz);
        let mut header = tar::Header::new_gnu();
        header.set_entry_type(tar::EntryType::Fifo);
        header.set_size(0);
        header.set_mode(0o644);
        header.set_cksum();
        builder
            .append_data(&mut header, "pipe_entry", std::io::empty())
            .unwrap();
        builder.into_inner().unwrap().finish().unwrap();
    }
    let fifo_err = binary::extract_binary_from_archive_with_limit(
        &fifo_tgz,
        &tmp_dir.path().join("out_fifo"),
        "strmflow",
        1024,
    )
    .expect_err("tar.gz FIFO entry must be rejected");
    assert!(fifo_err.to_string().contains("特殊设备条目"));

    // tar.gz with Windows-style backslash traversal and drive-letter prefix must be rejected.
    for (name, raw_path, expected_substr) in [
        ("bs_trav.tar.gz", &b"..\\evil"[..], "路径穿越"),
        ("drive.tar.gz", &b"C:\\strmflow.exe"[..], "驱动器前缀"),
        ("rel_drive.tar.gz", &b"./D:evil.exe"[..], "驱动器前缀"),
        ("ntfs_ads.tar.gz", &b"sub/file:ads"[..], "驱动器前缀"),
    ] {
        let bad_tgz = tmp_dir.path().join(name);
        let mut tar_bytes = Vec::new();
        let mut header = tar::Header::new_gnu();
        header.as_gnu_mut().unwrap().name[..raw_path.len()].copy_from_slice(raw_path);
        header.set_size(4);
        header.set_mode(0o755);
        header.set_entry_type(tar::EntryType::Regular);
        header.set_cksum();
        tar_bytes.extend_from_slice(header.as_bytes());
        let mut block = [0u8; 512];
        block[..4].copy_from_slice(b"evil");
        tar_bytes.extend_from_slice(&block);
        tar_bytes.extend_from_slice(&[0u8; 1024]);

        let file = std::fs::File::create(&bad_tgz).unwrap();
        let mut gz = flate2::write::GzEncoder::new(file, flate2::Compression::default());
        gz.write_all(&tar_bytes).unwrap();
        gz.finish().unwrap();

        let err = binary::extract_binary_from_archive_with_limit(
            &bad_tgz,
            &tmp_dir.path().join(format!("out_{name}")),
            "strmflow",
            1024,
        )
        .expect_err("malicious tar path must be rejected");
        assert!(
            err.to_string().contains(expected_substr),
            "expected '{}' in error, got: {}",
            expected_substr,
            err
        );
    }

    // zip with directory entry + case-insensitive nested binary name succeeds.
    let nested_zip = tmp_dir.path().join("nested_case.zip");
    {
        let file = std::fs::File::create(&nested_zip).unwrap();
        let mut writer = zip::ZipWriter::new(file);
        let opts = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored);
        writer.add_directory("pkg/bin/", opts).unwrap();
        writer.start_file("pkg/bin/StrmFlow.EXE", opts).unwrap();
        writer.write_all(b"MZ-case-match").unwrap();
        writer.finish().unwrap();
    }
    let extracted_case = binary::extract_binary_from_archive_with_limit(
        &nested_zip,
        &tmp_dir.path().join("out_case_zip"),
        "strmflow.exe",
        1024,
    )
    .expect("case-insensitive nested zip binary should extract");
    assert_eq!(std::fs::read(&extracted_case).unwrap(), b"MZ-case-match");

    // zip with Windows drive-letter prefix must be rejected.
    let drive_zip = tmp_dir.path().join("drive.zip");
    {
        let file = std::fs::File::create(&drive_zip).unwrap();
        let mut writer = zip::ZipWriter::new(file);
        let opts = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored);
        writer.start_file("C:\\evil\\strmflow.exe", opts).unwrap();
        writer.write_all(b"evil").unwrap();
        writer.finish().unwrap();
    }
    assert!(binary::extract_binary_from_archive_with_limit(
        &drive_zip,
        &tmp_dir.path().join("out_drive_zip"),
        "strmflow.exe",
        1024,
    )
    .is_err());

    // zip with cumulative multi-file payload exceeding total budget must fail.
    let multi_zip = tmp_dir.path().join("multi.zip");
    {
        let file = std::fs::File::create(&multi_zip).unwrap();
        let mut writer = zip::ZipWriter::new(file);
        let opts = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored);
        writer.start_file("a.bin", opts).unwrap();
        writer.write_all(&[b'a'; 12]).unwrap();
        writer.start_file("strmflow", opts).unwrap();
        writer.write_all(&[b'b'; 12]).unwrap();
        writer.finish().unwrap();
    }
    let budget_err = binary::extract_binary_from_archive_with_limit(
        &multi_zip,
        &tmp_dir.path().join("out_multi_zip"),
        "strmflow",
        20,
    )
    .expect_err("cumulative zip extraction over budget must fail");
    assert!(budget_err.to_string().contains("超过上限"));
}

#[tokio::test]
async fn test_download_text_with_limit_rejects_invalid_utf8() {
    let app = Router::new().route("/bad-utf8", get(|| async { vec![0xffu8, 0xfe, 0xfd] }));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let cfg = AppConfig::default();
    let policy = OutboundPolicy::from_options(false, &[]);
    let client = build_binary_download_client_with_policy(&cfg, policy).unwrap();
    let resp = client
        .get(format!("http://{}/bad-utf8", addr))
        .send()
        .await
        .unwrap();
    let err = binary::download_text_with_limit(resp, 1024, "SHA256SUMS.txt")
        .await
        .expect_err("invalid UTF-8 checksum text must fail");
    assert!(err.to_string().contains("UTF-8"));

    server.abort();
}
