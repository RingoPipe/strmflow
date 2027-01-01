use super::helpers::{
    compute_exact_archive_size, deduplicate_entry_path, is_precompressed_media_ext,
    parse_single_byte_range, round_up_512, sanitize_archive_base_name, sanitize_entry_rel_path,
    sanitize_passthrough_range, should_use_zip64,
};
use super::io_pipe::LAST_BLOCKING_ENCODER_THREAD;
use super::stream::{produce_archive_entries, spawn_archive_producer, ArchiveProduceSpec};
use super::tar::{
    build_tar_virtual_layout, produce_tar_range_entries, run_tar_gz_encoder_blocking,
    write_tar_entry_header, write_tar_padding, write_tar_size, TarGzEncoderMsg, TarVirtualSegment,
};
use super::zip::{
    run_zip_encoder_blocking, write_zip_central_directory, write_zip_data_descriptor,
    write_zip_local_header, ZipCentralEntry, ZipEncoderMsg,
};
use super::*;
use crate::filemanager::types::FmDownloadArchiveReq;
use axum::body::Bytes;
use crc32fast::Hasher as Crc32Hasher;
use flate2::read::GzDecoder;
use flate2::write::GzEncoder;
use flate2::Compression;
use std::collections::HashSet;
use std::io::{Read, Write};
use tokio::sync::mpsc;

#[test]
fn test_archive_format_parsing_and_extensions() {
    assert_eq!(FmArchiveFormat::parse("zip").unwrap().ext(), "zip");
    assert_eq!(FmArchiveFormat::parse("zip_store").unwrap().ext(), "zip");
    assert_eq!(FmArchiveFormat::parse("tar.gz").unwrap().ext(), "tar.gz");
    assert_eq!(FmArchiveFormat::parse("tar_gz").unwrap().ext(), "tar.gz");
    assert_eq!(FmArchiveFormat::parse("tar").unwrap().ext(), "tar");
    assert!(FmArchiveFormat::parse("rar").is_err());
}

#[test]
fn test_zip_and_tar_gz_builders_produce_valid_headers() {
    let mut zip_buf: Vec<u8> = Vec::new();
    let name = b"folder/hello.txt";
    write_zip_local_header(&mut zip_buf, name, 0, false).unwrap();
    let payload = b"hello strmflow";
    let mut crc = Crc32Hasher::new();
    crc.update(payload);
    let crc_val = crc.finalize();
    zip_buf.extend_from_slice(payload);
    write_zip_data_descriptor(
        &mut zip_buf,
        crc_val,
        payload.len() as u64,
        payload.len() as u64,
        false,
    )
    .unwrap();
    let cd_off = zip_buf.len() as u64;
    write_zip_central_directory(
        &mut zip_buf,
        &[ZipCentralEntry {
            name: name.to_vec(),
            method: 0,
            crc32: crc_val,
            comp_size: payload.len() as u64,
            uncomp_size: payload.len() as u64,
            local_header_offset: 0,
        }],
        cd_off,
        false,
    )
    .unwrap();
    assert_eq!(&zip_buf[0..4], &0x0403_4b50u32.to_le_bytes());
    assert!(zip_buf
        .windows(4)
        .any(|w| w == 0x0605_4b50u32.to_le_bytes()));

    let mut gz_buf: Vec<u8> = Vec::new();
    {
        let mut gz = GzEncoder::new(&mut gz_buf, Compression::fast());
        write_tar_entry_header(
            &mut gz,
            "中文目录/测试文件.strm",
            payload.len() as u64,
            1_700_000_000,
        )
        .unwrap();
        gz.write_all(payload).unwrap();
        write_tar_padding(&mut gz, payload.len() as u64).unwrap();
        gz.write_all(&[0u8; 1024]).unwrap();
        gz.finish().unwrap();
    }
    let mut dec = GzDecoder::new(&gz_buf[..]);
    let mut raw_tar = Vec::new();
    dec.read_to_end(&mut raw_tar).unwrap();
    assert_eq!(raw_tar.len() % 512, 0);
    assert!(raw_tar.windows(payload.len()).any(|w| w == payload));
}

#[test]
fn test_sanitize_entry_rel_path_blocks_control_char_zip_slip_and_drive_prefix() {
    assert_eq!(
        sanitize_entry_rel_path("C:/\x00../.\x07./safe/video.mkv"),
        "safe/video.mkv"
    );
    assert_eq!(sanitize_entry_rel_path(".."), "file");

    let mut big_size = [0u8; 12];
    let ten_gib: u64 = 10 * 1024 * 1024 * 1024;
    write_tar_size(&mut big_size, ten_gib);
    assert_eq!(big_size[0], 0x80);
    assert_eq!(
        u64::from_be_bytes(big_size[4..12].try_into().unwrap()),
        ten_gib
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn test_produce_archive_entries_streams_all_formats_without_blocking_panic() {
    let dir = tempfile::tempdir().unwrap();
    let file_path = dir.path().join("sample-ep01.mkv");
    let payload: Vec<u8> = (0..(DOWNLOAD_CHUNK_BYTES * 3 + 1234))
        .map(|i| ((i * 31 + 7) % 251) as u8)
        .collect();
    std::fs::write(&file_path, &payload).unwrap();

    let entries = vec![ArchiveSourceEntry::Local {
        archive_path: "Anime/sample-ep01.mkv".to_string(),
        disk_path: file_path,
        size: payload.len() as u64,
    }];

    for format in [
        FmArchiveFormat::Zip,
        FmArchiveFormat::ZipStore,
        FmArchiveFormat::Tar,
        FmArchiveFormat::TarGz,
    ] {
        let expected_exact = compute_exact_archive_size(format, &entries, false);
        let (tx, mut rx) = mpsc::channel(4);
        let entries_clone = entries.clone();
        let producer = tokio::spawn(async move {
            let ctx = ArchiveSourceCtx {
                coord: None,
                cloud_ctx: &None,
                cancel: None,
                byte_tracker: None,
            };
            produce_archive_entries(
                &ctx,
                ArchiveProduceSpec {
                    format,
                    use_zip64: false,
                    mtime: 1_700_000_000,
                    entries: &entries_clone,
                    tar_layout: None,
                },
                tx,
                None,
            )
            .await
        });
        let mut out = Vec::new();
        while let Some(item) = rx.recv().await {
            out.extend_from_slice(&item.unwrap());
        }
        producer.await.unwrap().unwrap();
        assert!(
            !out.is_empty(),
            "format {:?} produced empty archive",
            format
        );
        if let Some(exact) = expected_exact {
            assert_eq!(
                out.len() as u64,
                exact,
                "format {:?} streamed length must match exact Content-Length",
                format
            );
        }
        match format {
            FmArchiveFormat::Zip | FmArchiveFormat::ZipStore => {
                assert_eq!(&out[0..4], &0x0403_4b50u32.to_le_bytes());
                assert!(out.windows(4).any(|w| w == 0x0605_4b50u32.to_le_bytes()));
            }
            FmArchiveFormat::Tar => {
                assert_eq!(out.len() % 512, 0);
                assert!(out.windows(256).any(|w| w == &payload[..256]));
            }
            FmArchiveFormat::TarGz => {
                let mut dec = GzDecoder::new(&out[..]);
                let mut raw_tar = Vec::new();
                dec.read_to_end(&mut raw_tar).unwrap();
                assert_eq!(raw_tar.len() % 512, 0);
                assert!(raw_tar.windows(256).any(|w| w == &payload[..256]));
            }
        }
    }
}

#[test]
fn test_parse_single_byte_range_and_passthrough() {
    assert_eq!(parse_single_byte_range("bytes=0-99", 500), Some((0, 99)));
    assert_eq!(parse_single_byte_range("bytes=100-", 500), Some((100, 499)));
    assert_eq!(parse_single_byte_range("bytes=-50", 500), Some((450, 499)));
    assert_eq!(parse_single_byte_range("bytes=500-600", 500), None);
    assert_eq!(parse_single_byte_range("bytes=0-10, 20-30", 500), None);
    assert_eq!(
        sanitize_passthrough_range("bytes=0-1048575"),
        Some("bytes=0-1048575")
    );
    assert_eq!(sanitize_passthrough_range("bytes=0-10,20-30"), None);
    assert!(is_precompressed_media_ext("Anime/ep01.mkv"));
    assert!(!is_precompressed_media_ext("Anime/ep01.ass"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn test_zip64_exact_size_and_signatures() {
    let dir = tempfile::tempdir().unwrap();
    let file1 = dir.path().join("ep01.mkv");
    let file2 = dir.path().join("ep02.ass");
    let data1: Vec<u8> = (0..70_000).map(|i| (i % 251) as u8).collect();
    let data2 = b"[Script Info]\nTitle: Frieren\n".to_vec();
    std::fs::write(&file1, &data1).unwrap();
    std::fs::write(&file2, &data2).unwrap();

    let entries = vec![
        ArchiveSourceEntry::Local {
            archive_path: "Frieren/ep01.mkv".to_string(),
            disk_path: file1,
            size: data1.len() as u64,
        },
        ArchiveSourceEntry::Local {
            archive_path: "Frieren/ep02.ass".to_string(),
            disk_path: file2,
            size: data2.len() as u64,
        },
    ];

    assert!(!should_use_zip64(&entries));
    let large_virtual = vec![ArchiveSourceEntry::Cloud {
        archive_path: "Movie/4k.mkv".to_string(),
        node_id: "id1".to_string(),
        size: 5 * 1024 * 1024 * 1024,
    }];
    assert!(should_use_zip64(&large_virtual));

    let expected = compute_exact_archive_size(FmArchiveFormat::ZipStore, &entries, true)
        .expect("zip64 store size must be exact");
    let (tx, mut rx) = mpsc::channel(8);
    let entries_clone = entries.clone();
    let producer = tokio::spawn(async move {
        let ctx = ArchiveSourceCtx {
            coord: None,
            cloud_ctx: &None,
            cancel: None,
            byte_tracker: None,
        };
        produce_archive_entries(
            &ctx,
            ArchiveProduceSpec {
                format: FmArchiveFormat::ZipStore,
                use_zip64: true,
                mtime: 1_700_000_000,
                entries: &entries_clone,
                tar_layout: None,
            },
            tx,
            None,
        )
        .await
    });
    let mut out = Vec::new();
    while let Some(item) = rx.recv().await {
        out.extend_from_slice(&item.unwrap());
    }
    producer.await.unwrap().unwrap();
    assert_eq!(out.len() as u64, expected);
    assert_eq!(&out[0..4], &0x0403_4b50u32.to_le_bytes());
    assert!(out.windows(4).any(|w| w == 0x0606_4b50u32.to_le_bytes()));
    assert!(out.windows(4).any(|w| w == 0x0706_4b50u32.to_le_bytes()));
    assert!(out.windows(4).any(|w| w == 0x0605_4b50u32.to_le_bytes()));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn test_tar_range_chunks_reassemble_exact_full_archive() {
    let dir = tempfile::tempdir().unwrap();
    let file1 = dir.path().join("first.bin");
    let file2 = dir.path().join("second.bin");
    let data1: Vec<u8> = (0..1300).map(|i| ((i * 17 + 3) % 256) as u8).collect();
    let data2: Vec<u8> = (0..2500).map(|i| ((i * 29 + 11) % 256) as u8).collect();
    std::fs::write(&file1, &data1).unwrap();
    std::fs::write(&file2, &data2).unwrap();

    let long_name = format!("Anime/{}/second.bin", "长路径测试目录".repeat(8));
    let entries = vec![
        ArchiveSourceEntry::Local {
            archive_path: "Anime/first.bin".to_string(),
            disk_path: file1,
            size: data1.len() as u64,
        },
        ArchiveSourceEntry::Local {
            archive_path: long_name,
            disk_path: file2,
            size: data2.len() as u64,
        },
    ];

    let mtime = 1_700_000_123u64;
    let total = compute_exact_archive_size(FmArchiveFormat::Tar, &entries, false).unwrap();
    let cached_layout = Arc::new(build_tar_virtual_layout(&entries, mtime));
    assert_eq!(cached_layout.total_size, total);

    let (tx_full, mut rx_full) = mpsc::channel(8);
    let e_full = entries.clone();
    let l_full = Arc::clone(&cached_layout);
    let p_full = tokio::spawn(async move {
        let ctx = ArchiveSourceCtx {
            coord: None,
            cloud_ctx: &None,
            cancel: None,
            byte_tracker: None,
        };
        produce_tar_range_entries(&ctx, &e_full, &l_full, (0, total - 1), tx_full).await
    });
    let mut full = Vec::new();
    while let Some(item) = rx_full.recv().await {
        full.extend_from_slice(&item.unwrap());
    }
    p_full.await.unwrap().unwrap();
    assert_eq!(full.len() as u64, total);

    let splits = [(0, 777), (778, 2049), (2050, 4123), (4124, total - 1)];
    let mut reassembled = Vec::new();
    for (start, end) in splits {
        let (tx, mut rx) = mpsc::channel(8);
        let e = entries.clone();
        let l = Arc::clone(&cached_layout);
        let p = tokio::spawn(async move {
            let ctx = ArchiveSourceCtx {
                coord: None,
                cloud_ctx: &None,
                cancel: None,
                byte_tracker: None,
            };
            produce_tar_range_entries(&ctx, &e, &l, (start, end), tx).await
        });
        let mut part = Vec::new();
        while let Some(item) = rx.recv().await {
            part.extend_from_slice(&item.unwrap());
        }
        p.await.unwrap().unwrap();
        assert_eq!(part.len() as u64, end - start + 1);
        assert_eq!(&part[..], &full[start as usize..=end as usize]);
        reassembled.extend_from_slice(&part);
    }
    assert_eq!(reassembled, full);
}

#[test]
fn test_deduplicate_entry_path_edge_cases() {
    let mut used = HashSet::new();
    assert_eq!(
        deduplicate_entry_path("notes.txt".to_string(), &mut used),
        "notes.txt"
    );
    assert_eq!(
        deduplicate_entry_path("notes.txt".to_string(), &mut used),
        "notes (2).txt"
    );
    assert_eq!(
        deduplicate_entry_path("notes.txt".to_string(), &mut used),
        "notes (3).txt"
    );

    assert_eq!(
        deduplicate_entry_path("dir/sub/README".to_string(), &mut used),
        "dir/sub/README"
    );
    assert_eq!(
        deduplicate_entry_path("dir/sub/README".to_string(), &mut used),
        "dir/sub/README (2)"
    );

    assert_eq!(
        deduplicate_entry_path("dir/.gitignore".to_string(), &mut used),
        "dir/.gitignore"
    );
    assert_eq!(
        deduplicate_entry_path("dir/.gitignore".to_string(), &mut used),
        "dir/.gitignore (2)"
    );

    assert_eq!(
        deduplicate_entry_path("dir/archive.tar.gz".to_string(), &mut used),
        "dir/archive.tar.gz"
    );
    assert_eq!(
        deduplicate_entry_path("dir/archive.tar.gz".to_string(), &mut used),
        "dir/archive.tar (2).gz"
    );
}

#[test]
fn test_sanitize_archive_base_name_edge_cases() {
    assert_eq!(
        sanitize_archive_base_name("  .. /\\:*?\"<>|\x00\x1f ..  "),
        "___________"
    );
    assert_eq!(sanitize_archive_base_name(""), "strmflow-download");
    assert_eq!(sanitize_archive_base_name("   ...  "), "strmflow-download");
    assert_eq!(
        sanitize_archive_base_name("  动漫合集:第1季  "),
        "动漫合集_第1季"
    );
    let long_name = "a".repeat(120);
    assert_eq!(sanitize_archive_base_name(&long_name).len(), 80);
    let long_unicode = "影".repeat(100);
    assert_eq!(
        sanitize_archive_base_name(&long_unicode).chars().count(),
        80
    );
}

#[tokio::test(flavor = "current_thread")]
async fn test_compression_and_crc_execute_on_spawn_blocking_threads() {
    let dir = tempfile::tempdir().unwrap();
    let text_file = dir.path().join("notes.txt");
    let payload = "StrmFlow blocking compression verification line\n"
        .repeat(256)
        .into_bytes();
    std::fs::write(&text_file, &payload).unwrap();

    let entries = vec![ArchiveSourceEntry::Local {
        archive_path: "docs/notes.txt".to_string(),
        disk_path: text_file,
        size: payload.len() as u64,
    }];
    let tokio_worker_tid = std::thread::current().id();

    for format in [
        FmArchiveFormat::Zip,
        FmArchiveFormat::ZipStore,
        FmArchiveFormat::TarGz,
    ] {
        *LAST_BLOCKING_ENCODER_THREAD.lock() = None;
        let (tx, mut rx) = mpsc::channel(ARCHIVE_CHANNEL_CAPACITY);
        let entries_clone = entries.clone();
        let producer = tokio::spawn(async move {
            let ctx = ArchiveSourceCtx {
                coord: None,
                cloud_ctx: &None,
                cancel: None,
                byte_tracker: None,
            };
            produce_archive_entries(
                &ctx,
                ArchiveProduceSpec {
                    format,
                    use_zip64: false,
                    mtime: 1_700_000_000,
                    entries: &entries_clone,
                    tar_layout: None,
                },
                tx,
                None,
            )
            .await
        });
        let mut out = Vec::new();
        while let Some(item) = rx.recv().await {
            out.extend_from_slice(&item.unwrap());
        }
        producer.await.unwrap().unwrap();
        assert!(!out.is_empty());

        let encoder_tid = LAST_BLOCKING_ENCODER_THREAD
            .lock()
            .expect("blocking encoder thread id must be recorded");
        assert_ne!(
            encoder_tid, tokio_worker_tid,
            "format {:?} must run compression/CRC on a spawn_blocking worker thread",
            format
        );
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn test_prepare_tar_plan_caches_layout_with_entry_indices() {
    let tmp = tempfile::tempdir().unwrap();
    let data_dir = tmp.path().join("data");
    let media_dir = tmp.path().join("media");
    std::fs::create_dir_all(&data_dir).unwrap();
    std::fs::create_dir_all(&media_dir).unwrap();

    let file_a = media_dir.join("a.bin");
    let file_b = media_dir.join("b.bin");
    std::fs::write(&file_a, vec![0xAA; 1500]).unwrap();
    std::fs::write(&file_b, vec![0xBB; 2100]).unwrap();

    let db = crate::db::Database::open(&data_dir.join("tar_cache.db")).unwrap();
    let mut cfg = db.load_config().unwrap();
    cfg.logging.log_save_enabled = false;
    cfg.file_manager_roots.push(crate::models::FileManagerRoot {
        id: "root-tar".into(),
        name: "Media".into(),
        path: media_dir.to_string_lossy().to_string(),
    });
    db.save_config(&cfg).await.unwrap();

    let gdrive = crate::gdrive::GoogleDriveHub::new("", 4.0).unwrap();
    let dispatcher = crate::integrations::IntegrationDispatcher::new().unwrap();
    let coord = SyncCoordinator::new(db, gdrive, dispatcher)
        .with_disk_logging_disabled()
        .with_allowed_local_roots(vec![media_dir.clone()]);

    let tar_plan = prepare_archive_plan(
        &coord,
        &FmDownloadArchiveReq {
            medium: "local".into(),
            drive_id: String::new(),
            item_ids: vec![
                file_a.to_string_lossy().to_string(),
                file_b.to_string_lossy().to_string(),
            ],
            format: "tar".into(),
            archive_name: Some("cached".into()),
        },
    )
    .await
    .unwrap();

    let layout = tar_plan
        .tar_layout
        .as_ref()
        .expect("TAR plan must cache virtual layout");
    let entry_indices: Vec<usize> = layout
        .segments
        .iter()
        .filter_map(|seg| match seg {
            TarVirtualSegment::Entry { entry_idx, .. } => Some(*entry_idx),
            TarVirtualSegment::Bytes { .. } => None,
        })
        .collect();
    assert_eq!(entry_indices, vec![0, 1]);
    assert_eq!(
        Some(layout.total_size),
        compute_exact_archive_size(FmArchiveFormat::Tar, &tar_plan.entries, false)
    );

    let cloned_plan = tar_plan.clone();
    assert!(Arc::ptr_eq(
        layout,
        cloned_plan.tar_layout.as_ref().unwrap()
    ));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn test_client_disconnect_wakes_blocking_workers_while_feeder_stalled() {
    let small_payload = Bytes::from_static(b"highly compressible subtitle text\n");

    // ZIP deflate and ZIP store workers must exit with BrokenPipe and close raw_tx
    // when the downstream client drops rx while the feeder is stalled.
    for use_deflate in [true, false] {
        let (raw_tx, raw_rx) = mpsc::channel::<ZipEncoderMsg>(ARCHIVE_CHANNEL_CAPACITY);
        let (tx, rx) =
            mpsc::channel::<std::result::Result<Bytes, std::io::Error>>(ARCHIVE_CHANNEL_CAPACITY);
        let worker = tokio::task::spawn_blocking(move || {
            run_zip_encoder_blocking(raw_rx, tx, false, 1, None, None)
        });

        raw_tx
            .send(ZipEncoderMsg::StartEntry {
                name: b"subs/ep01.srt".to_vec(),
                use_deflate,
            })
            .await
            .unwrap();
        raw_tx
            .send(ZipEncoderMsg::Data(small_payload.clone()))
            .await
            .unwrap();

        // Drop client receiver while keeping raw_tx alive (simulating stalled feeder).
        drop(rx);

        tokio::time::timeout(std::time::Duration::from_secs(5), raw_tx.closed())
            .await
            .expect("ZIP blocking worker must drop raw_rx on client disconnect");
        let err = tokio::time::timeout(std::time::Duration::from_secs(5), worker)
            .await
            .expect("ZIP blocking worker must exit promptly on client disconnect")
            .unwrap()
            .expect_err("ZIP blocking worker must return BrokenPipe on client disconnect");
        assert_eq!(err.kind(), std::io::ErrorKind::BrokenPipe);
    }

    // TAR.GZ worker must likewise exit with BrokenPipe and close raw_tx on disconnect.
    let (raw_tx, raw_rx) = mpsc::channel::<TarGzEncoderMsg>(ARCHIVE_CHANNEL_CAPACITY);
    let (tx, rx) =
        mpsc::channel::<std::result::Result<Bytes, std::io::Error>>(ARCHIVE_CHANNEL_CAPACITY);
    let worker = tokio::task::spawn_blocking(move || {
        run_tar_gz_encoder_blocking(raw_rx, tx, 1_700_000_000, None, None)
    });

    raw_tx
        .send(TarGzEncoderMsg::StartEntry {
            archive_path: "subs/ep01.nfo".to_string(),
            size: 1024 * 1024,
        })
        .await
        .unwrap();
    raw_tx
        .send(TarGzEncoderMsg::Data(small_payload))
        .await
        .unwrap();

    drop(rx);

    tokio::time::timeout(std::time::Duration::from_secs(5), raw_tx.closed())
        .await
        .expect("TAR.GZ blocking worker must drop raw_rx on client disconnect");
    let err = tokio::time::timeout(std::time::Duration::from_secs(5), worker)
        .await
        .expect("TAR.GZ blocking worker must exit promptly on client disconnect")
        .unwrap()
        .expect_err("TAR.GZ blocking worker must return BrokenPipe on client disconnect");
    assert_eq!(err.kind(), std::io::ErrorKind::BrokenPipe);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn test_mid_stream_error_delivered_under_channel_backpressure() {
    let tmp = tempfile::tempdir().unwrap();
    let data_dir = tmp.path().join("data");
    let media_dir = tmp.path().join("media");
    std::fs::create_dir_all(&data_dir).unwrap();
    std::fs::create_dir_all(&media_dir).unwrap();

    // Fill all 8 channel slots before hitting a missing second entry:
    // 1 chunk (entry1 header) + 6 chunks (entry1 data) + 1 chunk (entry2 header) = 8 chunks.
    let first_file = media_dir.join("part1.bin");
    let first_len = (ARCHIVE_CHANNEL_CAPACITY - 2) * DOWNLOAD_CHUNK_BYTES;
    std::fs::write(&first_file, vec![0x5Au8; first_len]).unwrap();
    let missing_file = media_dir.join("missing.bin");

    let entries = vec![
        ArchiveSourceEntry::Local {
            archive_path: "part1.bin".to_string(),
            disk_path: first_file,
            size: first_len as u64,
        },
        ArchiveSourceEntry::Local {
            archive_path: "missing.bin".to_string(),
            disk_path: missing_file,
            size: 512,
        },
    ];
    let mtime = 1_700_000_000u64;
    let layout = Arc::new(build_tar_virtual_layout(&entries, mtime));
    let plan = Arc::new(PreparedArchivePlan {
        filename: "backpressure.tar".to_string(),
        format: FmArchiveFormat::Tar,
        use_zip64: false,
        created_mtime: mtime,
        file_count: 2,
        total_bytes: (first_len + 512) as u64,
        entries,
        tar_layout: Some(layout),
        cloud_ctx: None,
    });

    let db = crate::db::Database::open(&data_dir.join("bp.db")).unwrap();
    let gdrive = crate::gdrive::GoogleDriveHub::new("", 4.0).unwrap();
    let dispatcher = crate::integrations::IntegrationDispatcher::new().unwrap();
    let coord = SyncCoordinator::new(db, gdrive, dispatcher)
        .with_disk_logging_disabled()
        .with_allowed_local_roots(vec![media_dir]);

    let sem = Arc::new(tokio::sync::Semaphore::new(1));
    let permit = sem.clone().try_acquire_owned().unwrap();
    let mut rx = spawn_archive_producer(
        coord.clone(),
        plan,
        None,
        Some(permit),
        "backpressure test stream failed",
    )
    .expect("producer must spawn");

    // Wait until the bounded channel is completely full so err_tx.send faces backpressure.
    tokio::time::timeout(std::time::Duration::from_secs(5), async {
        while rx.len() < ARCHIVE_CHANNEL_CAPACITY {
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("producer must fill bounded channel");

    let mut ok_chunks = 0usize;
    let mut saw_err = false;
    while let Some(item) = tokio::time::timeout(std::time::Duration::from_secs(5), rx.recv())
        .await
        .expect("stream must not stall while draining")
    {
        match item {
            Ok(_) => ok_chunks += 1,
            Err(_) => {
                saw_err = true;
                break;
            }
        }
    }
    assert_eq!(ok_chunks, ARCHIVE_CHANNEL_CAPACITY);
    assert!(
        saw_err,
        "mid-stream error must be delivered after buffered chunks instead of clean EOF"
    );
    assert!(
        coord
            .drain_background_tasks(std::time::Duration::from_secs(5))
            .await,
        "background tasks must drain promptly after mid-stream error"
    );
    assert_eq!(sem.available_permits(), 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn test_truncated_local_archive_entries_fail_fast_without_zero_padding() {
    let dir = tempfile::tempdir().unwrap();
    let actual_payload = vec![0x5Au8; 512 + 77];
    let planned_size = 4096u64;

    let text_file = dir.path().join("notes.txt");
    let media_file = dir.path().join("video.mkv");
    std::fs::write(&text_file, &actual_payload).unwrap();
    std::fs::write(&media_file, &actual_payload).unwrap();

    let text_entries = vec![ArchiveSourceEntry::Local {
        archive_path: "Pack/notes.txt".to_string(),
        disk_path: text_file,
        size: planned_size,
    }];
    let media_entries = vec![ArchiveSourceEntry::Local {
        archive_path: "Pack/video.mkv".to_string(),
        disk_path: media_file,
        size: planned_size,
    }];

    for (format, entries) in [
        (FmArchiveFormat::Zip, &text_entries),
        (FmArchiveFormat::Zip, &media_entries),
        (FmArchiveFormat::ZipStore, &text_entries),
        (FmArchiveFormat::Tar, &text_entries),
        (FmArchiveFormat::TarGz, &text_entries),
    ] {
        let (tx, mut rx) = mpsc::channel(ARCHIVE_CHANNEL_CAPACITY);
        let entries_clone = entries.clone();
        let producer = tokio::spawn(async move {
            let ctx = ArchiveSourceCtx {
                coord: None,
                cloud_ctx: &None,
                cancel: None,
                byte_tracker: None,
            };
            produce_archive_entries(
                &ctx,
                ArchiveProduceSpec {
                    format,
                    use_zip64: false,
                    mtime: 1_700_000_000,
                    entries: &entries_clone,
                    tar_layout: None,
                },
                tx,
                None,
            )
            .await
        });
        let mut emitted = Vec::new();
        while let Some(item) = rx.recv().await {
            emitted.extend_from_slice(&item.unwrap());
        }
        let res = producer.await.unwrap();
        assert!(
            res.is_err(),
            "format {:?} must fail fast when local source is shorter than planned size",
            format
        );
        match format {
            FmArchiveFormat::Zip | FmArchiveFormat::ZipStore => {
                assert!(
                    !emitted
                        .windows(4)
                        .any(|w| w == 0x0605_4b50u32.to_le_bytes()),
                    "format {:?} must not emit ZIP EOCD after truncation",
                    format
                );
                assert!(
                    !emitted
                        .windows(4)
                        .any(|w| w == 0x0201_4b50u32.to_le_bytes()),
                    "format {:?} must not emit ZIP Central Directory after truncation",
                    format
                );
            }
            FmArchiveFormat::Tar => {
                let full_size =
                    compute_exact_archive_size(FmArchiveFormat::Tar, entries, false).unwrap();
                assert!(
                    (emitted.len() as u64) < full_size,
                    "truncated TAR must abort before padding or trailer"
                );
                assert_eq!(
                    emitted.len(),
                    512 + actual_payload.len(),
                    "truncated TAR must emit only header + real bytes with zero fabricated padding"
                );
            }
            FmArchiveFormat::TarGz => {
                let mut dec = GzDecoder::new(&emitted[..]);
                let mut raw_tar = Vec::new();
                assert!(
                    dec.read_to_end(&mut raw_tar).is_err(),
                    "truncated TAR.GZ must not contain a valid Gzip trailer"
                );
            }
        }
    }

    // Verify TAR byte-range streaming also fails fast without zero-padding
    let range_start = 512u64;
    let range_end = 512 + planned_size - 1;
    let (tx, mut rx) = mpsc::channel(ARCHIVE_CHANNEL_CAPACITY);
    let entries_clone = text_entries.clone();
    let producer = tokio::spawn(async move {
        let ctx = ArchiveSourceCtx {
            coord: None,
            cloud_ctx: &None,
            cancel: None,
            byte_tracker: None,
        };
        let layout = build_tar_virtual_layout(&entries_clone, 1_700_000_000);
        produce_tar_range_entries(&ctx, &entries_clone, &layout, (range_start, range_end), tx).await
    });
    let mut emitted = Vec::new();
    while let Some(item) = rx.recv().await {
        emitted.extend_from_slice(&item.unwrap());
    }
    assert!(
        producer.await.unwrap().is_err(),
        "produce_tar_range_entries must fail fast on truncated local entry"
    );
    assert_eq!(
        emitted, actual_payload,
        "TAR range stream must not append zero-padding bytes after EOF"
    );
}

#[test]
fn test_download_helper_path_range_and_archive_size_boundaries() {
    // Archive base name sanitization, reserved characters, dot/space trim, fallback, and 80-char cap.
    assert_eq!(sanitize_archive_base_name("   ...  "), "strmflow-download");
    assert_eq!(
        sanitize_archive_base_name("  bad:/\\*?\"<>|\x07name. "),
        "bad__________name"
    );
    let long_cjk = "影".repeat(100);
    assert_eq!(sanitize_archive_base_name(&long_cjk).chars().count(), 80);

    // Entry relative path sanitization handles repeated drive prefixes and >1024 byte UTF-8 truncation.
    assert_eq!(
        sanitize_entry_rel_path(r"D:\E:\.\..\dir\file.mkv"),
        "dir/file.mkv"
    );
    let long_dir = "a".repeat(900);
    let long_cjk_leaf = format!("{}.mkv", "剧".repeat(100));
    let truncated = sanitize_entry_rel_path(&format!("{}/{}", long_dir, long_cjk_leaf));
    assert!(truncated.len() <= 240);
    assert!(std::str::from_utf8(truncated.as_bytes()).is_ok());

    // Entry path deduplication for dotfiles, nested paths, and extensionless files.
    let mut used = HashSet::new();
    assert_eq!(deduplicate_entry_path(".env".into(), &mut used), ".env");
    assert_eq!(deduplicate_entry_path(".env".into(), &mut used), ".env (2)");
    assert_eq!(
        deduplicate_entry_path("sub/movie.mkv".into(), &mut used),
        "sub/movie.mkv"
    );
    assert_eq!(
        deduplicate_entry_path("sub/movie.mkv".into(), &mut used),
        "sub/movie (2).mkv"
    );
    assert_eq!(
        deduplicate_entry_path("sub/movie.mkv".into(), &mut used),
        "sub/movie (3).mkv"
    );
    assert_eq!(deduplicate_entry_path("README".into(), &mut used), "README");
    assert_eq!(
        deduplicate_entry_path("README".into(), &mut used),
        "README (2)"
    );

    // Single byte range and passthrough range boundary inputs.
    assert_eq!(parse_single_byte_range("bytes=0-10", 0), None);
    assert_eq!(parse_single_byte_range("bytes=-0", 100), None);
    assert_eq!(parse_single_byte_range("bytes=-999", 100), Some((0, 99)));
    assert_eq!(parse_single_byte_range("bytes=10-999", 100), Some((10, 99)));
    assert_eq!(parse_single_byte_range("bytes=50-10", 100), None);
    assert_eq!(parse_single_byte_range("items=0-10", 100), None);

    assert_eq!(sanitize_passthrough_range("bytes=-0"), None);
    assert_eq!(sanitize_passthrough_range("bytes=-64"), Some("bytes=-64"));
    assert_eq!(sanitize_passthrough_range("bytes=10-5"), None);
    assert_eq!(sanitize_passthrough_range("bytes=1-2-3"), None);
    assert_eq!(
        sanitize_passthrough_range(&format!("bytes=0-{}", "9".repeat(50))),
        None
    );

    // round_up_512 boundary values including saturation.
    assert_eq!(round_up_512(0), 0);
    assert_eq!(round_up_512(1), 512);
    assert_eq!(round_up_512(512), 512);
    assert_eq!(round_up_512(513), 1024);
    assert_eq!(round_up_512(u64::MAX), u64::MAX);

    // Exact archive size calculation for Tar >100-byte GNU LongLink names and overflow safety.
    let long_name_entry = vec![ArchiveSourceEntry::Cloud {
        archive_path: format!("{}.mkv", "x".repeat(120)),
        node_id: "n1".into(),
        size: 100,
    }];
    // 1024 trailer + 512 LongLink header + 512 LongLink payload (125 bytes rounded) + 512 file header + 512 file data
    assert_eq!(
        compute_exact_archive_size(FmArchiveFormat::Tar, &long_name_entry, false),
        Some(1024 + 512 + 512 + 512 + 512)
    );
    assert_eq!(
        compute_exact_archive_size(FmArchiveFormat::Zip, &long_name_entry, false),
        None
    );
    assert_eq!(
        compute_exact_archive_size(FmArchiveFormat::TarGz, &long_name_entry, false),
        None
    );
    let overflow_entry = vec![ArchiveSourceEntry::Cloud {
        archive_path: "huge.bin".into(),
        node_id: "n2".into(),
        size: u64::MAX,
    }];
    assert_eq!(
        compute_exact_archive_size(FmArchiveFormat::ZipStore, &overflow_entry, true),
        None
    );
    assert_eq!(
        compute_exact_archive_size(FmArchiveFormat::Tar, &overflow_entry, false),
        None
    );
}

#[test]
fn test_archive_format_aliases_codes_and_content_types() {
    assert_eq!(FmArchiveFormat::parse("").unwrap(), FmArchiveFormat::Zip);
    assert_eq!(
        FmArchiveFormat::parse("  ZIP_DEFLATE  ").unwrap(),
        FmArchiveFormat::Zip
    );
    assert_eq!(
        FmArchiveFormat::parse("zip-deflate").unwrap(),
        FmArchiveFormat::Zip
    );
    assert_eq!(
        FmArchiveFormat::parse("Zip-Store").unwrap(),
        FmArchiveFormat::ZipStore
    );
    assert_eq!(
        FmArchiveFormat::parse("STORE").unwrap(),
        FmArchiveFormat::ZipStore
    );
    assert_eq!(
        FmArchiveFormat::parse("TGZ").unwrap(),
        FmArchiveFormat::TarGz
    );
    assert_eq!(
        FmArchiveFormat::parse("gzip").unwrap(),
        FmArchiveFormat::TarGz
    );
    assert_eq!(
        FmArchiveFormat::parse(" TAR ").unwrap(),
        FmArchiveFormat::Tar
    );

    assert_eq!(FmArchiveFormat::Zip.code(), "zip");
    assert_eq!(FmArchiveFormat::ZipStore.code(), "zip_store");
    assert_eq!(FmArchiveFormat::TarGz.code(), "tar_gz");
    assert_eq!(FmArchiveFormat::Tar.code(), "tar");

    assert_eq!(FmArchiveFormat::Zip.content_type(), "application/zip");
    assert_eq!(FmArchiveFormat::ZipStore.content_type(), "application/zip");
    assert_eq!(FmArchiveFormat::TarGz.content_type(), "application/gzip");
    assert_eq!(FmArchiveFormat::Tar.content_type(), "application/x-tar");
}

#[test]
fn test_range_parsing_and_passthrough_edge_cases() {
    // Whitespace, single-byte files, exact last byte, and malformed headers.
    assert_eq!(
        parse_single_byte_range("  bytes= 10 - 20  ", 100),
        Some((10, 20))
    );
    assert_eq!(parse_single_byte_range("bytes= - 5 ", 100), Some((95, 99)));
    assert_eq!(parse_single_byte_range("bytes= 10 - ", 100), Some((10, 99)));
    assert_eq!(parse_single_byte_range("bytes=99-99", 100), Some((99, 99)));
    assert_eq!(parse_single_byte_range("bytes=99-", 100), Some((99, 99)));
    assert_eq!(parse_single_byte_range("bytes=0-0", 1), Some((0, 0)));
    assert_eq!(parse_single_byte_range("bytes=0-", 1), Some((0, 0)));
    assert_eq!(parse_single_byte_range("bytes=-1", 1), Some((0, 0)));
    assert_eq!(parse_single_byte_range("bytes=1-1", 1), None);
    assert_eq!(
        parse_single_byte_range("bytes=-18446744073709551615", 100),
        Some((0, 99))
    );
    for invalid in [
        "bytes=",
        "bytes=-",
        "bytes=abc-10",
        "bytes=0-xyz",
        "bytes=1-2-3",
        "BYTES=0-10",
        "bytes=99999999999999999999999999-",
    ] {
        assert_eq!(
            parse_single_byte_range(invalid, 100),
            None,
            "expected None for '{}'",
            invalid
        );
    }

    // Passthrough range trimming, open-ended/single-byte, and exact 48-byte spec cap.
    assert_eq!(
        sanitize_passthrough_range("  bytes=0-100  "),
        Some("bytes=0-100")
    );
    assert_eq!(sanitize_passthrough_range("bytes=0-"), Some("bytes=0-"));
    assert_eq!(
        sanitize_passthrough_range("bytes=50-50"),
        Some("bytes=50-50")
    );
    assert_eq!(sanitize_passthrough_range("bytes="), None);
    assert_eq!(sanitize_passthrough_range("bytes=-"), None);
    assert_eq!(sanitize_passthrough_range("bytes=abc-"), None);
    assert_eq!(sanitize_passthrough_range("bytes=0-abc"), None);
    assert_eq!(sanitize_passthrough_range("bytes= 0-10"), None);
    assert_eq!(sanitize_passthrough_range("items=0-10"), None);

    // 48-byte spec (e.g. "0-" + 19 digits + leading zeros) vs 49-byte spec.
    let spec_48 = format!("bytes={}-{}", "0".repeat(23), "0".repeat(24));
    assert_eq!(spec_48.strip_prefix("bytes=").unwrap().len(), 48);
    assert_eq!(sanitize_passthrough_range(&spec_48), Some(spec_48.as_str()));
    let spec_49 = format!("bytes={}-{}", "0".repeat(24), "0".repeat(24));
    assert_eq!(spec_49.strip_prefix("bytes=").unwrap().len(), 49);
    assert_eq!(sanitize_passthrough_range(&spec_49), None);
}

#[test]
fn test_archive_size_precompressed_ext_zip64_and_path_boundaries() {
    // Precompressed extension matching is ASCII case-insensitive and ignores extensionless/dotfiles.
    for pre in [
        "VIDEO.MKV",
        "Photo.JpEg",
        "track.FLAC",
        "clip.WEBM",
        "bundle.7Z",
        "archive.ZST",
    ] {
        assert!(
            is_precompressed_media_ext(pre),
            "expected precompressed: {}",
            pre
        );
    }
    for non_pre in [
        "README",
        ".mkv",
        "file.",
        "sub.srt",
        "movie.nfo",
        "pack.tar",
    ] {
        assert!(
            !is_precompressed_media_ext(non_pre),
            "expected non-precompressed: {}",
            non_pre
        );
    }

    // should_use_zip64 boundaries: empty, cumulative threshold, and u16::MAX entry count.
    assert!(!should_use_zip64(&[]));
    let half_threshold = ZIP64_THRESHOLD_BYTES / 2;
    let two_entries = vec![
        ArchiveSourceEntry::Cloud {
            archive_path: "a.bin".into(),
            node_id: "1".into(),
            size: half_threshold,
        },
        ArchiveSourceEntry::Cloud {
            archive_path: "b.bin".into(),
            node_id: "2".into(),
            size: half_threshold,
        },
    ];
    assert!(should_use_zip64(&two_entries));
    let max_u16_entries: Vec<ArchiveSourceEntry> = (0..u16::MAX as usize)
        .map(|i| ArchiveSourceEntry::Cloud {
            archive_path: format!("f{i}"),
            node_id: format!("n{i}"),
            size: 0,
        })
        .collect();
    assert!(should_use_zip64(&max_u16_entries));
    assert!(!should_use_zip64(&max_u16_entries[..u16::MAX as usize - 1]));

    // Empty archive exact sizes and TAR 100/101 and 511/512 name length boundaries.
    assert_eq!(
        compute_exact_archive_size(FmArchiveFormat::ZipStore, &[], false),
        Some(22)
    );
    assert_eq!(
        compute_exact_archive_size(FmArchiveFormat::ZipStore, &[], true),
        Some(98)
    );
    assert_eq!(
        compute_exact_archive_size(FmArchiveFormat::Tar, &[], false),
        Some(1024)
    );

    let make_tar_entry = |name_len: usize, size: u64| {
        vec![ArchiveSourceEntry::Cloud {
            archive_path: "a".repeat(name_len),
            node_id: "n".into(),
            size,
        }]
    };
    assert_eq!(
        compute_exact_archive_size(FmArchiveFormat::Tar, &make_tar_entry(100, 0), false),
        Some(1024 + 512)
    );
    assert_eq!(
        compute_exact_archive_size(FmArchiveFormat::Tar, &make_tar_entry(101, 0), false),
        Some(1024 + 512 + 512 + 512)
    );
    assert_eq!(
        compute_exact_archive_size(FmArchiveFormat::Tar, &make_tar_entry(511, 512), false),
        Some(1024 + 512 + 512 + 512 + 512)
    );
    assert_eq!(
        compute_exact_archive_size(FmArchiveFormat::Tar, &make_tar_entry(512, 512), false),
        Some(1024 + 512 + 1024 + 512 + 512)
    );

    // Path sanitization: repeated separators, empty/control-only, exact 1024 vs 1025, 4-byte UTF-8 leaf.
    assert_eq!(sanitize_entry_rel_path("///a\\\\b///"), "a/b");
    assert_eq!(sanitize_entry_rel_path(""), "file");
    assert_eq!(sanitize_entry_rel_path("./../."), "file");
    assert_eq!(sanitize_entry_rel_path("\x00\x01\x1f"), "file");
    assert_eq!(sanitize_entry_rel_path("C:\\..\\."), "file");
    assert_eq!(
        sanitize_entry_rel_path("C:D:folder/he\x00llo.txt"),
        "folder/hello.txt"
    );

    let exact_1024 = format!("{}/{}", "d".repeat(511), "f".repeat(512));
    assert_eq!(exact_1024.len(), 1024);
    assert_eq!(sanitize_entry_rel_path(&exact_1024), exact_1024);

    let emoji_leaf = "🎬".repeat(70);
    let over_1024 = format!("{}/{}", "d".repeat(900), emoji_leaf);
    let sanitized_over = sanitize_entry_rel_path(&over_1024);
    assert_eq!(sanitized_over.len(), 240);
    assert_eq!(sanitized_over.chars().count(), 60);

    // Deduplication skips already-occupied numbered slots.
    let mut used = HashSet::from(["a.txt".to_string(), "a (2).txt".to_string()]);
    assert_eq!(
        deduplicate_entry_path("a.txt".into(), &mut used),
        "a (3).txt"
    );
}

#[test]
fn test_tar_header_checksums_size_boundaries_padding_and_layout_contiguity() {
    fn verify_ustar_checksum(block: &[u8]) {
        assert_eq!(block.len(), 512);
        assert_eq!(&block[257..263], b"ustar\0");
        assert_eq!(&block[263..265], b"00");
        let stored_str = std::str::from_utf8(&block[148..154]).unwrap();
        let stored = u32::from_str_radix(stored_str, 8).unwrap();
        let computed: u32 = block
            .iter()
            .enumerate()
            .map(|(i, &b)| {
                if (148..156).contains(&i) {
                    b' ' as u32
                } else {
                    b as u32
                }
            })
            .sum();
        assert_eq!(stored, computed);
    }

    // write_tar_size boundaries: 0, max octal (8 GiB - 1), exact 8 GiB, u64::MAX.
    let mut buf = [0u8; 12];
    write_tar_size(&mut buf, 0);
    assert_eq!(&buf, b"00000000000\0");

    let max_octal = 0o77_777_777_777u64;
    write_tar_size(&mut buf, max_octal);
    assert_eq!(&buf, b"77777777777\0");

    write_tar_size(&mut buf, max_octal + 1);
    assert_eq!(buf[0], 0x80);
    assert_eq!(
        u64::from_be_bytes(buf[4..12].try_into().unwrap()),
        max_octal + 1
    );

    write_tar_size(&mut buf, u64::MAX);
    assert_eq!(buf[0], 0x80);
    assert_eq!(u64::from_be_bytes(buf[4..12].try_into().unwrap()), u64::MAX);

    // 100-byte name -> 1 block; 101-byte name -> 3 blocks; 512-byte name -> 4 blocks.
    let mut hdr100 = Vec::new();
    write_tar_entry_header(&mut hdr100, &"a".repeat(100), 12, 1_700_000_000).unwrap();
    assert_eq!(hdr100.len(), 512);
    verify_ustar_checksum(&hdr100[..512]);
    assert_eq!(hdr100[156], b'0');

    let mut hdr101 = Vec::new();
    let name101 = "b".repeat(101);
    write_tar_entry_header(&mut hdr101, &name101, 12, 1_700_000_000).unwrap();
    assert_eq!(hdr101.len(), 1536);
    verify_ustar_checksum(&hdr101[0..512]);
    assert_eq!(hdr101[156], b'L');
    assert_eq!(&hdr101[512..512 + 101], name101.as_bytes());
    assert_eq!(hdr101[512 + 101], 0);
    verify_ustar_checksum(&hdr101[1024..1536]);
    assert_eq!(hdr101[1024 + 156], b'0');

    let mut hdr512 = Vec::new();
    write_tar_entry_header(&mut hdr512, &"c".repeat(512), 0, 1_700_000_000).unwrap();
    assert_eq!(hdr512.len(), 2048);
    verify_ustar_checksum(&hdr512[0..512]);
    verify_ustar_checksum(&hdr512[1536..2048]);

    // write_tar_padding boundary values.
    for (size, expected_pad) in [(0, 0), (1, 511), (511, 1), (512, 0), (513, 511)] {
        let mut pad_buf = Vec::new();
        write_tar_padding(&mut pad_buf, size).unwrap();
        assert_eq!(pad_buf.len(), expected_pad);
        assert!(pad_buf.iter().all(|&b| b == 0));
    }

    // build_tar_virtual_layout contiguity for empty, 0-byte, and exact 512-byte entries.
    let empty_layout = build_tar_virtual_layout(&[], 0);
    assert_eq!(empty_layout.total_size, 1024);
    assert_eq!(empty_layout.segments.len(), 1);

    let mixed_entries = vec![
        ArchiveSourceEntry::Cloud {
            archive_path: "zero.bin".into(),
            node_id: "z".into(),
            size: 0,
        },
        ArchiveSourceEntry::Cloud {
            archive_path: "exact.bin".into(),
            node_id: "e".into(),
            size: 512,
        },
    ];
    let mixed_layout = build_tar_virtual_layout(&mixed_entries, 1_700_000_000);
    assert_eq!(mixed_layout.total_size, 512 + 512 + 512 + 1024);
    let mut cursor = 0u64;
    for seg in &mixed_layout.segments {
        match seg {
            TarVirtualSegment::Bytes { offset, data } => {
                assert_eq!(*offset, cursor);
                cursor += data.len() as u64;
            }
            TarVirtualSegment::Entry { offset, size, .. } => {
                assert_eq!(*offset, cursor);
                cursor += *size;
            }
        }
    }
    assert_eq!(cursor, mixed_layout.total_size);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn test_zip_encoder_protocol_errors_and_empty_or_zero_byte_archives() {
    // Nested StartEntry -> InvalidInput.
    let (raw_tx, raw_rx) = mpsc::channel(4);
    let (tx, _rx) = mpsc::channel(4);
    let worker = tokio::task::spawn_blocking(move || {
        run_zip_encoder_blocking(raw_rx, tx, false, 1, None, None)
    });
    raw_tx
        .send(ZipEncoderMsg::StartEntry {
            name: b"a.txt".to_vec(),
            use_deflate: false,
        })
        .await
        .unwrap();
    raw_tx
        .send(ZipEncoderMsg::StartEntry {
            name: b"b.txt".to_vec(),
            use_deflate: false,
        })
        .await
        .unwrap();
    let err = worker.await.unwrap().unwrap_err();
    assert_eq!(err.kind(), std::io::ErrorKind::InvalidInput);

    // Data without StartEntry -> InvalidInput.
    let (raw_tx, raw_rx) = mpsc::channel(4);
    let (tx, _rx) = mpsc::channel(4);
    let worker = tokio::task::spawn_blocking(move || {
        run_zip_encoder_blocking(raw_rx, tx, false, 1, None, None)
    });
    raw_tx
        .send(ZipEncoderMsg::Data(Bytes::from_static(b"orphan")))
        .await
        .unwrap();
    let err = worker.await.unwrap().unwrap_err();
    assert_eq!(err.kind(), std::io::ErrorKind::InvalidInput);

    // EndEntry without StartEntry -> InvalidInput.
    let (raw_tx, raw_rx) = mpsc::channel(4);
    let (tx, _rx) = mpsc::channel(4);
    let worker = tokio::task::spawn_blocking(move || {
        run_zip_encoder_blocking(raw_rx, tx, false, 1, None, None)
    });
    raw_tx.send(ZipEncoderMsg::EndEntry).await.unwrap();
    let err = worker.await.unwrap().unwrap_err();
    assert_eq!(err.kind(), std::io::ErrorKind::InvalidInput);

    // Finish while entry is still open -> InvalidInput.
    let (raw_tx, raw_rx) = mpsc::channel(4);
    let (tx, _rx) = mpsc::channel(4);
    let worker = tokio::task::spawn_blocking(move || {
        run_zip_encoder_blocking(raw_rx, tx, false, 1, None, None)
    });
    raw_tx
        .send(ZipEncoderMsg::StartEntry {
            name: b"open.txt".to_vec(),
            use_deflate: true,
        })
        .await
        .unwrap();
    raw_tx.send(ZipEncoderMsg::Finish).await.unwrap();
    let err = worker.await.unwrap().unwrap_err();
    assert_eq!(err.kind(), std::io::ErrorKind::InvalidInput);

    // Empty ZIP32 (22 bytes) and ZIP64 (98 bytes), plus zero-byte entry in Store and Deflate modes.
    for (use_zip64, expected_empty_len) in [(false, 22usize), (true, 98usize)] {
        let (raw_tx, raw_rx) = mpsc::channel(4);
        let (tx, mut rx) = mpsc::channel(4);
        let worker = tokio::task::spawn_blocking(move || {
            run_zip_encoder_blocking(raw_rx, tx, use_zip64, 0, None, None)
        });
        raw_tx.send(ZipEncoderMsg::Finish).await.unwrap();
        drop(raw_tx);
        let mut out = Vec::new();
        while let Some(chunk) = rx.recv().await {
            out.extend_from_slice(&chunk.unwrap());
        }
        worker.await.unwrap().unwrap();
        assert_eq!(out.len(), expected_empty_len);
    }

    for use_deflate in [false, true] {
        let (raw_tx, raw_rx) = mpsc::channel(4);
        let (tx, mut rx) = mpsc::channel(4);
        let worker = tokio::task::spawn_blocking(move || {
            run_zip_encoder_blocking(raw_rx, tx, false, 1, None, None)
        });
        raw_tx
            .send(ZipEncoderMsg::StartEntry {
                name: b"empty.txt".to_vec(),
                use_deflate,
            })
            .await
            .unwrap();
        raw_tx.send(ZipEncoderMsg::EndEntry).await.unwrap();
        raw_tx.send(ZipEncoderMsg::Finish).await.unwrap();
        drop(raw_tx);
        let mut out = Vec::new();
        while let Some(chunk) = rx.recv().await {
            out.extend_from_slice(&chunk.unwrap());
        }
        worker.await.unwrap().unwrap();
        assert_eq!(&out[0..4], &0x0403_4b50u32.to_le_bytes());
        assert!(out.windows(4).any(|w| w == 0x0605_4b50u32.to_le_bytes()));
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn test_tar_range_trailer_only_missing_cloud_ctx_and_cancellation() {
    // Trailer-only range must succeed without opening the missing local file.
    let missing_path = PathBuf::from("/nonexistent/should_not_be_opened.bin");
    let entries = vec![ArchiveSourceEntry::Local {
        archive_path: "never_opened.bin".into(),
        disk_path: missing_path,
        size: 100,
    }];
    let layout = build_tar_virtual_layout(&entries, 1_700_000_000);
    let trailer_start = layout.total_size - 1024;
    let (tx, mut rx) = mpsc::channel(4);
    let ctx = ArchiveSourceCtx {
        coord: None,
        cloud_ctx: &None,
        cancel: None,
        byte_tracker: None,
    };
    produce_tar_range_entries(
        &ctx,
        &entries,
        &layout,
        (trailer_start, layout.total_size - 1),
        tx,
    )
    .await
    .expect("trailer-only range should not touch disk");
    let mut trailer = Vec::new();
    while let Some(chunk) = rx.recv().await {
        trailer.extend_from_slice(&chunk.unwrap());
    }
    assert_eq!(trailer.len(), 1024);
    assert!(trailer.iter().all(|&b| b == 0));

    // Pre-cancelled JobControl aborts produce_tar_range_entries immediately.
    let ctrl = JobControl::new();
    ctrl.cancel();
    let (tx, _rx) = mpsc::channel(4);
    let cancel_ctx = ArchiveSourceCtx {
        coord: None,
        cloud_ctx: &None,
        cancel: Some(&ctrl),
        byte_tracker: None,
    };
    let err = produce_tar_range_entries(&cancel_ctx, &entries, &layout, (0, 0), tx)
        .await
        .unwrap_err();
    assert!(err.to_string().contains("归档流已取消"));

    // Cloud entry without coord returns descriptive context error.
    let cloud_entries = vec![ArchiveSourceEntry::Cloud {
        archive_path: "cloud.bin".into(),
        node_id: "node1".into(),
        size: 64,
    }];
    let cloud_layout = build_tar_virtual_layout(&cloud_entries, 1_700_000_000);
    let (tx, _rx) = mpsc::channel(4);
    let err = produce_tar_range_entries(&ctx, &cloud_entries, &cloud_layout, (512, 520), tx)
        .await
        .unwrap_err();
    assert!(err.to_string().contains("缺少云端调度上下文"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn test_stream_prepared_archive_head_and_shutdown_and_plan_validation() {
    let tmp = tempfile::tempdir().unwrap();
    let data_dir = tmp.path().join("data");
    let empty_dir = tmp.path().join("empty_media");
    std::fs::create_dir_all(&data_dir).unwrap();
    std::fs::create_dir_all(&empty_dir).unwrap();

    let db = crate::db::Database::open(&data_dir.join("stream_head.db")).unwrap();
    let mut cfg = db.load_config().unwrap();
    cfg.logging.log_save_enabled = false;
    cfg.file_manager_roots.push(crate::models::FileManagerRoot {
        id: "root-empty".into(),
        name: "Empty".into(),
        path: empty_dir.to_string_lossy().to_string(),
    });
    db.save_config(&cfg).await.unwrap();
    let gdrive = crate::gdrive::GoogleDriveHub::new("", 4.0).unwrap();
    let dispatcher = crate::integrations::IntegrationDispatcher::new().unwrap();
    let (shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
    let coord = SyncCoordinator::new(db, gdrive, dispatcher)
        .with_disk_logging_disabled()
        .with_allowed_local_roots(vec![empty_dir.clone()])
        .with_shutdown_rx(shutdown_rx);

    // prepare_archive_plan validation errors: empty items, bad format, empty directory.
    let empty_req = FmDownloadArchiveReq {
        medium: "local".into(),
        drive_id: String::new(),
        item_ids: vec![],
        format: "zip".into(),
        archive_name: None,
    };
    assert!(prepare_archive_plan(&coord, &empty_req).await.is_err());

    let bad_fmt_req = FmDownloadArchiveReq {
        medium: "local".into(),
        drive_id: String::new(),
        item_ids: vec![empty_dir.to_string_lossy().to_string()],
        format: "7z".into(),
        archive_name: None,
    };
    assert!(prepare_archive_plan(&coord, &bad_fmt_req).await.is_err());

    let empty_dir_req = FmDownloadArchiveReq {
        medium: "local".into(),
        drive_id: String::new(),
        item_ids: vec![empty_dir.to_string_lossy().to_string()],
        format: "tar".into(),
        archive_name: None,
    };
    let empty_dir_err = prepare_archive_plan(&coord, &empty_dir_req)
        .await
        .unwrap_err();
    assert!(empty_dir_err.to_string().contains("空目录无法打包"));

    // stream_prepared_archive HEAD responses for Tar (200/206/416) and Zip/ZipStore/TarGz.
    let entries = vec![ArchiveSourceEntry::Cloud {
        archive_path: "demo.txt".into(),
        node_id: "n1".into(),
        size: 100,
    }];
    let tar_layout = Arc::new(build_tar_virtual_layout(&entries, 1_700_000_000));
    let total_tar = tar_layout.total_size;
    let tar_plan = Arc::new(PreparedArchivePlan {
        filename: "demo.tar".into(),
        format: FmArchiveFormat::Tar,
        file_count: 1,
        total_bytes: 100,
        use_zip64: false,
        created_mtime: 1_700_000_000,
        cloud_ctx: None,
        entries: entries.clone(),
        tar_layout: Some(tar_layout),
    });

    let head_ok = stream_prepared_archive(coord.clone(), Arc::clone(&tar_plan), None, true, None)
        .expect("HEAD tar should succeed");
    assert_eq!(head_ok.status, StatusCode::OK);
    assert_eq!(head_ok.content_length, Some(total_tar));
    assert!(head_ok.accept_ranges);
    assert!(head_ok.content_range.is_none());

    let head_partial = stream_prepared_archive(
        coord.clone(),
        Arc::clone(&tar_plan),
        Some("bytes=0-99"),
        true,
        None,
    )
    .expect("HEAD tar range should succeed");
    assert_eq!(head_partial.status, StatusCode::PARTIAL_CONTENT);
    assert_eq!(head_partial.content_length, Some(100));
    assert_eq!(
        head_partial.content_range.as_deref(),
        Some(format!("bytes 0-99/{}", total_tar).as_str())
    );

    let head_416 = stream_prepared_archive(
        coord.clone(),
        Arc::clone(&tar_plan),
        Some("bytes=999999-"),
        true,
        None,
    )
    .expect("HEAD invalid range should return 416");
    assert_eq!(head_416.status, StatusCode::RANGE_NOT_SATISFIABLE);
    assert_eq!(head_416.content_length, Some(0));
    assert_eq!(
        head_416.content_range.as_deref(),
        Some(format!("bytes */{}", total_tar).as_str())
    );

    for (format, expect_len) in [
        (FmArchiveFormat::Zip, None),
        (
            FmArchiveFormat::ZipStore,
            compute_exact_archive_size(FmArchiveFormat::ZipStore, &entries, false),
        ),
        (FmArchiveFormat::TarGz, None),
    ] {
        let plan = Arc::new(PreparedArchivePlan {
            filename: format!("demo.{}", format.ext()),
            format,
            file_count: 1,
            total_bytes: 100,
            use_zip64: false,
            created_mtime: 1_700_000_000,
            cloud_ctx: None,
            entries: entries.clone(),
            tar_layout: None,
        });
        let head = stream_prepared_archive(coord.clone(), plan, Some("bytes=0-10"), true, None)
            .expect("HEAD non-tar should succeed");
        assert_eq!(head.status, StatusCode::OK);
        assert_eq!(head.content_length, expect_len);
        assert!(!head.accept_ranges);
    }

    // Once coordinator begins shutdown, non-HEAD streaming must return None.
    let _ = shutdown_tx.send(true);
    assert!(
        stream_prepared_archive(coord, tar_plan, None, false, None).is_none(),
        "stream_prepared_archive must reject new streams during shutdown"
    );
}

#[test]
fn test_range_parsers_reject_signed_and_malformed_digits_and_base_name_truncation() {
    for bad in [
        "bytes=+0-10",
        "bytes=0-+10",
        "bytes=-+5",
        "bytes=+0-",
        "bytes=0-10,20-30",
        "bytes=abc-def",
        "items=0-10",
    ] {
        assert_eq!(
            parse_single_byte_range(bad, 100),
            None,
            "parse_single_byte_range must reject '{}'",
            bad
        );
        assert_eq!(
            sanitize_passthrough_range(bad),
            None,
            "sanitize_passthrough_range must reject '{}'",
            bad
        );
    }

    let trailing_dot_at_80 = format!("{}..ext", "a".repeat(79));
    let sanitized = sanitize_archive_base_name(&trailing_dot_at_80);
    assert_eq!(sanitized.len(), 79);
    assert!(!sanitized.ends_with('.'));
    assert!(!sanitized.ends_with(' '));
}

#[tokio::test]
async fn test_open_download_stream_local_ranges_empty_file_and_confinement() {
    use crate::db::Database;
    use crate::filemanager::types::FmDownloadQuery;
    use crate::models::FileManagerRoot;

    let tmp = tempfile::tempdir().unwrap();
    let data_dir = tmp.path().join("data");
    let media_dir = tmp.path().join("media");
    let outside_dir = tmp.path().join("outside");
    std::fs::create_dir_all(&data_dir).unwrap();
    std::fs::create_dir_all(&media_dir).unwrap();
    std::fs::create_dir_all(&outside_dir).unwrap();

    let sample_file = media_dir.join("sample.txt");
    let empty_file = media_dir.join("empty.bin");
    let outside_file = outside_dir.join("secret.txt");
    std::fs::write(&sample_file, b"0123456789abcdef").unwrap();
    std::fs::write(&empty_file, b"").unwrap();
    std::fs::write(&outside_file, b"secret").unwrap();

    let db = Database::open(&data_dir.join("dl_single.db")).unwrap();
    let mut cfg = db.load_config().unwrap();
    cfg.file_manager_roots.push(FileManagerRoot {
        id: "r1".into(),
        name: "Media".into(),
        path: media_dir.to_string_lossy().to_string(),
    });
    db.save_config(&cfg).await.unwrap();
    let coord = SyncCoordinator::new(
        db,
        crate::gdrive::GoogleDriveHub::new("", 4.0).unwrap(),
        crate::integrations::IntegrationDispatcher::new().unwrap(),
    )
    .with_disk_logging_disabled();

    let mk_query = |p: &std::path::Path| FmDownloadQuery {
        medium: "local".into(),
        drive_id: String::new(),
        item_id: p.to_string_lossy().to_string(),
    };

    let full = open_download_stream(&coord, &mk_query(&sample_file), None)
        .await
        .unwrap();
    assert_eq!(full.status, StatusCode::OK);
    assert_eq!(full.content_length, Some(16));
    assert!(full.accept_ranges);
    let full_bytes = axum::body::to_bytes(full.body, 1024).await.unwrap();
    assert_eq!(&full_bytes[..], b"0123456789abcdef");

    let partial = open_download_stream(&coord, &mk_query(&sample_file), Some("bytes=2-5"))
        .await
        .unwrap();
    assert_eq!(partial.status, StatusCode::PARTIAL_CONTENT);
    assert_eq!(partial.content_length, Some(4));
    assert_eq!(partial.content_range.as_deref(), Some("bytes 2-5/16"));
    let partial_bytes = axum::body::to_bytes(partial.body, 1024).await.unwrap();
    assert_eq!(&partial_bytes[..], b"2345");

    let suffix = open_download_stream(&coord, &mk_query(&sample_file), Some("bytes=-4"))
        .await
        .unwrap();
    assert_eq!(suffix.status, StatusCode::PARTIAL_CONTENT);
    assert_eq!(suffix.content_range.as_deref(), Some("bytes 12-15/16"));
    let suffix_bytes = axum::body::to_bytes(suffix.body, 1024).await.unwrap();
    assert_eq!(&suffix_bytes[..], b"cdef");

    let oob = open_download_stream(&coord, &mk_query(&sample_file), Some("bytes=100-200"))
        .await
        .unwrap();
    assert_eq!(oob.status, StatusCode::RANGE_NOT_SATISFIABLE);
    assert_eq!(oob.content_range.as_deref(), Some("bytes */16"));

    let signed_bad = open_download_stream(&coord, &mk_query(&sample_file), Some("bytes=+0-5"))
        .await
        .unwrap();
    assert_eq!(signed_bad.status, StatusCode::RANGE_NOT_SATISFIABLE);

    let empty_ok = open_download_stream(&coord, &mk_query(&empty_file), None)
        .await
        .unwrap();
    assert_eq!(empty_ok.status, StatusCode::OK);
    assert_eq!(empty_ok.content_length, Some(0));

    let empty_range = open_download_stream(&coord, &mk_query(&empty_file), Some("bytes=0-0"))
        .await
        .unwrap();
    assert_eq!(empty_range.status, StatusCode::RANGE_NOT_SATISFIABLE);
    assert_eq!(empty_range.content_range.as_deref(), Some("bytes */0"));

    assert!(open_download_stream(&coord, &mk_query(&media_dir), None)
        .await
        .is_err());
    assert!(open_download_stream(&coord, &mk_query(&outside_file), None)
        .await
        .is_err());

    #[cfg(unix)]
    {
        let escape_link = media_dir.join("escape.txt");
        std::os::unix::fs::symlink(&outside_file, &escape_link).unwrap();
        assert!(open_download_stream(&coord, &mk_query(&escape_link), None)
            .await
            .is_err());
    }
}

#[tokio::test]
async fn test_prepare_archive_plan_rejects_ancestor_of_data_dir_and_skips_symlinks() {
    use crate::db::Database;
    use crate::filemanager::types::FmDownloadArchiveReq;
    use crate::models::FileManagerRoot;

    let tmp = tempfile::tempdir().unwrap();
    let media_dir = tmp.path().join("media");
    let nested_data_dir = media_dir.join(".strmflow-data");
    let sibling_data_dir = tmp.path().join("data");
    let outside_dir = tmp.path().join("outside");
    std::fs::create_dir_all(&nested_data_dir).unwrap();
    std::fs::create_dir_all(&sibling_data_dir).unwrap();
    std::fs::create_dir_all(&outside_dir).unwrap();

    std::fs::write(media_dir.join("movie.mkv"), b"video-data").unwrap();
    std::fs::write(outside_dir.join("secret.txt"), b"top-secret").unwrap();

    #[cfg(unix)]
    std::os::unix::fs::symlink(
        outside_dir.join("secret.txt"),
        media_dir.join("leak_link.txt"),
    )
    .unwrap();

    // A configured root that contains data_dir must be denied by root validation.
    let nested_db = Database::open(&nested_data_dir.join("strmflow.db")).unwrap();
    let mut nested_cfg = nested_db.load_config().unwrap();
    nested_cfg.file_manager_roots.push(FileManagerRoot {
        id: "r-nested".into(),
        name: "NestedMedia".into(),
        path: media_dir.to_string_lossy().to_string(),
    });
    nested_db.save_config(&nested_cfg).await.unwrap();
    let nested_coord = SyncCoordinator::new(
        nested_db,
        crate::gdrive::GoogleDriveHub::new("", 4.0).unwrap(),
        crate::integrations::IntegrationDispatcher::new().unwrap(),
    )
    .with_disk_logging_disabled();
    let denied = prepare_archive_plan(
        &nested_coord,
        &FmDownloadArchiveReq {
            medium: "local".into(),
            drive_id: String::new(),
            item_ids: vec![media_dir.to_string_lossy().to_string()],
            format: "tar".into(),
            archive_name: None,
        },
    )
    .await;
    assert!(denied.is_err());

    // With a normal sibling data_dir, archiving skips symlinks and packs only real files.
    let db = Database::open(&sibling_data_dir.join("strmflow.db")).unwrap();
    let mut cfg = db.load_config().unwrap();
    cfg.file_manager_roots.push(FileManagerRoot {
        id: "r1".into(),
        name: "Media".into(),
        path: media_dir.to_string_lossy().to_string(),
    });
    db.save_config(&cfg).await.unwrap();

    let coord = SyncCoordinator::new(
        db,
        crate::gdrive::GoogleDriveHub::new("", 4.0).unwrap(),
        crate::integrations::IntegrationDispatcher::new().unwrap(),
    )
    .with_disk_logging_disabled();

    let plan = prepare_archive_plan(
        &coord,
        &FmDownloadArchiveReq {
            medium: "local".into(),
            drive_id: String::new(),
            item_ids: vec![media_dir.to_string_lossy().to_string()],
            format: "tar".into(),
            archive_name: None,
        },
    )
    .await
    .unwrap();

    let paths: Vec<&str> = plan.entries.iter().map(|e| e.archive_path()).collect();
    assert!(paths.contains(&"media/movie.mkv"));
    assert!(!paths.iter().any(|p| p.contains("leak_link")));
}

#[test]
fn test_archive_size_and_tar_layout_reject_u64_overflow() {
    use super::tar::try_build_tar_virtual_layout;

    let overflow_entries = vec![
        ArchiveSourceEntry::Cloud {
            archive_path: "huge_a.bin".into(),
            node_id: "n1".into(),
            size: u64::MAX - 10,
        },
        ArchiveSourceEntry::Cloud {
            archive_path: "huge_b.bin".into(),
            node_id: "n2".into(),
            size: 1024,
        },
    ];
    assert_eq!(
        compute_exact_archive_size(FmArchiveFormat::Tar, &overflow_entries, false),
        None
    );
    assert_eq!(
        compute_exact_archive_size(FmArchiveFormat::ZipStore, &overflow_entries, true),
        None
    );
    assert!(try_build_tar_virtual_layout(&overflow_entries, 1_700_000_000).is_err());
}
