use super::payload::build_helper_container_payload;
use super::socket::{docker_request, pull_image};
use super::{DockerRuntimeInfo, DockerSelfUpdateOutcome};
use anyhow::{anyhow, bail, Context, Result};
use serde_json::Value;
use std::time::Duration;

const MAX_RETAINED_EXITED_HELPERS: usize = 3;

const STALE_CREATED_HELPER_GRACE_SECS: i64 = 30;

async fn wait_shutdown_signal(shutdown_rx: &mut Option<tokio::sync::watch::Receiver<bool>>) {
    match shutdown_rx.as_mut() {
        Some(rx) => {
            if *rx.borrow() {
                return;
            }
            loop {
                if rx.changed().await.is_err() {
                    std::future::pending::<()>().await;
                }
                if *rx.borrow() {
                    return;
                }
            }
        }
        None => std::future::pending::<()>().await,
    }
}

struct UnstartedHelperGuard {
    socket_path: String,
    helper_id: String,
    armed: bool,
}

impl UnstartedHelperGuard {
    fn new(socket_path: &str, helper_id: String) -> Self {
        Self {
            socket_path: socket_path.to_string(),
            helper_id,
            armed: true,
        }
    }

    fn disarm(&mut self) {
        self.armed = false;
    }
}

impl Drop for UnstartedHelperGuard {
    fn drop(&mut self) {
        if !self.armed {
            return;
        }
        let socket_path = std::mem::take(&mut self.socket_path);
        let helper_id = std::mem::take(&mut self.helper_id);
        if let Ok(handle) = tokio::runtime::Handle::try_current() {
            handle.spawn(async move {
                let encoded = percent_encoding::utf8_percent_encode(
                    &helper_id,
                    percent_encoding::NON_ALPHANUMERIC,
                );
                let _ = docker_request(
                    &socket_path,
                    "DELETE",
                    &format!("/containers/{}?force=true", encoded),
                    None,
                    Duration::from_secs(10),
                )
                .await;
            });
        }
    }
}

pub async fn trigger_docker_socket_self_update(
    socket_path: &str,
    runtime: &DockerRuntimeInfo,
    target_image: &str,
) -> Result<DockerSelfUpdateOutcome> {
    let (outcome, _) = trigger_docker_socket_self_update_tracked_with_cancel(
        socket_path,
        runtime,
        target_image,
        None,
    )
    .await?;
    Ok(outcome)
}

async fn guard_and_prune_helper_containers(socket_path: &str) -> Result<()> {
    let (list_st, list_body) = match docker_request(
        socket_path,
        "GET",
        "/containers/json?all=1",
        None,
        Duration::from_secs(10),
    )
    .await
    {
        Ok(resp) => resp,
        Err(err) => {
            tracing::warn!(
                component = "docker_updater",
                stage = "list_helpers",
                error = %err,
                "Failed to list existing updater helper containers; continuing self-update"
            );
            return Ok(());
        }
    };
    if list_st != 200 {
        tracing::warn!(
            component = "docker_updater",
            stage = "list_helpers",
            status = list_st,
            body = %String::from_utf8_lossy(&list_body).trim(),
            "Docker returned non-200 while listing updater helper containers; continuing self-update"
        );
        return Ok(());
    }
    let Ok(Value::Array(items)) = serde_json::from_slice::<Value>(&list_body) else {
        tracing::warn!(
            component = "docker_updater",
            stage = "list_helpers",
            "Failed to parse updater helper container list JSON; continuing self-update"
        );
        return Ok(());
    };

    let now_secs = chrono::Utc::now().timestamp();
    let mut exited_helpers: Vec<(i64, String)> = Vec::new();
    let mut stale_created_helpers: Vec<String> = Vec::new();
    for item in &items {
        let is_helper = item
            .get("Names")
            .and_then(Value::as_array)
            .is_some_and(|names| {
                names.iter().any(|n| {
                    n.as_str()
                        .is_some_and(|s| s.trim_start_matches('/').starts_with("strmflow-updater-"))
                })
            });
        if !is_helper {
            continue;
        }
        let state = item
            .get("State")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_ascii_lowercase();
        let helper_id = item
            .get("Id")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let created = item.get("Created").and_then(Value::as_i64).unwrap_or(0);
        if matches!(state.as_str(), "exited" | "dead") {
            if let Some(stale_id) = helper_id {
                exited_helpers.push((created, stale_id.to_string()));
            }
        } else if state == "created" {
            let is_fresh =
                created > 0 && now_secs.saturating_sub(created) < STALE_CREATED_HELPER_GRACE_SECS;
            if is_fresh {
                bail!("上一次自更新助手仍在收尾健康检查，请等待约 15-30 秒后再触发");
            }
            if let Some(stale_id) = helper_id {
                stale_created_helpers.push(stale_id.to_string());
            }
        } else if state != "removing" {
            bail!("上一次自更新助手仍在收尾健康检查，请等待约 15-30 秒后再触发");
        }
    }

    // Retain the newest exited helper containers for post-mortem `docker logs` inspection.
    exited_helpers.sort_by_key(|a| std::cmp::Reverse(a.0));
    let to_prune = stale_created_helpers.into_iter().chain(
        exited_helpers
            .into_iter()
            .skip(MAX_RETAINED_EXITED_HELPERS)
            .map(|(_, stale_id)| stale_id),
    );
    for stale_id in to_prune {
        let encoded_stale_id =
            percent_encoding::utf8_percent_encode(&stale_id, percent_encoding::NON_ALPHANUMERIC);
        match docker_request(
            socket_path,
            "DELETE",
            &format!("/containers/{}?force=true", encoded_stale_id),
            None,
            Duration::from_secs(10),
        )
        .await
        {
            Ok((del_st, _)) if (200..300).contains(&del_st) || del_st == 404 => {
                tracing::info!(
                    component = "docker_updater",
                    stage = "prune_exited_helpers",
                    helper_id = %stale_id,
                    status = del_st,
                    "Pruned stale updater helper container"
                );
            }
            Ok((del_st, del_body)) => {
                tracing::warn!(
                    component = "docker_updater",
                    stage = "prune_exited_helpers",
                    helper_id = %stale_id,
                    status = del_st,
                    body = %String::from_utf8_lossy(&del_body).trim(),
                    "Failed to prune stale updater helper container; continuing self-update"
                );
            }
            Err(err) => {
                tracing::warn!(
                    component = "docker_updater",
                    stage = "prune_exited_helpers",
                    helper_id = %stale_id,
                    error = %err,
                    "Failed to request pruning of stale updater helper container; continuing self-update"
                );
            }
        }
    }
    Ok(())
}

async fn force_delete_helper_container(socket_path: &str, helper_id: &str) {
    let _ = docker_request(
        socket_path,
        "DELETE",
        &format!("/containers/{}?force=true", helper_id),
        None,
        Duration::from_secs(10),
    )
    .await;
}

async fn create_helper_container(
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
        _ = wait_shutdown_signal(shutdown_rx) => {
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

async fn start_helper_container_with_cleanup(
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
        _ = wait_shutdown_signal(shutdown_rx) => {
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

pub(crate) async fn trigger_docker_socket_self_update_tracked_with_cancel(
    socket_path: &str,
    runtime: &DockerRuntimeInfo,
    target_image: &str,
    mut shutdown_rx: Option<tokio::sync::watch::Receiver<bool>>,
) -> Result<(DockerSelfUpdateOutcome, Option<String>)> {
    if shutdown_rx.as_ref().is_some_and(|rx| *rx.borrow()) {
        bail!("服务正在关闭，已取消 Docker 自更新");
    }
    let started = std::time::Instant::now();
    let pulled_image_id = tokio::select! {
        biased;
        _ = wait_shutdown_signal(&mut shutdown_rx) => {
            bail!("服务正在关闭，已取消 Docker 自更新");
        }
        res = pull_image(socket_path, target_image) => res?,
    };
    if !pulled_image_id.is_empty()
        && pulled_image_id == runtime.current_image_id
        && target_image == runtime.current_image
    {
        tracing::info!(
            component = "docker_updater",
            stage = "pull_image",
            target_image = %target_image,
            duration_ms = started.elapsed().as_millis() as u64,
            "Pulled Docker image matches running container image; skipping helper launch"
        );
        return Ok((DockerSelfUpdateOutcome::AlreadyCurrentImage, None));
    }

    tokio::select! {
        biased;
        _ = wait_shutdown_signal(&mut shutdown_rx) => {
            bail!("服务正在关闭，已取消 Docker 自更新");
        }
        res = guard_and_prune_helper_containers(socket_path) => res?,
    }

    let helper_id = create_helper_container(
        socket_path,
        runtime,
        target_image,
        started,
        &mut shutdown_rx,
    )
    .await?;
    start_helper_container_with_cleanup(
        socket_path,
        &helper_id,
        target_image,
        started,
        &mut shutdown_rx,
    )
    .await?;

    tracing::info!(
        component = "docker_updater",
        stage = "start_helper",
        target_image = %target_image,
        helper_id = %helper_id,
        duration_ms = started.elapsed().as_millis() as u64,
        "Started Docker self-update helper container"
    );

    Ok((
        DockerSelfUpdateOutcome::Started(format!(
            "已拉取镜像 {} 并启动热切换助手，容器即将重启更新（约 10-20 秒后自动恢复）",
            target_image
        )),
        Some(helper_id),
    ))
}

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
