use super::guard::{force_delete_helper_container, wait_shutdown_signal, UnstartedHelperGuard};
use crate::updater::docker::payload::build_helper_container_payload;
use crate::updater::docker::socket::docker_request;
use crate::updater::docker::DockerRuntimeInfo;
use anyhow::{anyhow, bail, Context, Result};
use serde_json::Value;
use std::time::Duration;

pub(super) async fn create_helper_container(
    socket_path: &str,
    runtime: &DockerRuntimeInfo,
    target_image: &str,
    started: std::time::Instant,
    shutdown_rx: &mut Option<tokio::sync::watch::Receiver<bool>>,
) -> Result<String> {
    let helper_name = format!("strmflow-updater-{}", uuid::Uuid::new_v4().simple());
    let helper_payload = build_helper_container_payload(runtime, target_image);
    let create_path = format!("/containers/create?name={}", helper_name);

    let (create_st, create_body) = tokio::select! {
        biased;
        () = wait_shutdown_signal(shutdown_rx) => {
            bail!("服务正在关闭，已取消 Docker 自更新");
        }
        res = docker_request(
            socket_path,
            "POST",
            &create_path,
            Some(&helper_payload),
            Duration::from_secs(60),
        ) => res?,
    };
    if !(200..300).contains(&create_st) {
        tracing::warn!(
            component = "docker_updater",
            stage = "create_helper",
            target_image = %target_image,
            status = create_st,
            duration_ms = started.elapsed().as_millis() as u64,
            "Failed to create Docker self-update helper container"
        );
        bail!(
            "创建自更新辅助容器失败 (HTTP {}): {}",
            create_st,
            String::from_utf8_lossy(&create_body).trim()
        );
    }
    let created: Value = serde_json::from_slice(&create_body)?;
    created
        .get("Id")
        .and_then(Value::as_str)
        .ok_or_else(|| anyhow!("Docker 创建辅助容器未返回 Id"))
        .map(str::to_string)
}

pub(super) async fn start_helper_container_with_cleanup(
    socket_path: &str,
    helper_id: &str,
    target_image: &str,
    started: std::time::Instant,
    shutdown_rx: &mut Option<tokio::sync::watch::Receiver<bool>>,
) -> Result<()> {
    let mut helper_guard = UnstartedHelperGuard::new(socket_path, helper_id.to_string());
    let start_path = format!("/containers/{}/start", helper_id);
    let start_res = tokio::select! {
        biased;
        () = wait_shutdown_signal(shutdown_rx) => {
            force_delete_helper_container(socket_path, helper_id).await;
            helper_guard.disarm();
            bail!("服务正在关闭，已取消 Docker 自更新");
        }
        res = docker_request(
            socket_path,
            "POST",
            &start_path,
            None,
            Duration::from_secs(30),
        ) => res,
    };
    match start_res {
        Ok((start_st, _)) if (200..300).contains(&start_st) => {
            helper_guard.disarm();
            Ok(())
        }
        Ok((start_st, start_body)) => {
            tracing::warn!(
                component = "docker_updater",
                stage = "start_helper",
                target_image = %target_image,
                helper_id = %helper_id,
                status = start_st,
                duration_ms = started.elapsed().as_millis() as u64,
                "Failed to start Docker self-update helper container; cleaning up"
            );
            force_delete_helper_container(socket_path, helper_id).await;
            helper_guard.disarm();
            bail!(
                "启动自更新辅助容器失败 (HTTP {}): {}",
                start_st,
                String::from_utf8_lossy(&start_body).trim()
            );
        }
        Err(err) => {
            tracing::warn!(
                component = "docker_updater",
                stage = "start_helper",
                target_image = %target_image,
                helper_id = %helper_id,
                duration_ms = started.elapsed().as_millis() as u64,
                error = %err,
                "Transport error while starting Docker self-update helper container; cleaning up"
            );
            force_delete_helper_container(socket_path, helper_id).await;
            helper_guard.disarm();
            Err(err).context("启动自更新辅助容器请求失败")
        }
    }
}
