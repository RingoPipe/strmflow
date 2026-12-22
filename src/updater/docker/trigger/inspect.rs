use crate::updater::docker::socket::docker_request;
use serde_json::Value;
use std::time::Duration;

/// Inspects a helper container to check whether it has already exited or been auto-removed.
/// Returns `Some(exit_code)` once the helper is no longer running, or `None` while running
/// or when the Docker daemon cannot be reached.
pub(crate) async fn inspect_helper_container_exited(
    socket_path: &str,
    helper_id: &str,
) -> Option<Option<i64>> {
    let encoded_id =
        percent_encoding::utf8_percent_encode(helper_id, percent_encoding::NON_ALPHANUMERIC);
    let Ok((status, body)) = docker_request(
        socket_path,
        "GET",
        &format!("/containers/{}/json", encoded_id),
        None,
        Duration::from_secs(5),
    )
    .await
    else {
        return None;
    };
    if status == 404 {
        return Some(None);
    }
    if status != 200 {
        return None;
    }
    let Ok(inspect) = serde_json::from_slice::<Value>(&body) else {
        return None;
    };
    let running = inspect
        .pointer("/State/Running")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let restarting = inspect
        .pointer("/State/Restarting")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    if running || restarting {
        None
    } else {
        let exit_code = inspect.pointer("/State/ExitCode").and_then(Value::as_i64);
        Some(exit_code)
    }
}
