use super::binary;
use super::client::build_binary_download_client_with_policy;
use super::docker;
use super::manager::{ApplyFailure, UpdateManager};
use super::types::{current_version, UpdateApplyResult, UpdateCapability};
use super::watchtower::trigger_watchtower_update;
use crate::models::AppConfig;
use crate::outbound::OutboundPolicy;
use anyhow::{anyhow, bail, Result};
use std::time::{Duration, Instant};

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
            UpdateCapability::DockerSocket => {
                let runtime = self
                    .probe_docker_runtime()
                    .await
                    .ok_or_else(|| fail_error(anyhow!("Docker Socket 不可用，请检查挂载权限")))?;
                let target_image = snap
                    .target_image
                    .clone()
                    .unwrap_or_else(|| runtime.current_image.clone());
                let (outcome, helper_id) =
                    docker::trigger_docker_socket_self_update_tracked_with_cancel(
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
                if snap.effective_channel != "stable" {
                    return Err(fail_rejected(anyhow!(
                        "原生二进制部署仅支持稳定版 (stable) 自动下载更新；测试版请使用 Docker :dev 镜像"
                    )));
                }
                if !latest.has_update {
                    return Ok((
                        UpdateApplyResult {
                            started: false,
                            will_restart: false,
                            capability: UpdateCapability::NativeBinary,
                            target_version: latest.latest_version,
                            message: format!("当前已是最新版本 v{}", current_version()),
                        },
                        None,
                    ));
                }
                let (_, binary_name) = binary::current_release_asset_spec().ok_or_else(|| {
                    fail_error(anyhow!("当前操作系统/架构暂未提供官方预编译二进制包"))
                })?;
                let asset_name = latest
                    .binary_asset_name
                    .as_deref()
                    .ok_or_else(|| fail_error(anyhow!("该 Release 未包含适配当前平台的安装包")))?;
                let asset_url = latest
                    .binary_asset_url
                    .as_deref()
                    .ok_or_else(|| fail_error(anyhow!("缺少二进制安装包下载地址")))?;
                let checksums_url = latest.checksums_url.as_deref().ok_or_else(|| {
                    fail_error(anyhow!("缺少 SHA256SUMS.txt 校验文件，为安全起见已拒绝更新"))
                })?;

                let policy = OutboundPolicy::from_config_and_env(
                    cfg.server.block_private_outbound,
                    &cfg.server.outbound_allowlist,
                );
                let client = build_binary_download_client_with_policy(cfg, policy.clone())
                    .map_err(fail_error)?;
                let shutdown_rx = self.current_shutdown_rx();
                let msg = {
                    #[cfg(test)]
                    if let Some(ref stub_msg) = self.test_native_apply_result {
                        stub_msg.clone()
                    } else {
                        binary::apply_native_binary_update_with_cancel(
                            &client,
                            &policy,
                            binary::BinaryUpdateSpec {
                                asset_name,
                                asset_url,
                                checksums_url,
                                binary_name,
                            },
                            shutdown_rx,
                        )
                        .await
                        .map_err(fail_error)?
                    }
                    #[cfg(not(test))]
                    {
                        binary::apply_native_binary_update_with_cancel(
                            &client,
                            &policy,
                            binary::BinaryUpdateSpec {
                                asset_name,
                                asset_url,
                                checksums_url,
                                binary_name,
                            },
                            shutdown_rx,
                        )
                        .await
                        .map_err(fail_error)?
                    }
                };

                tokio::spawn(async move {
                    tokio::time::sleep(Duration::from_millis(800)).await;
                    request_shutdown();
                });

                Ok((
                    UpdateApplyResult {
                        started: true,
                        will_restart: true,
                        capability: UpdateCapability::NativeBinary,
                        target_version: latest.latest_version,
                        message: msg,
                    },
                    None,
                ))
            }
        }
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
