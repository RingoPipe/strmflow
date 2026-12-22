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
    let (status, body) = docker::parse_http_response("GET", raw).expect("parse chunked");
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

#[test]
fn test_build_recreate_container_plan_splits_primary_and_secondary_networks() {
    let inspect = json!({
        "Id": "abcdef1234567890",
        "Name": "/strmflow",
        "Config": {
            "Hostname": "abcdef123456",
            "Image": "ghcr.io/ringopipe/strmflow:0.2.0"
        },
        "HostConfig": {
            "NetworkMode": "service_net"
        },
        "NetworkSettings": {
            "Networks": {
                "alpha_net": {
                    "IPAMConfig": { "IPv4Address": "172.30.0.10" },
                    "Aliases": ["strmflow-alpha", "abcdef123456"],
                    "Links": ["db:db"]
                },
                "service_net": {
                    "IPAMConfig": { "IPv4Address": "172.28.0.6" },
                    "Aliases": ["strmflow", "abcdef123456"]
                },
                "zeta_net": {
                    "Aliases": ["strmflow-zeta"]
                }
            }
        }
    });

    let plan = docker::build_recreate_container_plan(&inspect, "ghcr.io/ringopipe/strmflow:latest")
        .expect("build multi-network plan");
    assert_eq!(plan.container_name, "strmflow");

    let endpoints = plan
        .create_payload
        .pointer("/NetworkingConfig/EndpointsConfig")
        .and_then(Value::as_object)
        .expect("primary endpoints config");
    assert_eq!(endpoints.len(), 1);
    assert!(endpoints.contains_key("service_net"));
    assert_eq!(
        endpoints["service_net"]
            .pointer("/IPAMConfig/IPv4Address")
            .and_then(Value::as_str),
        Some("172.28.0.6")
    );
    assert_eq!(endpoints["service_net"]["Aliases"], json!(["strmflow"]));

    assert_eq!(plan.secondary_networks.len(), 2);
    assert_eq!(plan.secondary_networks[0].network_name, "alpha_net");
    assert_eq!(
        plan.secondary_networks[0].endpoint_config,
        json!({
            "IPAMConfig": { "IPv4Address": "172.30.0.10" },
            "Aliases": ["strmflow-alpha"],
            "Links": ["db:db"]
        })
    );
    assert_eq!(plan.secondary_networks[1].network_name, "zeta_net");
    assert_eq!(
        plan.secondary_networks[1].endpoint_config,
        json!({
            "Aliases": ["strmflow-zeta"]
        })
    );

    // When NetworkMode is not present in Networks map, select the first network as primary.
    let fallback_inspect = json!({
        "Id": "9988776655443322",
        "Name": "/strmflow",
        "Config": {
            "Image": "ghcr.io/ringopipe/strmflow:0.2.0"
        },
        "HostConfig": {
            "NetworkMode": "default"
        },
        "NetworkSettings": {
            "Networks": {
                "backend_net": { "Aliases": ["backend"] },
                "frontend_net": { "Aliases": ["frontend"] }
            }
        }
    });
    let fallback_plan =
        docker::build_recreate_container_plan(&fallback_inspect, "ghcr.io/ringopipe/strmflow:dev")
            .expect("build fallback plan");
    let fb_endpoints = fallback_plan
        .create_payload
        .pointer("/NetworkingConfig/EndpointsConfig")
        .and_then(Value::as_object)
        .expect("fallback primary endpoint");
    assert_eq!(fb_endpoints.len(), 1);
    assert!(fb_endpoints.contains_key("backend_net"));
    assert_eq!(fallback_plan.secondary_networks.len(), 1);
    assert_eq!(
        fallback_plan.secondary_networks[0].network_name,
        "frontend_net"
    );

    // Special network modes omit NetworkingConfig and secondary attachments.
    for mode in ["host", "none", "container:other", "service:proxy"] {
        let special = json!({
            "Id": "1122334455667788",
            "Name": "/strmflow",
            "Config": { "Image": "ghcr.io/ringopipe/strmflow:latest" },
            "HostConfig": { "NetworkMode": mode },
            "NetworkSettings": {
                "Networks": {
                    "ignored_net": {}
                }
            }
        });
        let special_plan =
            docker::build_recreate_container_plan(&special, "ghcr.io/ringopipe/strmflow:latest")
                .expect("special network mode plan");
        assert!(special_plan
            .create_payload
            .get("NetworkingConfig")
            .is_none());
        assert!(special_plan.secondary_networks.is_empty());
    }
}

#[test]
fn test_resolve_host_socket_path_from_mounts() {
    let rootless_inspect = json!({
        "Mounts": [
            {
                "Type": "bind",
                "Source": "/data/strmflow",
                "Destination": "/app/data"
            },
            {
                "Type": "bind",
                "Source": "/run/user/1000/docker.sock",
                "Destination": "/var/run/docker.sock"
            }
        ]
    });
    assert_eq!(
        docker::resolve_host_socket_path(&rootless_inspect, "/var/run/docker.sock"),
        "/run/user/1000/docker.sock"
    );
    assert_eq!(
        docker::resolve_host_socket_path(&rootless_inspect, "/var//run/./docker.sock/"),
        "/run/user/1000/docker.sock"
    );
    assert_eq!(
        docker::resolve_host_socket_path(&rootless_inspect, "/custom/unmatched.sock"),
        "/custom/unmatched.sock"
    );

    let no_mounts = json!({});
    assert_eq!(
        docker::resolve_host_socket_path(&no_mounts, "/var/run/docker.sock"),
        "/var/run/docker.sock"
    );
}

#[test]
fn test_build_helper_container_payload_image_and_host_socket_bind() {
    let runtime = docker::DockerRuntimeInfo {
        container_id: "cid_old_123456".to_string(),
        container_name: "strmflow".to_string(),
        current_image: "ghcr.io/ringopipe/strmflow:dev".to_string(),
        current_image_id: "sha256:currentimageid0001".to_string(),
        host_socket_path: "/run/user/1000/docker.sock".to_string(),
        compose_project: Some("strmflow".to_string()),
    };
    let payload =
        docker::build_helper_container_payload(&runtime, "ghcr.io/ringopipe/strmflow:0.1.0");
    assert_eq!(
        payload.get("Image").and_then(Value::as_str),
        Some("sha256:currentimageid0001")
    );
    assert_eq!(
        payload.get("Cmd"),
        Some(&json!([
            "--docker-self-update",
            "--container-id",
            "cid_old_123456",
            "--image",
            "ghcr.io/ringopipe/strmflow:0.1.0"
        ]))
    );
    assert_eq!(
        payload.pointer("/HostConfig/AutoRemove"),
        Some(&json!(false))
    );
    assert_eq!(
        payload.pointer("/HostConfig/Binds"),
        Some(&json!(["/run/user/1000/docker.sock:/var/run/docker.sock"]))
    );

    // Fallback to current_image when current_image_id is empty.
    let runtime_no_id = docker::DockerRuntimeInfo {
        current_image_id: String::new(),
        ..runtime
    };
    let fallback_payload =
        docker::build_helper_container_payload(&runtime_no_id, "ghcr.io/ringopipe/strmflow:latest");
    assert_eq!(
        fallback_payload.get("Image").and_then(Value::as_str),
        Some("ghcr.io/ringopipe/strmflow:dev")
    );
    assert_eq!(
        fallback_payload.pointer("/HostConfig/AutoRemove"),
        Some(&json!(false))
    );
}

#[test]
fn test_build_helper_container_payload_disables_autoremove_and_forwards_log_env() {
    let runtime = docker::DockerRuntimeInfo {
        container_id: "cid_old_123456".to_string(),
        container_name: "strmflow".to_string(),
        current_image: "ghcr.io/ringopipe/strmflow:dev".to_string(),
        current_image_id: "sha256:currentimageid0001".to_string(),
        host_socket_path: "/var/run/docker.sock".to_string(),
        compose_project: None,
    };

    let default_payload = docker::build_helper_container_payload_with_env(
        &runtime,
        "ghcr.io/ringopipe/strmflow:latest",
        None,
        None,
    );
    assert_eq!(
        default_payload.pointer("/HostConfig/AutoRemove"),
        Some(&json!(false))
    );
    assert_eq!(
        default_payload.pointer("/HostConfig/RestartPolicy"),
        Some(&json!({
            "Name": "on-failure",
            "MaximumRetryCount": 3
        }))
    );
    assert_eq!(
        default_payload.pointer("/Labels/io.strmflow.role"),
        Some(&json!("docker-self-update-helper"))
    );
    assert_eq!(
        default_payload.pointer("/Labels/io.strmflow.target-container-id"),
        Some(&json!("cid_old_123456"))
    );
    assert_eq!(
        default_payload.get("Env"),
        Some(&json!([
            "STRMFLOW_LOG_FORMAT=text",
            "STRMFLOW_LOG_LEVEL=info"
        ]))
    );

    let forwarded_payload = docker::build_helper_container_payload_with_env(
        &runtime,
        "ghcr.io/ringopipe/strmflow:latest",
        Some(" json "),
        Some(" debug "),
    );
    assert_eq!(
        forwarded_payload.get("Env"),
        Some(&json!([
            "STRMFLOW_LOG_FORMAT=json",
            "STRMFLOW_LOG_LEVEL=debug"
        ]))
    );

    let blank_payload = docker::build_helper_container_payload_with_env(
        &runtime,
        "ghcr.io/ringopipe/strmflow:latest",
        Some("   "),
        Some(""),
    );
    assert_eq!(
        blank_payload.get("Env"),
        Some(&json!([
            "STRMFLOW_LOG_FORMAT=text",
            "STRMFLOW_LOG_LEVEL=info"
        ]))
    );
}

#[test]
fn test_derive_original_name_from_rollback() {
    assert_eq!(
        docker::derive_original_name_from_rollback(
            "/strmflow-rollback-0123456789abcdef0123456789abcdef"
        ),
        Some("strmflow")
    );
    assert_eq!(
        docker::derive_original_name_from_rollback(
            "my-app-rollback-deadbeef1234567890abcdef12345678"
        ),
        Some("my-app")
    );
    assert_eq!(
        docker::derive_original_name_from_rollback("/strmflow"),
        None
    );
    assert_eq!(
        docker::derive_original_name_from_rollback("-rollback-0123456789abcdef0123456789abcdef"),
        None
    );
    assert_eq!(
        docker::derive_original_name_from_rollback("strmflow-rollback-"),
        None
    );
    assert_eq!(
        docker::derive_original_name_from_rollback("app-rollback-1"),
        None
    );
    assert_eq!(
        docker::derive_original_name_from_rollback("/strmflow-rollback-deadbeef1234"),
        None
    );
    assert_eq!(
        docker::derive_original_name_from_rollback(
            "strmflow-rollback-zzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzz"
        ),
        None
    );
}

#[cfg(unix)]
mod docker_mock_socket_tests {
    use super::*;
    use std::path::PathBuf;
    use std::sync::{Arc, Mutex};
    use std::time::Duration;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::UnixListener;

    #[derive(Debug, Clone)]
    struct RecordedRequest {
        method: String,
        path: String,
        headers: Vec<(String, String)>,
        body: Vec<u8>,
    }

    type MockHandler = Arc<dyn Fn(&RecordedRequest) -> (u16, Vec<u8>) + Send + Sync>;

    struct MockDockerServer {
        socket_path: PathBuf,
        requests: Arc<Mutex<Vec<RecordedRequest>>>,
        handle: tokio::task::JoinHandle<()>,
        _temp_dir: tempfile::TempDir,
    }

    impl Drop for MockDockerServer {
        fn drop(&mut self) {
            self.handle.abort();
        }
    }

    impl MockDockerServer {
        async fn start(handler: MockHandler) -> Self {
            let temp_dir = tempfile::tempdir().expect("create tempdir for mock docker socket");
            let socket_path = temp_dir.path().join("docker.sock");
            let listener = UnixListener::bind(&socket_path).expect("bind mock unix socket");
            let requests = Arc::new(Mutex::new(Vec::new()));
            let reqs_clone = Arc::clone(&requests);

            let handle = tokio::spawn(async move {
                while let Ok((mut stream, _)) = listener.accept().await {
                    let handler = Arc::clone(&handler);
                    let reqs = Arc::clone(&reqs_clone);
                    tokio::spawn(async move {
                        let mut buf = Vec::new();
                        let mut chunk = [0u8; 4096];
                        let mut header_end = None;
                        let mut content_length = 0usize;

                        loop {
                            let Ok(n) = stream.read(&mut chunk).await else {
                                return;
                            };
                            if n == 0 {
                                break;
                            }
                            buf.extend_from_slice(&chunk[..n]);
                            if header_end.is_none() {
                                if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                                    header_end = Some(pos);
                                    let hdr = String::from_utf8_lossy(&buf[..pos]);
                                    for line in hdr.lines().skip(1) {
                                        if let Some((k, v)) = line.split_once(':') {
                                            if k.trim().eq_ignore_ascii_case("content-length") {
                                                content_length =
                                                    v.trim().parse::<usize>().unwrap_or(0);
                                            }
                                        }
                                    }
                                }
                            }
                            if let Some(pos) = header_end {
                                if buf.len() >= pos + 4 + content_length {
                                    break;
                                }
                            }
                        }

                        let Some(pos) = header_end else {
                            return;
                        };
                        let hdr = String::from_utf8_lossy(&buf[..pos]);
                        let mut hdr_lines = hdr.lines();
                        let mut first_line = hdr_lines.next().unwrap_or("").split_whitespace();
                        let method = first_line.next().unwrap_or("").to_string();
                        let path = first_line.next().unwrap_or("").to_string();
                        let headers: Vec<(String, String)> = hdr_lines
                            .filter_map(|line| {
                                line.split_once(':').map(|(k, v)| {
                                    (k.trim().to_ascii_lowercase(), v.trim().to_string())
                                })
                            })
                            .collect();
                        let body = buf[pos + 4..].to_vec();

                        let recorded = RecordedRequest {
                            method,
                            path,
                            headers,
                            body,
                        };
                        let (status, resp_body) = handler(&recorded);
                        reqs.lock().expect("lock recorded requests").push(recorded);

                        let reason = match status {
                            200 => "OK",
                            201 => "Created",
                            204 => "No Content",
                            304 => "Not Modified",
                            404 => "Not Found",
                            _ => "Internal Server Error",
                        };
                        let resp_head = if status == 204 || status == 304 {
                            format!(
                                "HTTP/1.1 {} {}\r\nConnection: close\r\n\r\n",
                                status, reason
                            )
                        } else {
                            format!(
                                "HTTP/1.1 {} {}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                                status,
                                reason,
                                resp_body.len()
                            )
                        };
                        let _ = stream.write_all(resp_head.as_bytes()).await;
                        if status != 204 && status != 304 && !resp_body.is_empty() {
                            let _ = stream.write_all(&resp_body).await;
                        }
                        let _ = stream.shutdown().await;
                    });
                }
            });

            Self {
                socket_path,
                requests,
                handle,
                _temp_dir: temp_dir,
            }
        }

        fn socket_str(&self) -> String {
            self.socket_path.to_string_lossy().to_string()
        }

        fn recorded(&self) -> Vec<RecordedRequest> {
            self.requests.lock().expect("lock recorded").clone()
        }
    }

    fn fast_timings() -> docker::HelperTimings {
        docker::HelperTimings {
            pre_stop_delay: Duration::ZERO,
            health_poll_interval: Duration::ZERO,
            health_max_attempts: 3,
            no_healthcheck_consecutive_checks: 3,
            stop_inspect_timeout: Duration::from_secs(5),
            create_timeout: Duration::from_secs(5),
        }
    }

    fn multi_network_inspect(running: bool) -> Value {
        json!({
            "Id": "oldcid123456",
            "Name": "/strmflow",
            "State": { "Running": running },
            "Config": {
                "Hostname": "oldcid1234",
                "Image": "ghcr.io/ringopipe/strmflow:0.2.0"
            },
            "HostConfig": {
                "NetworkMode": "primary_net"
            },
            "NetworkSettings": {
                "Networks": {
                    "alpha_net": {
                        "IPAMConfig": { "IPv4Address": "172.30.0.10" },
                        "Aliases": ["strmflow-alpha", "oldcid1234"]
                    },
                    "primary_net": {
                        "IPAMConfig": { "IPv4Address": "172.28.0.6" },
                        "Aliases": ["strmflow", "oldcid1234"]
                    },
                    "zeta_net": {
                        "Aliases": ["strmflow-zeta"]
                    }
                }
            }
        })
    }

    #[tokio::test]
    async fn test_helper_multi_network_staged_connect_order_and_cleanup() {
        let stopped = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let stopped_clone = Arc::clone(&stopped);
        let server = MockDockerServer::start(Arc::new(move |req| {
            match (req.method.as_str(), req.path.as_str()) {
                ("GET", "/containers/oldcid123456/json") => {
                    let is_running = !stopped_clone.load(std::sync::atomic::Ordering::SeqCst);
                    (
                        200,
                        serde_json::to_vec(&multi_network_inspect(is_running)).unwrap(),
                    )
                }
                ("POST", "/containers/oldcid123456/stop?t=25") => {
                    stopped_clone.store(true, std::sync::atomic::Ordering::SeqCst);
                    (204, Vec::new())
                }
                ("POST", p)
                    if p.starts_with(
                        "/containers/oldcid123456/rename?name=strmflow%2Drollback%2D",
                    ) =>
                {
                    (204, Vec::new())
                }
                ("POST", "/containers/create?name=strmflow") => (
                    201,
                    serde_json::to_vec(&json!({ "Id": "newcid999999" })).unwrap(),
                ),
                ("POST", "/networks/alpha%5Fnet/connect")
                | ("POST", "/networks/zeta%5Fnet/connect") => (200, Vec::new()),
                ("POST", "/containers/newcid999999/start") => (204, Vec::new()),
                ("GET", "/containers/newcid999999/json") => (
                    200,
                    serde_json::to_vec(&json!({
                        "State": { "Running": true, "Health": { "Status": "healthy" } }
                    }))
                    .unwrap(),
                ),
                ("DELETE", "/containers/oldcid123456?force=true") => (204, Vec::new()),
                other => panic!("unexpected mock docker request: {:?}", other),
            }
        }))
        .await;

        docker::run_docker_self_update_helper_with_timings(
            &server.socket_str(),
            "oldcid123456",
            "ghcr.io/ringopipe/strmflow:latest",
            fast_timings(),
        )
        .await
        .expect("multi-network helper should succeed");

        let reqs = server.recorded();
        let summary: Vec<(&str, &str)> = reqs
            .iter()
            .map(|r| (r.method.as_str(), r.path.as_str()))
            .collect();

        assert_eq!(summary[0], ("GET", "/containers/oldcid123456/json"));
        assert_eq!(summary[1], ("POST", "/containers/oldcid123456/stop?t=25"));
        assert_eq!(summary[2], ("GET", "/containers/oldcid123456/json"));
        assert!(summary[3]
            .1
            .starts_with("/containers/oldcid123456/rename?name=strmflow%2Drollback%2D"));
        assert_eq!(summary[4], ("POST", "/containers/create?name=strmflow"));
        assert_eq!(summary[5], ("POST", "/networks/alpha%5Fnet/connect"));
        assert_eq!(summary[6], ("POST", "/networks/zeta%5Fnet/connect"));
        assert_eq!(summary[7], ("POST", "/containers/newcid999999/start"));
        assert_eq!(summary[8], ("GET", "/containers/newcid999999/json"));
        assert_eq!(
            summary[9],
            ("DELETE", "/containers/oldcid123456?force=true")
        );

        let create_body: Value = serde_json::from_slice(&reqs[4].body).unwrap();
        let endpoints = create_body
            .pointer("/NetworkingConfig/EndpointsConfig")
            .and_then(Value::as_object)
            .unwrap();
        assert_eq!(endpoints.len(), 1);
        assert!(endpoints.contains_key("primary_net"));

        let alpha_connect: Value = serde_json::from_slice(&reqs[5].body).unwrap();
        assert_eq!(alpha_connect["Container"], json!("newcid999999"));
        assert_eq!(
            alpha_connect.pointer("/EndpointConfig/IPAMConfig/IPv4Address"),
            Some(&json!("172.30.0.10"))
        );
        assert_eq!(
            alpha_connect.pointer("/EndpointConfig/Aliases"),
            Some(&json!(["strmflow-alpha"]))
        );
    }

    #[tokio::test]
    async fn test_helper_aborts_before_rename_on_stop_failure_or_still_running() {
        // Case A: stop returns HTTP 500.
        let server_500 = MockDockerServer::start(Arc::new(|req| {
            match (req.method.as_str(), req.path.as_str()) {
                ("GET", "/containers/oldcid123456/json") => (
                    200,
                    serde_json::to_vec(&multi_network_inspect(true)).unwrap(),
                ),
                ("POST", "/containers/oldcid123456/stop?t=25") => {
                    (500, b"daemon stop error".to_vec())
                }
                other => panic!("should have aborted before {:?}", other),
            }
        }))
        .await;

        let res = docker::run_docker_self_update_helper_with_timings(
            &server_500.socket_str(),
            "oldcid123456",
            "ghcr.io/ringopipe/strmflow:latest",
            fast_timings(),
        )
        .await;
        assert_eq!(docker::HelperOutcome::process_exit_code(&res), 0);
        let outcome = res.expect("stop 500 should abort cleanly with exit code 0");
        match outcome {
            docker::HelperOutcome::Aborted(msg) => assert!(msg.contains("500"), "got: {}", msg),
            other => panic!("expected Aborted outcome, got {:?}", other),
        }
        assert!(server_500
            .recorded()
            .iter()
            .all(|r| !r.path.contains("/rename") && !r.path.contains("/create")));

        // Case B: stop returns 204 but post-stop inspect reports State.Running == true.
        let server_running = MockDockerServer::start(Arc::new(|req| {
            match (req.method.as_str(), req.path.as_str()) {
                ("GET", "/containers/oldcid123456/json") => (
                    200,
                    serde_json::to_vec(&multi_network_inspect(true)).unwrap(),
                ),
                ("POST", "/containers/oldcid123456/stop?t=25") => (204, Vec::new()),
                other => panic!("should have aborted before {:?}", other),
            }
        }))
        .await;

        let res = docker::run_docker_self_update_helper_with_timings(
            &server_running.socket_str(),
            "oldcid123456",
            "ghcr.io/ringopipe/strmflow:latest",
            fast_timings(),
        )
        .await;
        assert_eq!(docker::HelperOutcome::process_exit_code(&res), 0);
        let outcome = res.expect("still-running container should abort cleanly with exit code 0");
        match outcome {
            docker::HelperOutcome::Aborted(msg) => {
                assert!(msg.contains("State.Running"), "got: {}", msg)
            }
            other => panic!("expected Aborted outcome, got {:?}", other),
        }
        assert!(server_running
            .recorded()
            .iter()
            .all(|r| !r.path.contains("/rename")
                && !r.path.contains("/create")
                && !r.path.contains("/start")));

        // Case C: stop returns 304 (already stopped) and inspect confirms Running == false.
        let server_304 = MockDockerServer::start(Arc::new(|req| {
            match (req.method.as_str(), req.path.as_str()) {
                ("GET", "/containers/oldcid123456/json") => (
                    200,
                    serde_json::to_vec(&multi_network_inspect(false)).unwrap(),
                ),
                ("POST", "/containers/oldcid123456/stop?t=25") => (304, Vec::new()),
                ("POST", p) if p.starts_with("/containers/oldcid123456/rename?name=") => {
                    (204, Vec::new())
                }
                ("POST", "/containers/create?name=strmflow") => (
                    201,
                    serde_json::to_vec(&json!({ "Id": "newcid304" })).unwrap(),
                ),
                ("POST", "/networks/alpha%5Fnet/connect")
                | ("POST", "/networks/zeta%5Fnet/connect") => (200, Vec::new()),
                ("POST", "/containers/newcid304/start") => (204, Vec::new()),
                ("GET", "/containers/newcid304/json") => (
                    200,
                    serde_json::to_vec(&json!({ "State": { "Running": true } })).unwrap(),
                ),
                ("DELETE", "/containers/oldcid123456?force=true") => (204, Vec::new()),
                other => panic!("unexpected request: {:?}", other),
            }
        }))
        .await;

        docker::run_docker_self_update_helper_with_timings(
            &server_304.socket_str(),
            "oldcid123456",
            "ghcr.io/ringopipe/strmflow:latest",
            fast_timings(),
        )
        .await
        .expect("304 already stopped should proceed");
    }

    #[tokio::test]
    async fn test_helper_rolls_back_on_create_parse_errors() {
        for (label, create_body) in [
            ("malformed_json", b"not-valid-json".to_vec()),
            (
                "missing_id",
                serde_json::to_vec(&json!({ "Warnings": [] })).unwrap(),
            ),
        ] {
            let body_clone = create_body.clone();
            let server = MockDockerServer::start(Arc::new(move |req| {
                match (req.method.as_str(), req.path.as_str()) {
                    ("GET", "/containers/oldcid123456/json") => (
                        200,
                        serde_json::to_vec(&multi_network_inspect(false)).unwrap(),
                    ),
                    ("POST", "/containers/oldcid123456/stop?t=25") => (204, Vec::new()),
                    ("POST", p) if p.starts_with("/containers/oldcid123456/rename?name=") => {
                        (204, Vec::new())
                    }
                    ("POST", "/containers/create?name=strmflow") => (201, body_clone.clone()),
                    ("GET", "/containers/strmflow/json") => (404, b"no such container".to_vec()),
                    ("POST", "/containers/oldcid123456/start") => (204, Vec::new()),
                    other => panic!("unexpected request in {}: {:?}", label, other),
                }
            }))
            .await;

            let res = docker::run_docker_self_update_helper_with_timings(
                &server.socket_str(),
                "oldcid123456",
                "ghcr.io/ringopipe/strmflow:latest",
                fast_timings(),
            )
            .await;
            assert_eq!(docker::HelperOutcome::process_exit_code(&res), 0);
            match res.expect("create parse error should recover via rollback and exit 0") {
                docker::HelperOutcome::RecoveredRollback(msg) => {
                    assert!(msg.contains("已自动回滚原容器"), "got: {}", msg)
                }
                other => panic!("expected RecoveredRollback, got {:?}", other),
            }

            let reqs = server.recorded();
            assert!(
                reqs.iter().any(|r| r.method == "POST"
                    && r.path == "/containers/oldcid123456/rename?name=strmflow"),
                "{}: must rename old container back",
                label
            );
            assert!(
                reqs.iter()
                    .any(|r| r.method == "POST" && r.path == "/containers/oldcid123456/start"),
                "{}: must restart old container",
                label
            );
        }
    }

    #[tokio::test]
    async fn test_helper_rolls_back_and_cleans_up_on_network_start_and_health_errors() {
        #[derive(Clone, Copy)]
        enum FailStage {
            NetworkConnect,
            Start,
            Healthcheck,
        }

        for stage in [
            FailStage::NetworkConnect,
            FailStage::Start,
            FailStage::Healthcheck,
        ] {
            let server = MockDockerServer::start(Arc::new(move |req| {
                match (req.method.as_str(), req.path.as_str()) {
                    ("GET", "/containers/oldcid123456/json") => (
                        200,
                        serde_json::to_vec(&multi_network_inspect(false)).unwrap(),
                    ),
                    ("POST", "/containers/oldcid123456/stop?t=25") => (204, Vec::new()),
                    ("POST", p) if p.starts_with("/containers/oldcid123456/rename?name=") => {
                        (204, Vec::new())
                    }
                    ("POST", "/containers/create?name=strmflow") => (
                        201,
                        serde_json::to_vec(&json!({ "Id": "newcidfail" })).unwrap(),
                    ),
                    ("POST", "/networks/alpha%5Fnet/connect") => match stage {
                        FailStage::NetworkConnect => (500, b"network connect failed".to_vec()),
                        _ => (200, Vec::new()),
                    },
                    ("POST", "/networks/zeta%5Fnet/connect") => (200, Vec::new()),
                    ("POST", "/containers/newcidfail/start") => match stage {
                        FailStage::Start => (500, b"port conflict".to_vec()),
                        _ => (204, Vec::new()),
                    },
                    ("GET", "/containers/newcidfail/json") => (
                        200,
                        serde_json::to_vec(&json!({
                            "State": { "Running": true, "Health": { "Status": "unhealthy" } }
                        }))
                        .unwrap(),
                    ),
                    ("DELETE", "/containers/newcidfail?force=true") => (204, Vec::new()),
                    ("POST", "/containers/oldcid123456/start") => (204, Vec::new()),
                    other => panic!("unexpected request: {:?}", other),
                }
            }))
            .await;

            let res = docker::run_docker_self_update_helper_with_timings(
                &server.socket_str(),
                "oldcid123456",
                "ghcr.io/ringopipe/strmflow:latest",
                fast_timings(),
            )
            .await;
            assert_eq!(docker::HelperOutcome::process_exit_code(&res), 0);
            match res.expect("post-rename failure should recover via rollback and exit 0") {
                docker::HelperOutcome::RecoveredRollback(msg) => {
                    assert!(msg.contains("已自动回滚原容器"), "got: {}", msg)
                }
                other => panic!("expected RecoveredRollback, got {:?}", other),
            }

            let reqs = server.recorded();
            assert!(reqs
                .iter()
                .any(|r| r.method == "DELETE" && r.path == "/containers/newcidfail?force=true"));
            assert!(reqs.iter().any(|r| {
                r.method == "POST" && r.path == "/containers/oldcid123456/rename?name=strmflow"
            }));
            assert!(reqs
                .iter()
                .any(|r| r.method == "POST" && r.path == "/containers/oldcid123456/start"));
            if matches!(stage, FailStage::NetworkConnect) {
                assert!(reqs
                    .iter()
                    .all(|r| r.path != "/containers/newcidfail/start"));
            }
        }
    }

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

    async fn spawn_raw_socket_server(
        responses: Vec<Vec<Vec<u8>>>,
    ) -> (tempfile::TempDir, String, tokio::task::JoinHandle<()>) {
        let temp_dir = tempfile::tempdir().expect("create tempdir for raw unix socket");
        let socket_path = temp_dir.path().join("raw-docker.sock");
        let listener = UnixListener::bind(&socket_path).expect("bind raw unix socket");
        let sock_str = socket_path.to_string_lossy().to_string();
        let handle = tokio::spawn(async move {
            for fragments in responses {
                let Ok((mut stream, _)) = listener.accept().await else {
                    break;
                };
                let mut req_buf = [0u8; 2048];
                let _ = stream.read(&mut req_buf).await;
                for frag in fragments {
                    if stream.write_all(&frag).await.is_err() {
                        break;
                    }
                    let _ = stream.flush().await;
                    tokio::task::yield_now().await;
                }
                let _ = stream.shutdown().await;
            }
        });
        (temp_dir, sock_str, handle)
    }

    #[tokio::test]
    async fn test_docker_request_fragmented_reads_interim_1xx_and_head() {
        let interim_chunked = b"HTTP/1.1 100 Continue\r\n\r\nHTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n5;ext=1\r\nhello\r\n6\r\n world\r\n0\r\nX-Trailer: ok\r\n\r\n";
        let byte_by_byte: Vec<Vec<u8>> = interim_chunked.iter().map(|&b| vec![b]).collect();
        let head_fragments = vec![
            b"HTTP/1.1 200 OK\r\nContent-Length: 4096\r\n".to_vec(),
            b"\r\n".to_vec(),
        ];

        let (_tmp, sock, handle) =
            spawn_raw_socket_server(vec![byte_by_byte, head_fragments]).await;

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
    async fn test_helper_no_healthcheck_requires_consecutive_running_checks() {
        let polls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let polls_srv = Arc::clone(&polls);
        let server = MockDockerServer::start(Arc::new(move |req| {
            match (req.method.as_str(), req.path.as_str()) {
                ("GET", "/containers/oldcid123456/json") => (
                    200,
                    serde_json::to_vec(&multi_network_inspect(false)).unwrap(),
                ),
                ("POST", "/containers/oldcid123456/stop?t=25") => (204, Vec::new()),
                ("POST", p) if p.starts_with("/containers/oldcid123456/rename?name=") => {
                    (204, Vec::new())
                }
                ("POST", "/containers/create?name=strmflow") => (
                    201,
                    serde_json::to_vec(&json!({ "Id": "newcidcrash" })).unwrap(),
                ),
                ("POST", "/networks/alpha%5Fnet/connect")
                | ("POST", "/networks/zeta%5Fnet/connect") => (200, Vec::new()),
                ("POST", "/containers/newcidcrash/start") => (204, Vec::new()),
                ("GET", "/containers/newcidcrash/json") => {
                    let count = polls_srv.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                    let running = count == 0;
                    (
                        200,
                        serde_json::to_vec(&json!({ "State": { "Running": running } })).unwrap(),
                    )
                }
                ("DELETE", "/containers/newcidcrash?force=true") => (204, Vec::new()),
                ("POST", "/containers/oldcid123456/start") => (204, Vec::new()),
                other => panic!("unexpected request: {:?}", other),
            }
        }))
        .await;

        let res = docker::run_docker_self_update_helper_with_timings(
            &server.socket_str(),
            "oldcid123456",
            "ghcr.io/ringopipe/strmflow:latest",
            fast_timings(),
        )
        .await;
        assert_eq!(docker::HelperOutcome::process_exit_code(&res), 0);
        match res.expect("container crashing on second poll should rollback cleanly and exit 0") {
            docker::HelperOutcome::RecoveredRollback(msg) => {
                assert!(msg.contains("已自动回滚原容器"), "got: {}", msg)
            }
            other => panic!("expected RecoveredRollback, got {:?}", other),
        }
        assert_eq!(polls.load(std::sync::atomic::Ordering::SeqCst), 2);
        assert!(server
            .recorded()
            .iter()
            .any(|r| r.method == "POST" && r.path == "/containers/oldcid123456/start"));
    }

    #[tokio::test]
    async fn test_helper_surfaces_rollback_rename_and_start_errors() {
        let server = MockDockerServer::start(Arc::new(|req| {
            match (req.method.as_str(), req.path.as_str()) {
                ("GET", "/containers/oldcid123456/json") => (
                    200,
                    serde_json::to_vec(&multi_network_inspect(false)).unwrap(),
                ),
                ("POST", "/containers/oldcid123456/stop?t=25") => (204, Vec::new()),
                ("POST", p)
                    if p.starts_with(
                        "/containers/oldcid123456/rename?name=strmflow%2Drollback%2D",
                    ) =>
                {
                    (204, Vec::new())
                }
                ("POST", "/containers/create?name=strmflow") => (500, b"create failure".to_vec()),
                ("GET", "/containers/strmflow/json") => (404, b"no such container".to_vec()),
                ("POST", "/containers/oldcid123456/rename?name=strmflow") => {
                    (500, b"rename conflict".to_vec())
                }
                ("POST", "/containers/oldcid123456/start") => {
                    (500, b"start daemon failure".to_vec())
                }
                other => panic!("unexpected request: {:?}", other),
            }
        }))
        .await;

        let err = docker::run_docker_self_update_helper_with_timings(
            &server.socket_str(),
            "oldcid123456",
            "ghcr.io/ringopipe/strmflow:latest",
            fast_timings(),
        )
        .await
        .expect_err("failed deploy with failed rollback must surface both errors");
        let msg = err.to_string();
        assert!(
            msg.contains("创建新容器失败"),
            "missing deploy error: {}",
            msg
        );
        assert!(
            msg.contains("自动回滚原容器失败"),
            "missing rollback error marker: {}",
            msg
        );
        assert!(
            msg.contains("rename conflict"),
            "missing rename error: {}",
            msg
        );
        assert!(
            msg.contains("start daemon failure"),
            "missing start error: {}",
            msg
        );
        assert!(
            !msg.contains("已自动回滚原容器"),
            "must not claim rollback succeeded: {}",
            msg
        );
    }

    #[tokio::test]
    async fn test_helper_rollback_surfaces_failed_replacement_delete_and_accepts_404_and_304() {
        // Failed replacement DELETE (HTTP 500) must surface as a rollback failure.
        let server_del_500 = MockDockerServer::start(Arc::new(|req| {
            match (req.method.as_str(), req.path.as_str()) {
                ("GET", "/containers/oldcid123456/json") => (
                    200,
                    serde_json::to_vec(&multi_network_inspect(false)).unwrap(),
                ),
                ("POST", "/containers/oldcid123456/stop?t=25") => (204, Vec::new()),
                ("POST", p) if p.starts_with("/containers/oldcid123456/rename?name=") => {
                    (204, Vec::new())
                }
                ("POST", "/containers/create?name=strmflow") => (
                    201,
                    serde_json::to_vec(&json!({ "Id": "newcid_del500" })).unwrap(),
                ),
                ("POST", "/networks/alpha%5Fnet/connect")
                | ("POST", "/networks/zeta%5Fnet/connect") => (200, Vec::new()),
                ("POST", "/containers/newcid%5Fdel500/start") => (500, b"port conflict".to_vec()),
                ("DELETE", "/containers/newcid%5Fdel500?force=true") => {
                    (500, b"removal busy".to_vec())
                }
                ("POST", "/containers/oldcid123456/start") => (204, Vec::new()),
                other => panic!("unexpected request: {:?}", other),
            }
        }))
        .await;

        let err = docker::run_docker_self_update_helper_with_timings(
            &server_del_500.socket_str(),
            "oldcid123456",
            "ghcr.io/ringopipe/strmflow:latest",
            fast_timings(),
        )
        .await
        .expect_err("failed replacement delete must fail rollback");
        let msg = err.to_string();
        assert!(msg.contains("删除失败的新容器"), "got: {}", msg);
        assert!(msg.contains("removal busy"), "got: {}", msg);
        assert!(msg.contains("自动回滚原容器失败"), "got: {}", msg);
        assert!(!msg.contains("已自动回滚原容器"), "got: {}", msg);

        // DELETE 404 (already absent) and rollback start 304 (already started) are accepted as success.
        let server_404_304 = MockDockerServer::start(Arc::new(|req| {
            match (req.method.as_str(), req.path.as_str()) {
                ("GET", "/containers/oldcid123456/json") => (
                    200,
                    serde_json::to_vec(&multi_network_inspect(false)).unwrap(),
                ),
                ("POST", "/containers/oldcid123456/stop?t=25") => (204, Vec::new()),
                ("POST", p) if p.starts_with("/containers/oldcid123456/rename?name=") => {
                    (204, Vec::new())
                }
                ("POST", "/containers/create?name=strmflow") => (
                    201,
                    serde_json::to_vec(&json!({ "Id": "newcid_404" })).unwrap(),
                ),
                ("POST", "/networks/alpha%5Fnet/connect")
                | ("POST", "/networks/zeta%5Fnet/connect") => (200, Vec::new()),
                ("POST", "/containers/newcid%5F404/start") => (500, b"port conflict".to_vec()),
                ("DELETE", "/containers/newcid%5F404?force=true") => (404, b"not found".to_vec()),
                ("POST", "/containers/oldcid123456/start") => (304, Vec::new()),
                other => panic!("unexpected request: {:?}", other),
            }
        }))
        .await;

        let res = docker::run_docker_self_update_helper_with_timings(
            &server_404_304.socket_str(),
            "oldcid123456",
            "ghcr.io/ringopipe/strmflow:latest",
            fast_timings(),
        )
        .await;
        assert_eq!(docker::HelperOutcome::process_exit_code(&res), 0);
        match res.expect("start failure should roll back cleanly on 404/304 and exit 0") {
            docker::HelperOutcome::RecoveredRollback(msg) => {
                assert!(msg.contains("已自动回滚原容器"), "got: {}", msg);
                assert!(!msg.contains("自动回滚原容器失败"), "got: {}", msg);
            }
            other => panic!("expected RecoveredRollback, got {:?}", other),
        }
    }

    #[tokio::test]
    async fn test_helper_rollback_reports_single_step_rename_or_start_failure() {
        for (fail_rename, fail_start, expected_fragment) in [
            (true, false, "恢复原容器名称失败"),
            (false, true, "启动原容器失败"),
        ] {
            let server = MockDockerServer::start(Arc::new(move |req| {
                match (req.method.as_str(), req.path.as_str()) {
                    ("GET", "/containers/oldcid123456/json") => (
                        200,
                        serde_json::to_vec(&multi_network_inspect(false)).unwrap(),
                    ),
                    ("POST", "/containers/oldcid123456/stop?t=25") => (204, Vec::new()),
                    ("POST", p)
                        if p.starts_with(
                            "/containers/oldcid123456/rename?name=strmflow%2Drollback%2D",
                        ) =>
                    {
                        (204, Vec::new())
                    }
                    ("POST", "/containers/create?name=strmflow") => {
                        (500, b"create failure".to_vec())
                    }
                    ("GET", "/containers/strmflow/json") => (404, b"no such container".to_vec()),
                    ("POST", "/containers/oldcid123456/rename?name=strmflow") => {
                        if fail_rename {
                            (409, b"name already in use".to_vec())
                        } else {
                            (204, Vec::new())
                        }
                    }
                    ("POST", "/containers/oldcid123456/start") => {
                        if fail_start {
                            (500, b"cannot start container".to_vec())
                        } else {
                            (204, Vec::new())
                        }
                    }
                    other => panic!("unexpected request: {:?}", other),
                }
            }))
            .await;

            let err = docker::run_docker_self_update_helper_with_timings(
                &server.socket_str(),
                "oldcid123456",
                "ghcr.io/ringopipe/strmflow:latest",
                fast_timings(),
            )
            .await
            .expect_err("single rollback step failure must not claim rollback succeeded");
            let msg = err.to_string();
            assert!(msg.contains("自动回滚原容器失败"), "got: {}", msg);
            assert!(msg.contains(expected_fragment), "got: {}", msg);
            assert!(!msg.contains("已自动回滚原容器"), "got: {}", msg);
        }
    }

    #[tokio::test]
    async fn test_helper_rename_failure_recovery_reports_restart_success_and_failure() {
        // Rename fails, restart succeeds (304 already started).
        let server_recovered = MockDockerServer::start(Arc::new(|req| {
            match (req.method.as_str(), req.path.as_str()) {
                ("GET", "/containers/oldcid123456/json") => (
                    200,
                    serde_json::to_vec(&multi_network_inspect(false)).unwrap(),
                ),
                ("POST", "/containers/oldcid123456/stop?t=25") => (204, Vec::new()),
                ("POST", p)
                    if p.starts_with(
                        "/containers/oldcid123456/rename?name=strmflow%2Drollback%2D",
                    ) =>
                {
                    (409, b"rename denied".to_vec())
                }
                ("POST", "/containers/oldcid123456/start") => (304, Vec::new()),
                other => panic!("unexpected request: {:?}", other),
            }
        }))
        .await;

        let res = docker::run_docker_self_update_helper_with_timings(
            &server_recovered.socket_str(),
            "oldcid123456",
            "ghcr.io/ringopipe/strmflow:latest",
            fast_timings(),
        )
        .await;
        assert_eq!(docker::HelperOutcome::process_exit_code(&res), 0);
        match res.expect("rename failure with verified restart should exit 0") {
            docker::HelperOutcome::RecoveredRollback(msg) => {
                assert!(msg.contains("rename denied"), "got: {}", msg);
                assert!(msg.contains("已恢复原容器运行"), "got: {}", msg);
                assert!(!msg.contains("恢复原容器运行失败"), "got: {}", msg);
            }
            other => panic!("expected RecoveredRollback, got {:?}", other),
        }

        // Rename fails and recovery start also fails (HTTP 500).
        let server_stopped = MockDockerServer::start(Arc::new(|req| {
            match (req.method.as_str(), req.path.as_str()) {
                ("GET", "/containers/oldcid123456/json") => (
                    200,
                    serde_json::to_vec(&multi_network_inspect(false)).unwrap(),
                ),
                ("POST", "/containers/oldcid123456/stop?t=25") => (204, Vec::new()),
                ("POST", p)
                    if p.starts_with(
                        "/containers/oldcid123456/rename?name=strmflow%2Drollback%2D",
                    ) =>
                {
                    (409, b"rename denied".to_vec())
                }
                ("POST", "/containers/oldcid123456/start") => (500, b"daemon crashed".to_vec()),
                other => panic!("unexpected request: {:?}", other),
            }
        }))
        .await;

        let err = docker::run_docker_self_update_helper_with_timings(
            &server_stopped.socket_str(),
            "oldcid123456",
            "ghcr.io/ringopipe/strmflow:latest",
            fast_timings(),
        )
        .await
        .expect_err("rename + restart failure must report container remains stopped");
        let msg = err.to_string();
        assert!(msg.contains("rename denied"), "got: {}", msg);
        assert!(msg.contains("且恢复原容器运行失败"), "got: {}", msg);
        assert!(msg.contains("daemon crashed"), "got: {}", msg);
        assert!(!msg.contains("已恢复原容器运行"), "got: {}", msg);
    }

    #[tokio::test]
    async fn test_helper_post_cutover_cleanup_failure_warns_without_failing_update() {
        use std::io::Write;
        use tracing::instrument::WithSubscriber;

        #[derive(Clone)]
        struct SharedBufWriter(Arc<Mutex<Vec<u8>>>);

        struct BufGuard(Arc<Mutex<Vec<u8>>>);

        impl Write for BufGuard {
            fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
                self.0.lock().unwrap().extend_from_slice(buf);
                Ok(buf.len())
            }

            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }

        impl<'a> tracing_subscriber::fmt::MakeWriter<'a> for SharedBufWriter {
            type Writer = BufGuard;

            fn make_writer(&'a self) -> Self::Writer {
                BufGuard(Arc::clone(&self.0))
            }
        }

        let server = MockDockerServer::start(Arc::new(|req| {
            match (req.method.as_str(), req.path.as_str()) {
                ("GET", "/containers/oldcid123456/json") => (
                    200,
                    serde_json::to_vec(&multi_network_inspect(false)).unwrap(),
                ),
                ("POST", "/containers/oldcid123456/stop?t=25") => (204, Vec::new()),
                ("POST", p) if p.starts_with("/containers/oldcid123456/rename?name=") => {
                    (204, Vec::new())
                }
                ("POST", "/containers/create?name=strmflow") => (
                    201,
                    serde_json::to_vec(&json!({ "Id": "newcid_ok" })).unwrap(),
                ),
                ("POST", "/networks/alpha%5Fnet/connect")
                | ("POST", "/networks/zeta%5Fnet/connect") => (200, Vec::new()),
                ("POST", "/containers/newcid%5Fok/start") => (204, Vec::new()),
                ("GET", "/containers/newcid%5Fok/json") => (
                    200,
                    serde_json::to_vec(&json!({ "State": { "Running": true } })).unwrap(),
                ),
                ("DELETE", "/containers/oldcid123456?force=true") => {
                    (500, b"device or resource busy".to_vec())
                }
                other => panic!("unexpected request: {:?}", other),
            }
        }))
        .await;

        let captured = Arc::new(Mutex::new(Vec::new()));
        let subscriber = tracing_subscriber::fmt()
            .with_ansi(false)
            .with_max_level(tracing::Level::INFO)
            .with_writer(SharedBufWriter(Arc::clone(&captured)))
            .finish();

        docker::run_docker_self_update_helper_with_timings(
            &server.socket_str(),
            "oldcid123456",
            "ghcr.io/ringopipe/strmflow:latest",
            fast_timings(),
        )
        .with_subscriber(subscriber)
        .await
        .expect("post-cutover old container delete failure should warn without failing update");

        let logs = String::from_utf8_lossy(&captured.lock().unwrap()).to_string();
        assert!(logs.contains("WARN"), "expected WARN log, got:\n{}", logs);
        assert!(
            logs.contains("cleanup_old_container"),
            "expected cleanup_old_container stage in logs, got:\n{}",
            logs
        );
        assert!(
            logs.contains("device or resource busy"),
            "expected error body in warning log, got:\n{}",
            logs
        );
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
                        ("POST", p)
                            if p.starts_with("/containers/create?name=strmflow-updater-") =>
                        {
                            (
                                201,
                                serde_json::to_vec(&json!({ "Id": "helper_transport_01" }))
                                    .unwrap(),
                            )
                        }
                        ("DELETE", "/containers/helper_transport_01?force=true") => {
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
                        ("POST", p)
                            if p.starts_with("/containers/create?name=strmflow-updater-") =>
                        {
                            (
                                201,
                                serde_json::to_vec(&json!({ "Id": "helperdrop01" })).unwrap(),
                            )
                        }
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
    async fn test_helper_surfaces_rollback_delete_new_container_failure() {
        let server = MockDockerServer::start(Arc::new(|req| {
            match (req.method.as_str(), req.path.as_str()) {
                ("GET", "/containers/oldcid123456/json") => (
                    200,
                    serde_json::to_vec(&multi_network_inspect(false)).unwrap(),
                ),
                ("POST", "/containers/oldcid123456/stop?t=25") => (204, Vec::new()),
                ("POST", p)
                    if p.starts_with(
                        "/containers/oldcid123456/rename?name=strmflow%2Drollback%2D",
                    ) =>
                {
                    (204, Vec::new())
                }
                ("POST", "/containers/create?name=strmflow") => (
                    201,
                    serde_json::to_vec(&json!({ "Id": "newciddelfail" })).unwrap(),
                ),
                ("POST", "/networks/alpha%5Fnet/connect")
                | ("POST", "/networks/zeta%5Fnet/connect") => (200, Vec::new()),
                ("POST", "/containers/newciddelfail/start") => (204, Vec::new()),
                ("GET", "/containers/newciddelfail/json") => (
                    200,
                    serde_json::to_vec(&json!({
                        "State": { "Running": true, "Health": { "Status": "unhealthy" } }
                    }))
                    .unwrap(),
                ),
                ("DELETE", "/containers/newciddelfail?force=true") => {
                    (500, b"device or resource busy".to_vec())
                }
                ("POST", "/containers/oldcid123456/rename?name=strmflow") => (204, Vec::new()),
                ("POST", "/containers/oldcid123456/start") => (204, Vec::new()),
                other => panic!("unexpected request: {:?}", other),
            }
        }))
        .await;

        let err = docker::run_docker_self_update_helper_with_timings(
            &server.socket_str(),
            "oldcid123456",
            "ghcr.io/ringopipe/strmflow:latest",
            fast_timings(),
        )
        .await
        .expect_err("DELETE failure during rollback must not report rollback success");
        let msg = err.to_string();
        assert!(
            !msg.contains("已自动回滚原容器"),
            "must not claim clean rollback when DELETE failed: {}",
            msg
        );
        assert!(
            msg.contains("自动回滚原容器失败")
                && msg.contains("newciddelfail")
                && msg.contains("device or resource busy"),
            "expected DELETE failure details in error, got: {}",
            msg
        );
    }

    #[tokio::test]
    async fn test_helper_healthcheck_respects_start_period_before_becoming_healthy() {
        let polls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let polls_srv = Arc::clone(&polls);
        let server = MockDockerServer::start(Arc::new(move |req| {
            match (req.method.as_str(), req.path.as_str()) {
                ("GET", "/containers/oldcid123456/json") => (
                    200,
                    serde_json::to_vec(&multi_network_inspect(false)).unwrap(),
                ),
                ("POST", "/containers/oldcid123456/stop?t=25") => (204, Vec::new()),
                ("POST", p)
                    if p.starts_with(
                        "/containers/oldcid123456/rename?name=strmflow%2Drollback%2D",
                    ) =>
                {
                    (204, Vec::new())
                }
                ("POST", "/containers/create?name=strmflow") => (
                    201,
                    serde_json::to_vec(&json!({ "Id": "newcidstartperiod" })).unwrap(),
                ),
                ("POST", "/networks/alpha%5Fnet/connect")
                | ("POST", "/networks/zeta%5Fnet/connect") => (200, Vec::new()),
                ("POST", "/containers/newcidstartperiod/start") => (204, Vec::new()),
                ("GET", "/containers/newcidstartperiod/json") => {
                    let count = polls_srv.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                    let health_status = if count < 5 { "starting" } else { "healthy" };
                    (
                        200,
                        serde_json::to_vec(&json!({
                            "Config": {
                                "Healthcheck": {
                                    "StartPeriod": 6_000_000_000u64
                                }
                            },
                            "State": {
                                "Running": true,
                                "Health": { "Status": health_status }
                            }
                        }))
                        .unwrap(),
                    )
                }
                ("DELETE", "/containers/oldcid123456?force=true") => (204, Vec::new()),
                other => panic!("unexpected request: {:?}", other),
            }
        }))
        .await;

        // fast_timings() has health_max_attempts = 3, so reaching healthy on poll 6 proves
        // Config.Healthcheck.StartPeriod extended the polling budget while starting.
        docker::run_docker_self_update_helper_with_timings(
            &server.socket_str(),
            "oldcid123456",
            "ghcr.io/ringopipe/strmflow:latest",
            fast_timings(),
        )
        .await
        .expect(
            "StartPeriod should allow starting container to become healthy after base attempts",
        );
        assert_eq!(polls.load(std::sync::atomic::Ordering::SeqCst), 6);
    }

    #[derive(Clone)]
    struct TestLogWriter(Arc<Mutex<Vec<u8>>>);

    struct TestLogGuard(Arc<Mutex<Vec<u8>>>);

    impl std::io::Write for TestLogGuard {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(buf);
            Ok(buf.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    impl<'a> tracing_subscriber::fmt::MakeWriter<'a> for TestLogWriter {
        type Writer = TestLogGuard;

        fn make_writer(&'a self) -> Self::Writer {
            TestLogGuard(Arc::clone(&self.0))
        }
    }

    #[tokio::test]
    async fn test_helper_restarts_container_on_post_stop_inspect_non_200_and_bad_json() {
        use tracing::instrument::WithSubscriber;

        for (label, inspect_resp) in [
            ("non_200", (500u16, b"inspect unavailable".to_vec())),
            ("malformed_json", (200u16, b"{bad-json".to_vec())),
        ] {
            let inspect_calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
            let inspect_calls_srv = Arc::clone(&inspect_calls);
            let resp_clone = inspect_resp.clone();
            let server = MockDockerServer::start(Arc::new(move |req| {
                match (req.method.as_str(), req.path.as_str()) {
                    ("GET", "/containers/oldcid123456/json") => {
                        let call =
                            inspect_calls_srv.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                        if call == 0 {
                            (
                                200,
                                serde_json::to_vec(&multi_network_inspect(true)).unwrap(),
                            )
                        } else {
                            resp_clone.clone()
                        }
                    }
                    ("POST", "/containers/oldcid123456/stop?t=25") => (204, Vec::new()),
                    ("POST", "/containers/oldcid123456/start") => (204, Vec::new()),
                    other => panic!("unexpected request in {}: {:?}", label, other),
                }
            }))
            .await;

            let captured = Arc::new(Mutex::new(Vec::new()));
            let subscriber = tracing_subscriber::fmt()
                .with_ansi(false)
                .with_max_level(tracing::Level::INFO)
                .with_writer(TestLogWriter(Arc::clone(&captured)))
                .finish();

            let res = docker::run_docker_self_update_helper_with_timings(
                &server.socket_str(),
                "oldcid123456",
                "ghcr.io/ringopipe/strmflow:latest",
                fast_timings(),
            )
            .with_subscriber(subscriber)
            .await;
            assert_eq!(docker::HelperOutcome::process_exit_code(&res), 0);
            match res.expect("post-stop inspect error with verified restart should exit 0") {
                docker::HelperOutcome::RecoveredRollback(msg) => {
                    assert!(
                        msg.contains("已恢复原容器运行"),
                        "{}: expected restart confirmation in reason, got: {}",
                        label,
                        msg
                    );
                }
                other => panic!("{}: expected RecoveredRollback, got {:?}", label, other),
            }
            assert!(
                server
                    .recorded()
                    .iter()
                    .any(|r| r.method == "POST" && r.path == "/containers/oldcid123456/start"),
                "{}: must call restart_stopped_container",
                label
            );
            let logs = String::from_utf8_lossy(&captured.lock().unwrap()).to_string();
            assert!(
                logs.contains("recovery_state=\"old_container_restarted\"")
                    || logs.contains("recovery_state=old_container_restarted"),
                "{}: expected recovery_state log, got:\n{}",
                label,
                logs
            );
        }
    }

    #[tokio::test]
    async fn test_helper_restarts_container_on_post_stop_inspect_timeout() {
        use tracing::instrument::WithSubscriber;

        let temp_dir = tempfile::tempdir().expect("create tempdir for timeout mock socket");
        let socket_path = temp_dir.path().join("docker-timeout.sock");
        let listener = UnixListener::bind(&socket_path).expect("bind timeout mock unix socket");
        let sock_str = socket_path.to_string_lossy().to_string();
        let recorded = Arc::new(Mutex::new(Vec::<(String, String)>::new()));
        let recorded_srv = Arc::clone(&recorded);
        let inspect_calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let inspect_calls_srv = Arc::clone(&inspect_calls);

        let handle = tokio::spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
                let recorded = Arc::clone(&recorded_srv);
                let inspect_calls = Arc::clone(&inspect_calls_srv);
                tokio::spawn(async move {
                    let mut buf = [0u8; 4096];
                    let Ok(n) = stream.read(&mut buf).await else {
                        return;
                    };
                    let head = String::from_utf8_lossy(&buf[..n]);
                    let mut parts = head.lines().next().unwrap_or("").split_whitespace();
                    let method = parts.next().unwrap_or("").to_string();
                    let path = parts.next().unwrap_or("").to_string();
                    recorded
                        .lock()
                        .unwrap()
                        .push((method.clone(), path.clone()));

                    match (method.as_str(), path.as_str()) {
                        ("GET", "/containers/oldcid123456/json") => {
                            let call =
                                inspect_calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                            if call == 0 {
                                let body =
                                    serde_json::to_vec(&multi_network_inspect(true)).unwrap();
                                let resp = format!(
                                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                                    body.len()
                                );
                                let _ = stream.write_all(resp.as_bytes()).await;
                                let _ = stream.write_all(&body).await;
                            } else {
                                tokio::time::sleep(Duration::from_secs(2)).await;
                            }
                        }
                        ("POST", "/containers/oldcid123456/stop?t=25")
                        | ("POST", "/containers/oldcid123456/start") => {
                            let _ = stream
                                .write_all(b"HTTP/1.1 204 No Content\r\nConnection: close\r\n\r\n")
                                .await;
                        }
                        other => panic!("unexpected timeout test request: {:?}", other),
                    }
                    let _ = stream.shutdown().await;
                });
            }
        });

        let captured = Arc::new(Mutex::new(Vec::new()));
        let subscriber = tracing_subscriber::fmt()
            .with_ansi(false)
            .with_max_level(tracing::Level::INFO)
            .with_writer(TestLogWriter(Arc::clone(&captured)))
            .finish();

        let mut timings = fast_timings();
        timings.stop_inspect_timeout = Duration::from_millis(80);
        let res = docker::run_docker_self_update_helper_with_timings(
            &sock_str,
            "oldcid123456",
            "ghcr.io/ringopipe/strmflow:latest",
            timings,
        )
        .with_subscriber(subscriber)
        .await;
        assert_eq!(docker::HelperOutcome::process_exit_code(&res), 0);
        match res.expect("post-stop inspect timeout with verified restart should exit 0") {
            docker::HelperOutcome::RecoveredRollback(msg) => {
                assert!(msg.contains("已恢复原容器运行"), "got: {}", msg)
            }
            other => panic!("expected RecoveredRollback, got {:?}", other),
        }
        assert!(recorded
            .lock()
            .unwrap()
            .iter()
            .any(|(m, p)| m == "POST" && p == "/containers/oldcid123456/start"));
        let logs = String::from_utf8_lossy(&captured.lock().unwrap()).to_string();
        assert!(
            logs.contains("old_container_restarted"),
            "expected recovery_state in logs, got:\n{}",
            logs
        );
        handle.abort();
    }

    #[tokio::test]
    async fn test_helper_cleans_up_untracked_replacement_on_create_malformed_json() {
        let untracked_deleted = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let deleted_srv = Arc::clone(&untracked_deleted);
        let server = MockDockerServer::start(Arc::new(move |req| {
            match (req.method.as_str(), req.path.as_str()) {
                ("GET", "/containers/oldcid123456/json") => (
                    200,
                    serde_json::to_vec(&multi_network_inspect(false)).unwrap(),
                ),
                ("POST", "/containers/oldcid123456/stop?t=25") => (204, Vec::new()),
                ("POST", p)
                    if p.starts_with(
                        "/containers/oldcid123456/rename?name=strmflow%2Drollback%2D",
                    ) =>
                {
                    (204, Vec::new())
                }
                ("POST", "/containers/create?name=strmflow") => (201, b"{truncated".to_vec()),
                ("GET", "/containers/strmflow/json") => (
                    200,
                    serde_json::to_vec(&json!({
                        "Id": "untracked_new_01",
                        "Name": "/strmflow"
                    }))
                    .unwrap(),
                ),
                ("DELETE", "/containers/untracked%5Fnew%5F01?force=true") => {
                    deleted_srv.store(true, std::sync::atomic::Ordering::SeqCst);
                    (204, Vec::new())
                }
                ("POST", "/containers/oldcid123456/rename?name=strmflow") => {
                    if deleted_srv.load(std::sync::atomic::Ordering::SeqCst) {
                        (204, Vec::new())
                    } else {
                        (409, b"name already in use".to_vec())
                    }
                }
                ("POST", "/containers/oldcid123456/start") => (204, Vec::new()),
                other => panic!("unexpected request: {:?}", other),
            }
        }))
        .await;

        let res = docker::run_docker_self_update_helper_with_timings(
            &server.socket_str(),
            "oldcid123456",
            "ghcr.io/ringopipe/strmflow:latest",
            fast_timings(),
        )
        .await;
        assert_eq!(docker::HelperOutcome::process_exit_code(&res), 0);
        match res.expect("malformed create JSON should roll back cleanly and exit 0") {
            docker::HelperOutcome::RecoveredRollback(msg) => {
                assert!(msg.contains("已自动回滚原容器"), "got: {}", msg)
            }
            other => panic!("expected RecoveredRollback, got {:?}", other),
        }
        assert!(untracked_deleted.load(std::sync::atomic::Ordering::SeqCst));
        let reqs = server.recorded();
        let del_pos = reqs
            .iter()
            .position(|r| {
                r.method == "DELETE" && r.path == "/containers/untracked%5Fnew%5F01?force=true"
            })
            .expect("untracked replacement must be deleted");
        let rename_pos = reqs
            .iter()
            .position(|r| {
                r.method == "POST" && r.path == "/containers/oldcid123456/rename?name=strmflow"
            })
            .expect("old container must be renamed back");
        assert!(del_pos < rename_pos, "delete must precede rollback rename");
    }

    #[tokio::test]
    async fn test_helper_cleans_up_untracked_replacement_on_create_timeout() {
        let temp_dir = tempfile::tempdir().expect("create tempdir for create timeout mock socket");
        let socket_path = temp_dir.path().join("docker-create-timeout.sock");
        let listener = UnixListener::bind(&socket_path).expect("bind create timeout unix socket");
        let sock_str = socket_path.to_string_lossy().to_string();
        let untracked_deleted = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let deleted_srv = Arc::clone(&untracked_deleted);

        let handle = tokio::spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
                let deleted = Arc::clone(&deleted_srv);
                tokio::spawn(async move {
                    let mut buf = [0u8; 4096];
                    let Ok(n) = stream.read(&mut buf).await else {
                        return;
                    };
                    let head = String::from_utf8_lossy(&buf[..n]);
                    let mut parts = head.lines().next().unwrap_or("").split_whitespace();
                    let method = parts.next().unwrap_or("").to_string();
                    let path = parts.next().unwrap_or("").to_string();

                    let write_json = |status: u16, reason: &str, body: Vec<u8>| {
                        let mut out = format!(
                            "HTTP/1.1 {} {}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            status,
                            reason,
                            body.len()
                        )
                        .into_bytes();
                        out.extend_from_slice(&body);
                        out
                    };

                    match (method.as_str(), path.as_str()) {
                        ("GET", "/containers/oldcid123456/json") => {
                            let body = serde_json::to_vec(&multi_network_inspect(false)).unwrap();
                            let _ = stream.write_all(&write_json(200, "OK", body)).await;
                        }
                        ("POST", "/containers/oldcid123456/stop?t=25") => {
                            let _ = stream
                                .write_all(b"HTTP/1.1 204 No Content\r\nConnection: close\r\n\r\n")
                                .await;
                        }
                        ("POST", p)
                            if p.starts_with(
                                "/containers/oldcid123456/rename?name=strmflow%2Drollback%2D",
                            ) =>
                        {
                            let _ = stream
                                .write_all(b"HTTP/1.1 204 No Content\r\nConnection: close\r\n\r\n")
                                .await;
                        }
                        ("POST", "/containers/create?name=strmflow") => {
                            tokio::time::sleep(Duration::from_secs(2)).await;
                        }
                        ("GET", "/containers/strmflow/json") => {
                            let body = serde_json::to_vec(&json!({
                                "Id": "untracked_timeout_02",
                                "Name": "/strmflow"
                            }))
                            .unwrap();
                            let _ = stream.write_all(&write_json(200, "OK", body)).await;
                        }
                        ("DELETE", "/containers/untracked%5Ftimeout%5F02?force=true") => {
                            deleted.store(true, std::sync::atomic::Ordering::SeqCst);
                            let _ = stream
                                .write_all(b"HTTP/1.1 204 No Content\r\nConnection: close\r\n\r\n")
                                .await;
                        }
                        ("POST", "/containers/oldcid123456/rename?name=strmflow") => {
                            if deleted.load(std::sync::atomic::Ordering::SeqCst) {
                                let _ = stream
                                    .write_all(
                                        b"HTTP/1.1 204 No Content\r\nConnection: close\r\n\r\n",
                                    )
                                    .await;
                            } else {
                                let _ = stream
                                    .write_all(&write_json(
                                        409,
                                        "Conflict",
                                        b"name already in use".to_vec(),
                                    ))
                                    .await;
                            }
                        }
                        ("POST", "/containers/oldcid123456/start") => {
                            let _ = stream
                                .write_all(b"HTTP/1.1 204 No Content\r\nConnection: close\r\n\r\n")
                                .await;
                        }
                        other => panic!("unexpected create timeout request: {:?}", other),
                    }
                    let _ = stream.shutdown().await;
                });
            }
        });

        let mut timings = fast_timings();
        timings.create_timeout = Duration::from_millis(80);
        let res = docker::run_docker_self_update_helper_with_timings(
            &sock_str,
            "oldcid123456",
            "ghcr.io/ringopipe/strmflow:latest",
            timings,
        )
        .await;
        assert_eq!(docker::HelperOutcome::process_exit_code(&res), 0);
        match res.expect("create timeout should roll back cleanly and exit 0") {
            docker::HelperOutcome::RecoveredRollback(msg) => {
                assert!(msg.contains("已自动回滚原容器"), "got: {}", msg)
            }
            other => panic!("expected RecoveredRollback, got {:?}", other),
        }
        assert!(untracked_deleted.load(std::sync::atomic::Ordering::SeqCst));
        handle.abort();
    }

    #[tokio::test]
    async fn test_helper_reentry_cleans_up_rollback_when_replacement_is_healthy() {
        let server = MockDockerServer::start(Arc::new(|req| {
            match (req.method.as_str(), req.path.as_str()) {
                ("GET", "/containers/oldcid123456/json") => (
                    200,
                    serde_json::to_vec(&json!({
                        "Id": "oldcid123456",
                        "Name": "/strmflow-rollback-0123456789abcdef0123456789abcdef",
                        "State": { "Running": false }
                    }))
                    .unwrap(),
                ),
                ("GET", "/containers/strmflow/json") => (
                    200,
                    serde_json::to_vec(&json!({
                        "Id": "newcidhealthy99",
                        "Name": "/strmflow",
                        "Config": { "Image": "ghcr.io/ringopipe/strmflow:latest" },
                        "State": {
                            "Running": true,
                            "Health": { "Status": "healthy" }
                        }
                    }))
                    .unwrap(),
                ),
                ("DELETE", "/containers/oldcid123456?force=true") => (204, Vec::new()),
                other => panic!("unexpected healthy reentry request: {:?}", other),
            }
        }))
        .await;

        let outcome = docker::run_docker_self_update_helper_with_timings(
            &server.socket_str(),
            "oldcid123456",
            "ghcr.io/ringopipe/strmflow:latest",
            fast_timings(),
        )
        .await
        .expect("reentry with healthy replacement should clean up rollback container and exit 0");
        assert_eq!(outcome, docker::HelperOutcome::Completed);

        let reqs = server.recorded();
        assert!(reqs
            .iter()
            .any(|r| r.method == "DELETE" && r.path == "/containers/oldcid123456?force=true"));
        assert!(reqs.iter().all(|r| !r.path.contains("/rename")));
    }

    #[tokio::test]
    async fn test_helper_reentry_rolls_back_when_replacement_unhealthy_or_missing() {
        // Case 1: unhealthy replacement holds original name.
        let server_unhealthy = MockDockerServer::start(Arc::new(|req| {
            match (req.method.as_str(), req.path.as_str()) {
                ("GET", "/containers/oldcid123456/json") => (
                    200,
                    serde_json::to_vec(&json!({
                        "Id": "oldcid123456",
                        "Name": "/strmflow-rollback-0123456789abcdef0123456789abcdef",
                        "State": { "Running": false }
                    }))
                    .unwrap(),
                ),
                ("GET", "/containers/strmflow/json") => (
                    200,
                    serde_json::to_vec(&json!({
                        "Id": "badnewcid88",
                        "Name": "/strmflow",
                        "Config": { "Image": "ghcr.io/ringopipe/strmflow:latest" },
                        "State": {
                            "Running": true,
                            "Health": { "Status": "unhealthy" }
                        }
                    }))
                    .unwrap(),
                ),
                ("DELETE", "/containers/badnewcid88?force=true") => (204, Vec::new()),
                ("POST", "/containers/oldcid123456/rename?name=strmflow") => (204, Vec::new()),
                ("POST", "/containers/oldcid123456/start") => (204, Vec::new()),
                other => panic!("unexpected unhealthy reentry request: {:?}", other),
            }
        }))
        .await;

        let outcome = docker::run_docker_self_update_helper_with_timings(
            &server_unhealthy.socket_str(),
            "oldcid123456",
            "ghcr.io/ringopipe/strmflow:latest",
            fast_timings(),
        )
        .await
        .expect("reentry rollback with unhealthy replacement should recover and exit 0");
        assert!(matches!(
            outcome,
            docker::HelperOutcome::RecoveredRollback(_)
        ));

        let reqs = server_unhealthy.recorded();
        assert!(reqs
            .iter()
            .any(|r| r.method == "DELETE" && r.path == "/containers/badnewcid88?force=true"));
        assert!(reqs.iter().any(|r| {
            r.method == "POST" && r.path == "/containers/oldcid123456/rename?name=strmflow"
        }));
        assert!(reqs
            .iter()
            .any(|r| r.method == "POST" && r.path == "/containers/oldcid123456/start"));

        // Case 2: original name is absent (404) after crash right after rename.
        let server_absent = MockDockerServer::start(Arc::new(|req| {
            match (req.method.as_str(), req.path.as_str()) {
                ("GET", "/containers/oldcid123456/json") => (
                    200,
                    serde_json::to_vec(&json!({
                        "Id": "oldcid123456",
                        "Name": "/strmflow-rollback-0123456789abcdef0123456789abcdef",
                        "State": { "Running": false }
                    }))
                    .unwrap(),
                ),
                ("GET", "/containers/strmflow/json") => (404, b"no such container".to_vec()),
                ("POST", "/containers/oldcid123456/rename?name=strmflow") => (204, Vec::new()),
                ("POST", "/containers/oldcid123456/start") => (204, Vec::new()),
                other => panic!("unexpected absent reentry request: {:?}", other),
            }
        }))
        .await;

        let absent_outcome = docker::run_docker_self_update_helper_with_timings(
            &server_absent.socket_str(),
            "oldcid123456",
            "ghcr.io/ringopipe/strmflow:latest",
            fast_timings(),
        )
        .await
        .expect("reentry rollback with absent replacement should recover and exit 0");
        assert!(matches!(
            absent_outcome,
            docker::HelperOutcome::RecoveredRollback(_)
        ));

        let absent_reqs = server_absent.recorded();
        assert!(absent_reqs.iter().any(|r| {
            r.method == "POST" && r.path == "/containers/oldcid123456/rename?name=strmflow"
        }));
        assert!(absent_reqs
            .iter()
            .any(|r| r.method == "POST" && r.path == "/containers/oldcid123456/start"));
    }

    #[tokio::test]
    async fn test_helper_recovered_rollback_does_not_retrigger_on_failure_cutover_loop() {
        #[derive(Clone)]
        struct StatefulContainer {
            name: String,
            running: bool,
        }

        // Case A: verified rollback on initial run exits 0 so Docker on-failure:3 does not retry.
        let state_a = Arc::new(Mutex::new(StatefulContainer {
            name: "/strmflow".to_string(),
            running: true,
        }));
        let state_a_srv = Arc::clone(&state_a);
        let server_a = MockDockerServer::start(Arc::new(move |req| {
            let mut st = state_a_srv.lock().unwrap();
            match (req.method.as_str(), req.path.as_str()) {
                ("GET", "/containers/oldcid123456/json") => {
                    let mut inspect = multi_network_inspect(st.running);
                    inspect["Name"] = json!(st.name);
                    (200, serde_json::to_vec(&inspect).unwrap())
                }
                ("POST", "/containers/oldcid123456/stop?t=25") => {
                    st.running = false;
                    (204, Vec::new())
                }
                ("POST", p)
                    if p.starts_with(
                        "/containers/oldcid123456/rename?name=strmflow%2Drollback%2D",
                    ) =>
                {
                    let suffix = p
                        .strip_prefix("/containers/oldcid123456/rename?name=strmflow%2Drollback%2D")
                        .unwrap();
                    st.name = format!("/strmflow-rollback-{}", suffix);
                    (204, Vec::new())
                }
                ("POST", "/containers/create?name=strmflow") => (
                    201,
                    serde_json::to_vec(&json!({ "Id": "badnewcid_loop" })).unwrap(),
                ),
                ("POST", "/networks/alpha%5Fnet/connect")
                | ("POST", "/networks/zeta%5Fnet/connect") => (200, Vec::new()),
                ("POST", "/containers/badnewcid%5Floop/start") => (204, Vec::new()),
                ("GET", "/containers/badnewcid%5Floop/json") => (
                    200,
                    serde_json::to_vec(&json!({
                        "State": { "Running": true, "Health": { "Status": "unhealthy" } }
                    }))
                    .unwrap(),
                ),
                ("DELETE", "/containers/badnewcid%5Floop?force=true") => (204, Vec::new()),
                ("POST", "/containers/oldcid123456/rename?name=strmflow") => {
                    st.name = "/strmflow".to_string();
                    (204, Vec::new())
                }
                ("POST", "/containers/oldcid123456/start") => {
                    st.running = true;
                    (204, Vec::new())
                }
                other => panic!("unexpected stateful request in Case A: {:?}", other),
            }
        }))
        .await;

        let mut runs_a = 0usize;
        for _ in 0..=docker::HELPER_RESTART_MAX_RETRIES {
            runs_a += 1;
            let res = docker::run_docker_self_update_helper_with_timings(
                &server_a.socket_str(),
                "oldcid123456",
                "ghcr.io/ringopipe/strmflow:latest",
                fast_timings(),
            )
            .await;
            if docker::HelperOutcome::process_exit_code(&res) == 0 {
                assert!(matches!(
                    res.unwrap(),
                    docker::HelperOutcome::RecoveredRollback(_)
                ));
                break;
            }
        }
        assert_eq!(
            runs_a, 1,
            "verified rollback must exit 0 and never re-trigger on-failure retries"
        );
        let stop_count_a = server_a
            .recorded()
            .iter()
            .filter(|r| r.method == "POST" && r.path == "/containers/oldcid123456/stop?t=25")
            .count();
        assert_eq!(
            stop_count_a, 1,
            "original container must only be stopped once"
        );
        assert_eq!(state_a.lock().unwrap().name, "/strmflow");
        assert!(state_a.lock().unwrap().running);
    }

    #[tokio::test]
    async fn test_helper_failed_rollback_retries_and_reconciles_on_reentry() {
        #[derive(Clone)]
        struct StatefulContainer {
            name: String,
            running: bool,
            fail_first_rollback_rename: bool,
        }

        // Failed rollback exits 1 so Docker on-failure retries and reconciles -rollback-<uuid>.
        let state_b = Arc::new(Mutex::new(StatefulContainer {
            name: "/strmflow".to_string(),
            running: true,
            fail_first_rollback_rename: true,
        }));
        let state_b_srv = Arc::clone(&state_b);
        let server_b = MockDockerServer::start(Arc::new(move |req| {
            let mut st = state_b_srv.lock().unwrap();
            match (req.method.as_str(), req.path.as_str()) {
                ("GET", "/containers/oldcid123456/json") => {
                    let mut inspect = multi_network_inspect(st.running);
                    inspect["Name"] = json!(st.name);
                    (200, serde_json::to_vec(&inspect).unwrap())
                }
                ("POST", "/containers/oldcid123456/stop?t=25") => {
                    st.running = false;
                    (204, Vec::new())
                }
                ("POST", p)
                    if p.starts_with(
                        "/containers/oldcid123456/rename?name=strmflow%2Drollback%2D",
                    ) =>
                {
                    let suffix = p
                        .strip_prefix("/containers/oldcid123456/rename?name=strmflow%2Drollback%2D")
                        .unwrap();
                    st.name = format!("/strmflow-rollback-{}", suffix);
                    (204, Vec::new())
                }
                ("POST", "/containers/create?name=strmflow") => (500, b"create failed".to_vec()),
                ("GET", "/containers/strmflow/json") => (404, b"no such container".to_vec()),
                ("POST", "/containers/oldcid123456/rename?name=strmflow") => {
                    if st.fail_first_rollback_rename {
                        st.fail_first_rollback_rename = false;
                        (500, b"transient daemon rename error".to_vec())
                    } else {
                        st.name = "/strmflow".to_string();
                        (204, Vec::new())
                    }
                }
                ("POST", "/containers/oldcid123456/start") => {
                    st.running = true;
                    (204, Vec::new())
                }
                other => panic!("unexpected stateful request in Case B: {:?}", other),
            }
        }))
        .await;

        let mut runs_b = 0usize;
        for _ in 0..=docker::HELPER_RESTART_MAX_RETRIES {
            runs_b += 1;
            let res = docker::run_docker_self_update_helper_with_timings(
                &server_b.socket_str(),
                "oldcid123456",
                "ghcr.io/ringopipe/strmflow:latest",
                fast_timings(),
            )
            .await;
            if docker::HelperOutcome::process_exit_code(&res) == 0 {
                assert!(matches!(
                    res.unwrap(),
                    docker::HelperOutcome::RecoveredRollback(_)
                ));
                break;
            }
        }
        assert_eq!(
            runs_b, 2,
            "failed rollback must exit 1, retry once, reconcile -rollback-<uuid>, and exit 0"
        );
        let stop_count_b = server_b
            .recorded()
            .iter()
            .filter(|r| r.method == "POST" && r.path == "/containers/oldcid123456/stop?t=25")
            .count();
        assert_eq!(
            stop_count_b, 1,
            "re-entry reconciliation must not re-stop container"
        );
        assert_eq!(state_b.lock().unwrap().name, "/strmflow");
        assert!(state_b.lock().unwrap().running);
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
            docker::inspect_helper_container_exited(&server.socket_str(), "restarting_helper_1")
                .await;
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

        let (_tmp, sock, handle) =
            spawn_raw_socket_server(vec![pull_fragments, inspect_resp]).await;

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
    if cfg!(target_os = "linux")
        || std::env::var("HOSTNAME")
            .ok()
            .is_some_and(|h| !h.trim().is_empty())
    {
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
fn test_build_github_client_enforces_proxy_outbound_policy() {
    let base_cfg = AppConfig::default();

    let mut strict_cfg = base_cfg.clone();
    strict_cfg.server.block_private_outbound = true;

    let blocked_proxies = [
        "http://127.0.0.1:7890",
        "http://[::1]:7890",
        "http://localhost:7890",
        "http://10.0.0.5:8080",
        "socks5://192.168.1.10:1080",
        "http://169.254.169.254:80",
        "http://metadata.google.internal:80",
    ];
    for proxy in blocked_proxies {
        let mut cfg = strict_cfg.clone();
        cfg.google.proxy_url = proxy.to_string();
        let err = build_github_client(&cfg)
            .expect_err(&format!("strict mode should reject proxy {}", proxy));
        assert!(
            err.to_string().contains("出站请求已拦截"),
            "unexpected error for proxy {}: {}",
            proxy,
            err
        );
    }

    let mut bad_scheme_cfg = strict_cfg.clone();
    bad_scheme_cfg.google.proxy_url = "ftp://proxy.example.com:21".to_string();
    let err = build_github_client(&bad_scheme_cfg).expect_err("ftp proxy must be rejected");
    assert!(
        err.to_string().contains("不允许的代理 URL 协议"),
        "unexpected scheme error: {}",
        err
    );

    let mut cred_cfg = strict_cfg.clone();
    cred_cfg.google.proxy_url = "http://secret_user:secret_pass@127.0.0.1:7890".to_string();
    let err = build_github_client(&cred_cfg).expect_err("loopback proxy with creds must fail");
    let err_msg = err.to_string();
    assert!(err_msg.contains("出站请求已拦截"));
    assert!(
        !err_msg.contains("secret_pass") && !err_msg.contains("secret_user"),
        "proxy credentials must not leak into error message: {}",
        err_msg
    );

    let allowed_proxies = [
        "http://proxy.example.com:8080",
        "https://proxy.example.com:8443",
        "socks5://proxy.example.com:1080",
        "socks5h://user:pass@proxy.example.com:1080",
    ];
    for proxy in allowed_proxies {
        let mut cfg = strict_cfg.clone();
        cfg.google.proxy_url = proxy.to_string();
        build_github_client(&cfg)
            .unwrap_or_else(|e| panic!("allowed proxy {} should succeed: {}", proxy, e));
    }

    let mut allowlisted_cfg = strict_cfg.clone();
    allowlisted_cfg.server.outbound_allowlist = vec!["192.168.1.10".to_string()];
    allowlisted_cfg.google.proxy_url = "socks5h://192.168.1.10:1080".to_string();
    build_github_client(&allowlisted_cfg).expect("allowlisted private proxy should succeed");

    let mut allowlisted_meta_cfg = strict_cfg;
    allowlisted_meta_cfg.server.outbound_allowlist = vec!["169.254.169.254".to_string()];
    allowlisted_meta_cfg.google.proxy_url = "http://169.254.169.254:80".to_string();
    let err =
        build_github_client(&allowlisted_meta_cfg).expect_err("metadata IP must never be allowed");
    assert!(err.to_string().contains("出站请求已拦截"));
}

#[tokio::test]
async fn test_build_github_client_blocks_dns_loopback_and_disallowed_redirects() {
    use axum::response::Redirect;
    use std::sync::atomic::{AtomicUsize, Ordering};

    let hits = Arc::new(AtomicUsize::new(0));
    let hits_srv = hits.clone();

    let app = Router::new()
        .route(
            "/final",
            get(move || {
                let hits = hits_srv.clone();
                async move {
                    hits.fetch_add(1, Ordering::SeqCst);
                    "ok"
                }
            }),
        )
        .route(
            "/redirect-ok",
            get(|| async { Redirect::temporary("/final") }),
        )
        .route(
            "/redirect-meta",
            get(|| async { Redirect::temporary("http://169.254.169.254/latest/meta-data/") }),
        );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let base_cfg = AppConfig::default();

    let mut strict_cfg = base_cfg.clone();
    strict_cfg.server.block_private_outbound = true;
    let strict_client = build_github_client(&strict_cfg).expect("build strict client");

    let err = strict_client
        .get(format!("http://localhost:{}/final", addr.port()))
        .send()
        .await
        .expect_err("localhost must be blocked by ValidatingDnsResolver in strict mode");
    let formatted = format_request_error("test request failed", err);
    assert!(
        formatted.to_string().contains("出站请求已拦截"),
        "expected outbound policy error, got: {}",
        formatted
    );
    assert_eq!(
        hits.load(Ordering::SeqCst),
        0,
        "local listener must receive zero connections when blocked"
    );

    let mgr = UpdateManager::new().with_github_api_base(format!("http://{}", addr));
    let check_err = mgr
        .check_for_updates(&strict_cfg, Some("stable"))
        .await
        .expect_err("check_for_updates must reject literal loopback in strict mode");
    assert!(
        check_err.to_string().contains("出站请求已拦截"),
        "expected outbound policy error from check_for_updates, got: {}",
        check_err
    );
    assert_eq!(hits.load(Ordering::SeqCst), 0);

    let default_client = build_github_client(&base_cfg).expect("build default client");
    let ok_body = default_client
        .get(format!("http://{}/redirect-ok", addr))
        .send()
        .await
        .expect("legitimate redirect within MAX_REDIRECT_HOPS should succeed")
        .text()
        .await
        .unwrap();
    assert_eq!(ok_body, "ok");
    assert_eq!(hits.load(Ordering::SeqCst), 1);

    let redir_err = default_client
        .get(format!("http://{}/redirect-meta", addr))
        .send()
        .await
        .expect_err("redirect to metadata endpoint must be blocked");
    let redir_formatted = format_request_error("redirect test failed", redir_err);
    assert!(
        redir_formatted.to_string().contains("出站请求已拦截"),
        "expected outbound policy redirect error, got: {}",
        redir_formatted
    );

    server.abort();
}

#[tokio::test]
async fn test_apply_native_binary_update_validates_download_urls() {
    use std::sync::atomic::{AtomicUsize, Ordering};

    let hits = Arc::new(AtomicUsize::new(0));
    let hits_srv = hits.clone();
    let app = Router::new().fallback(get(move || {
        let hits = hits_srv.clone();
        async move {
            hits.fetch_add(1, Ordering::SeqCst);
            "unexpected"
        }
    }));

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let mut strict_cfg = AppConfig::default();
    strict_cfg.server.block_private_outbound = true;
    let policy = OutboundPolicy::from_options(true, &[]);
    let client = build_github_client_with_policy(&strict_cfg, policy.clone())
        .expect("build strict github client");

    let err = binary::apply_native_binary_update(
        &client,
        &policy,
        "strmflow-linux-amd64.tar.gz",
        "https://github.com/RingoPipe/strmflow/releases/download/v9.9.9/strmflow-linux-amd64.tar.gz",
        &format!("http://{}/SHA256SUMS.txt", addr),
        "strmflow",
    )
    .await
    .expect_err("loopback checksums_url must be rejected");
    assert!(
        err.to_string().contains("出站请求已拦截"),
        "unexpected checksums_url error: {}",
        err
    );

    let err = binary::apply_native_binary_update(
        &client,
        &policy,
        "strmflow-linux-amd64.tar.gz",
        "http://169.254.169.254/latest/meta-data/",
        "https://github.com/RingoPipe/strmflow/releases/download/v9.9.9/SHA256SUMS.txt",
        "strmflow",
    )
    .await
    .expect_err("metadata asset_url must be rejected");
    assert!(
        err.to_string().contains("出站请求已拦截"),
        "unexpected asset_url error: {}",
        err
    );

    let err = binary::apply_native_binary_update(
        &client,
        &policy,
        "strmflow-linux-amd64.tar.gz",
        "file:///etc/passwd",
        "https://github.com/RingoPipe/strmflow/releases/download/v9.9.9/SHA256SUMS.txt",
        "strmflow",
    )
    .await
    .expect_err("non-http scheme must be rejected");
    assert!(
        err.to_string().contains("不允许的出站 URL 协议"),
        "unexpected scheme error: {}",
        err
    );

    assert_eq!(
        hits.load(Ordering::SeqCst),
        0,
        "local listener must receive zero requests when download URLs are rejected"
    );

    server.abort();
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
async fn test_binary_download_streaming_sha256_and_size_caps() {
    use axum::body::Body;
    use axum::response::IntoResponse;

    let payload = b"chunk-one-chunk-two-chunk-three-strmflow-binary".to_vec();
    let payload_for_ok = payload.clone();
    let app = Router::new()
        .route("/sums-big", get(|| async { "a".repeat(256) }))
        .route(
            "/archive-stream-ok",
            get(move || {
                let data = payload_for_ok.clone();
                async move {
                    let chunks: Vec<Result<Vec<u8>, std::io::Error>> =
                        data.chunks(7).map(|c| Ok(c.to_vec())).collect();
                    Body::from_stream(futures::stream::iter(chunks)).into_response()
                }
            }),
        )
        .route(
            "/archive-stream-overflow",
            get(|| async {
                let chunks: Vec<Result<Vec<u8>, std::io::Error>> =
                    (0..10).map(|_| Ok(vec![b'x'; 32])).collect();
                Body::from_stream(futures::stream::iter(chunks)).into_response()
            }),
        );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let cfg = AppConfig::default();
    let policy = OutboundPolicy::from_options(false, &[]);
    let client = build_binary_download_client_with_policy(&cfg, policy)
        .expect("build binary download client");

    // SHA256SUMS.txt size cap enforcement.
    let sums_resp = client
        .get(format!("http://{}/sums-big", addr))
        .send()
        .await
        .unwrap();
    let sums_err = binary::download_text_with_limit(sums_resp, 64, "SHA256SUMS.txt")
        .await
        .expect_err("oversized checksums response must fail");
    assert!(sums_err.to_string().contains("超过上限"));

    // Streaming archive download with incremental SHA-256 verification.
    let tmp_dir = tempfile::tempdir().unwrap();
    let ok_path = tmp_dir.path().join("archive.tar.gz");
    let ok_resp = client
        .get(format!("http://{}/archive-stream-ok", addr))
        .send()
        .await
        .unwrap();
    let actual_hex = binary::download_file_with_sha256(ok_resp, &ok_path, 1024, "test archive")
        .await
        .expect("streaming download should succeed");
    assert_eq!(std::fs::read(&ok_path).unwrap(), payload);

    let sums_text = format!("{}  strmflow-test.tar.gz\n", actual_hex);
    binary::verify_sha256_hex(&sums_text, "strmflow-test.tar.gz", &actual_hex)
        .expect("matching streaming SHA-256 must pass");
    assert!(
        binary::verify_sha256_hex(&sums_text, "strmflow-test.tar.gz", &"0".repeat(64)).is_err()
    );

    // Chunked archive exceeding max_bytes mid-stream without Content-Length must fail.
    let overflow_path = tmp_dir.path().join("overflow.tar.gz");
    let overflow_resp = client
        .get(format!("http://{}/archive-stream-overflow", addr))
        .send()
        .await
        .unwrap();
    let overflow_err =
        binary::download_file_with_sha256(overflow_resp, &overflow_path, 100, "test archive")
            .await
            .expect_err("streaming archive over cap must fail");
    assert!(overflow_err.to_string().contains("超过上限"));

    server.abort();
}

#[test]
fn test_extract_binary_from_tar_gz_and_zip_guards_traversal_symlinks_and_size() {
    use std::io::Write;

    let tmp_dir = tempfile::tempdir().unwrap();

    // Valid tar.gz extraction (nested directory).
    let valid_tgz = tmp_dir.path().join("valid.tar.gz");
    {
        let file = std::fs::File::create(&valid_tgz).unwrap();
        let gz = flate2::write::GzEncoder::new(file, flate2::Compression::default());
        let mut builder = tar::Builder::new(gz);
        let data = b"#!/bin/sh\necho strmflow\n";
        let mut header = tar::Header::new_gnu();
        header.set_size(data.len() as u64);
        header.set_mode(0o755);
        header.set_cksum();
        builder
            .append_data(&mut header, "release/strmflow", &data[..])
            .unwrap();
        builder.into_inner().unwrap().finish().unwrap();
    }
    let out_tgz = tmp_dir.path().join("out_tgz");
    let bin_path =
        binary::extract_binary_from_archive_with_limit(&valid_tgz, &out_tgz, "strmflow", 1024)
            .expect("valid tar.gz should extract");
    assert_eq!(
        std::fs::read(&bin_path).unwrap(),
        b"#!/bin/sh\necho strmflow\n"
    );

    // tar.gz with oversized payload must be rejected.
    let out_tgz_small = tmp_dir.path().join("out_tgz_small");
    let size_err =
        binary::extract_binary_from_archive_with_limit(&valid_tgz, &out_tgz_small, "strmflow", 8)
            .expect_err("oversized tar.gz extraction must fail");
    assert!(size_err.to_string().contains("超过上限"));

    // tar.gz with symlink entry must be rejected.
    let symlink_tgz = tmp_dir.path().join("symlink.tar.gz");
    {
        let file = std::fs::File::create(&symlink_tgz).unwrap();
        let gz = flate2::write::GzEncoder::new(file, flate2::Compression::default());
        let mut builder = tar::Builder::new(gz);
        let mut header = tar::Header::new_gnu();
        header.set_entry_type(tar::EntryType::Symlink);
        header.set_size(0);
        header.set_mode(0o777);
        header.set_cksum();
        builder
            .append_link(&mut header, "strmflow", "/etc/passwd")
            .unwrap();
        builder.into_inner().unwrap().finish().unwrap();
    }
    let sym_err = binary::extract_binary_from_archive_with_limit(
        &symlink_tgz,
        &tmp_dir.path().join("out_sym_tgz"),
        "strmflow",
        1024,
    )
    .expect_err("tar.gz symlink must be rejected");
    assert!(sym_err.to_string().contains("符号链接"));

    // tar.gz with hardlink entry must be rejected.
    let hardlink_tgz = tmp_dir.path().join("hardlink.tar.gz");
    {
        let file = std::fs::File::create(&hardlink_tgz).unwrap();
        let gz = flate2::write::GzEncoder::new(file, flate2::Compression::default());
        let mut builder = tar::Builder::new(gz);
        let mut header = tar::Header::new_gnu();
        header.set_entry_type(tar::EntryType::Link);
        header.set_size(0);
        header.set_mode(0o755);
        header.set_cksum();
        builder
            .append_link(&mut header, "strmflow", "/etc/passwd")
            .unwrap();
        builder.into_inner().unwrap().finish().unwrap();
    }
    let hl_err = binary::extract_binary_from_archive_with_limit(
        &hardlink_tgz,
        &tmp_dir.path().join("out_hl_tgz"),
        "strmflow",
        1024,
    )
    .expect_err("tar.gz hardlink must be rejected");
    assert!(hl_err.to_string().contains("硬链接"));

    // tar.gz with raw Zip-Slip `../evil` path (crafted directly in tar header bytes) must fail.
    let traversal_tgz = tmp_dir.path().join("traversal.tar.gz");
    {
        let mut tar_bytes = Vec::new();
        let mut header = tar::Header::new_gnu();
        let raw_name = b"../evil-strmflow";
        header.as_gnu_mut().unwrap().name[..raw_name.len()].copy_from_slice(raw_name);
        header.set_size(4);
        header.set_mode(0o755);
        header.set_entry_type(tar::EntryType::Regular);
        header.set_cksum();
        tar_bytes.extend_from_slice(header.as_bytes());
        let mut block = [0u8; 512];
        block[..4].copy_from_slice(b"evil");
        tar_bytes.extend_from_slice(&block);
        tar_bytes.extend_from_slice(&[0u8; 1024]);

        let file = std::fs::File::create(&traversal_tgz).unwrap();
        let mut gz = flate2::write::GzEncoder::new(file, flate2::Compression::default());
        gz.write_all(&tar_bytes).unwrap();
        gz.finish().unwrap();
    }
    let trav_err = binary::extract_binary_from_archive_with_limit(
        &traversal_tgz,
        &tmp_dir.path().join("out_trav_tgz"),
        "strmflow",
        1024,
    )
    .expect_err("tar.gz path traversal must be rejected");
    assert!(
        trav_err.to_string().contains("路径穿越") || trav_err.to_string().contains(".."),
        "unexpected traversal error: {}",
        trav_err
    );

    // Valid zip extraction.
    let valid_zip = tmp_dir.path().join("valid.zip");
    {
        let file = std::fs::File::create(&valid_zip).unwrap();
        let mut writer = zip::ZipWriter::new(file);
        let opts = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        writer.start_file("nested/strmflow.exe", opts).unwrap();
        writer.write_all(b"MZ-strmflow-binary").unwrap();
        writer.finish().unwrap();
    }
    let out_zip = tmp_dir.path().join("out_zip");
    let zip_bin =
        binary::extract_binary_from_archive_with_limit(&valid_zip, &out_zip, "strmflow.exe", 1024)
            .expect("valid zip should extract");
    assert_eq!(std::fs::read(&zip_bin).unwrap(), b"MZ-strmflow-binary");

    // zip with oversized payload must be rejected.
    let zip_size_err = binary::extract_binary_from_archive_with_limit(
        &valid_zip,
        &tmp_dir.path().join("out_zip_small"),
        "strmflow.exe",
        4,
    )
    .expect_err("oversized zip extraction must fail");
    assert!(zip_size_err.to_string().contains("超过上限"));

    // zip with Zip-Slip `../escape.exe` must be rejected.
    let slip_zip = tmp_dir.path().join("slip.zip");
    {
        let file = std::fs::File::create(&slip_zip).unwrap();
        let mut writer = zip::ZipWriter::new(file);
        let opts = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored);
        writer.start_file("../escape.exe", opts).unwrap();
        writer.write_all(b"evil").unwrap();
        writer.finish().unwrap();
    }
    let slip_err = binary::extract_binary_from_archive_with_limit(
        &slip_zip,
        &tmp_dir.path().join("out_slip_zip"),
        "strmflow.exe",
        1024,
    )
    .expect_err("zip-slip entry must be rejected");
    assert!(
        slip_err.to_string().contains("非法路径") || slip_err.to_string().contains("路径穿越"),
        "unexpected zip-slip error: {}",
        slip_err
    );

    // zip with absolute path `/etc/strmflow` must be rejected.
    let abs_zip = tmp_dir.path().join("abs.zip");
    {
        let file = std::fs::File::create(&abs_zip).unwrap();
        let mut writer = zip::ZipWriter::new(file);
        let opts = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored);
        writer.start_file("/etc/strmflow", opts).unwrap();
        writer.write_all(b"evil").unwrap();
        writer.finish().unwrap();
    }
    assert!(binary::extract_binary_from_archive_with_limit(
        &abs_zip,
        &tmp_dir.path().join("out_abs_zip"),
        "strmflow",
        1024,
    )
    .is_err());

    // zip with Unix symlink entry must be rejected.
    let sym_zip = tmp_dir.path().join("sym.zip");
    {
        let file = std::fs::File::create(&sym_zip).unwrap();
        let mut writer = zip::ZipWriter::new(file);
        let opts = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored);
        writer.add_symlink("strmflow", "/etc/passwd", opts).unwrap();
        writer.finish().unwrap();
    }
    let sym_zip_err = binary::extract_binary_from_archive_with_limit(
        &sym_zip,
        &tmp_dir.path().join("out_sym_zip"),
        "strmflow",
        1024,
    )
    .expect_err("zip symlink must be rejected");
    assert!(sym_zip_err.to_string().contains("符号链接"));
}

#[test]
fn test_replace_executable_atomically_and_rollback_retry_handling() {
    let tmp_dir = tempfile::tempdir().unwrap();
    let target = tmp_dir.path().join("strmflow");
    let new_bin = tmp_dir.path().join("strmflow-new");
    let backup = tmp_dir.path().join("strmflow.bak");

    std::fs::write(&target, b"old-binary-v1").unwrap();
    std::fs::write(&new_bin, b"new-binary-v2").unwrap();

    binary::replace_executable_atomically(&target, &new_bin)
        .expect("atomic replacement should succeed");
    assert_eq!(std::fs::read(&target).unwrap(), b"new-binary-v2");
    assert_eq!(std::fs::read(&backup).unwrap(), b"old-binary-v1");

    // On Unix, backup creation failure (e.g. .bak path blocked by a directory) must fail explicitly
    // instead of silently ignoring backup errors.
    #[cfg(unix)]
    {
        let fail_dir = tempfile::tempdir().unwrap();
        let fail_target = fail_dir.path().join("strmflow");
        let fail_new = fail_dir.path().join("strmflow-new");
        let blocking_bak_dir = fail_dir.path().join("strmflow.bak");
        std::fs::write(&fail_target, b"old-v1").unwrap();
        std::fs::write(&fail_new, b"new-v2").unwrap();
        std::fs::create_dir(&blocking_bak_dir).unwrap();

        let err = binary::replace_executable_atomically(&fail_target, &fail_new)
            .expect_err("Unix backup failure must return explicit error");
        assert!(
            err.to_string().contains("备份当前可执行文件失败"),
            "unexpected backup error: {}",
            err
        );
        assert_eq!(std::fs::read(&fail_target).unwrap(), b"old-v1");
        assert!(!fail_dir.path().join(".strmflow.update.tmp").exists());
    }

    // Transient lock errors during rollback rename should retry and succeed.
    let mut attempts = 0usize;
    binary::rollback_rename_with_retry(&backup, &target, 4, Duration::ZERO, |_, _| {
        attempts += 1;
        if attempts < 3 {
            Err(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                "simulated file lock",
            ))
        } else {
            Ok(())
        }
    })
    .expect("transient lock errors should succeed on retry");
    assert_eq!(attempts, 3);

    // Exhausted rollback retries must return an actionable error containing the .bak path.
    let mut failed_attempts = 0usize;
    let rb_err = binary::rollback_rename_with_retry(&backup, &target, 3, Duration::ZERO, |_, _| {
        failed_attempts += 1;
        Err(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            "persistent file lock",
        ))
    })
    .expect_err("exhausted rollback retries must fail");
    assert_eq!(failed_attempts, 3);
    let msg = rb_err.to_string();
    assert!(
        msg.contains("strmflow.bak") && msg.contains("请手动重命名"),
        "expected actionable .bak recovery message, got: {}",
        msg
    );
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

#[cfg(unix)]
#[test]
fn test_resolve_canonical_exe_follows_symlink() {
    use std::os::unix::fs::symlink;

    let tmp_dir = tempfile::tempdir().unwrap();
    let real_bin = tmp_dir.path().join("strmflow-real");
    let link_bin = tmp_dir.path().join("strmflow-link");
    std::fs::write(&real_bin, b"binary").unwrap();
    symlink(&real_bin, &link_bin).unwrap();

    let resolved = binary::resolve_canonical_exe(&link_bin).expect("resolve symlinked exe");
    let expected = crate::path_utils::canonicalize_clean(&real_bin).unwrap();
    assert_eq!(resolved, expected);
}

#[cfg(unix)]
#[test]
fn test_smoke_test_binary_valid_invalid_and_timeout() {
    let tmp_dir = tempfile::tempdir().unwrap();

    let good = tmp_dir.path().join("strmflow-good");
    std::fs::write(&good, "#!/bin/sh\necho \"strmflow 9.9.9\"\n").unwrap();
    let out = binary::smoke_test_binary(&good).expect("valid --version binary should pass");
    assert_eq!(out, "strmflow 9.9.9");

    let bad_exit = tmp_dir.path().join("strmflow-fail");
    std::fs::write(&bad_exit, "#!/bin/sh\necho \"broken\" >&2\nexit 2\n").unwrap();
    let err = binary::smoke_test_binary(&bad_exit).expect_err("non-zero exit must fail");
    assert!(err.to_string().contains("自检 (--version) 失败"));

    let bad_output = tmp_dir.path().join("strmflow-wrong");
    std::fs::write(&bad_output, "#!/bin/sh\necho \"unrelated-tool 1.0\"\n").unwrap();
    let out_err = binary::smoke_test_binary(&bad_output).expect_err("unexpected output must fail");
    assert!(out_err.to_string().contains("输出异常"));

    let hang = tmp_dir.path().join("strmflow-hang");
    std::fs::write(&hang, "#!/bin/sh\nsleep 5\n").unwrap();
    let timeout_err = binary::smoke_test_binary_with_timeout(&hang, Duration::from_millis(150))
        .expect_err("hanging binary must time out");
    assert!(timeout_err.to_string().contains("超时"));
}

#[test]
fn test_restore_and_cleanup_backup_executable() {
    let tmp_dir = tempfile::tempdir().unwrap();
    let target = tmp_dir.path().join("strmflow");
    let new_bin = tmp_dir.path().join("strmflow-new");
    let backup = binary::backup_path_for(&target).unwrap();

    std::fs::write(&target, b"old-v1").unwrap();
    std::fs::write(&new_bin, b"new-v2").unwrap();
    binary::replace_executable_atomically(&target, &new_bin).unwrap();
    assert_eq!(std::fs::read(&target).unwrap(), b"new-v2");
    assert_eq!(std::fs::read(&backup).unwrap(), b"old-v1");

    binary::restore_backup_executable(&target).expect("restore .bak should succeed");
    assert_eq!(std::fs::read(&target).unwrap(), b"old-v1");
    assert!(!backup.exists());

    std::fs::write(&backup, b"stale-bak").unwrap();
    assert!(binary::cleanup_stale_backup(&target).unwrap());
    assert!(!backup.exists());
    assert!(!binary::cleanup_stale_backup(&target).unwrap());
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

async fn spawn_mock_github_api(stable_body: Value, dev_body: Value) -> String {
    let app = Router::new()
        .route(
            "/repos/RingoPipe/strmflow/releases/latest",
            get(move || {
                let body = stable_body.clone();
                async move { Json(body) }
            }),
        )
        .route(
            "/repos/RingoPipe/strmflow/commits/dev",
            get(move || {
                let body = dev_body.clone();
                async move { Json(body) }
            }),
        );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    format!("http://{}", addr)
}

fn sample_docker_runtime(current_image: &str) -> docker::DockerRuntimeInfo {
    docker::DockerRuntimeInfo {
        container_id: "cid-test-001".to_string(),
        container_name: "strmflow".to_string(),
        current_image: current_image.to_string(),
        current_image_id: "sha256:current0001".to_string(),
        host_socket_path: "/var/run/docker.sock".to_string(),
        compose_project: Some("strmflow".to_string()),
    }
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
async fn test_apply_update_watchtower_api_and_docker_manual_dispatch() {
    use axum::http::HeaderMap;
    use axum::routing::post;

    let gh_base = spawn_mock_github_api(
        json!({
            "tag_name": "v99.0.0",
            "html_url": "https://github.com/RingoPipe/strmflow/releases/tag/v99.0.0",
            "body": "release notes",
            "assets": []
        }),
        json!({
            "sha": "abcdef1234567890abcdef1234567890abcdef12",
            "html_url": "https://github.com/RingoPipe/strmflow/commit/abcdef1",
            "commit": { "message": "dev" }
        }),
    )
    .await;

    let captured_auth: Arc<parking_lot::Mutex<Option<String>>> =
        Arc::new(parking_lot::Mutex::new(None));
    let captured_auth_srv = captured_auth.clone();
    let wt_app = Router::new().route(
        "/v1/update",
        post(move |headers: HeaderMap| {
            let captured = captured_auth_srv.clone();
            async move {
                *captured.lock() = headers
                    .get(axum::http::header::AUTHORIZATION)
                    .and_then(|v| v.to_str().ok())
                    .map(str::to_string);
                axum::http::StatusCode::OK
            }
        }),
    );
    let wt_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let wt_addr = wt_listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(wt_listener, wt_app).await;
    });

    let mut cfg = AppConfig::default();
    cfg.server.block_private_outbound = false;
    cfg.update.watchtower_url = format!("http://{}/v1/update", wt_addr);
    cfg.update.watchtower_token = "wt-dispatch-token".to_string();

    let wt_mgr = UpdateManager::new()
        .with_github_api_base(gh_base.clone())
        .with_docker_runtime_override(None)
        .with_in_docker_override(true);
    let wt_res = wt_mgr
        .apply_update(&cfg, Some("stable"), false, false, false, || {})
        .await
        .expect("watchtower dispatch should succeed");
    assert!(wt_res.started);
    assert!(wt_res.will_restart);
    assert_eq!(wt_res.capability, UpdateCapability::WatchtowerApi);
    assert_eq!(wt_res.target_version, "v99.0.0");
    assert_eq!(
        captured_auth.lock().as_deref(),
        Some("Bearer wt-dispatch-token")
    );
    assert!(wt_mgr.is_applying());

    // Without Watchtower URL or Docker socket, in-Docker mode must report manual guidance.
    cfg.update.watchtower_url.clear();
    let manual_mgr = UpdateManager::new()
        .with_github_api_base(gh_base)
        .with_docker_runtime_override(None)
        .with_in_docker_override(true);
    let manual_err = manual_mgr
        .apply_update(&cfg, Some("stable"), false, false, false, || {})
        .await
        .expect_err("DockerManual must return compose guidance error");
    assert!(manual_err
        .to_string()
        .contains("docker compose pull && docker compose up -d"));
    assert!(!manual_mgr.is_applying());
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

#[tokio::test]
async fn test_trigger_watchtower_update_rejects_empty_and_ssrf_urls() {
    use axum::response::Redirect;
    use axum::routing::post;

    let mut cfg = AppConfig::default();
    for empty in ["", "   "] {
        cfg.update.watchtower_url = empty.to_string();
        let err = trigger_watchtower_update(&cfg)
            .await
            .expect_err("empty watchtower url must fail");
        assert!(err.to_string().contains("未配置 Watchtower HTTP API 地址"));
    }

    cfg.server.block_private_outbound = true;
    cfg.server.outbound_allowlist.clear();
    for (blocked, expected_fragments) in [
        ("http://127.0.0.1:8080/v1/update", &["出站请求已拦截"][..]),
        ("http://localhost:8080/v1/update", &["出站请求已拦截"][..]),
        ("http://10.0.0.5:8080/v1/update", &["出站请求已拦截"][..]),
        (
            "http://192.168.1.10:8080/v1/update",
            &["出站请求已拦截"][..],
        ),
        (
            "http://169.254.169.254/latest/meta-data/",
            &["出站请求已拦截", "链路本地/云元数据"][..],
        ),
        ("file:///etc/passwd", &["协议"][..]),
    ] {
        cfg.update.watchtower_url = blocked.to_string();
        let err = trigger_watchtower_update(&cfg)
            .await
            .expect_err("SSRF or non-http watchtower url must be rejected");
        let chain = format!("{:#}", err);
        for expected in expected_fragments {
            assert!(
                chain.contains(expected),
                "blocked URL {} error chain must contain {:?}, got: {}",
                blocked,
                expected,
                chain
            );
        }
    }

    // Allow initial loopback hop so the redirect policy is exercised against a metadata target.
    let redirect_app = Router::new().route(
        "/v1/update",
        post(|| async { Redirect::temporary("http://169.254.169.254/latest/meta-data/") }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(listener, redirect_app).await;
    });

    cfg.server.block_private_outbound = true;
    cfg.server.outbound_allowlist = vec!["127.0.0.1".to_string()];
    cfg.update.watchtower_url = format!("http://{}/v1/update", addr);
    let redirect_err = trigger_watchtower_update(&cfg)
        .await
        .expect_err("redirect to metadata IP must be blocked by OutboundPolicy");
    assert!(redirect_err
        .to_string()
        .contains("调用 Watchtower 更新接口失败"));
    let redirect_chain = format!("{:#}", redirect_err);
    assert!(
        redirect_chain.contains("出站请求已拦截") && redirect_chain.contains("链路本地/云元数据"),
        "redirect error chain must confirm OutboundPolicy metadata block, got: {}",
        redirect_chain
    );
}

#[tokio::test]
async fn test_trigger_watchtower_update_auth_header_and_status_handling() {
    use axum::http::{HeaderMap, StatusCode};
    use axum::routing::post;

    let observed_auths: Arc<parking_lot::Mutex<Vec<Option<String>>>> =
        Arc::new(parking_lot::Mutex::new(Vec::new()));
    let auths_ok = observed_auths.clone();
    let auths_no_content = observed_auths.clone();

    let app = Router::new()
        .route(
            "/ok",
            post(move |headers: HeaderMap| {
                let auths = auths_ok.clone();
                async move {
                    auths.lock().push(
                        headers
                            .get(axum::http::header::AUTHORIZATION)
                            .and_then(|v| v.to_str().ok())
                            .map(str::to_string),
                    );
                    StatusCode::OK
                }
            }),
        )
        .route(
            "/no-content",
            post(move |headers: HeaderMap| {
                let auths = auths_no_content.clone();
                async move {
                    auths.lock().push(
                        headers
                            .get(axum::http::header::AUTHORIZATION)
                            .and_then(|v| v.to_str().ok())
                            .map(str::to_string),
                    );
                    StatusCode::NO_CONTENT
                }
            }),
        )
        .route("/fail", post(|| async { StatusCode::BAD_GATEWAY }));

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let mut cfg = AppConfig::default();
    cfg.server.block_private_outbound = false;

    cfg.update.watchtower_url = format!("http://{}/ok", addr);
    cfg.update.watchtower_token = "  wt-secret-123  ".to_string();
    let ok_msg = trigger_watchtower_update(&cfg)
        .await
        .expect("200 OK watchtower response should succeed");
    assert!(ok_msg.contains("Watchtower API"));

    cfg.update.watchtower_url = format!("http://{}/no-content", addr);
    cfg.update.watchtower_token = "   ".to_string();
    let no_content_msg = trigger_watchtower_update(&cfg)
        .await
        .expect("204 No Content watchtower response should succeed");
    assert!(no_content_msg.contains("Watchtower API"));

    let recorded = observed_auths.lock().clone();
    assert_eq!(
        recorded,
        vec![Some("Bearer wt-secret-123".to_string()), None]
    );

    cfg.update.watchtower_url = format!("http://{}/fail", addr);
    let err = trigger_watchtower_update(&cfg)
        .await
        .expect_err("502 watchtower response must fail");
    assert!(err.to_string().contains("HTTP 502"));
}

#[test]
fn test_release_asset_spec_for_all_five_platforms_and_unsupported() {
    let cases: &[(&str, &str, &[&str], &str)] = &[
        (
            "linux",
            "x86_64",
            &["-linux-amd64.tar.gz", "-x86_64-unknown-linux-gnu.tar.gz"],
            "strmflow",
        ),
        (
            "linux",
            "aarch64",
            &["-linux-arm64.tar.gz", "-aarch64-unknown-linux-gnu.tar.gz"],
            "strmflow",
        ),
        (
            "windows",
            "x86_64",
            &["-windows-amd64.zip", "-x86_64-pc-windows-msvc.zip"],
            "strmflow.exe",
        ),
        (
            "macos",
            "aarch64",
            &["-macos-arm64.tar.gz", "-aarch64-apple-darwin.tar.gz"],
            "strmflow",
        ),
        (
            "macos",
            "x86_64",
            &["-macos-amd64.tar.gz", "-x86_64-apple-darwin.tar.gz"],
            "strmflow",
        ),
    ];

    for &(os, arch, expected_suffixes, expected_bin) in cases {
        let (suffixes, bin_name) = binary::release_asset_spec_for(os, arch)
            .unwrap_or_else(|| panic!("expected asset spec for ({os}, {arch})"));
        assert_eq!(suffixes, expected_suffixes);
        assert_eq!(bin_name, expected_bin);
        assert!(
            !suffixes[0].contains("unknown"),
            "preferred suffix for ({os}, {arch}) must not contain raw unknown triple"
        );
    }

    assert_eq!(
        binary::current_release_asset_spec(),
        binary::release_asset_spec_for(std::env::consts::OS, std::env::consts::ARCH)
    );

    for &(os, arch) in &[
        ("windows", "aarch64"),
        ("freebsd", "x86_64"),
        ("linux", "riscv64"),
        ("macos", "arm"),
    ] {
        assert_eq!(binary::release_asset_spec_for(os, arch), None);
    }
}

#[test]
fn test_release_asset_spec_prefers_clean_suffix_over_legacy_fallback() {
    let pick_best = |os: &str, arch: &str, names: &[&str]| -> Option<String> {
        let (suffixes, _) = binary::release_asset_spec_for(os, arch)?;
        let mut best_rank: Option<usize> = None;
        let mut best_name: Option<String> = None;
        for &name in names {
            if let Some(rank) = suffixes.iter().position(|suffix| name.ends_with(suffix)) {
                if best_rank.is_none_or(|best| rank < best) {
                    best_rank = Some(rank);
                    best_name = Some(name.to_string());
                }
            }
        }
        best_name
    };

    // Preferred clean archive name must win even when legacy target triple appears earlier.
    assert_eq!(
        pick_best(
            "linux",
            "x86_64",
            &[
                "strmflow-v0.3.3-x86_64-unknown-linux-gnu.tar.gz",
                "strmflow-v0.3.3-linux-amd64.tar.gz",
            ],
        )
        .as_deref(),
        Some("strmflow-v0.3.3-linux-amd64.tar.gz")
    );
    assert_eq!(
        pick_best(
            "windows",
            "x86_64",
            &[
                "strmflow-v0.3.3-x86_64-pc-windows-msvc.zip",
                "strmflow-v0.3.3-windows-amd64.zip",
            ],
        )
        .as_deref(),
        Some("strmflow-v0.3.3-windows-amd64.zip")
    );
    assert_eq!(
        pick_best(
            "macos",
            "aarch64",
            &[
                "strmflow-v0.3.3-aarch64-apple-darwin.tar.gz",
                "strmflow-v0.3.3-macos-arm64.tar.gz",
            ],
        )
        .as_deref(),
        Some("strmflow-v0.3.3-macos-arm64.tar.gz")
    );

    // Legacy archive name remains selectable when clean name is absent.
    assert_eq!(
        pick_best(
            "macos",
            "x86_64",
            &["strmflow-v0.3.3-x86_64-apple-darwin.tar.gz"],
        )
        .as_deref(),
        Some("strmflow-v0.3.3-x86_64-apple-darwin.tar.gz")
    );
}

#[test]
fn test_sha256_sums_strips_leading_dot_slash_and_binary_marker() {
    use sha2::Digest;

    let data = b"strmflow-atomic-checksum-test-payload";
    let mut hasher = sha2::Sha256::new();
    hasher.update(data);
    let hex = format!("{:x}", hasher.finalize());

    let filename = "strmflow-v0.3.4-macos-arm64.tar.gz";
    let dot_slash_sums = format!("{hex}  ./{filename}\n");
    binary::verify_sha256_sums(&dot_slash_sums, filename, data)
        .expect("leading ./ prefix in SHA256SUMS.txt should be stripped");

    let binary_dot_slash_sums = format!("{hex} *./{filename}\n");
    binary::verify_sha256_sums(&binary_dot_slash_sums, filename, data)
        .expect("leading *./ prefix in SHA256SUMS.txt should be stripped");

    let star_sums = format!("{hex} *{filename}\n");
    binary::verify_sha256_sums(&star_sums, filename, data)
        .expect("leading * prefix in SHA256SUMS.txt should be stripped");

    assert!(
        binary::verify_sha256_sums(&dot_slash_sums, filename, b"corrupted").is_err(),
        "corrupted payload must still fail verification"
    );
}
