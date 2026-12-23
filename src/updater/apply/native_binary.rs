use super::super::binary;
use super::super::client::build_binary_download_client_with_policy;
use super::super::manager::{ApplyFailure, UpdateManager};
use super::super::types::{
    current_version, UpdateApplyResult, UpdateCapability, UpdateCheckInfo, UpdateStatusSnapshot,
};
use crate::models::AppConfig;
use crate::outbound::OutboundPolicy;
use anyhow::anyhow;
use std::time::Duration;

impl UpdateManager {
    pub(super) async fn apply_native_binary_update<F>(
        &self,
        cfg: &AppConfig,
        snap: &UpdateStatusSnapshot,
        latest: UpdateCheckInfo,
        request_shutdown: F,
    ) -> std::result::Result<(UpdateApplyResult, Option<String>), ApplyFailure>
    where
        F: FnOnce() + Send + 'static,
    {
        let fail_error = |err: anyhow::Error| ApplyFailure {
            capability: UpdateCapability::NativeBinary,
            outcome: "error",
            err,
        };
        let fail_rejected = |err: anyhow::Error| ApplyFailure {
            capability: UpdateCapability::NativeBinary,
            outcome: "rejected",
            err,
        };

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
        let (_, binary_name) = binary::current_release_asset_spec()
            .ok_or_else(|| fail_error(anyhow!("当前操作系统/架构暂未提供官方预编译二进制包")))?;
        let asset_name = latest
            .binary_asset_name
            .as_deref()
            .ok_or_else(|| fail_error(anyhow!("该 Release 未包含适配当前平台的安装包")))?;
        let asset_url = latest
            .binary_asset_url
            .as_deref()
            .ok_or_else(|| fail_error(anyhow!("缺少二进制安装包下载地址")))?;
        let checksums_url = latest.checksums_url.as_deref().ok_or_else(|| {
            fail_error(anyhow!(
                "缺少 SHA256SUMS.txt 校验文件，为安全起见已拒绝更新"
            ))
        })?;

        let policy = OutboundPolicy::from_config_and_env(
            cfg.server.block_private_outbound,
            &cfg.server.outbound_allowlist,
        );
        let client =
            build_binary_download_client_with_policy(cfg, policy.clone()).map_err(fail_error)?;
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
