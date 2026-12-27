use super::sample_node;
use crate::db::Database;
use crate::gdrive::GoogleDriveHub;
use crate::job_control::JobControl;
use crate::metadata_transfer::{
    atomic_copy_file, MetaDownloadItem, MetaDownloadOptions, MetaReadPool, MetadataTransferPipeline,
};
use crate::models::PoolScheduleStrategy;
use crate::path_utils::ATOMIC_COPY_CHUNK_BYTES as COPY_CHUNK_BYTES;
use parking_lot::Mutex;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

#[tokio::test]
async fn test_download_batch_dedup_local_mount_and_progress_callback() {
    let tmp = tempfile::TempDir::new().unwrap();
    let db = Database::open(&tmp.path().join("meta_pipe.db")).unwrap();
    let hub = GoogleDriveHub::new("", 20.0).unwrap();
    let pipeline = MetadataTransferPipeline::new(hub, db);

    let mount_root = tmp.path().join("mount");
    let dst_root = tmp.path().join("dst");
    std::fs::create_dir_all(mount_root.join("ShowA")).unwrap();
    std::fs::write(mount_root.join("ShowA/poster.nfo"), b"<nfo>ok</nfo>").unwrap();

    let dst = dst_root.join("ShowA/poster.nfo");
    let item = MetaDownloadItem {
        node: sample_node("f1", "poster.nfo"),
        full_cp: "/Drive/ShowA/poster.nfo".into(),
        rel_path: "ShowA/poster.nfo".into(),
        dst: dst.clone(),
        dst_display: dst.to_string_lossy().to_string(),
        local_mount_root: mount_root.to_string_lossy().to_string(),
        use_local_mount: true,
        is_overwrite: false,
    };
    let dup_item = MetaDownloadItem {
        node: sample_node("f2", "poster.nfo"),
        ..item.clone()
    };

    let progress_calls: Arc<Mutex<Vec<(usize, usize)>>> = Arc::new(Mutex::new(Vec::new()));
    let progress_calls_cb = Arc::clone(&progress_calls);

    let read_pool = MetaReadPool {
        accounts: Arc::new(Vec::new()),
        pool_key: "pool_local".into(),
        strategy: PoolScheduleStrategy::RoundRobin,
        cooldown_base_secs: 5,
    };

    let outcome = pipeline
        .download_batch(
            vec![item, dup_item],
            &read_pool,
            MetaDownloadOptions {
                drive_id: "drv_test".into(),
                concurrency: 2,
                control: None,
                stream_to_path: false,
                local_mount_resolver: None,
                on_rate_limit_backoff: None,
                on_progress: Some(Arc::new(move |done, total, _cap| {
                    progress_calls_cb.lock().push((done, total));
                })),
            },
        )
        .await;

    assert!(!outcome.was_cancelled);
    assert_eq!(outcome.downloaded, 1);
    assert!(outcome.errors.is_empty(), "{:?}", outcome.errors);
    assert_eq!(outcome.events.len(), 2);
    assert!(outcome.events[0].is_some());
    assert!(outcome.events[1].is_none());
    assert_eq!(std::fs::read_to_string(&dst).unwrap(), "<nfo>ok</nfo>");
    assert_eq!(*progress_calls.lock(), vec![(1, 1)]);
}

#[tokio::test]
async fn test_download_batch_respects_job_control_cancellation() {
    let tmp = tempfile::TempDir::new().unwrap();
    let db = Database::open(&tmp.path().join("meta_cancel.db")).unwrap();
    let hub = GoogleDriveHub::new("", 20.0).unwrap();
    let pipeline = MetadataTransferPipeline::new(hub, db);

    let ctrl = Arc::new(JobControl::new());
    ctrl.cancel();

    let dst = tmp.path().join("dst/cancel.nfo");
    let item = MetaDownloadItem {
        node: sample_node("f_cancel", "cancel.nfo"),
        full_cp: "/Drive/cancel.nfo".into(),
        rel_path: "cancel.nfo".into(),
        dst: dst.clone(),
        dst_display: dst.to_string_lossy().to_string(),
        local_mount_root: tmp.path().to_string_lossy().to_string(),
        use_local_mount: true,
        is_overwrite: false,
    };
    let read_pool = MetaReadPool {
        accounts: Arc::new(Vec::new()),
        pool_key: "pool_cancel".into(),
        strategy: PoolScheduleStrategy::RoundRobin,
        cooldown_base_secs: 5,
    };

    let outcome = pipeline
        .download_batch(
            vec![item],
            &read_pool,
            MetaDownloadOptions {
                drive_id: "drv_test".into(),
                concurrency: 2,
                control: Some(ctrl),
                stream_to_path: false,
                local_mount_resolver: None,
                on_rate_limit_backoff: None,
                on_progress: None,
            },
        )
        .await;

    assert!(outcome.was_cancelled);
    assert_eq!(outcome.downloaded, 0);
    assert!(!dst.exists());
}

#[tokio::test]
async fn test_download_batch_local_mount_rejects_traversal_before_resolver() {
    let tmp = tempfile::TempDir::new().unwrap();
    let db = Database::open(&tmp.path().join("meta_traversal.db")).unwrap();
    let hub = GoogleDriveHub::new("", 20.0).unwrap();
    let pipeline = MetadataTransferPipeline::new(hub, db);

    let mount_root = tmp.path().join("mount");
    let dst_root = tmp.path().join("dst");
    std::fs::create_dir_all(&mount_root).unwrap();
    std::fs::write(tmp.path().join("secret.nfo"), b"<nfo>secret</nfo>").unwrap();

    let dst = dst_root.join("escaped.nfo");
    let item = MetaDownloadItem {
        node: sample_node("f_trav", "secret.nfo"),
        full_cp: "/Drive/../secret.nfo".into(),
        rel_path: "../secret.nfo".into(),
        dst: dst.clone(),
        dst_display: dst.to_string_lossy().to_string(),
        local_mount_root: mount_root.to_string_lossy().to_string(),
        use_local_mount: true,
        is_overwrite: false,
    };

    let resolver_calls = Arc::new(AtomicUsize::new(0));
    let resolver_calls_cb = Arc::clone(&resolver_calls);
    let progress_calls: Arc<Mutex<Vec<(usize, usize)>>> = Arc::new(Mutex::new(Vec::new()));
    let progress_calls_cb = Arc::clone(&progress_calls);

    let read_pool = MetaReadPool {
        accounts: Arc::new(Vec::new()),
        pool_key: "pool_trav".into(),
        strategy: PoolScheduleStrategy::RoundRobin,
        cooldown_base_secs: 5,
    };

    let outcome = pipeline
        .download_batch(
            vec![item],
            &read_pool,
            MetaDownloadOptions {
                drive_id: "drv_test".into(),
                concurrency: 2,
                control: None,
                stream_to_path: false,
                local_mount_resolver: Some(Arc::new(move |p| {
                    resolver_calls_cb.fetch_add(1, Ordering::SeqCst);
                    Ok(p.to_path_buf())
                })),
                on_rate_limit_backoff: None,
                on_progress: Some(Arc::new(move |done, total, _cap| {
                    progress_calls_cb.lock().push((done, total));
                })),
            },
        )
        .await;

    assert!(!outcome.was_cancelled);
    assert_eq!(outcome.downloaded, 0);
    assert!(outcome.succeeded_items.is_empty());
    assert_eq!(outcome.errors.len(), 1);
    assert_eq!(outcome.errors[0].0, "../secret.nfo");
    assert_eq!(resolver_calls.load(Ordering::SeqCst), 0);
    assert!(!dst.exists());
    assert_eq!(*progress_calls.lock(), vec![(1, 1)]);
}

#[cfg(unix)]
#[tokio::test]
async fn test_download_batch_local_mount_rejects_symlink_escape_before_resolver() {
    use std::os::unix::fs::symlink;

    let tmp = tempfile::TempDir::new().unwrap();
    let db = Database::open(&tmp.path().join("meta_symlink.db")).unwrap();
    let hub = GoogleDriveHub::new("", 20.0).unwrap();
    let pipeline = MetadataTransferPipeline::new(hub, db);

    let mount_root = tmp.path().join("mount");
    let outside_dir = tmp.path().join("outside");
    let dst_root = tmp.path().join("dst");
    std::fs::create_dir_all(&mount_root).unwrap();
    std::fs::create_dir_all(&outside_dir).unwrap();
    let outside_file = outside_dir.join("leak.nfo");
    std::fs::write(&outside_file, b"<nfo>outside</nfo>").unwrap();
    symlink(&outside_file, mount_root.join("escape.nfo")).unwrap();

    let dst = dst_root.join("escape.nfo");
    let item = MetaDownloadItem {
        node: sample_node("f_sym", "escape.nfo"),
        full_cp: "/Drive/escape.nfo".into(),
        rel_path: "escape.nfo".into(),
        dst: dst.clone(),
        dst_display: dst.to_string_lossy().to_string(),
        local_mount_root: mount_root.to_string_lossy().to_string(),
        use_local_mount: true,
        is_overwrite: false,
    };

    let resolver_calls = Arc::new(AtomicUsize::new(0));
    let resolver_calls_cb = Arc::clone(&resolver_calls);
    let progress_calls: Arc<Mutex<Vec<(usize, usize)>>> = Arc::new(Mutex::new(Vec::new()));
    let progress_calls_cb = Arc::clone(&progress_calls);

    let read_pool = MetaReadPool {
        accounts: Arc::new(Vec::new()),
        pool_key: "pool_sym".into(),
        strategy: PoolScheduleStrategy::RoundRobin,
        cooldown_base_secs: 5,
    };

    let outcome = pipeline
        .download_batch(
            vec![item],
            &read_pool,
            MetaDownloadOptions {
                drive_id: "drv_test".into(),
                concurrency: 2,
                control: None,
                stream_to_path: false,
                local_mount_resolver: Some(Arc::new(move |p| {
                    resolver_calls_cb.fetch_add(1, Ordering::SeqCst);
                    Ok(p.to_path_buf())
                })),
                on_rate_limit_backoff: None,
                on_progress: Some(Arc::new(move |done, total, _cap| {
                    progress_calls_cb.lock().push((done, total));
                })),
            },
        )
        .await;

    assert!(!outcome.was_cancelled);
    assert_eq!(outcome.downloaded, 0);
    assert!(outcome.succeeded_items.is_empty());
    assert_eq!(outcome.errors.len(), 1);
    assert_eq!(outcome.errors[0].0, "escape.nfo");
    assert_eq!(resolver_calls.load(Ordering::SeqCst), 0);
    assert!(!dst.exists());
    assert_eq!(*progress_calls.lock(), vec![(1, 1)]);
}

#[tokio::test]
async fn test_download_batch_local_mount_invokes_custom_resolver() {
    let tmp = tempfile::TempDir::new().unwrap();
    let db = Database::open(&tmp.path().join("meta_resolver.db")).unwrap();
    let hub = GoogleDriveHub::new("", 20.0).unwrap();
    let pipeline = MetadataTransferPipeline::new(hub, db);

    let mount_root = tmp.path().join("mount");
    let resolved_root = tmp.path().join("resolved");
    let dst_root = tmp.path().join("dst");
    std::fs::create_dir_all(mount_root.join("ShowB")).unwrap();
    std::fs::create_dir_all(&resolved_root).unwrap();
    std::fs::write(mount_root.join("ShowB/tvshow.nfo"), b"<nfo>original</nfo>").unwrap();
    let redirected_src = resolved_root.join("redirected.nfo");
    std::fs::write(&redirected_src, b"<nfo>resolved</nfo>").unwrap();

    let dst = dst_root.join("ShowB/tvshow.nfo");
    let item = MetaDownloadItem {
        node: sample_node("f_res", "tvshow.nfo"),
        full_cp: "/Drive/ShowB/tvshow.nfo".into(),
        rel_path: "ShowB/tvshow.nfo".into(),
        dst: dst.clone(),
        dst_display: dst.to_string_lossy().to_string(),
        local_mount_root: mount_root.to_string_lossy().to_string(),
        use_local_mount: true,
        is_overwrite: false,
    };

    let seen_raw: Arc<Mutex<Vec<PathBuf>>> = Arc::new(Mutex::new(Vec::new()));
    let seen_raw_cb = Arc::clone(&seen_raw);
    let redirected_for_cb = redirected_src.clone();

    let read_pool = MetaReadPool {
        accounts: Arc::new(Vec::new()),
        pool_key: "pool_res".into(),
        strategy: PoolScheduleStrategy::RoundRobin,
        cooldown_base_secs: 5,
    };

    let outcome = pipeline
        .download_batch(
            vec![item],
            &read_pool,
            MetaDownloadOptions {
                drive_id: "drv_test".into(),
                concurrency: 2,
                control: None,
                stream_to_path: false,
                local_mount_resolver: Some(Arc::new(move |raw_src| {
                    seen_raw_cb.lock().push(raw_src.to_path_buf());
                    Ok(redirected_for_cb.clone())
                })),
                on_rate_limit_backoff: None,
                on_progress: None,
            },
        )
        .await;

    assert!(!outcome.was_cancelled);
    assert_eq!(outcome.downloaded, 1);
    assert!(outcome.errors.is_empty(), "{:?}", outcome.errors);
    assert_eq!(
        std::fs::read_to_string(&dst).unwrap(),
        "<nfo>resolved</nfo>"
    );
    let recorded = seen_raw.lock();
    assert_eq!(recorded.len(), 1);
    assert!(recorded[0].ends_with(Path::new("ShowB").join("tvshow.nfo")));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn test_download_batch_local_mount_does_not_starve_single_worker_runtime() {
    let tmp = tempfile::TempDir::new().unwrap();
    let db = Database::open(&tmp.path().join("meta_non_starve.db")).unwrap();
    let hub = GoogleDriveHub::new("", 20.0).unwrap();
    let pipeline = MetadataTransferPipeline::new(hub, db);

    let mount_root = tmp.path().join("mount");
    let dst_root = tmp.path().join("dst");
    let item_count = 500usize;
    let mut items = Vec::with_capacity(item_count);

    for i in 0..item_count {
        let rel_dir = format!("l0/l1/l2/l3/l4/l5/group_{}/sub_{}", i / 25, i % 25);
        let rel_path = format!("{}/meta_{}.nfo", rel_dir, i);
        let src_dir = mount_root.join(&rel_dir);
        std::fs::create_dir_all(&src_dir).unwrap();
        std::fs::write(src_dir.join(format!("meta_{}.nfo", i)), b"<nfo>ok</nfo>").unwrap();

        let dst = dst_root.join(&rel_path);
        items.push(MetaDownloadItem {
            node: sample_node(&format!("f_{}", i), &format!("meta_{}.nfo", i)),
            full_cp: format!("/Drive/{}", rel_path),
            rel_path,
            dst: dst.clone(),
            dst_display: dst.to_string_lossy().to_string(),
            local_mount_root: mount_root.to_string_lossy().to_string(),
            use_local_mount: true,
            is_overwrite: false,
        });
    }

    let read_pool = MetaReadPool {
        accounts: Arc::new(Vec::new()),
        pool_key: "pool_non_starve".into(),
        strategy: PoolScheduleStrategy::RoundRobin,
        cooldown_base_secs: 5,
    };

    let stop = Arc::new(AtomicBool::new(false));
    let stop_probe = Arc::clone(&stop);
    let probe_handle = tokio::spawn(async move {
        let mut latencies_us: Vec<u64> = Vec::new();
        while !stop_probe.load(Ordering::Relaxed) {
            let target = Duration::from_millis(2);
            let started = Instant::now();
            tokio::time::sleep(target).await;
            let elapsed = started.elapsed();
            let overshoot_us = elapsed.saturating_sub(target).as_micros() as u64;
            latencies_us.push(overshoot_us);
        }
        latencies_us
    });

    let outcome = pipeline
        .download_batch(
            items,
            &read_pool,
            MetaDownloadOptions {
                drive_id: "drv_test".into(),
                concurrency: 16,
                control: None,
                stream_to_path: false,
                local_mount_resolver: None,
                on_rate_limit_backoff: None,
                on_progress: None,
            },
        )
        .await;

    stop.store(true, Ordering::Relaxed);
    let latencies_us = probe_handle.await.unwrap();

    assert!(!outcome.was_cancelled);
    assert_eq!(outcome.downloaded, item_count);
    assert!(outcome.errors.is_empty(), "{:?}", outcome.errors);
    assert!(
        !latencies_us.is_empty(),
        "2ms sleep probe should tick while local-mount download_batch runs"
    );
}

#[test]
fn test_atomic_copy_file_cancellable_stops_and_cleans_tmp() {
    let tmp = tempfile::TempDir::new().unwrap();
    let src = tmp.path().join("big.bin");
    let dst = tmp.path().join("out").join("big.bin");
    std::fs::write(&src, vec![0xABu8; COPY_CHUNK_BYTES * 3 + 17]).unwrap();

    let ctrl = JobControl::new();
    ctrl.cancel();

    let err = atomic_copy_file(&src, &dst, Some(&ctrl)).expect_err("cancelled copy must fail");
    assert!(
        err.to_string().contains("取消"),
        "unexpected error: {}",
        err
    );
    assert!(
        !dst.exists(),
        "destination file must not exist after cancel"
    );

    let ok_ctrl = JobControl::new();
    atomic_copy_file(&src, &dst, Some(&ok_ctrl)).unwrap();
    assert_eq!(
        std::fs::read(&dst).unwrap().len(),
        COPY_CHUNK_BYTES * 3 + 17
    );

    let leftover_tmps: Vec<_> = std::fs::read_dir(dst.parent().unwrap())
        .unwrap()
        .filter_map(|e| e.ok())
        .filter(|e| {
            e.file_name()
                .to_string_lossy()
                .starts_with(crate::path_utils::ATOMIC_TMP_FILE_PREFIX)
        })
        .collect();
    assert!(
        leftover_tmps.is_empty(),
        "no temporary files should remain: {:?}",
        leftover_tmps
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn test_download_batch_drop_aborts_join_set_tasks_and_cancels_copy() {
    let tmp = tempfile::TempDir::new().unwrap();
    let db = Database::open(&tmp.path().join("meta_drop.db")).unwrap();
    let hub = GoogleDriveHub::new("", 20.0).unwrap();
    let pipeline = MetadataTransferPipeline::new(hub, db);

    let mount_root = tmp.path().join("mount");
    let dst_root = tmp.path().join("dst");
    std::fs::create_dir_all(&mount_root).unwrap();
    for i in 0..4 {
        std::fs::write(
            mount_root.join(format!("item_{}.nfo", i)),
            vec![0x55u8; COPY_CHUNK_BYTES * 2],
        )
        .unwrap();
    }

    let items: Vec<MetaDownloadItem> = (0..4)
        .map(|i| {
            let rel_path = format!("item_{}.nfo", i);
            let dst = dst_root.join(&rel_path);
            MetaDownloadItem {
                node: sample_node(&format!("f_{}", i), &rel_path),
                full_cp: format!("/Drive/{}", rel_path),
                rel_path,
                dst: dst.clone(),
                dst_display: dst.to_string_lossy().to_string(),
                local_mount_root: mount_root.to_string_lossy().to_string(),
                use_local_mount: true,
                is_overwrite: false,
            }
        })
        .collect();

    let read_pool = MetaReadPool {
        accounts: Arc::new(Vec::new()),
        pool_key: "pool_drop".into(),
        strategy: PoolScheduleStrategy::RoundRobin,
        cooldown_base_secs: 5,
    };

    let entered = Arc::new(tokio::sync::Notify::new());
    let entered_cb = Arc::clone(&entered);
    let release = Arc::new(AtomicBool::new(false));
    let release_cb = Arc::clone(&release);
    let completed_count = Arc::new(AtomicUsize::new(0));
    let completed_cb = Arc::clone(&completed_count);

    let dl_fut = pipeline.download_batch(
        items,
        &read_pool,
        MetaDownloadOptions {
            drive_id: "drv_test".into(),
            concurrency: 1,
            control: None,
            stream_to_path: false,
            local_mount_resolver: Some(Arc::new(move |p| {
                entered_cb.notify_one();
                while !release_cb.load(Ordering::Acquire) {
                    std::thread::sleep(Duration::from_millis(5));
                }
                Ok(p.to_path_buf())
            })),
            on_rate_limit_backoff: None,
            on_progress: Some(Arc::new(move |_done, _total, _cap| {
                completed_cb.fetch_add(1, Ordering::SeqCst);
            })),
        },
    );

    let mut pinned = Box::pin(dl_fut);
    tokio::select! {
        _ = &mut pinned => panic!("download_batch should still be waiting on resolver"),
        _ = entered.notified() => {}
    }

    // Drop the download_batch future mid-transfer; JoinSet must abort remaining
    // tasks and CancelOnDrop must cancel batch_ctrl before atomic_copy_file runs.
    drop(pinned);
    release.store(true, Ordering::Release);
    tokio::time::sleep(Duration::from_millis(120)).await;

    assert_eq!(
        completed_count.load(Ordering::SeqCst),
        0,
        "aborted JoinSet tasks must not report progress after drop"
    );
    for i in 0..4 {
        assert!(
            !dst_root.join(format!("item_{}.nfo", i)).exists(),
            "item_{}.nfo must not be published after download_batch drop",
            i
        );
    }
}

#[tokio::test]
async fn test_download_batch_empty_items_returns_empty_outcome() {
    let tmp = tempfile::TempDir::new().unwrap();
    let db = Database::open(&tmp.path().join("meta_empty.db")).unwrap();
    let hub = GoogleDriveHub::new("", 20.0).unwrap();
    let pipeline = MetadataTransferPipeline::new(hub, db);

    let read_pool = MetaReadPool {
        accounts: Arc::new(Vec::new()),
        pool_key: "pool_empty".into(),
        strategy: PoolScheduleStrategy::RoundRobin,
        cooldown_base_secs: 5,
    };

    let outcome = pipeline
        .download_batch(
            Vec::new(),
            &read_pool,
            MetaDownloadOptions {
                drive_id: "drv_test".into(),
                concurrency: 0,
                control: None,
                stream_to_path: false,
                local_mount_resolver: None,
                on_rate_limit_backoff: None,
                on_progress: None,
            },
        )
        .await;

    assert!(!outcome.was_cancelled);
    assert_eq!(outcome.downloaded, 0);
    assert!(outcome.events.is_empty());
    assert!(outcome.succeeded_items.is_empty());
    assert!(outcome.errors.is_empty());
}

#[tokio::test]
async fn test_download_batch_overwrite_unicode_partial_failure_and_local_429_no_backoff() {
    let tmp = tempfile::TempDir::new().unwrap();
    let db = Database::open(&tmp.path().join("meta_edges.db")).unwrap();
    let hub = GoogleDriveHub::new("", 20.0).unwrap();
    let pipeline = MetadataTransferPipeline::new(hub, db);

    let mount_root = tmp.path().join("mount");
    let dst_root = tmp.path().join("dst");
    let unicode_dir = mount_root.join("电影 (2026)");
    std::fs::create_dir_all(&unicode_dir).unwrap();
    std::fs::write(unicode_dir.join("剧集 01.nfo"), b"<nfo>unicode</nfo>").unwrap();
    std::fs::write(mount_root.join("update.nfo"), b"<nfo>updated</nfo>").unwrap();
    std::fs::write(mount_root.join("fail_429_a.nfo"), b"a").unwrap();
    std::fs::write(mount_root.join("fail_429_b.nfo"), b"b").unwrap();

    let dst_unicode = dst_root.join("电影 (2026)/剧集 01.nfo");
    let dst_update = dst_root.join("update.nfo");
    let dst_fail_a = dst_root.join("fail_429_a.nfo");
    let dst_fail_b = dst_root.join("fail_429_b.nfo");

    let items = vec![
        MetaDownloadItem {
            node: sample_node("f_u", "剧集 01.nfo"),
            full_cp: "/Drive/电影 (2026)/剧集 01.nfo".into(),
            rel_path: "电影 (2026)/剧集 01.nfo".into(),
            dst: dst_unicode.clone(),
            dst_display: dst_unicode.to_string_lossy().into_owned(),
            local_mount_root: mount_root.to_string_lossy().into_owned(),
            use_local_mount: true,
            is_overwrite: false,
        },
        MetaDownloadItem {
            node: sample_node("f_fail_a", "fail_429_a.nfo"),
            full_cp: "/Drive/fail_429_a.nfo".into(),
            rel_path: "fail_429_a.nfo".into(),
            dst: dst_fail_a.clone(),
            dst_display: dst_fail_a.to_string_lossy().into_owned(),
            local_mount_root: mount_root.to_string_lossy().into_owned(),
            use_local_mount: true,
            is_overwrite: false,
        },
        MetaDownloadItem {
            node: sample_node("f_fail_b", "fail_429_b.nfo"),
            full_cp: "/Drive/fail_429_b.nfo".into(),
            rel_path: "fail_429_b.nfo".into(),
            dst: dst_fail_b.clone(),
            dst_display: dst_fail_b.to_string_lossy().into_owned(),
            local_mount_root: mount_root.to_string_lossy().into_owned(),
            use_local_mount: true,
            is_overwrite: false,
        },
        MetaDownloadItem {
            node: sample_node("f_upd", "update.nfo"),
            full_cp: "/Drive/update.nfo".into(),
            rel_path: "update.nfo".into(),
            dst: dst_update.clone(),
            dst_display: dst_update.to_string_lossy().into_owned(),
            local_mount_root: mount_root.to_string_lossy().into_owned(),
            use_local_mount: true,
            is_overwrite: true,
        },
    ];

    let backoff_hits = Arc::new(AtomicUsize::new(0));
    let backoff_cb = Arc::clone(&backoff_hits);
    let read_pool = MetaReadPool {
        accounts: Arc::new(Vec::new()),
        pool_key: "pool_edges".into(),
        strategy: PoolScheduleStrategy::RoundRobin,
        cooldown_base_secs: 5,
    };

    let outcome = pipeline
        .download_batch(
            items,
            &read_pool,
            MetaDownloadOptions {
                drive_id: "drv_test".into(),
                concurrency: 4,
                control: None,
                stream_to_path: false,
                local_mount_resolver: Some(Arc::new(|raw| {
                    if raw
                        .file_name()
                        .and_then(|n| n.to_str())
                        .is_some_and(|n| n.starts_with("fail_429_"))
                    {
                        anyhow::bail!("HTTP 429 rateLimitExceeded from local mount")
                    }
                    Ok(raw.to_path_buf())
                })),
                on_rate_limit_backoff: Some(Arc::new(move |_prev, _next| {
                    backoff_cb.fetch_add(1, Ordering::SeqCst);
                })),
                on_progress: None,
            },
        )
        .await;

    assert!(!outcome.was_cancelled);
    assert_eq!(outcome.downloaded, 2);
    assert_eq!(outcome.errors.len(), 2);
    assert_eq!(
        backoff_hits.load(Ordering::SeqCst),
        0,
        "local mount failures must never trigger remote 429 backoff"
    );

    let succeeded_indices: Vec<usize> = outcome.succeeded_items.iter().map(|(i, _)| *i).collect();
    assert_eq!(succeeded_indices, vec![0, 3]);

    let ev_create = outcome.events[0].as_ref().expect("index 0 event");
    assert_eq!(ev_create.action, "create");
    assert_eq!(ev_create.media_kind, "metadata");
    assert!(!ev_create.is_dir);
    assert_eq!(ev_create.cloud_rel_path, "/Drive/电影 (2026)/剧集 01.nfo");

    let ev_update = outcome.events[3].as_ref().expect("index 3 event");
    assert_eq!(ev_update.action, "update_meta");
    assert_eq!(ev_update.cloud_rel_path, "/Drive/update.nfo");
    assert!(outcome.events[1].is_none());
    assert!(outcome.events[2].is_none());

    assert_eq!(
        std::fs::read_to_string(&dst_unicode).unwrap(),
        "<nfo>unicode</nfo>"
    );
    assert_eq!(
        std::fs::read_to_string(&dst_update).unwrap(),
        "<nfo>updated</nfo>"
    );
}

#[tokio::test]
async fn test_download_batch_local_missing_source_and_overwrite_dedup_first_wins() {
    let tmp = tempfile::TempDir::new().unwrap();
    let db = Database::open(&tmp.path().join("meta_missing_dedup.db")).unwrap();
    let hub = GoogleDriveHub::new("", 20.0).unwrap();
    let pipeline = MetadataTransferPipeline::new(hub, db);

    let mount_root = tmp.path().join("mount");
    let dst_root = tmp.path().join("dst");
    std::fs::create_dir_all(&mount_root).unwrap();
    std::fs::write(mount_root.join("shared.nfo"), b"<nfo>v2</nfo>").unwrap();

    let dst_shared = dst_root.join("shared.nfo");
    let dst_missing = dst_root.join("missing.nfo");
    let items = vec![
        MetaDownloadItem {
            node: sample_node("f_first", "shared.nfo"),
            full_cp: "/Drive/shared.nfo".into(),
            rel_path: "shared.nfo".into(),
            dst: dst_shared.clone(),
            dst_display: dst_shared.to_string_lossy().into_owned(),
            local_mount_root: mount_root.to_string_lossy().into_owned(),
            use_local_mount: true,
            is_overwrite: true,
        },
        MetaDownloadItem {
            node: sample_node("f_dup", "shared.nfo"),
            full_cp: "/Drive/shared_dup.nfo".into(),
            rel_path: "shared.nfo".into(),
            dst: dst_shared.clone(),
            dst_display: dst_shared.to_string_lossy().into_owned(),
            local_mount_root: mount_root.to_string_lossy().into_owned(),
            use_local_mount: true,
            is_overwrite: false,
        },
        MetaDownloadItem {
            node: sample_node("f_miss", "missing.nfo"),
            full_cp: "/Drive/missing.nfo".into(),
            rel_path: "missing.nfo".into(),
            dst: dst_missing.clone(),
            dst_display: dst_missing.to_string_lossy().into_owned(),
            local_mount_root: mount_root.to_string_lossy().into_owned(),
            use_local_mount: true,
            is_overwrite: false,
        },
    ];

    let progress_calls: Arc<Mutex<Vec<(usize, usize)>>> = Arc::new(Mutex::new(Vec::new()));
    let progress_cb = Arc::clone(&progress_calls);
    let read_pool = MetaReadPool {
        accounts: Arc::new(Vec::new()),
        pool_key: "pool_missing_dedup".into(),
        strategy: PoolScheduleStrategy::RoundRobin,
        cooldown_base_secs: 5,
    };

    let outcome = pipeline
        .download_batch(
            items,
            &read_pool,
            MetaDownloadOptions {
                drive_id: "drv_test".into(),
                concurrency: 2,
                control: None,
                stream_to_path: false,
                local_mount_resolver: None,
                on_rate_limit_backoff: None,
                on_progress: Some(Arc::new(move |done, total, _cap| {
                    progress_cb.lock().push((done, total));
                })),
            },
        )
        .await;

    assert!(!outcome.was_cancelled);
    assert_eq!(outcome.downloaded, 1);
    assert_eq!(outcome.errors.len(), 1);
    assert_eq!(outcome.errors[0].0, "missing.nfo");
    assert_eq!(outcome.events.len(), 3);
    assert_eq!(
        outcome.events[0].as_ref().map(|ev| ev.action.as_str()),
        Some("update_meta")
    );
    assert!(outcome.events[1].is_none());
    assert!(outcome.events[2].is_none());
    assert_eq!(outcome.succeeded_items.len(), 1);
    assert_eq!(outcome.succeeded_items[0].0, 0);
    assert!(!dst_missing.exists());
    let recorded_progress = progress_calls.lock();
    assert_eq!(recorded_progress.len(), 2);
    assert!(recorded_progress.iter().all(|(_, total)| *total == 2));
}

#[tokio::test]
async fn test_download_batch_pauses_and_resumes_via_job_control() {
    let tmp = tempfile::TempDir::new().unwrap();
    let db = Database::open(&tmp.path().join("meta_pause.db")).unwrap();
    let hub = GoogleDriveHub::new("", 20.0).unwrap();
    let pipeline = MetadataTransferPipeline::new(hub, db);

    let mount_root = tmp.path().join("mount");
    let dst_root = tmp.path().join("dst");
    std::fs::create_dir_all(&mount_root).unwrap();
    std::fs::write(mount_root.join("p.nfo"), b"<nfo>paused</nfo>").unwrap();

    let dst = dst_root.join("p.nfo");
    let item = MetaDownloadItem {
        node: sample_node("f_pause", "p.nfo"),
        full_cp: "/Drive/p.nfo".into(),
        rel_path: "p.nfo".into(),
        dst: dst.clone(),
        dst_display: dst.to_string_lossy().into_owned(),
        local_mount_root: mount_root.to_string_lossy().into_owned(),
        use_local_mount: true,
        is_overwrite: false,
    };

    let ctrl = Arc::new(JobControl::new());
    ctrl.pause();
    let ctrl_resume = Arc::clone(&ctrl);

    let read_pool = MetaReadPool {
        accounts: Arc::new(Vec::new()),
        pool_key: "pool_pause".into(),
        strategy: PoolScheduleStrategy::RoundRobin,
        cooldown_base_secs: 5,
    };

    let mut batch_fut = Box::pin(pipeline.download_batch(
        vec![item],
        &read_pool,
        MetaDownloadOptions {
            drive_id: "drv_test".into(),
            concurrency: 1,
            control: Some(ctrl),
            stream_to_path: false,
            local_mount_resolver: None,
            on_rate_limit_backoff: None,
            on_progress: None,
        },
    ));

    // Must remain parked while paused, then complete once resumed.
    assert!(
        tokio::time::timeout(Duration::from_millis(40), &mut batch_fut)
            .await
            .is_err(),
        "download_batch must not finish while JobControl is paused"
    );
    assert!(!dst.exists());

    ctrl_resume.resume();
    let outcome = tokio::time::timeout(Duration::from_secs(2), batch_fut)
        .await
        .expect("download_batch should finish promptly after resume");
    assert!(!outcome.was_cancelled);
    assert_eq!(outcome.downloaded, 1);
    assert!(outcome.errors.is_empty(), "{:?}", outcome.errors);
    assert_eq!(std::fs::read_to_string(&dst).unwrap(), "<nfo>paused</nfo>");
}

#[tokio::test]
async fn test_download_batch_bounded_concurrency_and_ordered_results_with_many_items() {
    let tmp = tempfile::TempDir::new().unwrap();
    let db = Database::open(&tmp.path().join("meta_many.db")).unwrap();
    let hub = GoogleDriveHub::new("", 20.0).unwrap();
    let pipeline = MetadataTransferPipeline::new(hub, db);

    let mount_root = tmp.path().join("mount");
    let dst_root = tmp.path().join("dst");
    std::fs::create_dir_all(&mount_root).unwrap();

    let total_items = 24usize;
    let max_conc = 3usize;
    let mut items = Vec::with_capacity(total_items);
    for i in 0..total_items {
        let name = format!("ep_{i:02}.nfo");
        std::fs::write(mount_root.join(&name), format!("<nfo>{i}</nfo>")).unwrap();
        let dst = dst_root.join(&name);
        items.push(MetaDownloadItem {
            node: sample_node(&format!("id_{i}"), &name),
            full_cp: format!("/Drive/{name}"),
            rel_path: name,
            dst: dst.clone(),
            dst_display: dst.to_string_lossy().to_string(),
            local_mount_root: mount_root.to_string_lossy().to_string(),
            use_local_mount: true,
            is_overwrite: false,
        });
    }

    let active = Arc::new(AtomicUsize::new(0));
    let peak = Arc::new(AtomicUsize::new(0));
    let active_r = Arc::clone(&active);
    let peak_r = Arc::clone(&peak);
    let resolver = Arc::new(move |p: &Path| {
        let cur = active_r.fetch_add(1, Ordering::SeqCst) + 1;
        peak_r.fetch_max(cur, Ordering::SeqCst);
        let res = Ok(p.to_path_buf());
        active_r.fetch_sub(1, Ordering::SeqCst);
        res
    });

    let read_pool = MetaReadPool {
        accounts: Arc::new(Vec::new()),
        pool_key: "pool_many".into(),
        strategy: PoolScheduleStrategy::RoundRobin,
        cooldown_base_secs: 5,
    };

    let outcome = pipeline
        .download_batch(
            items,
            &read_pool,
            MetaDownloadOptions {
                drive_id: "drv_test".into(),
                concurrency: max_conc,
                control: None,
                stream_to_path: false,
                local_mount_resolver: Some(resolver),
                on_rate_limit_backoff: None,
                on_progress: None,
            },
        )
        .await;

    assert!(!outcome.was_cancelled);
    assert_eq!(outcome.downloaded, total_items);
    assert!(outcome.errors.is_empty(), "{:?}", outcome.errors);
    assert!(peak.load(Ordering::SeqCst) <= max_conc);
    assert_eq!(outcome.succeeded_items.len(), total_items);
    for (expected_idx, (idx, item)) in outcome.succeeded_items.iter().enumerate() {
        assert_eq!(*idx, expected_idx);
        assert_eq!(
            std::fs::read_to_string(&item.dst).unwrap(),
            format!("<nfo>{expected_idx}</nfo>")
        );
    }
}
