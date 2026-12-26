use super::test_google_account;
use crate::db::Database;
use crate::gdrive::GoogleDriveHub;
use crate::job_control::JobControl;
use crate::metadata_transfer::{
    MetaUploadItem, MetaUploadOptions, MetaWritePool, MetadataTransferPipeline, UploadPreloadBudget,
};
use crate::models::PoolScheduleStrategy;
use axum::http::StatusCode;
use axum::routing::post;
use axum::Router;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

#[test]
fn test_upload_preload_budget_enforces_per_file_and_batch_caps() {
    let tmp = tempfile::tempdir().unwrap();
    let small_a = tmp.path().join("a.nfo");
    let small_b = tmp.path().join("b.nfo");
    let small_c = tmp.path().join("c.nfo");
    let oversized = tmp.path().join("track.sup");
    let tiny = tmp.path().join("tiny.nfo");

    std::fs::write(&small_a, vec![b'a'; 60]).unwrap();
    std::fs::write(&small_b, vec![b'b'; 60]).unwrap();
    std::fs::write(&small_c, vec![b'c'; 60]).unwrap();
    std::fs::write(&oversized, vec![b'x'; 80]).unwrap();
    std::fs::write(&tiny, vec![b't'; 10]).unwrap();

    let mut budget = UploadPreloadBudget::new(64, 130);

    // Oversized single file exceeds per-file cap (80 > 64): falls back to None without
    // consuming the cumulative batch budget.
    assert!(budget.try_preload_file(&oversized).is_none());
    assert_eq!(budget.remaining_bytes(), 130);

    // First two small files fit within both per-file (60 <= 64) and batch (120 <= 130) caps.
    assert_eq!(budget.try_preload_file(&small_a).unwrap(), vec![b'a'; 60]);
    assert_eq!(budget.remaining_bytes(), 70);
    assert_eq!(budget.try_preload_file(&small_b).unwrap(), vec![b'b'; 60]);
    assert_eq!(budget.remaining_bytes(), 10);

    // Third 60-byte file exceeds remaining batch budget (60 > 10): falls back to None.
    assert!(budget.try_preload_file(&small_c).is_none());
    assert_eq!(budget.remaining_bytes(), 10);

    // A tiny file that still fits the remaining 10 bytes succeeds and exhausts the budget.
    assert_eq!(budget.try_preload_file(&tiny).unwrap(), vec![b't'; 10]);
    assert_eq!(budget.remaining_bytes(), 0);

    // Once exhausted, even a 0-byte file falls back to None.
    let empty = tmp.path().join("empty.nfo");
    std::fs::write(&empty, b"").unwrap();
    assert!(budget.try_preload_file(&empty).is_none());
}

#[tokio::test]
async fn test_upload_batch_cancellation_aborts_inflight_tasks_promptly() {
    let entered = Arc::new(tokio::sync::Notify::new());
    let entered_srv = Arc::clone(&entered);
    let hits = Arc::new(AtomicUsize::new(0));
    let hits_srv = Arc::clone(&hits);
    let router = Router::new().route(
        "/upload/drive/v3/files",
        post(move || {
            let entered = Arc::clone(&entered_srv);
            let hits = Arc::clone(&hits_srv);
            async move {
                hits.fetch_add(1, Ordering::SeqCst);
                entered.notify_one();
                tokio::time::sleep(Duration::from_secs(30)).await;
                (StatusCode::OK, r#"{"id":"late"}"#)
            }
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(listener, router).await;
    });
    let base_url = format!("http://{}", addr);

    let tmp = tempfile::TempDir::new().unwrap();
    let db = Database::open(&tmp.path().join("meta_upload_cancel.db")).unwrap();
    let hub = GoogleDriveHub::new_with_base_urls("", 100.0, &base_url, &base_url).unwrap();
    let mut acc = test_google_account("meta-up-cancel");
    acc.read_only_lock = false;
    hub.seed_test_access_token(&acc.id, "tok-up-cancel");

    let mut items = Vec::new();
    for i in 0..4 {
        let src = tmp.path().join(format!("item_{}.nfo", i));
        std::fs::write(&src, b"<nfo>payload</nfo>").unwrap();
        items.push(MetaUploadItem {
            drive_id: "drv_test".into(),
            parent_id: "p1".into(),
            existing_file_id: None,
            file_name: format!("item_{}.nfo", i),
            rel_path: format!("Show/item_{}.nfo", i),
            src,
            preloaded_bytes: None,
        });
    }
    let write_pool = MetaWritePool {
        accounts: Arc::new(vec![acc]),
        pool_key: "pool_up_cancel".into(),
        strategy: PoolScheduleStrategy::Failover,
        cooldown_base_secs: 60,
    };
    let pipeline = MetadataTransferPipeline::new(hub, db);
    let ctrl = Arc::new(JobControl::new());
    let ctrl_c = Arc::clone(&ctrl);
    let entered_c = Arc::clone(&entered);
    tokio::spawn(async move {
        entered_c.notified().await;
        ctrl_c.cancel();
    });

    let started = Instant::now();
    let outcome = pipeline
        .upload_batch(
            items,
            &write_pool,
            MetaUploadOptions {
                concurrency: 2,
                use_resumable: false,
                upsert_node_immediately: false,
                control: Some(ctrl),
            },
        )
        .await;

    assert!(
        outcome.was_cancelled,
        "upload_batch must mark was_cancelled"
    );
    assert!(outcome.uploaded_items.is_empty());
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "upload_batch must abort in-flight uploads promptly (elapsed {:?})",
        started.elapsed()
    );
    assert!(hits.load(Ordering::SeqCst) >= 1);
}

#[test]
fn test_upload_preload_budget_edge_cases_and_default_caps() {
    let default_budget = UploadPreloadBudget::default_caps();
    assert_eq!(
        default_budget.remaining_bytes(),
        crate::metadata_transfer::UPLOAD_PRELOAD_MAX_BATCH_BYTES
    );

    let tmp = tempfile::tempdir().unwrap();
    let subdir = tmp.path().join("nested_dir");
    std::fs::create_dir_all(&subdir).unwrap();
    let missing = tmp.path().join("missing.nfo");
    let empty = tmp.path().join("empty.nfo");
    let exact = tmp.path().join("exact.nfo");
    let over_by_one = tmp.path().join("over.nfo");
    std::fs::write(&empty, b"").unwrap();
    std::fs::write(&exact, vec![b'e'; 16]).unwrap();
    std::fs::write(&over_by_one, vec![b'o'; 17]).unwrap();

    // Zero per-file cap or zero batch cap always returns None.
    let mut zero_file = UploadPreloadBudget::new(0, 100);
    assert!(zero_file.try_preload_file(&empty).is_none());
    let mut zero_batch = UploadPreloadBudget::new(100, 0);
    assert!(zero_batch.try_preload_file(&empty).is_none());

    let mut budget = UploadPreloadBudget::new(16, 32);
    // Missing file and directory return None without reducing budget.
    assert!(budget.try_preload_file(&missing).is_none());
    assert!(budget.try_preload_file(&subdir).is_none());
    assert_eq!(budget.remaining_bytes(), 32);

    // 0-byte file succeeds and consumes 0 bytes.
    assert_eq!(budget.try_preload_file(&empty).unwrap(), Vec::<u8>::new());
    assert_eq!(budget.remaining_bytes(), 32);

    // Exact per-file boundary succeeds; +1 byte fails.
    assert!(budget.try_preload_file(&over_by_one).is_none());
    assert_eq!(budget.remaining_bytes(), 32);
    assert_eq!(budget.try_preload_file(&exact).unwrap(), vec![b'e'; 16]);
    assert_eq!(budget.remaining_bytes(), 16);
}

#[tokio::test]
async fn test_upload_batch_empty_and_precancelled_fast_paths() {
    let tmp = tempfile::TempDir::new().unwrap();
    let db = Database::open(&tmp.path().join("meta_up_empty.db")).unwrap();
    let hub = GoogleDriveHub::new("", 20.0).unwrap();
    let pipeline = MetadataTransferPipeline::new(hub, db);

    let write_pool = MetaWritePool {
        accounts: Arc::new(Vec::new()),
        pool_key: "pool_up_empty".into(),
        strategy: PoolScheduleStrategy::Failover,
        cooldown_base_secs: 60,
    };

    let empty_outcome = pipeline
        .upload_batch(
            Vec::new(),
            &write_pool,
            MetaUploadOptions {
                concurrency: 0,
                use_resumable: false,
                upsert_node_immediately: true,
                control: None,
            },
        )
        .await;
    assert!(!empty_outcome.was_cancelled);
    assert!(empty_outcome.uploaded_items.is_empty());
    assert!(empty_outcome.errors.is_empty());

    let ctrl = Arc::new(JobControl::new());
    ctrl.cancel();
    let precancelled = pipeline
        .upload_batch(
            vec![MetaUploadItem {
                drive_id: "drv_test".into(),
                parent_id: "p1".into(),
                existing_file_id: None,
                file_name: "a.nfo".into(),
                rel_path: "Show/a.nfo".into(),
                src: tmp.path().join("missing.nfo"),
                preloaded_bytes: Some(b"ok".to_vec()),
            }],
            &write_pool,
            MetaUploadOptions {
                concurrency: 0,
                use_resumable: false,
                upsert_node_immediately: false,
                control: Some(ctrl),
            },
        )
        .await;
    assert!(precancelled.was_cancelled);
    assert!(precancelled.uploaded_items.is_empty());
    assert!(precancelled.errors.is_empty());
}

#[tokio::test]
async fn test_upload_batch_non_resumable_preloaded_disk_partial_errors_and_db_upsert() {
    let seq = Arc::new(AtomicUsize::new(0));
    let seq_srv = Arc::clone(&seq);

    let router = Router::new()
        .route(
            "/upload/drive/v3/files",
            post(move |body: axum::body::Bytes| {
                let seq = Arc::clone(&seq_srv);
                async move {
                    let body_str = String::from_utf8_lossy(&body);
                    if body_str.contains("remote_fail.nfo") {
                        return (
                            StatusCode::BAD_REQUEST,
                            r#"{"error":{"message":"invalid upload payload"}}"#.to_string(),
                        );
                    }
                    let n = seq.fetch_add(1, Ordering::SeqCst) + 1;
                    let json = format!(
                        r#"{{"id":"up_node_{n}","name":"file_{n}.nfo","parents":["p1"],"mimeType":"application/xml","size":"12"}}"#
                    );
                    (StatusCode::OK, json)
                }
            }),
        )
        .route(
            "/upload/drive/v3/files/:id",
            axum::routing::patch(|axum::extract::Path(id): axum::extract::Path<String>| async move {
                let json = format!(
                    r#"{{"id":"{id}","name":"existing.nfo","parents":["p1"],"mimeType":"application/xml","size":"15"}}"#
                );
                (StatusCode::OK, json)
            }),
        );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(listener, router).await;
    });
    let base_url = format!("http://{}", addr);

    let tmp = tempfile::TempDir::new().unwrap();
    let db = Database::open(&tmp.path().join("meta_up_ok.db")).unwrap();
    let hub = GoogleDriveHub::new_with_base_urls("", 100.0, &base_url, &base_url).unwrap();
    hub.set_retry_backoff_ms(10);

    let mut acc = test_google_account("meta-up-ok");
    acc.read_only_lock = false;
    hub.seed_test_access_token(&acc.id, "tok-up-ok");

    let disk_src = tmp.path().join("disk.nfo");
    std::fs::write(&disk_src, b"<nfo>from-disk</nfo>").unwrap();
    let update_src = tmp.path().join("existing.nfo");
    std::fs::write(&update_src, b"<nfo>updated</nfo>").unwrap();

    let items = vec![
        MetaUploadItem {
            drive_id: "drv_test".into(),
            parent_id: "p1".into(),
            existing_file_id: None,
            file_name: "preloaded.nfo".into(),
            rel_path: "Show/preloaded.nfo".into(),
            src: tmp.path().join("unused.nfo"),
            preloaded_bytes: Some(b"<nfo>preloaded</nfo>".to_vec()),
        },
        MetaUploadItem {
            drive_id: "drv_test".into(),
            parent_id: "p1".into(),
            existing_file_id: None,
            file_name: "disk.nfo".into(),
            rel_path: "Show/disk.nfo".into(),
            src: disk_src,
            preloaded_bytes: None,
        },
        MetaUploadItem {
            drive_id: "drv_test".into(),
            parent_id: "p1".into(),
            existing_file_id: Some("existing_id_42".into()),
            file_name: "existing.nfo".into(),
            rel_path: "Show/existing.nfo".into(),
            src: update_src,
            preloaded_bytes: None,
        },
        MetaUploadItem {
            drive_id: "drv_test".into(),
            parent_id: "p1".into(),
            existing_file_id: None,
            file_name: "missing_local.nfo".into(),
            rel_path: "Show/missing_local.nfo".into(),
            src: tmp.path().join("does_not_exist.nfo"),
            preloaded_bytes: None,
        },
        MetaUploadItem {
            drive_id: "drv_test".into(),
            parent_id: "p1".into(),
            existing_file_id: None,
            file_name: "remote_fail.nfo".into(),
            rel_path: "Show/remote_fail.nfo".into(),
            src: tmp.path().join("unused_fail.nfo"),
            preloaded_bytes: Some(b"<nfo>bad</nfo>".to_vec()),
        },
    ];

    let write_pool = MetaWritePool {
        accounts: Arc::new(vec![acc]),
        pool_key: "pool_up_ok".into(),
        strategy: PoolScheduleStrategy::Failover,
        cooldown_base_secs: 60,
    };
    let pipeline = MetadataTransferPipeline::new(hub, db.clone());

    let outcome = pipeline
        .upload_batch(
            items,
            &write_pool,
            MetaUploadOptions {
                concurrency: 3,
                use_resumable: false,
                upsert_node_immediately: true,
                control: None,
            },
        )
        .await;

    assert!(!outcome.was_cancelled);
    assert_eq!(outcome.uploaded_items.len(), 3);
    assert_eq!(outcome.errors.len(), 2);

    // Every uploaded node must be persisted in SQLite when upsert_node_immediately is true.
    for (_, node) in &outcome.uploaded_items {
        let stored = db
            .get_node(&node.id)
            .await
            .unwrap()
            .expect("uploaded node should be upserted in SQLite");
        assert_eq!(stored.id, node.id);
    }
    assert!(outcome
        .uploaded_items
        .iter()
        .any(|(rel, node)| rel == "Show/existing.nfo" && node.id == "existing_id_42"));
}

#[tokio::test]
async fn test_upload_batch_resumable_upload_succeeds_without_db_upsert() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let base_url = format!("http://{}", addr);
    let session_url = format!("{}/upload-session/resumable-1", base_url);

    let router = Router::new()
        .route(
            "/upload/drive/v3/files",
            post(move || {
                let loc = session_url.clone();
                async move {
                    (
                        StatusCode::OK,
                        [(axum::http::header::LOCATION, loc)],
                        "",
                    )
                }
            }),
        )
        .route(
            "/upload-session/resumable-1",
            axum::routing::put(|| async {
                (
                    StatusCode::OK,
                    r#"{"id":"resumable_node_1","name":"big.sup","parents":["p1"],"mimeType":"application/octet-stream","size":"32"}"#,
                )
            }),
        );

    tokio::spawn(async move {
        let _ = axum::serve(listener, router).await;
    });

    let tmp = tempfile::TempDir::new().unwrap();
    let db = Database::open(&tmp.path().join("meta_up_resumable.db")).unwrap();
    let hub = GoogleDriveHub::new_with_base_urls("", 100.0, &base_url, &base_url).unwrap();
    let mut acc = test_google_account("meta-up-res");
    acc.read_only_lock = false;
    hub.seed_test_access_token(&acc.id, "tok-up-res");

    let src = tmp.path().join("big.sup");
    std::fs::write(&src, vec![0x42u8; 32]).unwrap();

    let write_pool = MetaWritePool {
        accounts: Arc::new(vec![acc]),
        pool_key: "pool_up_res".into(),
        strategy: PoolScheduleStrategy::Failover,
        cooldown_base_secs: 60,
    };
    let pipeline = MetadataTransferPipeline::new(hub, db.clone());

    let outcome = pipeline
        .upload_batch(
            vec![MetaUploadItem {
                drive_id: "drv_test".into(),
                parent_id: "p1".into(),
                existing_file_id: None,
                file_name: "big.sup".into(),
                rel_path: "Show/big.sup".into(),
                src,
                preloaded_bytes: None,
            }],
            &write_pool,
            MetaUploadOptions {
                concurrency: 1,
                use_resumable: true,
                upsert_node_immediately: false,
                control: None,
            },
        )
        .await;

    assert!(!outcome.was_cancelled);
    assert!(outcome.errors.is_empty(), "{:?}", outcome.errors);
    assert_eq!(outcome.uploaded_items.len(), 1);
    assert_eq!(outcome.uploaded_items[0].0, "Show/big.sup");
    assert_eq!(outcome.uploaded_items[0].1.id, "resumable_node_1");
    assert!(
        db.get_node("resumable_node_1").await.unwrap().is_none(),
        "node must not be upserted when upsert_node_immediately is false"
    );
}

#[test]
fn test_upload_preload_budget_exact_remaining_batch_cap_smaller_than_file_cap() {
    let tmp = tempfile::tempdir().unwrap();
    let f1 = tmp.path().join("f1.nfo");
    let f2_over = tmp.path().join("f2_over.nfo");
    let f2_exact = tmp.path().join("f2_exact.nfo");
    std::fs::write(&f1, vec![b'1'; 20]).unwrap();
    std::fs::write(&f2_over, vec![b'2'; 13]).unwrap();
    std::fs::write(&f2_exact, vec![b'3'; 12]).unwrap();

    // max_file_bytes (64) > remaining_batch_bytes (12 after first file).
    let mut budget = UploadPreloadBudget::new(64, 32);
    assert_eq!(budget.try_preload_file(&f1).unwrap().len(), 20);
    assert_eq!(budget.remaining_bytes(), 12);
    assert!(budget.try_preload_file(&f2_over).is_none());
    assert_eq!(budget.remaining_bytes(), 12);
    assert_eq!(budget.try_preload_file(&f2_exact).unwrap().len(), 12);
    assert_eq!(budget.remaining_bytes(), 0);
}

#[tokio::test]
async fn test_upload_batch_pauses_resumes_and_drop_aborts_inflight() {
    struct NotifyOnDrop(Arc<tokio::sync::Notify>);
    impl Drop for NotifyOnDrop {
        fn drop(&mut self) {
            self.0.notify_one();
        }
    }

    let entered = Arc::new(tokio::sync::Notify::new());
    let entered_srv = Arc::clone(&entered);
    let release = Arc::new(tokio::sync::Notify::new());
    let release_srv = Arc::clone(&release);
    let handler_dropped = Arc::new(tokio::sync::Notify::new());
    let handler_dropped_srv = Arc::clone(&handler_dropped);
    let hits = Arc::new(AtomicUsize::new(0));
    let hits_srv = Arc::clone(&hits);

    let router = Router::new().route(
        "/upload/drive/v3/files",
        post(move || {
            let entered = Arc::clone(&entered_srv);
            let release = Arc::clone(&release_srv);
            let handler_dropped = Arc::clone(&handler_dropped_srv);
            let hits = Arc::clone(&hits_srv);
            async move {
                let n = hits.fetch_add(1, Ordering::SeqCst) + 1;
                if n == 2 {
                    let _on_drop = NotifyOnDrop(handler_dropped);
                    entered.notify_one();
                    release.notified().await;
                }
                let json = format!(
                    r#"{{"id":"up_pr_{n}","name":"f_{n}.nfo","parents":["p1"],"mimeType":"application/xml","size":"4"}}"#
                );
                (StatusCode::OK, json)
            }
        }),
    );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(listener, router).await;
    });
    let base_url = format!("http://{}", addr);

    let tmp = tempfile::TempDir::new().unwrap();
    let db = Database::open(&tmp.path().join("meta_up_pause.db")).unwrap();
    let hub = GoogleDriveHub::new_with_base_urls("", 100.0, &base_url, &base_url).unwrap();
    let mut acc = test_google_account("meta-up-pause");
    acc.read_only_lock = false;
    hub.seed_test_access_token(&acc.id, "tok-up-pause");

    let write_pool = MetaWritePool {
        accounts: Arc::new(vec![acc]),
        pool_key: "pool_up_pause".into(),
        strategy: PoolScheduleStrategy::Failover,
        cooldown_base_secs: 60,
    };
    let pipeline = MetadataTransferPipeline::new(hub, db);

    // Pause before dispatching; verify upload_batch stays parked until resumed.
    let ctrl = Arc::new(JobControl::new());
    ctrl.pause();
    let ctrl_resume = Arc::clone(&ctrl);

    let mut paused_fut = Box::pin(pipeline.upload_batch(
        vec![MetaUploadItem {
            drive_id: "drv_test".into(),
            parent_id: "p1".into(),
            existing_file_id: None,
            file_name: "paused.nfo".into(),
            rel_path: "Show/paused.nfo".into(),
            src: tmp.path().join("unused.nfo"),
            preloaded_bytes: Some(b"data".to_vec()),
        }],
        &write_pool,
        MetaUploadOptions {
            concurrency: 1,
            use_resumable: false,
            upsert_node_immediately: false,
            control: Some(ctrl),
        },
    ));
    assert!(
        tokio::time::timeout(Duration::from_millis(40), &mut paused_fut)
            .await
            .is_err(),
        "upload_batch must remain parked while paused"
    );
    assert_eq!(hits.load(Ordering::SeqCst), 0);

    ctrl_resume.resume();
    let outcome = tokio::time::timeout(Duration::from_secs(2), paused_fut)
        .await
        .expect("upload_batch should complete promptly after resume");
    assert!(!outcome.was_cancelled);
    assert_eq!(outcome.uploaded_items.len(), 1);
    assert!(outcome.errors.is_empty(), "{:?}", outcome.errors);

    // Dropping upload_batch mid-transfer aborts the in-flight request cleanly.
    let mut drop_fut = Box::pin(pipeline.upload_batch(
        vec![MetaUploadItem {
            drive_id: "drv_test".into(),
            parent_id: "p1".into(),
            existing_file_id: None,
            file_name: "drop.nfo".into(),
            rel_path: "Show/drop.nfo".into(),
            src: tmp.path().join("unused2.nfo"),
            preloaded_bytes: Some(b"data".to_vec()),
        }],
        &write_pool,
        MetaUploadOptions {
            concurrency: 1,
            use_resumable: false,
            upsert_node_immediately: false,
            control: None,
        },
    ));
    tokio::select! {
        _ = &mut drop_fut => panic!("drop_fut should wait on blocked handler"),
        _ = entered.notified() => {}
    }
    drop(drop_fut);
    tokio::time::timeout(Duration::from_secs(2), handler_dropped.notified())
        .await
        .expect("dropping upload_batch should disconnect the in-flight server handler");
    release.notify_waiters();
    assert_eq!(hits.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn test_upload_batch_resumable_update_upsert_and_error_paths() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let base_url = format!("http://{}", addr);
    let session_url = format!("{}/upload-session/res-upd", base_url);

    let router = Router::new()
        .route(
            "/upload/drive/v3/files/:id",
            axum::routing::patch(move || {
                let loc = session_url.clone();
                async move {
                    (
                        StatusCode::OK,
                        [(axum::http::header::LOCATION, loc)],
                        "",
                    )
                }
            }),
        )
        .route(
            "/upload/drive/v3/files",
            post(|| async {
                (
                    StatusCode::BAD_REQUEST,
                    r#"{"error":{"message":"bad resumable init"}}"#,
                )
            }),
        )
        .route(
            "/upload-session/res-upd",
            axum::routing::put(|| async {
                (
                    StatusCode::OK,
                    r#"{"id":"res_existing_9","name":"upd.sup","parents":["p1"],"mimeType":"application/octet-stream","size":"16"}"#,
                )
            }),
        );

    tokio::spawn(async move {
        let _ = axum::serve(listener, router).await;
    });

    let tmp = tempfile::TempDir::new().unwrap();
    let db = Database::open(&tmp.path().join("meta_up_res_err.db")).unwrap();
    let hub = GoogleDriveHub::new_with_base_urls("", 100.0, &base_url, &base_url).unwrap();
    hub.set_retry_backoff_ms(10);
    let mut acc = test_google_account("meta-up-res-err");
    acc.read_only_lock = false;
    hub.seed_test_access_token(&acc.id, "tok-up-res-err");

    let ok_src = tmp.path().join("upd.sup");
    let fail_src = tmp.path().join("fail.sup");
    std::fs::write(&ok_src, vec![0x11u8; 16]).unwrap();
    std::fs::write(&fail_src, vec![0x22u8; 16]).unwrap();

    let write_pool = MetaWritePool {
        accounts: Arc::new(vec![acc]),
        pool_key: "pool_up_res_err".into(),
        strategy: PoolScheduleStrategy::Failover,
        cooldown_base_secs: 60,
    };
    let pipeline = MetadataTransferPipeline::new(hub, db.clone());

    let outcome = pipeline
        .upload_batch(
            vec![
                MetaUploadItem {
                    drive_id: "drv_test".into(),
                    parent_id: "p1".into(),
                    existing_file_id: Some("res_existing_9".into()),
                    file_name: "upd.sup".into(),
                    rel_path: "Show/upd.sup".into(),
                    src: ok_src,
                    preloaded_bytes: None,
                },
                MetaUploadItem {
                    drive_id: "drv_test".into(),
                    parent_id: "p1".into(),
                    existing_file_id: None,
                    file_name: "fail.sup".into(),
                    rel_path: "Show/fail.sup".into(),
                    src: fail_src,
                    preloaded_bytes: None,
                },
                MetaUploadItem {
                    drive_id: "drv_test".into(),
                    parent_id: "p1".into(),
                    existing_file_id: None,
                    file_name: "missing.sup".into(),
                    rel_path: "Show/missing.sup".into(),
                    src: tmp.path().join("nonexistent.sup"),
                    preloaded_bytes: None,
                },
            ],
            &write_pool,
            MetaUploadOptions {
                concurrency: 2,
                use_resumable: true,
                upsert_node_immediately: true,
                control: None,
            },
        )
        .await;

    assert!(!outcome.was_cancelled);
    assert_eq!(outcome.uploaded_items.len(), 1);
    assert_eq!(outcome.uploaded_items[0].0, "Show/upd.sup");
    assert_eq!(outcome.uploaded_items[0].1.id, "res_existing_9");
    assert_eq!(outcome.errors.len(), 2);
    assert!(
        db.get_node("res_existing_9").await.unwrap().is_some(),
        "resumable update must upsert node when upsert_node_immediately is true"
    );
}
