mod docker_socket;
mod native_binary;

use super::manager::{ApplyFailure, UpdateManager};
use super::types::{UpdateApplyResult, UpdateCapability};
use super::watchtower::trigger_watchtower_update;
use crate::models::AppConfig;
use anyhow::{anyhow, bail, Result};
use std::time::Instant;

#[cfg(test)]
pub(crate) use docker_socket::build_docker_socket_apply_result;

impl UpdateManager {
    pub async fn apply_update<F>(
        &self,
        cfg: &AppConfig,
        override_channel: Option<&str>,
        allow_channel_switch: bool,
        force_while_busy: bool,
        has_active_jobs: bool,
        request_shutdown: F,
    ) -> Result<UpdateApplyResult>
    where
        F: FnOnce() + Send + 'static,
    {
        let started = Instant::now();
        if has_active_jobs && !force_while_busy {
            let capability = self.detect_capability(cfg).await;
            let elapsed = started.elapsed();
            let capability_label = capability.as_metric_label();
            crate::metrics::record_updater_apply(capability_label, "rejected", elapsed);
            tracing::warn!(
                component = "updater",
                capability = capability_label,
                outcome = "rejected",
                reason = "active_jobs",
                duration_ms = elapsed.as_millis() as u64,
                "Self-update apply rejected while background jobs are active"
            );
            bail!("当前有正在运行的同步、拉树或工作流任务，请等待空闲后再更新");
        }
        let Some(guard) = self.try_acquire_apply_guard() else {
            let capability = self.detect_capability(cfg).await;
            let elapsed = started.elapsed();
            let capability_label = capability.as_metric_label();
            crate::metrics::record_updater_apply(capability_label, "rejected", elapsed);
            tracing::warn!(
                component = "updater",
                capability = capability_label,
                outcome = "rejected",
                reason = "already_applying",
                duration_ms = elapsed.as_millis() as u64,
                "Self-update apply rejected because another update is already in progress"
            );
            bail!("已有更新任务正在执行中，请勿重复触发");
        };

        let res = self
            .apply_update_inner(
                cfg,
                override_channel,
                allow_channel_switch,
                request_shutdown,
            )
            .await;

        match res {
            Ok((ok, helper_id)) => {
                self.finish_apply_with_helper_timed(guard, Ok(ok), helper_id, started)
            }
            Err(failure) => self.finish_apply_with_helper_timed(guard, Err(failure), None, started),
        }
    }

    async fn apply_update_inner<F>(
        &self,
        cfg: &AppConfig,
        override_channel: Option<&str>,
        allow_channel_switch: bool,
        request_shutdown: F,
    ) -> std::result::Result<(UpdateApplyResult, Option<String>), ApplyFailure>
    where
        F: FnOnce() + Send + 'static,
    {
        let snap = match self.check_for_updates(cfg, override_channel).await {
            Ok(snap) => snap,
            Err(err) => {
                let capability = self.detect_capability(cfg).await;
                return Err(ApplyFailure {
                    capability,
                    outcome: "error",
                    err,
                });
            }
        };
        let capability = snap.capability;
        let fail_error = |err: anyhow::Error| ApplyFailure {
            capability,
            outcome: "error",
            err,
        };
        let fail_rejected = |err: anyhow::Error| ApplyFailure {
            capability,
            outcome: "rejected",
            err,
        };

        let latest = snap
            .latest
            .clone()
            .ok_or_else(|| fail_error(anyhow!("未能获取到最新版本信息")))?;

        if snap.compose_drift_warning.is_some() && !allow_channel_switch {
            return Err(fail_rejected(anyhow!(
                "{}",
                snap.compose_drift_warning
                    .as_deref()
                    .unwrap_or("跨通道更新需显式确认")
            )));
        }

        match capability {
            UpdateCapability::DockerSocket => self.apply_docker_socket_update(&snap, latest).await,
            UpdateCapability::WatchtowerApi => {
                let msg = trigger_watchtower_update(cfg).await.map_err(fail_error)?;
                Ok((
                    UpdateApplyResult {
                        started: true,
                        will_restart: true,
                        capability: UpdateCapability::WatchtowerApi,
                        target_version: latest.latest_version,
                        message: msg,
                    },
                    None,
                ))
            }
            UpdateCapability::DockerManual => Err(fail_rejected(anyhow!(
                "当前 Docker 容器未挂载 /var/run/docker.sock 且未配置 Watchtower API，请在宿主机执行 docker compose pull && docker compose up -d 完成更新"
            ))),
            UpdateCapability::NativeBinary => {
                self.apply_native_binary_update(cfg, &snap, latest, request_shutdown)
                    .await
            }
        }
    }
}
