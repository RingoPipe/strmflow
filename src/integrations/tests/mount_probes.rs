use super::super::*;
use std::sync::Arc;
use std::time::Duration;

#[tokio::test]
async fn test_check_mount_rule_local_sign_file_exists_missing_and_timeout() {
    let dispatcher = IntegrationDispatcher::new().unwrap();
    let tmp = tempfile::tempdir().unwrap();
    let sign_path = tmp.path().join(".mount_ok");
    std::fs::write(&sign_path, b"ok").unwrap();

    let ok_rule = CloudStatusRule {
        id: "r1".into(),
        name: "LocalMount".into(),
        enabled: true,
        sign_file: sign_path.to_string_lossy().to_string(),
        sign_file_url: String::new(),
    };
    let ok_msg = dispatcher.check_mount_rule(&ok_rule).await.unwrap();
    assert!(ok_msg.contains("本地标志文件正常"));

    let missing_rule = CloudStatusRule {
        id: "r2".into(),
        name: "MissingMount".into(),
        enabled: true,
        sign_file: tmp
            .path()
            .join("does_not_exist")
            .to_string_lossy()
            .to_string(),
        sign_file_url: String::new(),
    };
    let missing_err = dispatcher
        .check_mount_rule(&missing_rule)
        .await
        .unwrap_err();
    assert!(missing_err.to_string().contains("不存在"));

    // Verify a stalled blocking probe times out cleanly without blocking concurrent Tokio tasks
    let probe_entered = Arc::new(tokio::sync::Notify::new());
    let probe_entered_bg = Arc::clone(&probe_entered);
    let (release_tx, release_rx) = std::sync::mpsc::channel::<()>();
    let concurrent_ticks = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let ticks_bg = Arc::clone(&concurrent_ticks);
    let ticker = tokio::spawn(async move {
        probe_entered_bg.notified().await;
        for _ in 0..5 {
            tokio::task::yield_now().await;
            ticks_bg.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        }
    });

    let probe_entered_closure = Arc::clone(&probe_entered);
    let started = std::time::Instant::now();
    let timeout_err = dispatcher
        .probe_local_with_timeout(
            "/mnt/stalled_fuse/.sign",
            Duration::from_millis(80),
            move || {
                probe_entered_closure.notify_one();
                let _ = release_rx.recv_timeout(Duration::from_secs(5));
                true
            },
        )
        .await
        .unwrap_err();
    let elapsed = started.elapsed();

    // Concurrent Tokio task must complete even while the stalled blocking probe is still parked
    tokio::time::timeout(Duration::from_secs(2), ticker)
        .await
        .expect("concurrent Tokio task must not be blocked by stalled probe")
        .unwrap();
    let _ = release_tx.send(());

    assert!(timeout_err.to_string().contains("超时"));
    assert!(
        elapsed < Duration::from_secs(2),
        "stalled probe should time out promptly without waiting for blocking thread, took {:?}",
        elapsed
    );
    assert_eq!(
        concurrent_ticks.load(std::sync::atomic::Ordering::SeqCst),
        5
    );
}

#[tokio::test]
async fn test_probe_local_with_timeout_deduplicates_in_flight_per_sign_file() {
    use std::sync::atomic::{AtomicUsize, Ordering};

    let dispatcher = IntegrationDispatcher::new().unwrap();
    let sign_file = "/mnt/fuse_dedupe/.sign";
    let calls = Arc::new(AtomicUsize::new(0));
    let first_entered = Arc::new(tokio::sync::Notify::new());
    let (release_tx, release_rx) = std::sync::mpsc::channel::<()>();
    let release_rx = Arc::new(std::sync::Mutex::new(release_rx));

    let c1 = Arc::clone(&calls);
    let r1 = Arc::clone(&release_rx);
    let e1 = Arc::clone(&first_entered);
    let d1 = dispatcher.clone();
    let first = tokio::spawn(async move {
        d1.probe_local_with_timeout(sign_file, Duration::from_millis(60), move || {
            c1.fetch_add(1, Ordering::SeqCst);
            e1.notify_one();
            let _ = r1.lock().unwrap().recv_timeout(Duration::from_secs(5));
            true
        })
        .await
    });

    // Deterministically wait until the first probe has registered in-flight and started executing
    tokio::time::timeout(Duration::from_secs(2), first_entered.notified())
        .await
        .expect("first probe should enter blocking execution");

    // Second probe while first is still in flight must coalesce (no extra spawn_blocking)
    let c2 = Arc::clone(&calls);
    let second_err = dispatcher
        .probe_local_with_timeout(sign_file, Duration::from_millis(60), move || {
            c2.fetch_add(1, Ordering::SeqCst);
            true
        })
        .await
        .unwrap_err();
    assert!(second_err.to_string().contains("超时"));

    let first_err = first.await.unwrap().unwrap_err();
    assert!(first_err.to_string().contains("超时"));
    assert_eq!(calls.load(Ordering::SeqCst), 1);

    // Even after both timed out, a third probe while the blocking call is still stuck must still coalesce
    let c3 = Arc::clone(&calls);
    let d3 = dispatcher.clone();
    let third = d3.probe_local_with_timeout(sign_file, Duration::from_secs(2), move || {
        c3.fetch_add(1, Ordering::SeqCst);
        false
    });
    tokio::pin!(third);

    // Poll `third` once so it synchronously attaches to the existing in-flight watch receiver
    tokio::select! {
        biased;
        res = &mut third => panic!("third probe should wait on in-flight probe, got {:?}", res),
        _ = tokio::task::yield_now() => {}
    }
    assert_eq!(calls.load(Ordering::SeqCst), 1);

    // Unblock the single in-flight probe; the waiting third caller should receive its result
    let _ = release_tx.send(());
    let third_res = third.await.unwrap();
    assert!(third_res.contains("本地标志文件正常"));
    assert_eq!(calls.load(Ordering::SeqCst), 1);

    // Once finished, a new probe for the same sign_file executes freshly
    let c4 = Arc::clone(&calls);
    let fourth_res = dispatcher
        .probe_local_with_timeout(sign_file, Duration::from_secs(1), move || {
            c4.fetch_add(1, Ordering::SeqCst);
            true
        })
        .await
        .unwrap();
    assert!(fourth_res.contains("本地标志文件正常"));
    assert_eq!(calls.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn test_check_mount_rule_empty_config_local_false_and_http_probe_paths() {
    use axum::{http::StatusCode, routing::get, Router};

    let app = Router::new()
        .route("/ok", get(|| async { (StatusCode::OK, "alive") }))
        .route("/not-found", get(|| async { StatusCode::NOT_FOUND }))
        .route("/err", get(|| async { StatusCode::INTERNAL_SERVER_ERROR }));

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let _server = super::AbortOnDrop(tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    }));

    let dispatcher = IntegrationDispatcher::new().unwrap();

    // Rule with both sign_file and sign_file_url empty fails cleanly
    let empty_rule = CloudStatusRule {
        id: "r-empty".into(),
        name: "EmptyRule".into(),
        enabled: true,
        sign_file: "   ".into(),
        sign_file_url: "   ".into(),
    };
    assert!(dispatcher.check_mount_rule(&empty_rule).await.is_err());

    // Local probe returning false reports missing sign file
    let local_false_err = dispatcher
        .probe_local_with_timeout("/mnt/missing/.sign", Duration::from_secs(2), || false)
        .await
        .unwrap_err();
    assert!(local_false_err.to_string().contains("不存在"));

    // HTTP probe 200 OK succeeds
    let http_ok_rule = CloudStatusRule {
        id: "r-http-ok".into(),
        name: "HttpOk".into(),
        enabled: true,
        sign_file: String::new(),
        sign_file_url: format!("http://{}/ok", addr),
    };
    assert!(dispatcher.check_mount_rule(&http_ok_rule).await.is_ok());

    // HTTP probe 404 and 500 fail
    for path in ["/not-found", "/err"] {
        let fail_rule = CloudStatusRule {
            id: "r-http-fail".into(),
            name: "HttpFail".into(),
            enabled: true,
            sign_file: String::new(),
            sign_file_url: format!("http://{}{}", addr, path),
        };
        assert!(
            dispatcher.check_mount_rule(&fail_rule).await.is_err(),
            "expected HTTP probe {} to fail",
            path
        );
    }

    // Cloud metadata endpoint is blocked by outbound SSRF policy
    let ssrf_rule = CloudStatusRule {
        id: "r-ssrf".into(),
        name: "SsrfProbe".into(),
        enabled: true,
        sign_file: String::new(),
        sign_file_url: "http://169.254.169.254/latest/meta-data/".into(),
    };
    let ssrf_err = dispatcher
        .check_mount_rule(&ssrf_rule)
        .await
        .expect_err("metadata URL must be blocked by outbound policy");
    assert!(
        ssrf_err.to_string().contains("出站") || ssrf_err.to_string().contains("拦截"),
        "unexpected SSRF error: {}",
        ssrf_err
    );
}
