use super::super::binary;
use super::super::docker;
use super::super::types::{
    current_build_channel, current_build_commit, current_version, process_boot_id,
    UpdateCapability, UpdateStatusSnapshot,
};
use super::super::version::{
    build_target_image_for_channel, compose_drift_warning_for_channel,
    infer_channel_from_image_tag, pinned_tag_warning_for_image, resolve_effective_channel,
};
use super::UpdateManager;
use crate::models::AppConfig;

impl UpdateManager {
    pub(in crate::updater) async fn probe_docker_runtime(
        &self,
    ) -> Option<docker::DockerRuntimeInfo> {
        self.probe_docker_runtime_if_in_docker(true).await
    }

    async fn probe_docker_runtime_if_in_docker(
        &self,
        in_docker: bool,
    ) -> Option<docker::DockerRuntimeInfo> {
        #[cfg(test)]
        if let Some(ref override_runtime) = self.test_docker_runtime {
            return override_runtime.clone();
        }
        if in_docker {
            docker::probe_docker_runtime(&self.docker_socket_path).await
        } else {
            None
        }
    }

    fn is_running_in_docker(&self) -> bool {
        #[cfg(test)]
        if let Some(override_in_docker) = self.test_in_docker {
            return override_in_docker;
        }
        docker::is_running_in_docker()
    }

    pub(in crate::updater) async fn detect_capability(&self, cfg: &AppConfig) -> UpdateCapability {
        let in_docker = self.is_running_in_docker();
        let docker_runtime = self.probe_docker_runtime_if_in_docker(in_docker).await;
        if docker_runtime.is_some() {
            UpdateCapability::DockerSocket
        } else if in_docker {
            if !cfg.update.watchtower_url.trim().is_empty() {
                UpdateCapability::WatchtowerApi
            } else {
                UpdateCapability::DockerManual
            }
        } else {
            UpdateCapability::NativeBinary
        }
    }

    pub fn should_notify_for(&self, key: &str) -> bool {
        let trimmed = key.trim();
        if trimmed.is_empty() {
            return false;
        }
        let mut guard = self.last_notified_key.write();
        if guard.as_deref() == Some(trimmed) {
            return false;
        }
        *guard = Some(trimmed.to_string());
        true
    }

    pub async fn status_snapshot(
        &self,
        cfg: &AppConfig,
        override_channel: Option<&str>,
    ) -> UpdateStatusSnapshot {
        self.status_snapshot_with_docker_env(cfg, override_channel, self.is_running_in_docker())
            .await
    }

    pub(crate) async fn status_snapshot_with_docker_env(
        &self,
        cfg: &AppConfig,
        override_channel: Option<&str>,
        in_docker: bool,
    ) -> UpdateStatusSnapshot {
        let docker_runtime = self.probe_docker_runtime_if_in_docker(in_docker).await;
        let in_docker = docker_runtime.is_some() || in_docker;

        let runtime_channel = docker_runtime
            .as_ref()
            .and_then(|rt| infer_channel_from_image_tag(&rt.current_image))
            .unwrap_or_else(|| current_build_channel().to_string());

        let effective_channel = resolve_effective_channel(
            override_channel.unwrap_or(cfg.update.channel.as_str()),
            &runtime_channel,
        );

        let capability = if docker_runtime.is_some() {
            UpdateCapability::DockerSocket
        } else if in_docker {
            if !cfg.update.watchtower_url.trim().is_empty() {
                UpdateCapability::WatchtowerApi
            } else {
                UpdateCapability::DockerManual
            }
        } else {
            UpdateCapability::NativeBinary
        };

        let container_image = docker_runtime.as_ref().map(|r| r.current_image.clone());
        let target_image = container_image
            .as_deref()
            .map(|img| build_target_image_for_channel(img, &effective_channel));

        let compose_drift_warning = container_image
            .as_deref()
            .and_then(|img| compose_drift_warning_for_channel(img, &effective_channel));
        let pinned_tag_warning = container_image
            .as_deref()
            .and_then(|img| pinned_tag_warning_for_image(img, &effective_channel));

        let latest = self.cached_checks.read().get(&effective_channel).cloned();
        let can_self_update = match capability {
            UpdateCapability::DockerSocket | UpdateCapability::WatchtowerApi => true,
            UpdateCapability::DockerManual => false,
            UpdateCapability::NativeBinary => {
                effective_channel == "stable" && binary::current_release_asset_spec().is_some()
            }
        };

        let manual_command = if in_docker {
            let tag = if effective_channel == "dev" {
                "dev"
            } else {
                "latest"
            };
            Some(format!(
                "docker compose pull && docker compose up -d  # ghcr.io/ringopipe/strmflow:{}",
                tag
            ))
        } else {
            None
        };

        UpdateStatusSnapshot {
            boot_id: process_boot_id().to_string(),
            current_version: current_version().to_string(),
            current_commit: current_build_commit().to_string(),
            current_channel: runtime_channel,
            effective_channel,
            capability,
            can_self_update,
            in_docker,
            container_image,
            target_image,
            compose_drift_warning,
            pinned_tag_warning,
            manual_command,
            applying: self.is_applying(),
            last_error: self.last_error.read().clone(),
            latest,
        }
    }
}
