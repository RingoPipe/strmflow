use super::{DockerRuntimeInfo, DockerSelfUpdateOutcome, HelperOutcome};
use anyhow::{bail, Result};

pub fn is_running_in_docker() -> bool {
    false
}

pub async fn probe_docker_runtime(_socket_path: &str) -> Option<DockerRuntimeInfo> {
    None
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

pub(crate) async fn trigger_docker_socket_self_update_tracked_with_cancel(
    _socket_path: &str,
    _runtime: &DockerRuntimeInfo,
    _target_image: &str,
    _shutdown_rx: Option<tokio::sync::watch::Receiver<bool>>,
) -> Result<(DockerSelfUpdateOutcome, Option<String>)> {
    bail!("当前平台不支持 Docker Unix Socket 自更新")
}

pub(crate) async fn inspect_helper_container_exited(
    _socket_path: &str,
    _helper_id: &str,
) -> Option<Option<i64>> {
    None
}

pub async fn run_docker_self_update_helper(
    _socket_path: &str,
    _container_id: &str,
    _new_image: &str,
) -> Result<HelperOutcome> {
    bail!("当前平台不支持 Docker Unix Socket 自更新")
}
