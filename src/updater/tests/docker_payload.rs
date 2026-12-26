use super::super::*;
use serde_json::json;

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
            .map(Vec::len),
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

#[test]
fn test_build_recreate_container_plan_errors_fallback_and_links() {
    let missing_name = json!({ "Config": { "Image": "ghcr.io/ringopipe/strmflow:latest" } });
    assert!(
        docker::build_recreate_container_plan(&missing_name, "ghcr.io/ringopipe/strmflow:dev")
            .unwrap_err()
            .to_string()
            .contains("缺少 Name 字段")
    );

    let blank_name = json!({ "Name": "  / ", "Config": {} });
    assert!(
        docker::build_recreate_container_plan(&blank_name, "ghcr.io/ringopipe/strmflow:dev")
            .is_err()
    );

    let missing_config = json!({ "Name": "/strmflow" });
    assert!(docker::build_recreate_container_plan(
        &missing_config,
        "ghcr.io/ringopipe/strmflow:dev"
    )
    .unwrap_err()
    .to_string()
    .contains("缺少 Config 字段"));

    // When NetworkMode is not listed in NetworkSettings.Networks, the first network becomes primary
    // and endpoint Links are preserved while the previous short container ID alias is filtered out.
    let fallback_net = json!({
        "Id": "abcdef1234567890",
        "Name": "/strmflow",
        "Config": { "Image": "ghcr.io/ringopipe/strmflow:latest" },
        "HostConfig": { "NetworkMode": "default" },
        "NetworkSettings": {
            "Networks": {
                "custom_a": {
                    "Aliases": ["strmflow", "abcdef123456"],
                    "Links": ["db:db"]
                },
                "custom_b": {
                    "Links": ["cache:cache"]
                }
            }
        }
    });
    let plan =
        docker::build_recreate_container_plan(&fallback_net, "ghcr.io/ringopipe/strmflow:dev")
            .expect("fallback primary network plan");
    assert_eq!(plan.secondary_networks.len(), 1);
    assert!(plan
        .create_payload
        .pointer("/NetworkingConfig/EndpointsConfig/custom_a/Links")
        .is_some());
    assert_eq!(
        plan.create_payload
            .pointer("/NetworkingConfig/EndpointsConfig/custom_a/Aliases")
            .and_then(Value::as_array)
            .map(Vec::len),
        Some(1)
    );
}

#[test]
fn test_build_helper_container_payload_fallbacks_and_socket_normalization() {
    let mut rt = docker::DockerRuntimeInfo {
        container_id: "cid999".to_string(),
        container_name: "strmflow".to_string(),
        current_image: "ghcr.io/ringopipe/strmflow:stable".to_string(),
        current_image_id: "   ".to_string(),
        host_socket_path: "  ".to_string(),
        compose_project: None,
    };
    let payload_from_current = docker::build_helper_container_payload_with_env(
        &rt,
        "ghcr.io/ringopipe/strmflow:dev",
        Some("  "),
        Some(""),
    );
    assert_eq!(
        payload_from_current.get("Image").and_then(Value::as_str),
        Some("ghcr.io/ringopipe/strmflow:stable")
    );
    assert_eq!(
        payload_from_current
            .pointer("/HostConfig/Binds/0")
            .and_then(Value::as_str),
        Some("/var/run/docker.sock:/var/run/docker.sock")
    );
    assert_eq!(
        payload_from_current.get("Env"),
        Some(&json!([
            "STRMFLOW_LOG_FORMAT=text",
            "STRMFLOW_LOG_LEVEL=info"
        ]))
    );

    rt.current_image = " ".to_string();
    let payload_from_target = docker::build_helper_container_payload_with_env(
        &rt,
        "ghcr.io/ringopipe/strmflow:dev",
        None,
        None,
    );
    assert_eq!(
        payload_from_target.get("Image").and_then(Value::as_str),
        Some("ghcr.io/ringopipe/strmflow:dev")
    );

    let inspect_mounts = json!({
        "Mounts": [
            { "Destination": "/var/./run//docker.sock/", "Source": "  /host/run/docker.sock  " },
            { "Destination": "/empty-source.sock", "Source": "   " }
        ]
    });
    assert_eq!(
        docker::resolve_host_socket_path(&inspect_mounts, "/var/tmp/../run/docker.sock"),
        "/host/run/docker.sock"
    );
    assert_eq!(
        docker::resolve_host_socket_path(&inspect_mounts, "/empty-source.sock"),
        "/empty-source.sock"
    );
    assert_eq!(
        docker::resolve_host_socket_path(&json!({}), "  /custom/docker.sock  "),
        "/custom/docker.sock"
    );
}
