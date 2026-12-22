use crate::updater::docker::socket::docker_request;
use anyhow::{anyhow, Context};
use serde_json::Value;
use std::time::Duration;

pub(super) enum StopVerifyError {
    PreStopOrStillRunning(anyhow::Error),
    PostStopInspectFailed(anyhow::Error),
}

pub(super) async fn rename_old_container_for_rollback(
    socket_path: &str,
    container_id: &str,
    encoded_id: &str,
    rollback_name: &str,
) -> std::result::Result<(), String> {
    let encoded_rb =
        percent_encoding::utf8_percent_encode(rollback_name, percent_encoding::NON_ALPHANUMERIC);
    tracing::info!(
        component = "docker_updater",
        stage = "rename_old_container",
        container_id = %container_id,
        rollback_name = %rollback_name,
        "Renaming stopped container to rollback name"
    );
    match docker_request(
        socket_path,
        "POST",
        &format!("/containers/{}/rename?name={}", encoded_id, encoded_rb),
        None,
        Duration::from_secs(15),
    )
    .await
    {
        Ok((ren_st, ren_body)) if !(200..300).contains(&ren_st) => Err(format!(
            "重命名旧容器失败 (HTTP {}): {}",
            ren_st,
            String::from_utf8_lossy(&ren_body).trim()
        )),
        Err(err) => Err(format!("重命名旧容器请求失败: {}", err)),
        Ok(_) => Ok(()),
    }
}

pub(super) async fn stop_and_verify_container(
    socket_path: &str,
    container_id: &str,
    encoded_id: &str,
    inspect_timeout: Duration,
) -> std::result::Result<(), StopVerifyError> {
    tracing::info!(
        component = "docker_updater",
        stage = "stop_old_container",
        container_id = %container_id,
        "Stopping old container"
    );
    let (stop_st, stop_body) = docker_request(
        socket_path,
        "POST",
        &format!("/containers/{}/stop?t=25", encoded_id),
        None,
        Duration::from_secs(40),
    )
    .await
    .context("停止旧容器请求失败")
    .map_err(StopVerifyError::PreStopOrStillRunning)?;
    if !(200..300).contains(&stop_st) && stop_st != 304 {
        return Err(StopVerifyError::PreStopOrStillRunning(anyhow!(
            "停止旧容器失败 (HTTP {}): {}",
            stop_st,
            String::from_utf8_lossy(&stop_body).trim()
        )));
    }

    let (inspect_st, inspect_body) = docker_request(
        socket_path,
        "GET",
        &format!("/containers/{}/json", encoded_id),
        None,
        inspect_timeout,
    )
    .await
    .context("停止后检查旧容器状态失败")
    .map_err(StopVerifyError::PostStopInspectFailed)?;
    if inspect_st != 200 {
        return Err(StopVerifyError::PostStopInspectFailed(anyhow!(
            "停止后检查旧容器状态返回异常 (HTTP {}): {}",
            inspect_st,
            String::from_utf8_lossy(&inspect_body).trim()
        )));
    }
    let state_json: Value = serde_json::from_slice(&inspect_body)
        .context("解析停止后旧容器状态 JSON 失败")
        .map_err(StopVerifyError::PostStopInspectFailed)?;
    let running = state_json
        .pointer("/State/Running")
        .and_then(Value::as_bool);
    match running {
        Some(false) => {}
        Some(true) => {
            return Err(StopVerifyError::PreStopOrStillRunning(anyhow!(
                "停止旧容器后 State.Running 仍为 Some(true)，已中止更新以避免容器重复运行"
            )));
        }
        None => {
            return Err(StopVerifyError::PostStopInspectFailed(anyhow!(
                "停止旧容器后 State.Running 仍为 None，无法确认旧容器状态"
            )));
        }
    }
    tracing::info!(
        component = "docker_updater",
        stage = "stop_old_container",
        container_id = %container_id,
        stop_status = stop_st,
        "Verified old container is stopped"
    );
    Ok(())
}
