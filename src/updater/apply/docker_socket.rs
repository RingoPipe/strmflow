use super::super::docker;
use super::super::manager::{ApplyFailure, UpdateManager};
use super::super::types::{
    UpdateApplyResult, UpdateCapability, UpdateCheckInfo, UpdateStatusSnapshot,
};
use anyhow::anyhow;

impl UpdateManager {
    pub(super) async fn apply_docker_socket_update(
        &self,
        snap: &UpdateStatusSnapshot,
        latest: UpdateCheckInfo,
    ) -> std::result::Result<(UpdateApplyResult, Option<String>), ApplyFailure> {
        let fail_error = |err: anyhow::Error| ApplyFailure {
            capability: UpdateCapability::DockerSocket,
            outcome: "error",
            err,
        };
        let runtime = self
            .probe_docker_runtime()
            .await
            .ok_or_else(|| fail_error(anyhow!("Docker Socket 不可用，请检查挂载权限")))?;
        let target_image = snap
            .target_image
            .clone()
            .unwrap_or_else(|| runtime.current_image.clone());
        let (outcome, helper_id) = docker::trigger_docker_socket_self_update_tracked_with_cancel(
            &self.docker_socket_path,
            &runtime,
            &target_image,
            self.current_shutdown_rx(),
        )
        .await
        .map_err(fail_error)?;
        Ok((
            build_docker_socket_apply_result(
                outcome,
                latest.latest_version,
                latest.has_update,
                &target_image,
            ),
            helper_id,
        ))
    }
}

pub(crate) fn build_docker_socket_apply_result(
    outcome: docker::DockerSelfUpdateOutcome,
    latest_version: String,
    has_update: bool,
    target_image: &str,
) -> UpdateApplyResult {
    match outcome {
        docker::DockerSelfUpdateOutcome::AlreadyCurrentImage => {
            let message = if has_update {
                format!(
                    "已检测到新版本 {}，但远端镜像 ({}) 与当前容器一致；CI 镜像可能仍在构建发布中，请 3–5 分钟后重试",
                    latest_version, target_image
                )
            } else {
                format!("当前容器已是最新镜像 ({})", target_image)
            };
            UpdateApplyResult {
                started: false,
                will_restart: false,
                capability: UpdateCapability::DockerSocket,
                target_version: latest_version,
                message,
            }
        }
        docker::DockerSelfUpdateOutcome::Started(message) => UpdateApplyResult {
            started: true,
            will_restart: true,
            capability: UpdateCapability::DockerSocket,
            target_version: latest_version,
            message,
        },
    }
}
