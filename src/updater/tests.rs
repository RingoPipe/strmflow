use super::*;
use axum::{routing::get, Json, Router};
use serde_json::json;

#[test]
fn test_semver_comparison() {
    assert_eq!(parse_semver("v0.2.1"), Some((0, 2, 1)));
    assert_eq!(parse_semver("0.2.0"), Some((0, 2, 0)));
    assert_eq!(parse_semver("1.4.2-rc.1"), Some((1, 4, 2)));
    assert!(is_newer_semver("v0.2.1", "0.2.0"));
    assert!(is_newer_semver("v1.0.0", "0.9.9"));
    assert!(!is_newer_semver("v0.2.0", "0.2.0"));
    assert!(!is_newer_semver("v0.1.9", "0.2.0"));
    assert!(!is_newer_semver("dev-abc1234", "0.2.0"));
}

#[test]
fn test_docker_image_tag_parsing_and_drift_detection() {
    assert_eq!(
        split_image_repo_and_tag("ghcr.io/ringopipe/strmflow:latest"),
        ("ghcr.io/ringopipe/strmflow".into(), "latest".into())
    );
    assert_eq!(
        split_image_repo_and_tag("localhost:5000/ringopipe/strmflow:dev"),
        ("localhost:5000/ringopipe/strmflow".into(), "dev".into())
    );
    assert_eq!(
        split_image_repo_and_tag("ringopipe/strmflow:0.2.0@sha256:deadbeef"),
        ("ringopipe/strmflow".into(), "0.2.0".into())
    );

    assert_eq!(
        infer_channel_from_image_tag("ghcr.io/ringopipe/strmflow:latest").as_deref(),
        Some("stable")
    );
    assert_eq!(
        infer_channel_from_image_tag("ghcr.io/ringopipe/strmflow:dev").as_deref(),
        Some("dev")
    );
    assert_eq!(
        infer_channel_from_image_tag("ghcr.io/ringopipe/strmflow:dev-7d82be8").as_deref(),
        Some("dev")
    );

    assert!(
        compose_drift_warning_for_channel("ghcr.io/ringopipe/strmflow:latest", "stable").is_none()
    );
    assert!(compose_drift_warning_for_channel("ghcr.io/ringopipe/strmflow:dev", "dev").is_none());
    assert!(
        compose_drift_warning_for_channel("ghcr.io/ringopipe/strmflow:latest", "dev").is_some()
    );
    assert!(
        compose_drift_warning_for_channel("ghcr.io/ringopipe/strmflow:dev", "stable").is_some()
    );

    assert!(pinned_tag_warning_for_image("ghcr.io/ringopipe/strmflow:0.2.0", "stable").is_some());
    assert!(pinned_tag_warning_for_image("ghcr.io/ringopipe/strmflow:latest", "stable").is_none());
    assert!(pinned_tag_warning_for_image("ghcr.io/ringopipe/strmflow:dev", "dev").is_none());
}

#[test]
fn test_build_recreate_container_payload_preserves_static_ip_and_host_mode() {
    let p_inspect = json!({
        "Id": "abcdef1234567890",
        "Name": "/strmflow",
        "Config": {
            "Hostname": "abcdef123456",
            "Image": "ghcr.io/ringopipe/strmflow:0.2.0",
            "Env": ["TZ=Asia/Shanghai", "PUID=0"],
            "Labels": { "com.docker.compose.project": "strmflow" }
        },
        "HostConfig": {
            "NetworkMode": "service_net",
            "Binds": ["/data/docker/strmflow/data:/app/data", "/var/run/docker.sock:/var/run/docker.sock"],
            "RestartPolicy": { "Name": "unless-stopped" }
        },
        "NetworkSettings": {
            "Networks": {
                "service_net": {
                    "IPAMConfig": { "IPv4Address": "172.28.0.6" },
                    "Aliases": ["strmflow", "abcdef123456"],
                    "IPAddress": "172.28.0.6",
                    "EndpointID": "ep_old"
                }
            }
        }
    });

    let (name, payload) =
        docker::build_recreate_container_payload(&p_inspect, "ghcr.io/ringopipe/strmflow:latest")
            .expect("build P payload");
    assert_eq!(name, "strmflow");
    assert_eq!(
        payload.get("Image").and_then(Value::as_str),
        Some("ghcr.io/ringopipe/strmflow:latest")
    );
    assert!(payload.get("Hostname").is_none());
    assert_eq!(
        payload
            .pointer("/NetworkingConfig/EndpointsConfig/service_net/IPAMConfig/IPv4Address")
            .and_then(Value::as_str),
        Some("172.28.0.6")
    );
    assert_eq!(
        payload
            .pointer("/NetworkingConfig/EndpointsConfig/service_net/Aliases")
            .and_then(Value::as_array)
            .map(|a| a.len()),
        Some(1)
    );

    let sfo_inspect = json!({
        "Id": "1122334455667788",
        "Name": "/strmflow",
        "Config": {
            "Hostname": "sfo-host",
            "Image": "ghcr.io/ringopipe/strmflow:latest"
        },
        "HostConfig": {
            "NetworkMode": "host"
        },
        "NetworkSettings": {
            "Networks": {
                "host": {}
            }
        }
    });
    let (_, sfo_payload) =
        docker::build_recreate_container_payload(&sfo_inspect, "ghcr.io/ringopipe/strmflow:latest")
            .expect("build SFO host payload");
    assert_eq!(
        sfo_payload.get("Hostname").and_then(Value::as_str),
        Some("sfo-host")
    );
    assert!(sfo_payload.get("NetworkingConfig").is_none());
}

#[test]
fn test_http_chunked_response_parser() {
    let raw = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n5\r\nhello\r\n6\r\n world\r\n0\r\n\r\n";
    let (status, body) = docker::parse_http_response(raw).expect("parse chunked");
    assert_eq!(status, 200);
    assert_eq!(body, b"hello world");
}

#[test]
fn test_sha256_sums_verification() {
    let data = b"strmflow-release-binary-bytes";
    let mut hasher = sha2::Sha256::new();
    use sha2::Digest;
    hasher.update(data);
    let hex = format!("{:x}", hasher.finalize());
    let sums = format!("{}  strmflow-v0.2.1-x86_64-unknown-linux-gnu.tar.gz\n", hex);

    binary::verify_sha256_sums(
        &sums,
        "strmflow-v0.2.1-x86_64-unknown-linux-gnu.tar.gz",
        data,
    )
    .expect("valid sha256 should pass");
    assert!(binary::verify_sha256_sums(
        &sums,
        "strmflow-v0.2.1-x86_64-unknown-linux-gnu.tar.gz",
        b"tampered"
    )
    .is_err());
    assert!(binary::verify_sha256_sums(&sums, "missing.tar.gz", data).is_err());
}

#[tokio::test]
async fn test_update_manager_checks_mock_github_stable_and_dev() {
    let app = Router::new()
        .route(
            "/repos/RingoPipe/strmflow/releases/latest",
            get(|| async {
                Json(json!({
                    "tag_name": "v9.9.9",
                    "published_at": "2026-12-14T06:00:00Z",
                    "html_url": "https://github.com/RingoPipe/strmflow/releases/tag/v9.9.9",
                    "body": "## Highlights\n- Auto update support",
                    "assets": [
                        {
                            "name": "strmflow-v9.9.9-linux-amd64.tar.gz",
                            "browser_download_url": "https://example.invalid/linux-amd64.tar.gz"
                        },
                        {
                            "name": "strmflow-v9.9.9-linux-arm64.tar.gz",
                            "browser_download_url": "https://example.invalid/linux-arm64.tar.gz"
                        },
                        {
                            "name": "strmflow-v9.9.9-windows-amd64.zip",
                            "browser_download_url": "https://example.invalid/windows-amd64.zip"
                        },
                        {
                            "name": "strmflow-v9.9.9-macos-arm64.tar.gz",
                            "browser_download_url": "https://example.invalid/macos-arm64.tar.gz"
                        },
                        {
                            "name": "strmflow-v9.9.9-macos-amd64.tar.gz",
                            "browser_download_url": "https://example.invalid/macos-amd64.tar.gz"
                        },
                        {
                            "name": "SHA256SUMS.txt",
                            "browser_download_url": "https://example.invalid/SHA256SUMS.txt"
                        }
                    ]
                }))
            }),
        )
        .route(
            "/repos/RingoPipe/strmflow/commits/dev",
            get(|| async {
                Json(json!({
                    "sha": "9999999abcdef1234567890",
                    "html_url": "https://github.com/RingoPipe/strmflow/commit/9999999",
                    "commit": {
                        "message": "feat(updater): add self update",
                        "committer": { "date": "2026-12-14T06:05:00Z" }
                    }
                }))
            }),
        );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let mgr = UpdateManager::new().with_github_api_base(format!("http://{}", addr));
    let cfg = AppConfig::default();

    let stable = mgr
        .check_for_updates(&cfg, Some("stable"))
        .await
        .expect("stable check");
    let latest_stable = stable.latest.expect("stable latest");
    assert_eq!(latest_stable.latest_version, "v9.9.9");
    assert!(latest_stable.has_update);
    assert!(latest_stable.checksums_url.is_some());

    let dev = mgr
        .check_for_updates(&cfg, Some("dev"))
        .await
        .expect("dev check");
    let latest_dev = dev.latest.expect("dev latest");
    assert_eq!(latest_dev.latest_version, "dev-9999999");
    assert_eq!(latest_dev.latest_commit.as_deref(), Some("9999999"));
    assert!(latest_dev.has_update);

    // Busy jobs must block apply unless forced.
    let err = mgr
        .apply_update(&cfg, Some("stable"), false, false, true, || {})
        .await
        .expect_err("busy jobs should block update");
    assert!(err.to_string().contains("正在运行"));
}

#[tokio::test]
async fn test_apply_update_rejects_concurrent_reentry() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use tokio::sync::Notify;

    let entered = Arc::new(Notify::new());
    let release = Arc::new(Notify::new());
    let requests = Arc::new(AtomicUsize::new(0));

    let entered_srv = entered.clone();
    let release_srv = release.clone();
    let requests_srv = requests.clone();

    let app = Router::new().route(
        "/repos/RingoPipe/strmflow/releases/latest",
        get(move || {
            let entered = entered_srv.clone();
            let release = release_srv.clone();
            let requests = requests_srv.clone();
            async move {
                requests.fetch_add(1, Ordering::SeqCst);
                entered.notify_one();
                release.notified().await;
                Json(json!({
                    "tag_name": "v0.0.1",
                    "html_url": "https://github.com/RingoPipe/strmflow/releases/tag/v0.0.1",
                    "body": "",
                    "assets": []
                }))
            }
        }),
    );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let mgr = Arc::new(UpdateManager::new().with_github_api_base(format!("http://{}", addr)));
    let cfg = AppConfig::default();

    let mgr_first = mgr.clone();
    let cfg_first = cfg.clone();
    let first = tokio::spawn(async move {
        mgr_first
            .apply_update(&cfg_first, Some("stable"), false, false, false, || {})
            .await
    });

    entered.notified().await;
    assert!(mgr.is_applying());

    let err = mgr
        .apply_update(&cfg, Some("stable"), false, false, false, || {})
        .await
        .expect_err("concurrent apply_update must be rejected");
    assert!(err.to_string().contains("已有更新任务正在执行中"));
    assert_eq!(requests.load(Ordering::SeqCst), 1);

    release.notify_one();
    let _ = first.await.expect("first task should not panic");
    assert!(!mgr.is_applying());
}

#[tokio::test]
async fn test_apply_update_releases_lock_when_future_is_dropped() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use tokio::sync::Notify;

    let entered = Arc::new(Notify::new());
    let requests = Arc::new(AtomicUsize::new(0));

    let entered_srv = entered.clone();
    let requests_srv = requests.clone();

    let app = Router::new().route(
        "/repos/RingoPipe/strmflow/releases/latest",
        get(move || {
            let entered = entered_srv.clone();
            let requests = requests_srv.clone();
            async move {
                let call_idx = requests.fetch_add(1, Ordering::SeqCst);
                if call_idx == 0 {
                    entered.notify_one();
                    std::future::pending::<()>().await;
                }
                Json(json!({
                    "tag_name": "v0.0.1",
                    "html_url": "https://github.com/RingoPipe/strmflow/releases/tag/v0.0.1",
                    "body": "",
                    "assets": []
                }))
            }
        }),
    );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let mgr = Arc::new(UpdateManager::new().with_github_api_base(format!("http://{}", addr)));
    let cfg = AppConfig::default();

    let mgr_task = mgr.clone();
    let cfg_task = cfg.clone();
    let handle = tokio::spawn(async move {
        let _ = mgr_task
            .apply_update(&cfg_task, Some("stable"), false, false, false, || {})
            .await;
    });

    entered.notified().await;
    assert!(mgr.is_applying());

    handle.abort();
    let join_err = handle
        .await
        .expect_err("aborted task should return cancellation error");
    assert!(join_err.is_cancelled());

    assert!(!mgr.is_applying());

    // Subsequent call must acquire the lock and reach the upstream endpoint.
    let retry_res = mgr
        .apply_update(&cfg, Some("stable"), false, false, false, || {})
        .await;
    if let Err(ref err) = retry_res {
        assert!(!err.to_string().contains("已有更新任务正在执行中"));
    }
    assert_eq!(requests.load(Ordering::SeqCst), 2);
    assert!(!mgr.is_applying());
}

#[test]
fn test_apply_guard_releases_lock_on_panic() {
    let mgr = UpdateManager::new();
    let panicked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _guard = mgr.try_acquire_apply_guard().expect("acquire apply guard");
        assert!(mgr.is_applying());
        panic!("simulated panic inside apply_update");
    }));

    assert!(panicked.is_err());
    assert!(!mgr.is_applying());
    assert!(mgr.try_acquire_apply_guard().is_some());
}

#[tokio::test]
async fn test_apply_update_recovers_after_restart_lease_expires() {
    use std::sync::atomic::{AtomicUsize, Ordering};

    let requests = Arc::new(AtomicUsize::new(0));
    let requests_srv = requests.clone();

    let app = Router::new().route(
        "/repos/RingoPipe/strmflow/releases/latest",
        get(move || {
            let requests = requests_srv.clone();
            async move {
                requests.fetch_add(1, Ordering::SeqCst);
                Json(json!({
                    "tag_name": "v0.0.1",
                    "html_url": "https://github.com/RingoPipe/strmflow/releases/tag/v0.0.1",
                    "body": "",
                    "assets": []
                }))
            }
        }),
    );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let lease = Duration::from_millis(50);
    let mgr = UpdateManager::new()
        .with_github_api_base(format!("http://{}", addr))
        .with_restart_lease(lease);
    let cfg = AppConfig::default();

    let guard = mgr.try_acquire_apply_guard().expect("acquire apply guard");
    let restart_res = mgr
        .finish_apply(
            guard,
            Ok(UpdateApplyResult {
                started: true,
                will_restart: true,
                capability: UpdateCapability::WatchtowerApi,
                target_version: "v9.9.9".to_string(),
                message: "triggered watchtower".to_string(),
            }),
        )
        .expect("finish_apply with will_restart");
    assert!(restart_res.will_restart);
    assert!(mgr.is_applying());

    // Active restart lease must still reject concurrent retries.
    let err = mgr
        .apply_update(&cfg, Some("stable"), false, false, false, || {})
        .await
        .expect_err("active restart lease should block retry");
    assert!(err.to_string().contains("已有更新任务正在执行中"));
    assert_eq!(requests.load(Ordering::SeqCst), 0);

    tokio::time::sleep(Duration::from_millis(80)).await;
    assert!(!mgr.is_applying());

    // Re-enter RestartPending and verify apply_update atomically expires a stale lease
    // without requiring a prior is_applying call.
    let guard = mgr
        .try_acquire_apply_guard()
        .expect("re-acquire apply guard");
    mgr.finish_apply(
        guard,
        Ok(UpdateApplyResult {
            started: true,
            will_restart: true,
            capability: UpdateCapability::DockerSocket,
            target_version: "v9.9.9".to_string(),
            message: "recreating container".to_string(),
        }),
    )
    .expect("finish_apply second restart");

    tokio::time::sleep(Duration::from_millis(80)).await;

    let retry_res = mgr
        .apply_update(&cfg, Some("stable"), false, false, false, || {})
        .await;
    if let Err(ref err) = retry_res {
        assert!(!err.to_string().contains("已有更新任务正在执行中"));
    }
    assert_eq!(requests.load(Ordering::SeqCst), 1);
    assert!(!mgr.is_applying());
}
