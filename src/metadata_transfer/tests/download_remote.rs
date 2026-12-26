use super::{sample_node, test_google_account};
use crate::db::Database;
use crate::gdrive::{GoogleDriveHub, PoolErrorKind};
use crate::metadata_transfer::{
    MetaDownloadItem, MetaDownloadOptions, MetaReadPool, MetadataTransferPipeline,
};
use crate::models::PoolScheduleStrategy;
use axum::http::{HeaderMap, StatusCode};
use axum::response::IntoResponse;
use axum::routing::get;
use parking_lot::Mutex;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

#[tokio::test]
async fn test_download_batch_stream_to_path_fail_fast_failover_and_rate_limit_backoff() {
    let a1_hits = Arc::new(AtomicUsize::new(0));
    let a2_hits = Arc::new(AtomicUsize::new(0));
    let throttle_all = Arc::new(AtomicBool::new(false));

    let a1_srv = a1_hits.clone();
    let a2_srv = a2_hits.clone();
    let throttle_srv = throttle_all.clone();

    let router = axum::Router::new().route(
        "/drive/v3/files/:id",
        get(move |headers: HeaderMap| {
            let h1 = a1_srv.clone();
            let h2 = a2_srv.clone();
            let all_429 = throttle_srv.clone();
            async move {
                let auth = headers
                    .get(axum::http::header::AUTHORIZATION)
                    .and_then(|v| v.to_str().ok())
                    .unwrap_or("");
                if auth == "Bearer tok-meta-1" {
                    h1.fetch_add(1, Ordering::SeqCst);
                    return (
                        StatusCode::TOO_MANY_REQUESTS,
                        r#"{"error":{"message":"rateLimitExceeded"}}"#,
                    )
                        .into_response();
                }
                h2.fetch_add(1, Ordering::SeqCst);
                if all_429.load(Ordering::SeqCst) {
                    return (
                        StatusCode::TOO_MANY_REQUESTS,
                        r#"{"error":{"message":"rateLimitExceeded"}}"#,
                    )
                        .into_response();
                }
                (StatusCode::OK, b"<nfo>streamed</nfo>".to_vec()).into_response()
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
    let db = Database::open(&tmp.path().join("meta_stream_pool.db")).unwrap();
    let hub = GoogleDriveHub::new_with_base_urls("", 200.0, &base_url, &base_url).unwrap();
    // Large inner backoff ensures any accidental inner sleep fails timing checks.
    hub.set_retry_backoff_ms(5_000);
    hub.pool()
        .set_max_pool_cooldown_wait(Duration::from_millis(50));

    let a1 = test_google_account("meta-a1");
    let a2 = test_google_account("meta-a2");
    hub.auth().seed_access_token(&a1.id, "tok-meta-1");
    hub.auth().seed_access_token(&a2.id, "tok-meta-2");
    let read_pool = MetaReadPool {
        accounts: Arc::new(vec![a1.clone(), a2.clone()]),
        pool_key: "pool_meta_stream".into(),
        strategy: PoolScheduleStrategy::Failover,
        cooldown_base_secs: 60,
    };
    let pipeline = MetadataTransferPipeline::new(hub.clone(), db);

    // Single throttled account fails over immediately to healthy account with stream_to_path.
    let dst_ok = tmp.path().join("ok_batch");
    let ok_items: Vec<MetaDownloadItem> = (0..4)
        .map(|i| {
            let rel_path = format!("Show/ep_{}.nfo", i);
            let dst = dst_ok.join(&rel_path);
            MetaDownloadItem {
                node: sample_node(&format!("f_ok_{}", i), &format!("ep_{}.nfo", i)),
                full_cp: format!("/Drive/{}", rel_path),
                rel_path,
                dst: dst.clone(),
                dst_display: dst.to_string_lossy().to_string(),
                local_mount_root: String::new(),
                use_local_mount: false,
                is_overwrite: false,
            }
        })
        .collect();

    let started_ok = Instant::now();
    let ok_outcome = pipeline
        .download_batch(
            ok_items,
            &read_pool,
            MetaDownloadOptions {
                drive_id: "drv_test".into(),
                concurrency: 4,
                control: None,
                stream_to_path: true,
                local_mount_resolver: None,
                on_rate_limit_backoff: None,
                on_progress: None,
            },
        )
        .await;
    let elapsed_ok = started_ok.elapsed();

    assert!(!ok_outcome.was_cancelled);
    assert_eq!(ok_outcome.downloaded, 4);
    assert!(ok_outcome.errors.is_empty(), "{:?}", ok_outcome.errors);
    assert!(
        elapsed_ok < Duration::from_secs(2),
        "fail-fast failover batch must not sleep for inner backoff (took {:?})",
        elapsed_ok
    );
    let snap_a1 = hub
        .pool()
        .get_account_health_snapshots(&read_pool.accounts)
        .into_iter()
        .find(|s| s.account_id == a1.id)
        .unwrap();
    assert_eq!(snap_a1.status, "cooling");

    // When all pooled accounts return 429, batch fails fast and triggers on_rate_limit_backoff.
    hub.reset_accounts_health(&[a1.id.clone(), a2.id.clone()]);
    hub.auth().seed_access_token(&a1.id, "tok-meta-1");
    hub.auth().seed_access_token(&a2.id, "tok-meta-2");
    throttle_all.store(true, Ordering::SeqCst);
    let backoff_events: Arc<Mutex<Vec<(usize, usize)>>> = Arc::new(Mutex::new(Vec::new()));
    let backoff_cb = Arc::clone(&backoff_events);

    let dst_rl = tmp.path().join("rl_batch");
    let rl_items: Vec<MetaDownloadItem> = (0..4)
        .map(|i| {
            let rel_path = format!("Show/rl_{}.nfo", i);
            let dst = dst_rl.join(&rel_path);
            MetaDownloadItem {
                node: sample_node(&format!("f_rl_{}", i), &format!("rl_{}.nfo", i)),
                full_cp: format!("/Drive/{}", rel_path),
                rel_path,
                dst: dst.clone(),
                dst_display: dst.to_string_lossy().to_string(),
                local_mount_root: String::new(),
                use_local_mount: false,
                is_overwrite: false,
            }
        })
        .collect();

    let started_rl = Instant::now();
    let rl_outcome = pipeline
        .download_batch(
            rl_items,
            &read_pool,
            MetaDownloadOptions {
                drive_id: "drv_test".into(),
                concurrency: 4,
                control: None,
                stream_to_path: true,
                local_mount_resolver: None,
                on_rate_limit_backoff: Some(Arc::new(move |prev, next| {
                    backoff_cb.lock().push((prev, next));
                })),
                on_progress: None,
            },
        )
        .await;
    let elapsed_rl = started_rl.elapsed();

    assert!(!rl_outcome.was_cancelled);
    assert_eq!(rl_outcome.downloaded, 0);
    assert_eq!(rl_outcome.errors.len(), 4);
    assert!(
        elapsed_rl < Duration::from_secs(2),
        "all-429 stream_to_path batch must fail fast without inner sleep (took {:?})",
        elapsed_rl
    );
    for (_, err_msg) in &rl_outcome.errors {
        assert_eq!(
            crate::gdrive::classify_error(err_msg),
            PoolErrorKind::RateLimited,
            "unexpected error classification: {}",
            err_msg
        );
    }
    assert_eq!(
        *backoff_events.lock(),
        vec![(4, 2)],
        "on_rate_limit_backoff must fire promptly when all pooled accounts are rate-limited"
    );
}

#[tokio::test]
async fn test_download_batch_in_memory_bytes_and_non_429_errors_skip_backoff() {
    let router = axum::Router::new().route(
        "/drive/v3/files/:id",
        get(
            |axum::extract::Path(id): axum::extract::Path<String>| async move {
                match id.as_str() {
                    "f_ok_bytes" => {
                        (StatusCode::OK, b"<nfo>in-memory</nfo>".to_vec()).into_response()
                    }
                    "f_not_found" => (
                        StatusCode::NOT_FOUND,
                        r#"{"error":{"message":"File not found"}}"#,
                    )
                        .into_response(),
                    _ => (
                        StatusCode::BAD_REQUEST,
                        r#"{"error":{"message":"Invalid request"}}"#,
                    )
                        .into_response(),
                }
            },
        ),
    );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(listener, router).await;
    });
    let base_url = format!("http://{}", addr);

    let tmp = tempfile::TempDir::new().unwrap();
    let db = Database::open(&tmp.path().join("meta_mem_bytes.db")).unwrap();
    let hub = GoogleDriveHub::new_with_base_urls("", 200.0, &base_url, &base_url).unwrap();
    hub.set_retry_backoff_ms(10);

    let acc = test_google_account("meta-mem-a1");
    hub.auth().seed_access_token(&acc.id, "tok-meta-mem");
    let read_pool = MetaReadPool {
        accounts: Arc::new(vec![acc]),
        pool_key: "pool_meta_mem".into(),
        strategy: PoolScheduleStrategy::Failover,
        cooldown_base_secs: 60,
    };
    let pipeline = MetadataTransferPipeline::new(hub, db);

    let dst_ok = tmp.path().join("mem_out/ok.nfo");
    let dst_404 = tmp.path().join("mem_out/missing.nfo");
    let dst_400 = tmp.path().join("mem_out/bad.nfo");
    let items = vec![
        MetaDownloadItem {
            node: sample_node("f_ok_bytes", "ok.nfo"),
            full_cp: "/Drive/ok.nfo".into(),
            rel_path: "ok.nfo".into(),
            dst: dst_ok.clone(),
            dst_display: dst_ok.to_string_lossy().into_owned(),
            local_mount_root: String::new(),
            use_local_mount: false,
            is_overwrite: false,
        },
        MetaDownloadItem {
            node: sample_node("f_not_found", "missing.nfo"),
            full_cp: "/Drive/missing.nfo".into(),
            rel_path: "missing.nfo".into(),
            dst: dst_404.clone(),
            dst_display: dst_404.to_string_lossy().into_owned(),
            local_mount_root: String::new(),
            use_local_mount: false,
            is_overwrite: false,
        },
        MetaDownloadItem {
            node: sample_node("f_bad_req", "bad.nfo"),
            full_cp: "/Drive/bad.nfo".into(),
            rel_path: "bad.nfo".into(),
            dst: dst_400.clone(),
            dst_display: dst_400.to_string_lossy().into_owned(),
            local_mount_root: String::new(),
            use_local_mount: false,
            is_overwrite: false,
        },
    ];

    let backoff_events: Arc<Mutex<Vec<(usize, usize)>>> = Arc::new(Mutex::new(Vec::new()));
    let backoff_cb = Arc::clone(&backoff_events);
    let outcome = pipeline
        .download_batch(
            items,
            &read_pool,
            MetaDownloadOptions {
                drive_id: "drv_test".into(),
                concurrency: 3,
                control: None,
                stream_to_path: false,
                local_mount_resolver: None,
                on_rate_limit_backoff: Some(Arc::new(move |prev, next| {
                    backoff_cb.lock().push((prev, next));
                })),
                on_progress: None,
            },
        )
        .await;

    assert!(!outcome.was_cancelled);
    assert_eq!(outcome.downloaded, 1);
    assert_eq!(outcome.errors.len(), 2);
    assert!(
        backoff_events.lock().is_empty(),
        "non-429 errors must not trigger rate-limit backoff"
    );
    assert_eq!(
        std::fs::read_to_string(&dst_ok).unwrap(),
        "<nfo>in-memory</nfo>"
    );
    assert!(!dst_404.exists());
    assert!(!dst_400.exists());
}

#[tokio::test]
async fn test_download_batch_remote_cancellation_in_flight_both_modes() {
    for stream_to_path in [false, true] {
        let entered = Arc::new(tokio::sync::Notify::new());
        let entered_srv = Arc::clone(&entered);
        let release = Arc::new(tokio::sync::Notify::new());
        let release_srv = Arc::clone(&release);

        let router = axum::Router::new().route(
            "/drive/v3/files/:id",
            get(move || {
                let entered = Arc::clone(&entered_srv);
                let release = Arc::clone(&release_srv);
                async move {
                    entered.notify_one();
                    release.notified().await;
                    (StatusCode::OK, b"<nfo>late</nfo>".to_vec()).into_response()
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
        let db = Database::open(&tmp.path().join("meta_remote_cancel.db")).unwrap();
        let hub = GoogleDriveHub::new_with_base_urls("", 200.0, &base_url, &base_url).unwrap();
        let acc = test_google_account("meta-cancel-remote");
        hub.auth().seed_access_token(&acc.id, "tok-cancel-remote");

        let read_pool = MetaReadPool {
            accounts: Arc::new(vec![acc]),
            pool_key: "pool_remote_cancel".into(),
            strategy: PoolScheduleStrategy::Failover,
            cooldown_base_secs: 60,
        };
        let pipeline = MetadataTransferPipeline::new(hub, db);

        let dst = tmp.path().join("out/cancel.nfo");
        let item = MetaDownloadItem {
            node: sample_node("f_hang", "cancel.nfo"),
            full_cp: "/Drive/cancel.nfo".into(),
            rel_path: "cancel.nfo".into(),
            dst: dst.clone(),
            dst_display: dst.to_string_lossy().into_owned(),
            local_mount_root: String::new(),
            use_local_mount: false,
            is_overwrite: false,
        };

        let ctrl = Arc::new(crate::job_control::JobControl::new());
        let ctrl_c = Arc::clone(&ctrl);
        let entered_c = Arc::clone(&entered);
        tokio::spawn(async move {
            entered_c.notified().await;
            ctrl_c.cancel();
        });

        let outcome = tokio::time::timeout(
            Duration::from_secs(3),
            pipeline.download_batch(
                vec![item],
                &read_pool,
                MetaDownloadOptions {
                    drive_id: "drv_test".into(),
                    concurrency: 1,
                    control: Some(ctrl),
                    stream_to_path,
                    local_mount_resolver: None,
                    on_rate_limit_backoff: None,
                    on_progress: None,
                },
            ),
        )
        .await
        .expect("remote download_batch must cancel promptly");

        release.notify_waiters();
        assert!(
            outcome.was_cancelled,
            "stream_to_path={stream_to_path} must report was_cancelled"
        );
        assert_eq!(outcome.downloaded, 0);
        assert!(
            outcome.errors.is_empty(),
            "cancelled remote download should not record spurious errors: {:?}",
            outcome.errors
        );
        assert!(!dst.exists());
    }
}

#[tokio::test]
async fn test_download_batch_in_memory_write_failure_records_error() {
    let router = axum::Router::new().route(
        "/drive/v3/files/:id",
        get(|| async { (StatusCode::OK, b"<nfo>payload</nfo>".to_vec()).into_response() }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(listener, router).await;
    });
    let base_url = format!("http://{}", addr);

    let tmp = tempfile::TempDir::new().unwrap();
    let db = Database::open(&tmp.path().join("meta_write_err.db")).unwrap();
    let hub = GoogleDriveHub::new_with_base_urls("", 200.0, &base_url, &base_url).unwrap();
    let acc = test_google_account("meta-write-err");
    hub.auth().seed_access_token(&acc.id, "tok-write-err");

    let read_pool = MetaReadPool {
        accounts: Arc::new(vec![acc]),
        pool_key: "pool_write_err".into(),
        strategy: PoolScheduleStrategy::Failover,
        cooldown_base_secs: 60,
    };
    let pipeline = MetadataTransferPipeline::new(hub, db);

    // Place a directory at the destination file path so atomic_write_file fails.
    let dst_dir = tmp.path().join("dst_is_dir.nfo");
    std::fs::create_dir_all(&dst_dir).unwrap();
    let item = MetaDownloadItem {
        node: sample_node("f_dir_dst", "dst_is_dir.nfo"),
        full_cp: "/Drive/dst_is_dir.nfo".into(),
        rel_path: "dst_is_dir.nfo".into(),
        dst: dst_dir.clone(),
        dst_display: dst_dir.to_string_lossy().into_owned(),
        local_mount_root: String::new(),
        use_local_mount: false,
        is_overwrite: false,
    };

    let outcome = pipeline
        .download_batch(
            vec![item],
            &read_pool,
            MetaDownloadOptions {
                drive_id: "drv_test".into(),
                concurrency: 1,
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
    assert!(outcome.succeeded_items.is_empty());
    assert!(outcome.events[0].is_none());
    assert_eq!(outcome.errors.len(), 1);
    assert_eq!(outcome.errors[0].0, "dst_is_dir.nfo");
}
