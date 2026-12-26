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
