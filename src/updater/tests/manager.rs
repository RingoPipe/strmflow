use super::super::*;
use super::fixtures::{sample_docker_runtime, spawn_mock_github_api};
use axum::{routing::get, Json, Router};
use serde_json::json;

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
    if let Some((suffixes, _)) = binary::current_release_asset_spec() {
        let preferred = suffixes[0];
        let expected_name = format!("strmflow-v9.9.9{}", preferred);
        let expected_url = format!(
            "https://example.invalid/{}",
            preferred.trim_start_matches('-')
        );
        assert_eq!(
            latest_stable.binary_asset_name.as_deref(),
            Some(expected_name.as_str())
        );
        assert_eq!(
            latest_stable.binary_asset_url.as_deref(),
            Some(expected_url.as_str())
        );
    }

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

    let lease = Duration::from_secs(60);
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

    mgr.advance_test_clock(lease + Duration::from_secs(1));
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

    mgr.advance_test_clock(lease + Duration::from_secs(1));

    let retry_res = mgr
        .apply_update(&cfg, Some("stable"), false, false, false, || {})
        .await;
    if let Err(ref err) = retry_res {
        assert!(!err.to_string().contains("已有更新任务正在执行中"));
    }
    assert_eq!(requests.load(Ordering::SeqCst), 1);
    assert!(!mgr.is_applying());
}

#[tokio::test]
async fn test_status_snapshot_skips_docker_probe_on_non_container_hosts() {
    let cfg = AppConfig::default();
    let mgr = UpdateManager::new().with_docker_socket_path("/nonexistent/strmflow-docker.sock");

    let native_snap = mgr
        .status_snapshot_with_docker_env(&cfg, Some("stable"), false)
        .await;
    assert!(!native_snap.in_docker);
    assert_eq!(native_snap.capability, UpdateCapability::NativeBinary);
    assert!(native_snap.container_image.is_none());

    let container_snap = mgr
        .status_snapshot_with_docker_env(&cfg, Some("stable"), true)
        .await;
    assert!(container_snap.in_docker);
    assert_eq!(container_snap.capability, UpdateCapability::DockerManual);
}

#[cfg(unix)]
#[tokio::test]
async fn test_status_snapshot_unix_socket_probe_gated_by_in_docker() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::UnixListener;

    let tmp_dir = tempfile::tempdir().expect("create tempdir for mock docker socket");
    let sock_path = tmp_dir.path().join("docker.sock");
    let listener = UnixListener::bind(&sock_path).expect("bind mock docker unix socket");
    let connections = Arc::new(AtomicUsize::new(0));
    let conn_counter = connections.clone();

    let server_task = tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            conn_counter.fetch_add(1, Ordering::SeqCst);
            let mut buf = [0u8; 4096];
            let n = stream.read(&mut buf).await.unwrap_or(0);
            let req = String::from_utf8_lossy(&buf[..n]);
            let resp = if req.starts_with("GET /_ping ") {
                "HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nOK".to_string()
            } else {
                let body = json!({
                    "Id": "0123456789abcdef0123456789abcdef",
                    "Name": "/strmflow",
                    "Image": "sha256:abcdef",
                    "Config": {
                        "Image": "ghcr.io/ringopipe/strmflow:latest"
                    },
                    "Mounts": []
                })
                .to_string();
                format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                )
            };
            let _ = stream.write_all(resp.as_bytes()).await;
        }
    });

    let cfg = AppConfig::default();
    let mgr = UpdateManager::new().with_docker_socket_path(sock_path.to_string_lossy().to_string());

    // Native hosts must never connect to the Unix socket even when one exists on disk.
    let native_snap = mgr
        .status_snapshot_with_docker_env(&cfg, Some("stable"), false)
        .await;
    assert!(!native_snap.in_docker);
    assert_eq!(native_snap.capability, UpdateCapability::NativeBinary);
    assert_eq!(
        connections.load(Ordering::SeqCst),
        0,
        "status_snapshot must not open Docker Unix socket when not running in Docker"
    );

    // Container hosts probe the Unix socket and detect DockerSocket when inspect succeeds.
    let docker_snap = mgr
        .status_snapshot_with_docker_env(&cfg, Some("stable"), true)
        .await;
    assert!(docker_snap.in_docker);
    assert!(
        connections.load(Ordering::SeqCst) >= 1,
        "status_snapshot must probe Docker Unix socket when running inside a container"
    );
    if cfg!(target_os = "linux") || std::env::var("HOSTNAME").is_ok_and(|h| !h.trim().is_empty()) {
        assert_eq!(docker_snap.capability, UpdateCapability::DockerSocket);
        assert_eq!(
            docker_snap.container_image.as_deref(),
            Some("ghcr.io/ringopipe/strmflow:latest")
        );
    }

    server_task.abort();
}

#[test]
fn test_container_environment_detection_signals() {
    // Native Linux host with an overlay root and host-side /var/lib/docker mounts is not a container.
    let host_mountinfo = "\
29 1 0:23 / / rw,relatime shared:1 - overlay overlay rw,lowerdir=/mnt/lower,upperdir=/mnt/overlay/upper,workdir=/mnt/overlay/work\n\
32 29 254:0 /var-lib-docker /var/lib/docker rw,relatime shared:14 - ext4 /dev/vda rw\n\
33 29 254:0 /var-lib-containerd /var/lib/containerd rw,relatime shared:15 - ext4 /dev/vda rw\n\
512 28 0:55 / /var/lib/docker/containers/0123456789abcdef0123456789abcdef/mounts/shm rw - tmpfs shm rw\n";
    let host_cgroup = "0::/init.scope\n";

    assert!(!docker::is_container_environment_from_signals(
        false,
        false,
        Some(host_cgroup),
        Some(host_mountinfo),
        None,
    ));
    assert!(!docker::is_container_environment_from_signals(
        false,
        false,
        Some(host_cgroup),
        Some(host_mountinfo),
        Some("   "),
    ));

    // Classic /.dockerenv marker.
    assert!(docker::is_container_environment_from_signals(
        true, false, None, None, None
    ));

    // Podman /run/.containerenv marker.
    assert!(docker::is_container_environment_from_signals(
        false, true, None, None, None
    ));

    // Explicit STRMFLOW_DOCKER_SOCKET override.
    assert!(docker::is_container_environment_from_signals(
        false,
        false,
        Some(host_cgroup),
        Some(host_mountinfo),
        Some("/run/user/1000/podman/podman.sock"),
    ));

    // Cgroup markers for Docker, containerd, Podman/libpod, and Kubernetes.
    for cgroup in [
        "0::/system.slice/docker-0123456789abcdef.scope\n",
        "0::/system.slice/containerd.service/kubepods\n",
        "0::/machine.slice/libpod-0123456789abcdef.scope/container\n",
    ] {
        assert!(
            docker::is_container_environment_from_signals(
                false,
                false,
                Some(cgroup),
                Some(host_mountinfo),
                None,
            ),
            "expected container detection for cgroup: {}",
            cgroup
        );
    }

    // Cgroup v2 container without /.dockerenv detected via /proc/self/mountinfo.
    let cgroupv2_docker_mountinfo = "\
101 80 0:42 / / rw,relatime - overlay overlay rw,lowerdir=/var/lib/docker/overlay2/l/abc,upperdir=/var/lib/docker/overlay2/def/diff,workdir=/var/lib/docker/overlay2/def/work\n\
102 101 254:1 /var/lib/docker/containers/0123456789abcdef/hostname /etc/hostname rw,relatime - ext4 /dev/sda1 rw\n";
    assert!(docker::is_container_environment_from_signals(
        false,
        false,
        Some("0::/\n"),
        Some(cgroupv2_docker_mountinfo),
        None,
    ));

    // Podman container without /run/.containerenv detected via /proc/self/mountinfo.
    let podman_mountinfo = "\
201 80 254:1 /home/user/.local/share/containers/storage/overlay-containers/abcdef123456/userdata/hosts /etc/hosts rw - ext4 /dev/sda1 rw\n";
    assert!(docker::is_container_environment_from_signals(
        false,
        false,
        Some("0::/\n"),
        Some(podman_mountinfo),
        None,
    ));
}

#[test]
fn test_build_docker_socket_apply_result_distinguishes_building_lag_from_up_to_date() {
    let lagging = build_docker_socket_apply_result(
        docker::DockerSelfUpdateOutcome::AlreadyCurrentImage,
        "dev-afd9fc1".to_string(),
        true,
        "ghcr.io/ringopipe/strmflow:dev",
    );
    assert!(!lagging.started);
    assert!(!lagging.will_restart);
    assert!(lagging.message.contains("dev-afd9fc1"));
    assert!(lagging.message.contains("构建发布中"));

    let latest = build_docker_socket_apply_result(
        docker::DockerSelfUpdateOutcome::AlreadyCurrentImage,
        "dev-afd9fc1".to_string(),
        false,
        "ghcr.io/ringopipe/strmflow:dev",
    );
    assert!(!latest.started);
    assert!(!latest.will_restart);
    assert!(latest.message.contains("当前容器已是最新镜像"));

    let started = build_docker_socket_apply_result(
        docker::DockerSelfUpdateOutcome::Started("正在热切换".to_string()),
        "dev-afd9fc1".to_string(),
        true,
        "ghcr.io/ringopipe/strmflow:dev",
    );
    assert!(started.started);
    assert!(started.will_restart);
    assert_eq!(started.message, "正在热切换");
}

#[tokio::test]
async fn test_update_manager_isolates_cached_checks_per_channel() {
    let app = Router::new()
        .route(
            "/repos/RingoPipe/strmflow/releases/latest",
            get(|| async {
                Json(json!({
                    "tag_name": "v0.0.1",
                    "published_at": "2026-12-14T06:00:00Z",
                    "html_url": "https://github.com/RingoPipe/strmflow/releases/tag/v0.0.1",
                    "body": "stable release",
                    "assets": []
                }))
            }),
        )
        .route(
            "/repos/RingoPipe/strmflow/commits/dev",
            get(|| async {
                Json(json!({
                    "sha": "deadbeef1234567890",
                    "html_url": "https://github.com/RingoPipe/strmflow/commit/deadbeef",
                    "commit": {
                        "message": "feat: dev commit",
                        "committer": { "date": "2026-12-16T06:00:00Z" }
                    }
                }))
            }),
        );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let mgr = UpdateManager::new().with_github_api_base(format!("http://{}", addr));
    let mut cfg = AppConfig::default();
    cfg.update.channel = "stable".to_string();

    // Checking dev must store under "dev" without leaking into the default "stable" snapshot.
    let dev_snap = mgr
        .check_for_updates(&cfg, Some("dev"))
        .await
        .expect("dev check should succeed");
    assert_eq!(dev_snap.effective_channel, "dev");
    assert_eq!(
        dev_snap.latest.as_ref().map(|l| l.latest_version.as_str()),
        Some("dev-deadbee")
    );
    assert!(dev_snap.latest.as_ref().is_some_and(|l| l.has_update));

    let stable_before = mgr.status_snapshot(&cfg, None).await;
    assert_eq!(stable_before.effective_channel, "stable");
    assert!(
        stable_before.latest.is_none(),
        "dev check must not leak into stable status snapshot"
    );

    // Checking stable stores under "stable" while keeping the cached "dev" entry intact.
    let stable_after = mgr
        .check_for_updates(&cfg, Some("stable"))
        .await
        .expect("stable check should succeed");
    assert_eq!(
        stable_after
            .latest
            .as_ref()
            .map(|l| l.latest_version.as_str()),
        Some("v0.0.1")
    );
    assert!(stable_after.latest.as_ref().is_some_and(|l| !l.has_update));

    let dev_cached = mgr.status_snapshot(&cfg, Some("dev")).await;
    assert_eq!(
        dev_cached
            .latest
            .as_ref()
            .map(|l| l.latest_version.as_str()),
        Some("dev-deadbee")
    );

    server.abort();
}

#[test]
fn test_sync_coordinator_update_restart_shutdown_reason() {
    let tmp = tempfile::tempdir().unwrap();
    let db = crate::db::Database::open(&tmp.path().join("shutdown_reason.db")).unwrap();
    let (tx, rx) = tokio::sync::watch::channel(false);
    let coord = crate::engine::SyncCoordinator::new(
        db.clone(),
        crate::gdrive::GoogleDriveHub::new("", 4.0).unwrap(),
        crate::integrations::IntegrationDispatcher::new().unwrap(),
    )
    .with_shutdown_rx(rx)
    .with_shutdown_tx(tx);

    assert_eq!(
        coord.shutdown_reason(),
        crate::engine::ShutdownReason::Terminate
    );
    coord.request_graceful_shutdown();
    assert!(coord.is_shutting_down());
    assert_eq!(
        coord.shutdown_reason(),
        crate::engine::ShutdownReason::Terminate
    );

    let (tx2, rx2) = tokio::sync::watch::channel(false);
    let coord2 = crate::engine::SyncCoordinator::new(
        db,
        crate::gdrive::GoogleDriveHub::new("", 4.0).unwrap(),
        crate::integrations::IntegrationDispatcher::new().unwrap(),
    )
    .with_shutdown_rx(rx2)
    .with_shutdown_tx(tx2);

    coord2.request_update_restart();
    assert!(coord2.is_shutting_down());
    assert_eq!(
        coord2.shutdown_reason(),
        crate::engine::ShutdownReason::UpdateRestart
    );
}

#[tokio::test]
async fn test_apply_update_inner_compose_drift_guard_cross_platform() {
    let gh_base = spawn_mock_github_api(
        json!({
            "tag_name": "v99.0.0",
            "html_url": "https://github.com/RingoPipe/strmflow/releases/tag/v99.0.0",
            "body": "",
            "assets": []
        }),
        json!({
            "sha": "abcdef1234567890abcdef1234567890abcdef12",
            "html_url": "https://github.com/RingoPipe/strmflow/commit/abcdef1",
            "commit": {
                "message": "dev build",
                "committer": { "date": "2026-04-01T00:00:00Z" }
            }
        }),
    )
    .await;

    let tmp = tempfile::tempdir().unwrap();
    let mut cfg = AppConfig::default();
    cfg.server.block_private_outbound = false;
    let mgr = UpdateManager::new()
        .with_github_api_base(gh_base)
        .with_docker_runtime_override(Some(sample_docker_runtime(
            "ghcr.io/ringopipe/strmflow:latest",
        )))
        .with_docker_socket_path(tmp.path().join("nonexistent-docker.sock").to_string_lossy());

    let err = mgr
        .apply_update(&cfg, Some("dev"), false, false, false, || {})
        .await
        .expect_err("compose drift must be rejected when allow_channel_switch is false");
    assert!(err.to_string().contains("跨通道更新为 :dev"));
    assert!(!mgr.is_applying());

    // Allowing channel switch must pass the drift guard and fail locally on the nonexistent socket.
    let err = mgr
        .apply_update(&cfg, Some("dev"), true, false, false, || {})
        .await
        .expect_err("nonexistent docker socket must fail locally without hitting host socket");
    assert!(
        !err.to_string().contains("跨通道更新"),
        "allow_channel_switch=true must bypass drift guard, got: {}",
        err
    );
    assert!(!mgr.is_applying());
}

#[tokio::test]
async fn test_apply_update_native_binary_guards_and_shutdown_callback() {
    let mut cfg = AppConfig::default();
    cfg.server.block_private_outbound = false;

    let dev_payload = json!({
        "sha": "1111111234567890abcdef1234567890abcdef12",
        "html_url": "https://github.com/RingoPipe/strmflow/commit/1111111",
        "commit": { "message": "dev commit" }
    });

    // Non-stable channel rejection on NativeBinary.
    let gh_base = spawn_mock_github_api(
        json!({
            "tag_name": "v0.0.1",
            "html_url": "https://github.com/RingoPipe/strmflow/releases/tag/v0.0.1",
            "body": "",
            "assets": []
        }),
        dev_payload.clone(),
    )
    .await;
    let mgr = UpdateManager::new()
        .with_github_api_base(gh_base)
        .with_docker_runtime_override(None)
        .with_in_docker_override(false);

    let dev_err = mgr
        .apply_update(&cfg, Some("dev"), false, false, false, || {})
        .await
        .expect_err("native binary must reject dev channel");
    assert!(dev_err
        .to_string()
        .contains("原生二进制部署仅支持稳定版 (stable)"));

    // Up-to-date release short-circuits without restart.
    let (noop_tx, mut noop_rx) = tokio::sync::oneshot::channel();
    let noop_res = mgr
        .apply_update(&cfg, Some("stable"), false, false, false, move || {
            let _ = noop_tx.send(());
        })
        .await
        .expect("up-to-date native binary check should succeed as noop");
    assert!(!noop_res.started);
    assert!(!noop_res.will_restart);
    assert_eq!(noop_res.capability, UpdateCapability::NativeBinary);
    assert!(noop_res.message.contains("当前已是最新版本"));
    assert!(!mgr.is_applying());
    assert!(noop_rx.try_recv().is_err());

    // Newer release without platform asset fails cleanly.
    let gh_missing_asset = spawn_mock_github_api(
        json!({
            "tag_name": "v99.0.0",
            "html_url": "https://github.com/RingoPipe/strmflow/releases/tag/v99.0.0",
            "body": "",
            "assets": []
        }),
        dev_payload.clone(),
    )
    .await;
    let mgr_no_asset = UpdateManager::new()
        .with_github_api_base(gh_missing_asset)
        .with_docker_runtime_override(None)
        .with_in_docker_override(false);
    let asset_err = mgr_no_asset
        .apply_update(&cfg, Some("stable"), false, false, false, || {})
        .await
        .expect_err("missing platform asset must fail");
    assert!(asset_err.to_string().contains("未包含适配当前平台的安装包"));

    let Some((suffixes, _)) = binary::current_release_asset_spec() else {
        return;
    };
    let asset_name = format!("strmflow-v99.0.0{}", suffixes[0]);

    // Newer release with platform asset but missing SHA256SUMS.txt fails cleanly.
    let gh_no_sums = spawn_mock_github_api(
        json!({
            "tag_name": "v99.0.0",
            "html_url": "https://github.com/RingoPipe/strmflow/releases/tag/v99.0.0",
            "body": "",
            "assets": [
                {
                    "name": asset_name,
                    "browser_download_url": "https://example.invalid/strmflow.tar.gz"
                }
            ]
        }),
        dev_payload.clone(),
    )
    .await;
    let mgr_no_sums = UpdateManager::new()
        .with_github_api_base(gh_no_sums)
        .with_docker_runtime_override(None)
        .with_in_docker_override(false);
    let sums_err = mgr_no_sums
        .apply_update(&cfg, Some("stable"), false, false, false, || {})
        .await
        .expect_err("missing SHA256SUMS.txt must fail");
    assert!(sums_err.to_string().contains("缺少 SHA256SUMS.txt"));

    // Successful native apply triggers the delayed shutdown callback.
    let gh_complete = spawn_mock_github_api(
        json!({
            "tag_name": "v99.0.0",
            "html_url": "https://github.com/RingoPipe/strmflow/releases/tag/v99.0.0",
            "body": "",
            "assets": [
                {
                    "name": asset_name,
                    "browser_download_url": "https://example.invalid/strmflow.tar.gz"
                },
                {
                    "name": "SHA256SUMS.txt",
                    "browser_download_url": "https://example.invalid/SHA256SUMS.txt"
                }
            ]
        }),
        dev_payload,
    )
    .await;
    let mgr_ok = UpdateManager::new()
        .with_github_api_base(gh_complete)
        .with_docker_runtime_override(None)
        .with_in_docker_override(false)
        .with_native_apply_result("native binary swapped");

    let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel();
    let ok_res = mgr_ok
        .apply_update(&cfg, Some("stable"), false, false, false, move || {
            let _ = shutdown_tx.send(());
        })
        .await
        .expect("native binary apply with valid metadata should succeed");
    assert!(ok_res.started);
    assert!(ok_res.will_restart);
    assert_eq!(ok_res.capability, UpdateCapability::NativeBinary);
    assert_eq!(ok_res.target_version, "v99.0.0");
    assert_eq!(ok_res.message, "native binary swapped");
    assert!(mgr_ok.is_applying());

    tokio::time::timeout(Duration::from_secs(3), shutdown_rx)
        .await
        .expect("delayed shutdown callback must fire within timeout")
        .expect("shutdown sender must deliver signal");
}

#[test]
fn test_update_manager_should_notify_for_dedup_and_trim() {
    let mgr = UpdateManager::new();
    assert!(!mgr.should_notify_for(""));
    assert!(!mgr.should_notify_for("   \t\n "));
    assert!(mgr.should_notify_for("v1.2.3"));
    assert!(!mgr.should_notify_for("v1.2.3"));
    assert!(!mgr.should_notify_for("  v1.2.3  "));
    assert!(mgr.should_notify_for("v1.2.4"));
    assert!(!mgr.should_notify_for("v1.2.4"));
}

#[tokio::test]
async fn test_apply_update_active_jobs_rejection_and_force_override() {
    let gh_addr = spawn_mock_github_api(
        json!({
            "tag_name": format!("v{}", current_version()),
            "html_url": "https://github.com/RingoPipe/strmflow/releases/latest",
            "body": "",
            "assets": []
        }),
        json!({
            "sha": "abcdef1234567890",
            "html_url": "https://github.com/RingoPipe/strmflow/commit/abcdef1",
            "commit": { "message": "chore: test" }
        }),
    )
    .await;

    let mut cfg = AppConfig::default();
    cfg.server.block_private_outbound = false;

    let mgr = UpdateManager::new()
        .with_github_api_base(gh_addr)
        .with_docker_runtime_override(None)
        .with_in_docker_override(false);

    let err = mgr
        .apply_update(&cfg, Some("stable"), false, false, true, || {})
        .await
        .expect_err("active jobs without force_while_busy must be rejected");
    assert!(err.to_string().contains("当前有正在运行的同步"));
    assert!(!mgr.is_applying());

    let forced = mgr
        .apply_update(&cfg, Some("stable"), false, true, true, || {})
        .await
        .expect("force_while_busy=true must bypass active jobs guard");
    assert!(!forced.started);
    assert!(!forced.will_restart);
    assert_eq!(forced.capability, UpdateCapability::NativeBinary);
    assert!(!mgr.is_applying());
}

#[tokio::test]
async fn test_check_for_updates_sets_and_clears_last_error() {
    use axum::http::StatusCode;
    use axum::routing::get;
    use axum::Router;
    use std::sync::atomic::{AtomicBool, Ordering};

    let fail_mode = Arc::new(AtomicBool::new(true));
    let fail_srv = Arc::clone(&fail_mode);
    let app = Router::new().route(
        "/repos/RingoPipe/strmflow/releases/latest",
        get(move || {
            let should_fail = fail_srv.load(Ordering::SeqCst);
            async move {
                if should_fail {
                    (
                        StatusCode::INTERNAL_SERVER_ERROR,
                        "upstream error".to_string(),
                    )
                } else {
                    (
                        StatusCode::OK,
                        json!({
                            "tag_name": format!("v{}", current_version()),
                            "html_url": "https://github.com/RingoPipe/strmflow/releases/latest",
                            "body": "",
                            "assets": []
                        })
                        .to_string(),
                    )
                }
            }
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let mut cfg = AppConfig::default();
    cfg.server.block_private_outbound = false;
    let mgr = UpdateManager::new()
        .with_github_api_base(format!("http://{}", addr))
        .with_docker_runtime_override(None)
        .with_in_docker_override(false);

    assert!(mgr.check_for_updates(&cfg, Some("stable")).await.is_err());
    let snap_after_err = mgr.status_snapshot(&cfg, Some("stable")).await;
    assert!(snap_after_err.last_error.is_some());

    fail_mode.store(false, Ordering::SeqCst);
    let snap_after_ok = mgr
        .check_for_updates(&cfg, Some("stable"))
        .await
        .expect("subsequent check should succeed");
    assert!(snap_after_ok.last_error.is_none());
    assert!(snap_after_ok.latest.is_some());
}

#[tokio::test]
async fn test_status_snapshot_manual_command_and_can_self_update_matrix() {
    let mut cfg = AppConfig::default();

    let mgr_native = UpdateManager::new()
        .with_docker_runtime_override(None)
        .with_in_docker_override(false);
    let native_dev = mgr_native.status_snapshot(&cfg, Some("dev")).await;
    assert_eq!(native_dev.capability, UpdateCapability::NativeBinary);
    assert!(!native_dev.can_self_update);
    assert!(native_dev.manual_command.is_none());

    let mgr_docker_manual = UpdateManager::new()
        .with_docker_runtime_override(None)
        .with_in_docker_override(true);
    let docker_manual_dev = mgr_docker_manual.status_snapshot(&cfg, Some("dev")).await;
    assert_eq!(docker_manual_dev.capability, UpdateCapability::DockerManual);
    assert!(!docker_manual_dev.can_self_update);
    assert!(docker_manual_dev
        .manual_command
        .as_deref()
        .is_some_and(|cmd| cmd.ends_with(":dev")));

    let docker_manual_stable = mgr_docker_manual
        .status_snapshot(&cfg, Some("stable"))
        .await;
    assert!(docker_manual_stable
        .manual_command
        .as_deref()
        .is_some_and(|cmd| cmd.ends_with(":latest")));

    cfg.update.watchtower_url = "http://watchtower:8080/v1/update".to_string();
    let docker_wt = mgr_docker_manual
        .status_snapshot(&cfg, Some("stable"))
        .await;
    assert_eq!(docker_wt.capability, UpdateCapability::WatchtowerApi);
    assert!(docker_wt.can_self_update);
}
