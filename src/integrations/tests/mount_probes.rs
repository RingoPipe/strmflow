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
    let concurrent_ticks = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let ticks_bg = concurrent_ticks.clone();
    let ticker = tokio::spawn(async move {
        for _ in 0..5 {
            tokio::time::sleep(Duration::from_millis(10)).await;
            ticks_bg.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        }
    });

    let started = std::time::Instant::now();
    let timeout_err = dispatcher
        .probe_local_with_timeout("/mnt/stalled_fuse/.sign", Duration::from_millis(80), || {
            std::thread::sleep(Duration::from_millis(300));
            true
        })
        .await
        .unwrap_err();
    let elapsed = started.elapsed();
    ticker.await.unwrap();

    assert!(timeout_err.to_string().contains("超时"));
    assert!(elapsed < Duration::from_millis(250));
    assert!(concurrent_ticks.load(std::sync::atomic::Ordering::Relaxed) >= 3);
}

#[tokio::test]
async fn test_probe_local_with_timeout_deduplicates_in_flight_per_sign_file() {
    use std::sync::atomic::{AtomicUsize, Ordering};

    let dispatcher = IntegrationDispatcher::new().unwrap();
    let sign_file = "/mnt/fuse_dedupe/.sign";
    let calls = Arc::new(AtomicUsize::new(0));
    let (release_tx, release_rx) = std::sync::mpsc::channel::<()>();
    let release_rx = Arc::new(std::sync::Mutex::new(release_rx));

    let c1 = Arc::clone(&calls);
    let r1 = Arc::clone(&release_rx);
    let d1 = dispatcher.clone();
    let first = tokio::spawn(async move {
        d1.probe_local_with_timeout(sign_file, Duration::from_millis(60), move || {
            c1.fetch_add(1, Ordering::SeqCst);
            let _ = r1.lock().unwrap().recv_timeout(Duration::from_secs(2));
            true
        })
        .await
    });

    // Give the first probe a moment to register in-flight
    tokio::time::sleep(Duration::from_millis(15)).await;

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
    let third = tokio::spawn(async move {
        d3.probe_local_with_timeout(sign_file, Duration::from_secs(2), move || {
            c3.fetch_add(1, Ordering::SeqCst);
            false
        })
        .await
    });
    tokio::time::sleep(Duration::from_millis(15)).await;
    assert_eq!(calls.load(Ordering::SeqCst), 1);

    // Unblock the single in-flight probe; the waiting third caller should receive its result
    let _ = release_tx.send(());
    let third_res = third.await.unwrap().unwrap();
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
