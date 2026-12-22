use super::{
    DockerRuntimeInfo, RecreateContainerPlan, SecondaryNetworkAttachment,
    DEFAULT_DOCKER_SOCKET_PATH, HELPER_RESTART_MAX_RETRIES, HELPER_ROLE_LABEL_KEY,
    HELPER_ROLE_LABEL_VALUE, HELPER_TARGET_CONTAINER_LABEL_KEY,
};
use anyhow::{anyhow, bail, Result};
use serde_json::{json, Value};

fn normalize_posix_path(path: &str) -> String {
    let trimmed = path.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let is_abs = trimmed.starts_with('/');
    let mut parts: Vec<&str> = Vec::new();
    for seg in trimmed.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            other => parts.push(other),
        }
    }
    if is_abs {
        format!("/{}", parts.join("/"))
    } else {
        parts.join("/")
    }
}

/// Resolves the host-side Docker socket path by matching the normalized `socket_path`
/// against `inspect["Mounts"][*]["Destination"]` and returning its `Source`.
/// Falls back to `socket_path` when no matching mount entry exists.
pub fn resolve_host_socket_path(inspect: &Value, socket_path: &str) -> String {
    let normalized_target = normalize_posix_path(socket_path);
    if !normalized_target.is_empty() {
        if let Some(mounts) = inspect.get("Mounts").and_then(Value::as_array) {
            for mount in mounts {
                let dest = mount
                    .get("Destination")
                    .and_then(Value::as_str)
                    .map(normalize_posix_path)
                    .unwrap_or_default();
                if dest == normalized_target {
                    if let Some(source) = mount
                        .get("Source")
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                    {
                        return source.to_string();
                    }
                }
            }
        }
    }
    socket_path.trim().to_string()
}

/// Builds the Docker `POST /containers/create` payload for the self-update helper container.
/// Uses the currently running image ID (falling back to the running image tag) so cross-channel
/// switches and downgrades always execute a helper CLI compatible with the triggering binary.
pub fn build_helper_container_payload(runtime: &DockerRuntimeInfo, target_image: &str) -> Value {
    let log_format = std::env::var("STRMFLOW_LOG_FORMAT").ok();
    let log_level = std::env::var("STRMFLOW_LOG_LEVEL").ok();
    build_helper_container_payload_with_env(
        runtime,
        target_image,
        log_format.as_deref(),
        log_level.as_deref(),
    )
}

pub(crate) fn build_helper_container_payload_with_env(
    runtime: &DockerRuntimeInfo,
    target_image: &str,
    log_format: Option<&str>,
    log_level: Option<&str>,
) -> Value {
    let helper_image = if !runtime.current_image_id.trim().is_empty() {
        runtime.current_image_id.trim()
    } else if !runtime.current_image.trim().is_empty() {
        runtime.current_image.trim()
    } else {
        target_image
    };
    let host_sock = if !runtime.host_socket_path.trim().is_empty() {
        runtime.host_socket_path.trim()
    } else {
        DEFAULT_DOCKER_SOCKET_PATH
    };
    let effective_log_format = log_format
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("text");
    let effective_log_level = log_level
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("info");
    json!({
        "Image": helper_image,
        "User": "0:0",
        "Labels": {
            HELPER_ROLE_LABEL_KEY: HELPER_ROLE_LABEL_VALUE,
            HELPER_TARGET_CONTAINER_LABEL_KEY: runtime.container_id,
        },
        "Env": [
            format!("STRMFLOW_LOG_FORMAT={}", effective_log_format),
            format!("STRMFLOW_LOG_LEVEL={}", effective_log_level)
        ],
        "Entrypoint": ["/usr/local/bin/strmflow"],
        "Cmd": [
            "--docker-self-update",
            "--container-id",
            runtime.container_id,
            "--image",
            target_image
        ],
        "HostConfig": {
            "AutoRemove": false,
            "RestartPolicy": {
                "Name": "on-failure",
                "MaximumRetryCount": HELPER_RESTART_MAX_RETRIES
            },
            "Binds": [format!("{}:{}", host_sock, DEFAULT_DOCKER_SOCKET_PATH)]
        }
    })
}

/// Extracts the original container name when a container has been renamed with the
/// `-rollback-<32-hex-uuid>` convention during a self-update cutover.
#[cfg(any(unix, test))]
pub(crate) fn derive_original_name_from_rollback(container_name: &str) -> Option<&str> {
    let trimmed = container_name.trim().trim_start_matches('/');
    let (orig, suffix) = trimmed.rsplit_once("-rollback-")?;
    if orig.is_empty() || suffix.len() != 32 || !suffix.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    Some(orig)
}

fn build_endpoint_config(net_val: &Value, prev_id: &str) -> Value {
    let mut ep = serde_json::Map::new();
    if let Some(ipam) = net_val.get("IPAMConfig").filter(|v| !v.is_null()) {
        ep.insert("IPAMConfig".to_string(), ipam.clone());
    }
    if let Some(aliases) = net_val.get("Aliases").and_then(Value::as_array) {
        let filtered: Vec<Value> = aliases
            .iter()
            .filter(|a| {
                a.as_str()
                    .map(|s| prev_id.is_empty() || !prev_id.starts_with(s))
                    .unwrap_or(true)
            })
            .cloned()
            .collect();
        if !filtered.is_empty() {
            ep.insert("Aliases".to_string(), Value::Array(filtered));
        }
    }
    if let Some(links) = net_val.get("Links").filter(|v| !v.is_null()) {
        ep.insert("Links".to_string(), links.clone());
    }
    Value::Object(ep)
}

/// Builds a structured recreation plan from a `GET /containers/{id}/json` inspect response
/// while swapping `Config.Image` to `new_image`.
///
/// Places at most one primary network in `NetworkingConfig.EndpointsConfig` for compatibility
/// with Docker Engine < 25.0 and >= 25.0, returning remaining networks for staged attachment
/// via `POST /networks/{network}/connect` before starting the replacement container.
pub fn build_recreate_container_plan(
    inspect: &Value,
    new_image: &str,
) -> Result<RecreateContainerPlan> {
    let raw_name = inspect
        .get("Name")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .trim_start_matches('/');
    if raw_name.is_empty() {
        bail!("容器 inspect 数据缺少 Name 字段");
    }

    let mut config = inspect
        .get("Config")
        .and_then(Value::as_object)
        .cloned()
        .ok_or_else(|| anyhow!("容器 inspect 数据缺少 Config 字段"))?;
    config.insert("Image".to_string(), Value::String(new_image.to_string()));
    // Drop ephemeral hostname only when it equals the previous container's short ID so
    // Docker assigns the new container's ID (unless a custom hostname was explicitly set).
    let prev_id = inspect.get("Id").and_then(Value::as_str).unwrap_or("");
    if let Some(hostname) = config.get("Hostname").and_then(Value::as_str) {
        if !hostname.is_empty() && prev_id.starts_with(hostname) {
            config.remove("Hostname");
        }
    }

    let host_config = inspect
        .get("HostConfig")
        .cloned()
        .unwrap_or_else(|| json!({}));
    let network_mode = host_config
        .get("NetworkMode")
        .and_then(Value::as_str)
        .unwrap_or("default")
        .to_string();

    let mut payload = serde_json::Map::new();
    for (k, v) in config {
        payload.insert(k, v);
    }
    payload.insert("HostConfig".to_string(), host_config);

    let mut secondary_networks = Vec::new();
    let is_special_net = matches!(network_mode.as_str(), "host" | "none")
        || network_mode.starts_with("container:")
        || network_mode.starts_with("service:");
    if !is_special_net {
        if let Some(networks) = inspect
            .pointer("/NetworkSettings/Networks")
            .and_then(Value::as_object)
        {
            let primary_name = if networks.contains_key(&network_mode) {
                Some(network_mode.as_str())
            } else {
                networks.keys().next().map(String::as_str)
            };

            if let Some(primary) = primary_name {
                if let Some(primary_val) = networks.get(primary) {
                    let mut endpoints = serde_json::Map::new();
                    endpoints.insert(
                        primary.to_string(),
                        build_endpoint_config(primary_val, prev_id),
                    );
                    payload.insert(
                        "NetworkingConfig".to_string(),
                        json!({ "EndpointsConfig": endpoints }),
                    );
                }

                for (net_name, net_val) in networks {
                    if net_name.as_str() == primary {
                        continue;
                    }
                    secondary_networks.push(SecondaryNetworkAttachment {
                        network_name: net_name.clone(),
                        endpoint_config: build_endpoint_config(net_val, prev_id),
                    });
                }
            }
        }
    }

    Ok(RecreateContainerPlan {
        container_name: raw_name.to_string(),
        create_payload: Value::Object(payload),
        secondary_networks,
    })
}

/// Builds a Docker `POST /containers/create` JSON body from a `GET /containers/{id}/json`
/// inspect response while swapping `Config.Image` to `new_image`.
pub fn build_recreate_container_payload(
    inspect: &Value,
    new_image: &str,
) -> Result<(String, Value)> {
    let plan = build_recreate_container_plan(inspect, new_image)?;
    Ok((plan.container_name, plan.create_payload))
}
