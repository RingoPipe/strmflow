use super::super::{
    DockerRuntimeInfo, DEFAULT_DOCKER_SOCKET_PATH, HELPER_RESTART_MAX_RETRIES,
    HELPER_ROLE_LABEL_KEY, HELPER_ROLE_LABEL_VALUE, HELPER_TARGET_CONTAINER_LABEL_KEY,
};
use serde_json::{json, Value};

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
