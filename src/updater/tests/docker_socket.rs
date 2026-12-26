use super::super::*;
use super::fixtures::docker_mock::*;
use axum::{routing::get, Json, Router};
use serde_json::json;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::UnixListener;

#[tokio::test]
async fn test_trigger_docker_socket_self_update_uses_current_image_id_and_host_socket() {
    let server = MockDockerServer::start(Arc::new(|req| {
        match (req.method.as_str(), req.path.as_str()) {
            ("POST", p) if p.starts_with("/images/create?") => (200, b"{}\n".to_vec()),
            ("GET", p) if p.starts_with("/images/") && p.ends_with("/json") => (
                200,
                serde_json::to_vec(&json!({ "Id": "sha256:pulledtarget0002" })).unwrap(),
            ),
            ("GET", "/containers/json?all=1") => (200, b"[]".to_vec()),
            ("POST", p) if p.starts_with("/containers/create?name=strmflow-updater-") => (
                201,
                serde_json::to_vec(&json!({ "Id": "helper_cid_001" })).unwrap(),
            ),
            ("POST", "/containers/helper_cid_001/start") => (204, Vec::new()),
            other => panic!("unexpected request: {:?}", other),
        }
    }))
    .await;

    let runtime = docker::DockerRuntimeInfo {
        container_id: "old_cid_123456".to_string(),
        container_name: "strmflow".to_string(),
        current_image: "ghcr.io/ringopipe/strmflow:dev".to_string(),
        current_image_id: "sha256:currentimage0001".to_string(),
        host_socket_path: "/run/user/1000/docker.sock".to_string(),
        compose_project: None,
    };

    let outcome = docker::trigger_docker_socket_self_update(
        &server.socket_str(),
        &runtime,
        "ghcr.io/ringopipe/strmflow:0.1.0",
    )
    .await
    .expect("trigger self-update should succeed");
    assert!(matches!(
        outcome,
        docker::DockerSelfUpdateOutcome::Started(_)
    ));

    let reqs = server.recorded();
    let create_req = reqs
        .iter()
        .find(|r| {
            r.method == "POST"
                && r.path
                    .starts_with("/containers/create?name=strmflow-updater-")
        })
        .expect("helper create request");
    let create_json: Value = serde_json::from_slice(&create_req.body).unwrap();
    assert_eq!(create_json["Image"], json!("sha256:currentimage0001"));
    assert_eq!(
        create_json.pointer("/HostConfig/Binds"),
        Some(&json!(["/run/user/1000/docker.sock:/var/run/docker.sock"]))
    );

    let pull_req = reqs
        .iter()
        .find(|r| r.method == "POST" && r.path.starts_with("/images/create?"))
        .expect("pull_image POST request");
    assert!(
        pull_req
            .headers
            .iter()
            .any(|(k, v)| k == "content-length" && v == "0"),
        "bodyless POST must send Content-Length: 0"
    );
}

#[tokio::test]
async fn test_docker_request_fragmented_reads_interim_1xx_and_head() {
    let interim_chunked = b"HTTP/1.1 100 Continue\r\n\r\nHTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n5;ext=1\r\nhello\r\n6\r\n world\r\n0\r\nX-Trailer: ok\r\n\r\n";
    let byte_by_byte: Vec<Vec<u8>> = interim_chunked.iter().map(|&b| vec![b]).collect();
    let head_fragments = vec![
        b"HTTP/1.1 200 OK\r\nContent-Length: 4096\r\n".to_vec(),
        b"\r\n".to_vec(),
    ];

    let (_tmp, sock, handle) = spawn_raw_socket_server(vec![byte_by_byte, head_fragments]).await;

    let (status, body) = docker::docker_request(
        &sock,
        "POST",
        "/test-fragmented",
        None,
        Duration::from_secs(5),
    )
    .await
    .expect("fragmented interim + chunked response should succeed");
    assert_eq!(status, 200);
    assert_eq!(body, b"hello world");

    let (head_status, head_body) =
        docker::docker_request(&sock, "HEAD", "/_ping", None, Duration::from_secs(5))
            .await
            .expect("HEAD response should complete after headers");
    assert_eq!(head_status, 200);
    assert!(head_body.is_empty());

    handle.abort();
}

#[tokio::test]
async fn test_pull_image_rejects_premature_eof_streams() {
    let truncated_chunked = vec![
        b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n".to_vec(),
        b"12\r\n{\"status\":\"pull\"}\n\r\n".to_vec(),
    ];
    let (_tmp1, sock1, handle1) = spawn_raw_socket_server(vec![truncated_chunked]).await;
    let err1 = docker::pull_image(&sock1, "ghcr.io/ringopipe/strmflow:latest")
        .await
        .expect_err("pull_image must reject unterminated chunked stream on EOF");
    assert!(
        err1.to_string().contains("chunked"),
        "unexpected error: {}",
        err1
    );
    handle1.abort();

    let truncated_cl = vec![
        b"HTTP/1.1 200 OK\r\nContent-Length: 50\r\n\r\n".to_vec(),
        b"{\"status\":\"partial\"}".to_vec(),
    ];
    let (_tmp2, sock2, handle2) = spawn_raw_socket_server(vec![truncated_cl]).await;
    let err2 = docker::pull_image(&sock2, "ghcr.io/ringopipe/strmflow:latest")
        .await
        .expect_err("pull_image must reject truncated Content-Length stream on EOF");
    assert!(
        err2.to_string().contains("truncated"),
        "unexpected error: {}",
        err2
    );
    handle2.abort();
}

#[tokio::test]
async fn test_docker_request_enforces_response_buffer_cap() {
    let oversized = vec![
        b"HTTP/1.1 200 OK\r\nContent-Length: 200\r\n\r\n".to_vec(),
        vec![b'a'; 200],
    ];
    let (_tmp, sock, handle) = spawn_raw_socket_server(vec![oversized]).await;

    let err = docker::docker_request_with_limit(
        &sock,
        "GET",
        "/oversized",
        None,
        Duration::from_secs(5),
        64,
    )
    .await
    .expect_err("response exceeding buffer cap must fail");
    assert!(
        err.to_string().contains("超过最大缓冲限制"),
        "unexpected error: {}",
        err
    );
    handle.abort();
}

#[tokio::test]
async fn test_update_manager_clears_applying_when_helper_exits_early() {
    let helper_running = Arc::new(std::sync::atomic::AtomicBool::new(true));
    let running_srv = Arc::clone(&helper_running);
    let server = MockDockerServer::start(Arc::new(move |req| {
        match (req.method.as_str(), req.path.as_str()) {
            ("GET", "/containers/helper%5Fearly%5Fexit/json") => {
                if running_srv.load(std::sync::atomic::Ordering::SeqCst) {
                    (
                        200,
                        serde_json::to_vec(&json!({ "State": { "Running": true } })).unwrap(),
                    )
                } else {
                    (
                        200,
                        serde_json::to_vec(
                            &json!({ "State": { "Running": false, "ExitCode": 1 } }),
                        )
                        .unwrap(),
                    )
                }
            }
            other => panic!("unexpected request: {:?}", other),
        }
    }))
    .await;

    let mgr = UpdateManager::new()
        .with_docker_socket_path(server.socket_str())
        .with_restart_lease(Duration::from_secs(60))
        .with_helper_poll_interval(Duration::from_millis(15));

    let guard = mgr.try_acquire_apply_guard().expect("acquire apply guard");
    mgr.finish_apply_with_helper(
        guard,
        Ok(UpdateApplyResult {
            started: true,
            will_restart: true,
            capability: UpdateCapability::DockerSocket,
            target_version: "v9.9.9".to_string(),
            message: "helper started".to_string(),
        }),
        Some("helper_early_exit".to_string()),
    )
    .expect("finish_apply_with_helper");

    assert!(mgr.is_applying());

    helper_running.store(false, std::sync::atomic::Ordering::SeqCst);
    let deadline = std::time::Instant::now() + Duration::from_secs(2);
    while mgr.is_applying() && std::time::Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(
        !mgr.is_applying(),
        "applying guard should clear once helper exits"
    );
    let last_err = mgr.last_error.read().clone();
    assert!(
        last_err
            .as_deref()
            .is_some_and(|e| e.contains("exit code 1")),
        "expected non-zero helper exit code in last_error, got {:?}",
        last_err
    );
}

#[tokio::test]
async fn test_trigger_docker_socket_self_update_returns_already_current_when_digest_matches() {
    let server = MockDockerServer::start(Arc::new(|req| {
        match (req.method.as_str(), req.path.as_str()) {
            ("POST", p) if p.starts_with("/images/create?") => (200, b"{}\n".to_vec()),
            ("GET", p) if p.starts_with("/images/") && p.ends_with("/json") => (
                200,
                serde_json::to_vec(&json!({ "Id": "sha256:currentimage0001" })).unwrap(),
            ),
            other => panic!("unexpected request: {:?}", other),
        }
    }))
    .await;

    let runtime = docker::DockerRuntimeInfo {
        container_id: "old_cid_123456".to_string(),
        container_name: "strmflow".to_string(),
        current_image: "ghcr.io/ringopipe/strmflow:dev".to_string(),
        current_image_id: "sha256:currentimage0001".to_string(),
        host_socket_path: "/var/run/docker.sock".to_string(),
        compose_project: None,
    };

    let outcome = docker::trigger_docker_socket_self_update(
        &server.socket_str(),
        &runtime,
        "ghcr.io/ringopipe/strmflow:dev",
    )
    .await
    .expect("same-digest pull should succeed without creating helper");
    assert_eq!(
        outcome,
        docker::DockerSelfUpdateOutcome::AlreadyCurrentImage
    );
}

#[tokio::test]
async fn test_trigger_docker_socket_self_update_all1_rejects_running_and_cleans_stale_exited() {
    let runtime = docker::DockerRuntimeInfo {
        container_id: "old_cid_123456".to_string(),
        container_name: "strmflow".to_string(),
        current_image: "ghcr.io/ringopipe/strmflow:dev".to_string(),
        current_image_id: "sha256:currentimage0001".to_string(),
        host_socket_path: "/var/run/docker.sock".to_string(),
        compose_project: None,
    };

    // Running helper must reject concurrent trigger.
    let running_server = MockDockerServer::start(Arc::new(|req| {
        match (req.method.as_str(), req.path.as_str()) {
            ("POST", p) if p.starts_with("/images/create?") => (200, b"{}\n".to_vec()),
            ("GET", p) if p.starts_with("/images/") && p.ends_with("/json") => (
                200,
                serde_json::to_vec(&json!({ "Id": "sha256:newimage0002" })).unwrap(),
            ),
            ("GET", "/containers/json?all=1") => (
                200,
                serde_json::to_vec(&json!([
                    {
                        "Id": "active_helper_1",
                        "Names": ["/strmflow-updater-active"],
                        "State": "running"
                    }
                ]))
                .unwrap(),
            ),
            other => panic!("unexpected request when helper is running: {:?}", other),
        }
    }))
    .await;

    let err = docker::trigger_docker_socket_self_update(
        &running_server.socket_str(),
        &runtime,
        "ghcr.io/ringopipe/strmflow:dev",
    )
    .await
    .expect_err("running helper must block concurrent self-update");
    assert!(err.to_string().contains("上一次自更新助手仍在收尾健康检查"));

    // Exited helpers within the retention cap (<= 3) do not block and are preserved.
    let retained_server = MockDockerServer::start(Arc::new(|req| {
        match (req.method.as_str(), req.path.as_str()) {
            ("POST", p) if p.starts_with("/images/create?") => (200, b"{}\n".to_vec()),
            ("GET", p) if p.starts_with("/images/") && p.ends_with("/json") => (
                200,
                serde_json::to_vec(&json!({ "Id": "sha256:newimage0003" })).unwrap(),
            ),
            ("GET", "/containers/json?all=1") => (
                200,
                serde_json::to_vec(&json!([
                    {
                        "Id": "exited_helper_1",
                        "Names": ["/strmflow-updater-old1"],
                        "State": "exited",
                        "Created": 100
                    },
                    {
                        "Id": "exited_helper_2",
                        "Names": ["/strmflow-updater-old2"],
                        "State": "exited",
                        "Created": 200
                    },
                    {
                        "Id": "exited_helper_3",
                        "Names": ["/strmflow-updater-old3"],
                        "State": "exited",
                        "Created": 300
                    }
                ]))
                .unwrap(),
            ),
            ("POST", p) if p.starts_with("/containers/create?name=strmflow-updater-") => (
                201,
                serde_json::to_vec(&json!({ "Id": "fresh_helper_001" })).unwrap(),
            ),
            ("POST", "/containers/fresh_helper_001/start") => (204, Vec::new()),
            other => panic!("unexpected request within retention cap: {:?}", other),
        }
    }))
    .await;

    let outcome = docker::trigger_docker_socket_self_update(
        &retained_server.socket_str(),
        &runtime,
        "ghcr.io/ringopipe/strmflow:dev",
    )
    .await
    .expect("exited helpers within retention cap should not block or be deleted");
    assert!(matches!(
        outcome,
        docker::DockerSelfUpdateOutcome::Started(_)
    ));
    assert!(
        retained_server
            .recorded()
            .iter()
            .all(|r| r.method != "DELETE"),
        "no exited helpers should be deleted when count <= 3"
    );

    // Exited helpers exceeding the cap (keep newest 3) must prune older ones without
    // blocking even if one prune DELETE returns an error.
    let prune_server = MockDockerServer::start(Arc::new(|req| {
        match (req.method.as_str(), req.path.as_str()) {
            ("POST", p) if p.starts_with("/images/create?") => (200, b"{}\n".to_vec()),
            ("GET", p) if p.starts_with("/images/") && p.ends_with("/json") => (
                200,
                serde_json::to_vec(&json!({ "Id": "sha256:newimage0004" })).unwrap(),
            ),
            ("GET", "/containers/json?all=1") => (
                200,
                serde_json::to_vec(&json!([
                    {
                        "Id": "helper_t200",
                        "Names": ["/strmflow-updater-t200"],
                        "State": "exited",
                        "Created": 200
                    },
                    {
                        "Id": "helper_t500",
                        "Names": ["/strmflow-updater-t500"],
                        "State": "exited",
                        "Created": 500
                    },
                    {
                        "Id": "helper_t100",
                        "Names": ["/strmflow-updater-t100"],
                        "State": "dead",
                        "Created": 100
                    },
                    {
                        "Id": "helper_t400",
                        "Names": ["/strmflow-updater-t400"],
                        "State": "exited",
                        "Created": 400
                    },
                    {
                        "Id": "helper_t300",
                        "Names": ["/strmflow-updater-t300"],
                        "State": "exited",
                        "Created": 300
                    }
                ]))
                .unwrap(),
            ),
            ("DELETE", "/containers/helper%5Ft200?force=true") => (204, Vec::new()),
            ("DELETE", "/containers/helper%5Ft100?force=true") => {
                (500, b"prune error ignored".to_vec())
            }
            ("POST", p) if p.starts_with("/containers/create?name=strmflow-updater-") => (
                201,
                serde_json::to_vec(&json!({ "Id": "fresh_helper_002" })).unwrap(),
            ),
            ("POST", "/containers/fresh_helper_002/start") => (204, Vec::new()),
            other => panic!("unexpected request during bounded pruning: {:?}", other),
        }
    }))
    .await;

    let outcome = docker::trigger_docker_socket_self_update(
        &prune_server.socket_str(),
        &runtime,
        "ghcr.io/ringopipe/strmflow:dev",
    )
    .await
    .expect("bounded pruning should proceed even when a prune DELETE returns 500");
    assert!(matches!(
        outcome,
        docker::DockerSelfUpdateOutcome::Started(_)
    ));

    let reqs = prune_server.recorded();
    let del_200_idx = reqs
        .iter()
        .position(|r| r.method == "DELETE" && r.path == "/containers/helper%5Ft200?force=true")
        .expect("fourth newest exited helper must be pruned");
    let del_100_idx = reqs
        .iter()
        .position(|r| r.method == "DELETE" && r.path == "/containers/helper%5Ft100?force=true")
        .expect("oldest exited helper must be pruned");
    let create_idx = reqs
        .iter()
        .position(|r| {
            r.method == "POST"
                && r.path
                    .starts_with("/containers/create?name=strmflow-updater-")
        })
        .expect("new helper must be created");
    assert!(
        del_200_idx < create_idx && del_100_idx < create_idx,
        "older exited helpers must be pruned before creating new helper"
    );
    let helper_suffix = reqs[create_idx]
        .path
        .strip_prefix("/containers/create?name=strmflow-updater-")
        .expect("helper suffix");
    assert_eq!(
        helper_suffix.len(),
        32,
        "helper name suffix should be a 32-char UUID simple hex string, got {}",
        helper_suffix
    );
    assert!(helper_suffix.chars().all(|c| c.is_ascii_hexdigit()));
}

#[tokio::test]
async fn test_trigger_docker_socket_self_update_cleans_up_on_start_transport_error() {
    let temp_dir = tempfile::tempdir().expect("create tempdir");
    let socket_path = temp_dir.path().join("transport-fail.sock");
    let listener = UnixListener::bind(&socket_path).expect("bind unix socket");
    let sock_str = socket_path.to_string_lossy().to_string();
    let requests = Arc::new(Mutex::new(Vec::<(String, String)>::new()));
    let reqs_srv = Arc::clone(&requests);

    let handle = tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            let reqs = Arc::clone(&reqs_srv);
            tokio::spawn(async move {
                let mut buf = [0u8; 4096];
                let Ok(n) = stream.read(&mut buf).await else {
                    return;
                };
                if n == 0 {
                    return;
                }
                let req_text = String::from_utf8_lossy(&buf[..n]);
                let mut first = req_text.lines().next().unwrap_or("").split_whitespace();
                let method = first.next().unwrap_or("").to_string();
                let path = first.next().unwrap_or("").to_string();
                reqs.lock().unwrap().push((method.clone(), path.clone()));

                if method == "POST" && path == "/containers/helper_transport_01/start" {
                    // Drop the connection immediately without writing any HTTP response.
                    let _ = stream.shutdown().await;
                    return;
                }

                let (status, body): (u16, Vec<u8>) = match (method.as_str(), path.as_str()) {
                    ("POST", p) if p.starts_with("/images/create?") => (200, b"{}\n".to_vec()),
                    ("GET", p) if p.starts_with("/images/") && p.ends_with("/json") => (
                        200,
                        serde_json::to_vec(&json!({ "Id": "sha256:newimage9999" })).unwrap(),
                    ),
                    ("GET", "/containers/json?all=1") => (200, b"[]".to_vec()),
                    ("POST", p) if p.starts_with("/containers/create?name=strmflow-updater-") => (
                        201,
                        serde_json::to_vec(&json!({ "Id": "helper_transport_01" })).unwrap(),
                    ),
                    ("DELETE", "/containers/helper_transport_01?force=true") => (204, Vec::new()),
                    other => panic!("unexpected request: {:?}", other),
                };
                let resp = if status == 204 {
                    "HTTP/1.1 204 No Content\r\nConnection: close\r\n\r\n".to_string()
                } else {
                    format!(
                        "HTTP/1.1 {} OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        status,
                        body.len()
                    )
                };
                let _ = stream.write_all(resp.as_bytes()).await;
                if !body.is_empty() {
                    let _ = stream.write_all(&body).await;
                }
                let _ = stream.shutdown().await;
            });
        }
    });

    let runtime = docker::DockerRuntimeInfo {
        container_id: "old_cid_123456".to_string(),
        container_name: "strmflow".to_string(),
        current_image: "ghcr.io/ringopipe/strmflow:dev".to_string(),
        current_image_id: "sha256:currentimage0001".to_string(),
        host_socket_path: "/var/run/docker.sock".to_string(),
        compose_project: None,
    };

    let err = docker::trigger_docker_socket_self_update(
        &sock_str,
        &runtime,
        "ghcr.io/ringopipe/strmflow:dev",
    )
    .await
    .expect_err("/start transport error must fail");
    assert!(
        err.to_string().contains("启动自更新辅助容器请求失败"),
        "unexpected error: {}",
        err
    );

    let recorded = requests.lock().unwrap().clone();
    assert!(
        recorded
            .iter()
            .any(|(m, p)| m == "DELETE" && p == "/containers/helper_transport_01?force=true"),
        "helper container must be deleted after /start transport failure; recorded={:?}",
        recorded
    );
    handle.abort();
}

#[tokio::test]
async fn test_docker_self_update_future_drop_between_create_and_start_deletes_helper() {
    let temp_dir = tempfile::tempdir().expect("create tempdir");
    let socket_path = temp_dir.path().join("drop-between-create-start.sock");
    let listener = UnixListener::bind(&socket_path).expect("bind unix socket");
    let sock_str = socket_path.to_string_lossy().to_string();
    let requests = Arc::new(Mutex::new(Vec::<(String, String)>::new()));
    let reqs_srv = Arc::clone(&requests);
    let start_entered = Arc::new(tokio::sync::Notify::new());
    let start_entered_srv = Arc::clone(&start_entered);
    let delete_seen = Arc::new(tokio::sync::Notify::new());
    let delete_seen_srv = Arc::clone(&delete_seen);

    let handle = tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            let reqs = Arc::clone(&reqs_srv);
            let start_entered = Arc::clone(&start_entered_srv);
            let delete_seen = Arc::clone(&delete_seen_srv);
            tokio::spawn(async move {
                let mut buf = [0u8; 4096];
                let Ok(n) = stream.read(&mut buf).await else {
                    return;
                };
                if n == 0 {
                    return;
                }
                let req_text = String::from_utf8_lossy(&buf[..n]);
                let mut first = req_text.lines().next().unwrap_or("").split_whitespace();
                let method = first.next().unwrap_or("").to_string();
                let path = first.next().unwrap_or("").to_string();
                reqs.lock().unwrap().push((method.clone(), path.clone()));

                if method == "POST" && path == "/containers/helperdrop01/start" {
                    start_entered.notify_one();
                    tokio::time::sleep(Duration::from_secs(30)).await;
                    return;
                }

                let (status, body): (u16, Vec<u8>) = match (method.as_str(), path.as_str()) {
                    ("POST", p) if p.starts_with("/images/create?") => (200, b"{}\n".to_vec()),
                    ("GET", p) if p.starts_with("/images/") && p.ends_with("/json") => (
                        200,
                        serde_json::to_vec(&json!({ "Id": "sha256:newimage_drop" })).unwrap(),
                    ),
                    ("GET", "/containers/json?all=1") => (200, b"[]".to_vec()),
                    ("POST", p) if p.starts_with("/containers/create?name=strmflow-updater-") => (
                        201,
                        serde_json::to_vec(&json!({ "Id": "helperdrop01" })).unwrap(),
                    ),
                    ("DELETE", "/containers/helperdrop01?force=true") => {
                        delete_seen.notify_one();
                        (204, Vec::new())
                    }
                    other => panic!("unexpected request: {:?}", other),
                };
                let resp = if status == 204 {
                    "HTTP/1.1 204 No Content\r\nConnection: close\r\n\r\n".to_string()
                } else {
                    format!(
                        "HTTP/1.1 {} OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        status,
                        body.len()
                    )
                };
                let _ = stream.write_all(resp.as_bytes()).await;
                if !body.is_empty() {
                    let _ = stream.write_all(&body).await;
                }
                let _ = stream.shutdown().await;
            });
        }
    });

    let runtime = docker::DockerRuntimeInfo {
        container_id: "old_cid_drop".to_string(),
        container_name: "strmflow".to_string(),
        current_image: "ghcr.io/ringopipe/strmflow:dev".to_string(),
        current_image_id: "sha256:currentimage0001".to_string(),
        host_socket_path: "/var/run/docker.sock".to_string(),
        compose_project: None,
    };

    let sock_task = sock_str.clone();
    let update_task = tokio::spawn(async move {
        docker::trigger_docker_socket_self_update_tracked_with_cancel(
            &sock_task,
            &runtime,
            "ghcr.io/ringopipe/strmflow:dev",
            None,
        )
        .await
    });

    tokio::time::timeout(Duration::from_secs(3), start_entered.notified())
        .await
        .expect("update must reach /start");
    update_task.abort();
    let _ = update_task.await;

    tokio::time::timeout(Duration::from_secs(3), delete_seen.notified())
        .await
        .expect("UnstartedHelperGuard drop must issue DELETE for unstarted helper");

    let recorded = requests.lock().unwrap().clone();
    assert!(
        recorded
            .iter()
            .any(|(m, p)| m == "DELETE" && p == "/containers/helperdrop01?force=true"),
        "expected DELETE for dropped unstarted helper; recorded={:?}",
        recorded
    );
    handle.abort();
}

#[tokio::test]
async fn test_docker_guard_prunes_stale_created_helper_and_allows_update() {
    let stale_created_ts = chrono::Utc::now().timestamp() - 120;
    let server = MockDockerServer::start(Arc::new(move |req| {
        match (req.method.as_str(), req.path.as_str()) {
            ("POST", p) if p.starts_with("/images/create?") => (200, b"{}\n".to_vec()),
            ("GET", p) if p.starts_with("/images/") && p.ends_with("/json") => (
                200,
                serde_json::to_vec(&json!({ "Id": "sha256:newimage_stale_created" })).unwrap(),
            ),
            ("GET", "/containers/json?all=1") => (
                200,
                serde_json::to_vec(&json!([
                    {
                        "Id": "helperstalecreated01",
                        "Names": ["/strmflow-updater-stale01"],
                        "State": "created",
                        "Created": stale_created_ts
                    }
                ]))
                .unwrap(),
            ),
            ("DELETE", "/containers/helperstalecreated01?force=true") => (204, Vec::new()),
            ("POST", p) if p.starts_with("/containers/create?name=strmflow-updater-") => (
                201,
                serde_json::to_vec(&json!({ "Id": "helper_fresh_02" })).unwrap(),
            ),
            ("POST", "/containers/helper_fresh_02/start") => (204, Vec::new()),
            other => panic!("unexpected request: {:?}", other),
        }
    }))
    .await;

    let runtime = docker::DockerRuntimeInfo {
        container_id: "old_cid_stale".to_string(),
        container_name: "strmflow".to_string(),
        current_image: "ghcr.io/ringopipe/strmflow:dev".to_string(),
        current_image_id: "sha256:currentimage0001".to_string(),
        host_socket_path: "/var/run/docker.sock".to_string(),
        compose_project: None,
    };

    let outcome = docker::trigger_docker_socket_self_update(
        server.socket_path.to_str().unwrap(),
        &runtime,
        "ghcr.io/ringopipe/strmflow:dev",
    )
    .await
    .expect("stale created helper must be pruned instead of blocking self-update");
    assert!(matches!(
        outcome,
        docker::DockerSelfUpdateOutcome::Started(_)
    ));

    let recorded = server.requests.lock().unwrap().clone();
    assert!(
        recorded.iter().any(|r| {
            r.method == "DELETE" && r.path == "/containers/helperstalecreated01?force=true"
        }),
        "stale created helper must be deleted; recorded={:?}",
        recorded
    );
}

#[tokio::test]
async fn test_docker_self_update_cancels_on_shutdown_signal() {
    let temp_dir = tempfile::tempdir().expect("create tempdir");
    let socket_path = temp_dir.path().join("shutdown-cancel.sock");
    let listener = UnixListener::bind(&socket_path).expect("bind unix socket");
    let sock_str = socket_path.to_string_lossy().to_string();
    let pull_entered = Arc::new(tokio::sync::Notify::new());
    let pull_entered_srv = Arc::clone(&pull_entered);

    let handle = tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            let pull_entered = Arc::clone(&pull_entered_srv);
            tokio::spawn(async move {
                let mut buf = [0u8; 4096];
                let _ = stream.read(&mut buf).await;
                pull_entered.notify_one();
                tokio::time::sleep(Duration::from_secs(30)).await;
            });
        }
    });

    let runtime = docker::DockerRuntimeInfo {
        container_id: "old_cid_shutdown".to_string(),
        container_name: "strmflow".to_string(),
        current_image: "ghcr.io/ringopipe/strmflow:dev".to_string(),
        current_image_id: "sha256:currentimage0001".to_string(),
        host_socket_path: "/var/run/docker.sock".to_string(),
        compose_project: None,
    };

    let (shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
    let pull_entered_c = Arc::clone(&pull_entered);
    tokio::spawn(async move {
        pull_entered_c.notified().await;
        let _ = shutdown_tx.send(true);
    });

    let started = Instant::now();
    let err = docker::trigger_docker_socket_self_update_tracked_with_cancel(
        &sock_str,
        &runtime,
        "ghcr.io/ringopipe/strmflow:dev",
        Some(shutdown_rx),
    )
    .await
    .expect_err("shutdown signal must cancel docker pull");
    assert!(
        err.to_string().contains("服务正在关闭"),
        "unexpected error: {}",
        err
    );
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "docker self-update must cancel promptly on shutdown (elapsed {:?})",
        started.elapsed()
    );
    handle.abort();
}

#[tokio::test]
async fn test_guard_blocks_restarting_helper_and_inspect_treats_restarting_as_active() {
    let runtime = docker::DockerRuntimeInfo {
        container_id: "old_cid_123456".to_string(),
        container_name: "strmflow".to_string(),
        current_image: "ghcr.io/ringopipe/strmflow:dev".to_string(),
        current_image_id: "sha256:currentimage0001".to_string(),
        host_socket_path: "/var/run/docker.sock".to_string(),
        compose_project: None,
    };

    let server = MockDockerServer::start(Arc::new(|req| {
        match (req.method.as_str(), req.path.as_str()) {
            ("POST", p) if p.starts_with("/images/create?") => (200, b"{}\n".to_vec()),
            ("GET", p) if p.starts_with("/images/") && p.ends_with("/json") => (
                200,
                serde_json::to_vec(&json!({ "Id": "sha256:newimage0009" })).unwrap(),
            ),
            ("GET", "/containers/json?all=1") => (
                200,
                serde_json::to_vec(&json!([
                    {
                        "Id": "restarting_helper_1",
                        "Names": ["/strmflow-updater-restarting"],
                        "State": "restarting"
                    }
                ]))
                .unwrap(),
            ),
            ("GET", "/containers/restarting%5Fhelper%5F1/json") => (
                200,
                serde_json::to_vec(&json!({
                    "State": {
                        "Running": false,
                        "Restarting": true,
                        "ExitCode": 1
                    }
                }))
                .unwrap(),
            ),
            other => panic!("unexpected restarting guard request: {:?}", other),
        }
    }))
    .await;

    let err = docker::trigger_docker_socket_self_update(
        &server.socket_str(),
        &runtime,
        "ghcr.io/ringopipe/strmflow:dev",
    )
    .await
    .expect_err("restarting helper must block concurrent self-update");
    assert!(err.to_string().contains("上一次自更新助手仍在收尾健康检查"));

    let exited =
        docker::inspect_helper_container_exited(&server.socket_str(), "restarting_helper_1").await;
    assert_eq!(
        exited, None,
        "restarting helper must not be reported as exited"
    );
}

#[tokio::test]
async fn test_pull_image_streams_multi_thousand_line_chunked_response() {
    let mut ndjson = Vec::new();
    for idx in 0..4000usize {
        let line = format!(
            "{{\"status\":\"Downloading\",\"id\":\"layer{:04}\",\"progressDetail\":{{\"current\":{},\"total\":4000}}}}\n",
            idx % 16,
            idx
        );
        ndjson.extend_from_slice(line.as_bytes());
    }
    // Append a final progress line without trailing newline to verify flush on completion.
    ndjson.extend_from_slice(b"{\"status\":\"Status: Downloaded newer image\"}");

    let mut pull_fragments =
        vec![b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n".to_vec()];
    // Split into uneven 373-byte HTTP chunks so NDJSON lines routinely straddle chunk boundaries.
    for slice in ndjson.chunks(373) {
        let mut frame = format!("{:x}\r\n", slice.len()).into_bytes();
        frame.extend_from_slice(slice);
        frame.extend_from_slice(b"\r\n");
        pull_fragments.push(frame);
    }
    pull_fragments.push(b"0\r\n\r\n".to_vec());

    let inspect_body = serde_json::to_vec(&json!({ "Id": "sha256:streamed4000" })).unwrap();
    let inspect_resp = vec![format!(
        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n",
        inspect_body.len()
    )
    .into_bytes()
    .into_iter()
    .chain(inspect_body)
    .collect()];

    let (_tmp, sock, handle) = spawn_raw_socket_server(vec![pull_fragments, inspect_resp]).await;

    let image_id = docker::pull_image(&sock, "ghcr.io/ringopipe/strmflow:latest")
        .await
        .expect("multi-thousand-line chunked pull stream should succeed");
    assert_eq!(image_id, "sha256:streamed4000");
    handle.abort();
}

#[tokio::test]
async fn test_pull_image_detects_mid_stream_and_final_line_errors_across_chunks() {
    let frame = |data: &[u8]| {
        let mut out = format!("{:x}\r\n", data.len()).into_bytes();
        out.extend_from_slice(data);
        out.extend_from_slice(b"\r\n");
        out
    };

    let mid_stream_chunks = vec![
        b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n".to_vec(),
        frame(b"{\"status\":\"Pulling\"}\n"),
        frame(b"{\"error\":\"m"),
        frame(b"anifest not found\"}\n"),
        frame(b"{\"status\":\"ignored\"}\n"),
        b"0\r\n\r\n".to_vec(),
    ];
    let (_tmp1, sock1, handle1) = spawn_raw_socket_server(vec![mid_stream_chunks]).await;
    let err1 = docker::pull_image(&sock1, "ghcr.io/ringopipe/strmflow:missing")
        .await
        .expect_err("mid-stream split NDJSON error must fail pull_image");
    assert!(
        err1.to_string().contains("manifest not found"),
        "unexpected error: {}",
        err1
    );
    handle1.abort();

    let final_no_nl_chunks = vec![
        b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n".to_vec(),
        frame(b"{\"status\":\"Pulling\"}\n"),
        frame(b"{\"error\":\"rate limit hit\"}"),
        b"0\r\n\r\n".to_vec(),
    ];
    let (_tmp2, sock2, handle2) = spawn_raw_socket_server(vec![final_no_nl_chunks]).await;
    let err2 = docker::pull_image(&sock2, "ghcr.io/ringopipe/strmflow:ratelimited")
        .await
        .expect_err("final NDJSON error without trailing newline must fail pull_image");
    assert!(
        err2.to_string().contains("rate limit hit"),
        "unexpected error: {}",
        err2
    );
    handle2.abort();
}

#[tokio::test]
async fn test_pull_image_caps_non_2xx_error_body() {
    let oversized_err = vec![b'E'; docker::MAX_PULL_ERROR_BODY_BYTES + 32 * 1024];
    let head = format!(
        "HTTP/1.1 500 Internal Server Error\r\nContent-Length: {}\r\n\r\n",
        oversized_err.len()
    );
    let (_tmp, sock, handle) =
        spawn_raw_socket_server(vec![vec![head.into_bytes(), oversized_err]]).await;

    let err = docker::pull_image(&sock, "ghcr.io/ringopipe/strmflow:broken")
        .await
        .expect_err("HTTP 500 pull response must fail");
    let msg = err.to_string();
    assert!(msg.contains("HTTP 500"), "missing HTTP 500 status: {}", msg);
    assert!(
        msg.len() <= docker::MAX_PULL_ERROR_BODY_BYTES + 256,
        "error body should be capped at 64 KiB, got {} bytes",
        msg.len()
    );
    handle.abort();
}

#[tokio::test]
async fn test_apply_update_docker_socket_dispatch_and_channel_switch() {
    let gh_app = Router::new().route(
        "/repos/RingoPipe/strmflow/commits/dev",
        get(|| async {
            Json(json!({
                "sha": "9999999abcdef1234567890abcdef1234567890",
                "html_url": "https://github.com/RingoPipe/strmflow/commit/9999999",
                "commit": {
                    "message": "feat: dev snapshot",
                    "committer": { "date": "2026-04-01T00:00:00Z" }
                }
            }))
        }),
    );
    let gh_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let gh_addr = gh_listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(gh_listener, gh_app).await;
    });

    let pulled_id = Arc::new(parking_lot::Mutex::new(
        "sha256:pulleddevimage0002".to_string(),
    ));
    let pulled_id_srv = pulled_id.clone();
    let server = MockDockerServer::start(Arc::new(move |req| {
        match (req.method.as_str(), req.path.as_str()) {
            ("POST", p) if p.starts_with("/images/create?") => (200, b"{}\n".to_vec()),
            ("GET", p) if p.starts_with("/images/") && p.ends_with("/json") => (
                200,
                serde_json::to_vec(&json!({ "Id": pulled_id_srv.lock().clone() })).unwrap(),
            ),
            ("GET", "/containers/json?all=1") => (200, b"[]".to_vec()),
            ("POST", p) if p.starts_with("/containers/create?name=strmflow-updater-") => (
                201,
                serde_json::to_vec(&json!({ "Id": "helper_cid_dispatch" })).unwrap(),
            ),
            ("POST", "/containers/helper_cid_dispatch/start") => (204, Vec::new()),
            ("GET", "/containers/helper_cid_dispatch/json") => (
                200,
                serde_json::to_vec(&json!({
                    "State": { "Running": true, "ExitCode": 0 }
                }))
                .unwrap(),
            ),
            other => panic!("unexpected mock docker request: {:?}", other),
        }
    }))
    .await;

    let runtime = docker::DockerRuntimeInfo {
        container_id: "self_cid_001".to_string(),
        container_name: "strmflow".to_string(),
        current_image: "ghcr.io/ringopipe/strmflow:latest".to_string(),
        current_image_id: "sha256:currentimage0001".to_string(),
        host_socket_path: "/var/run/docker.sock".to_string(),
        compose_project: Some("strmflow".to_string()),
    };

    let mut cfg = AppConfig::default();
    cfg.server.block_private_outbound = false;

    let mgr = UpdateManager::new()
        .with_github_api_base(format!("http://{}", gh_addr))
        .with_docker_socket_path(server.socket_str())
        .with_docker_runtime_override(Some(runtime.clone()))
        .with_helper_poll_interval(Duration::from_secs(60));

    // Cross-channel update without explicit confirmation must be rejected before Docker calls.
    let drift_err = mgr
        .apply_update(&cfg, Some("dev"), false, false, false, || {})
        .await
        .expect_err("drift without allow_channel_switch must fail");
    assert!(drift_err.to_string().contains("跨通道更新为 :dev"));
    assert!(!mgr.is_applying());
    assert!(server.recorded().is_empty());

    // Enabling allow_channel_switch proceeds into DockerSocket recreation.
    let res = mgr
        .apply_update(&cfg, Some("dev"), true, false, false, || {})
        .await
        .expect("drift with allow_channel_switch=true should dispatch");
    assert!(res.started);
    assert!(res.will_restart);
    assert_eq!(res.capability, UpdateCapability::DockerSocket);
    assert_eq!(res.target_version, "dev-9999999");
    assert!(mgr.is_applying());
    assert!(server.recorded().iter().any(|r| r.method == "POST"
        && r.path.starts_with("/images/create?")
        && r.path.contains("dev")));

    // Matching pulled digest and image tag returns AlreadyCurrentImage without locking for restart.
    *pulled_id.lock() = runtime.current_image_id.clone();
    let mut runtime_same_tag = runtime;
    runtime_same_tag.current_image = "ghcr.io/ringopipe/strmflow:dev".to_string();
    let mgr_noop = UpdateManager::new()
        .with_github_api_base(format!("http://{}", gh_addr))
        .with_docker_socket_path(server.socket_str())
        .with_docker_runtime_override(Some(runtime_same_tag));
    let noop = mgr_noop
        .apply_update(&cfg, Some("dev"), false, false, false, || {})
        .await
        .expect("matching image digest should succeed as noop");
    assert!(!noop.started);
    assert!(!noop.will_restart);
    assert_eq!(noop.capability, UpdateCapability::DockerSocket);
    assert!(!mgr_noop.is_applying());
}

#[tokio::test]
async fn test_inspect_helper_container_exited_and_pull_image_inspect_error() {
    let server = MockDockerServer::start(Arc::new(|req| {
        match (req.method.as_str(), req.path.as_str()) {
            ("GET", "/containers/h%5F404/json") => (404, b"not found".to_vec()),
            ("GET", "/containers/h%5F500/json") => (500, b"boom".to_vec()),
            ("GET", "/containers/h%5Fbadjson/json") => (200, b"{not-json".to_vec()),
            ("GET", "/containers/h%5Frunning/json") => (
                200,
                serde_json::to_vec(
                    &json!({ "State": { "Running": true, "Restarting": false, "ExitCode": 0 } }),
                )
                .unwrap(),
            ),
            ("GET", "/containers/h%5Frestarting/json") => (
                200,
                serde_json::to_vec(
                    &json!({ "State": { "Running": false, "Restarting": true, "ExitCode": 1 } }),
                )
                .unwrap(),
            ),
            ("GET", "/containers/h%5Fexited/json") => (
                200,
                serde_json::to_vec(
                    &json!({ "State": { "Running": false, "Restarting": false, "ExitCode": 137 } }),
                )
                .unwrap(),
            ),
            ("POST", p) if p.starts_with("/images/create?") => {
                (200, b"{\"status\":\"Pull complete\"}\n".to_vec())
            }
            ("GET", p) if p.starts_with("/images/") && p.ends_with("/json") => {
                (404, b"image disappeared".to_vec())
            }
            other => panic!("unexpected request: {:?}", other),
        }
    }))
    .await;

    let sock = server.socket_str();
    assert_eq!(
        docker::inspect_helper_container_exited(&sock, "h_404").await,
        Some(None)
    );
    assert_eq!(
        docker::inspect_helper_container_exited(&sock, "h_500").await,
        None
    );
    assert_eq!(
        docker::inspect_helper_container_exited(&sock, "h_badjson").await,
        None
    );
    assert_eq!(
        docker::inspect_helper_container_exited(&sock, "h_running").await,
        None
    );
    assert_eq!(
        docker::inspect_helper_container_exited(&sock, "h_restarting").await,
        None
    );
    assert_eq!(
        docker::inspect_helper_container_exited(&sock, "h_exited").await,
        Some(Some(137))
    );

    let err = docker::pull_image(&sock, "ghcr.io/ringopipe/strmflow:latest")
        .await
        .expect_err("post-pull 404 on /images/{ref}/json must fail");
    assert!(err.to_string().contains("HTTP 404"));
}

#[tokio::test]
async fn test_docker_trigger_prune_fresh_created_rejected_and_list_error_continues() {
    let now_secs = chrono::Utc::now().timestamp();
    let runtime = super::fixtures::sample_docker_runtime("ghcr.io/ringopipe/strmflow:v0.2.0");

    // Fresh 'created' helper (< 30s) must block concurrent self-update trigger.
    let server_fresh = MockDockerServer::start(Arc::new(move |req| {
        match (req.method.as_str(), req.path.as_str()) {
            ("POST", p) if p.starts_with("/images/create?") => {
                (200, b"{\"status\":\"Downloaded\"}\n".to_vec())
            }
            ("GET", p) if p.starts_with("/images/") && p.ends_with("/json") => (
                200,
                serde_json::to_vec(&json!({ "Id": "sha256:newimage999" })).unwrap(),
            ),
            ("GET", "/containers/json?all=1") => (
                200,
                serde_json::to_vec(&json!([
                    {
                        "Id": "fresh_created_helper",
                        "Names": ["/strmflow-updater-fresh"],
                        "State": "created",
                        "Created": now_secs
                    }
                ]))
                .unwrap(),
            ),
            other => panic!("unexpected request in fresh-created test: {:?}", other),
        }
    }))
    .await;

    let err = docker::trigger_docker_socket_self_update(
        &server_fresh.socket_str(),
        &runtime,
        "ghcr.io/ringopipe/strmflow:latest",
    )
    .await
    .expect_err("fresh created helper must reject concurrent update");
    assert!(err.to_string().contains("上一次自更新助手仍在收尾健康检查"));

    // Non-200 on /containers/json?all=1 must log a warning and continue creating/starting helper.
    let server_list_err = MockDockerServer::start(Arc::new(move |req| {
        match (req.method.as_str(), req.path.as_str()) {
            ("POST", p) if p.starts_with("/images/create?") => {
                (200, b"{\"status\":\"Downloaded\"}\n".to_vec())
            }
            ("GET", p) if p.starts_with("/images/") && p.ends_with("/json") => (
                200,
                serde_json::to_vec(&json!({ "Id": "sha256:newimage999" })).unwrap(),
            ),
            ("GET", "/containers/json?all=1") => (500, b"list failed".to_vec()),
            ("POST", p) if p.starts_with("/containers/create?name=strmflow-updater-") => (
                201,
                serde_json::to_vec(&json!({ "Id": "helper_after_list_err" })).unwrap(),
            ),
            ("POST", "/containers/helper_after_list_err/start") => (204, Vec::new()),
            other => panic!("unexpected request in list-err test: {:?}", other),
        }
    }))
    .await;

    let outcome = docker::trigger_docker_socket_self_update(
        &server_list_err.socket_str(),
        &runtime,
        "ghcr.io/ringopipe/strmflow:latest",
    )
    .await
    .expect("non-200 list helpers response should gracefully continue");
    assert!(matches!(
        outcome,
        docker::DockerSelfUpdateOutcome::Started(_)
    ));
}
