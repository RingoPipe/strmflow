mod guard;
mod inspect;
mod lifecycle;
mod prune;

pub(crate) use inspect::inspect_helper_container_exited;

use super::socket::pull_image;
use super::{DockerRuntimeInfo, DockerSelfUpdateOutcome};
use anyhow::{bail, Result};
use guard::wait_shutdown_signal;
use lifecycle::{create_helper_container, start_helper_container_with_cleanup};
use prune::guard_and_prune_helper_containers;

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
        () = wait_shutdown_signal(&mut shutdown_rx) => {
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
        () = wait_shutdown_signal(&mut shutdown_rx) => {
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
