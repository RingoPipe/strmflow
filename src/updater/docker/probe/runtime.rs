use super::super::payload::resolve_host_socket_path;
use super::super::socket::docker_request;
use super::super::DockerRuntimeInfo;
use super::container_id::candidate_self_container_ids;
use serde_json::Value;
use std::path::Path;
use std::time::Duration;

async fn ping_docker_socket(socket_path: &str) -> bool {
    let (ping_status, ping_body) = match docker_request(
        socket_path,
        "GET",
        "/_ping",
        None,
        Duration::from_secs(3),
    )
    .await
    {
        Ok(resp) => resp,
        Err(err) => {
            tracing::warn!(
                component = "docker_updater",
                stage = "probe_ping",
                socket_path = %socket_path,
                error = %err,
                "Docker socket exists but GET /_ping failed; Docker self-update will be unavailable"
            );
            return false;
        }
    };
    if ping_status != 200 {
        tracing::warn!(
            component = "docker_updater",
            stage = "probe_ping",
            socket_path = %socket_path,
            status = ping_status,
            body = %String::from_utf8_lossy(&ping_body).trim(),
            "Docker socket GET /_ping returned non-200 status; Docker self-update will be unavailable"
        );
        return false;
    }
    true
}

pub(super) fn parse_runtime_info(inspect: &Value, socket_path: &str) -> Option<DockerRuntimeInfo> {
    let container_id = inspect
        .get("Id")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    if container_id.is_empty() {
        return None;
    }
    let container_name = inspect
        .get("Name")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim_start_matches('/')
        .to_string();
    let current_image = inspect
        .pointer("/Config/Image")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let current_image_id = inspect
        .get("Image")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let compose_project = inspect
        .pointer("/Config/Labels/com.docker.compose.project")
        .and_then(Value::as_str)
        .map(str::to_string);
    let host_socket_path = resolve_host_socket_path(inspect, socket_path);

    Some(DockerRuntimeInfo {
        container_id,
        container_name,
        current_image,
        current_image_id,
        host_socket_path,
        compose_project,
    })
}

pub async fn probe_docker_runtime(socket_path: &str) -> Option<DockerRuntimeInfo> {
    if !Path::new(socket_path).exists() {
        return None;
    }
    if !ping_docker_socket(socket_path).await {
        return None;
    }
    for cand in candidate_self_container_ids() {
        let encoded =
            percent_encoding::utf8_percent_encode(&cand, percent_encoding::NON_ALPHANUMERIC);
        let path = format!("/containers/{}/json", encoded);
        let Ok((status, body)) =
            docker_request(socket_path, "GET", &path, None, Duration::from_secs(5)).await
        else {
            continue;
        };
        if status != 200 {
            continue;
        }
        let Ok(inspect) = serde_json::from_slice::<Value>(&body) else {
            continue;
        };
        if let Some(info) = parse_runtime_info(&inspect, socket_path) {
            return Some(info);
        }
    }
    None
}
