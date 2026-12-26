use crate::models::AppConfig;
use crate::outbound::{build_redirect_policy, OutboundPolicy, ValidatingDnsResolver};
use anyhow::{bail, Context, Result};
use parking_lot::RwLock;
use std::sync::Arc;
use std::time::Duration;

pub(super) async fn trigger_watchtower_update(cfg: &AppConfig) -> Result<String> {
    let url = cfg.update.watchtower_url.trim();
    if url.is_empty() {
        bail!("未配置 Watchtower HTTP API 地址");
    }
    let policy = OutboundPolicy::from_config_and_env(
        cfg.server.block_private_outbound,
        &cfg.server.outbound_allowlist,
    );
    let validated = policy.validate_url(url)?;
    let shared_policy = Arc::new(RwLock::new(policy));
    let client = reqwest::Client::builder()
        .dns_resolver(Arc::new(ValidatingDnsResolver::new(shared_policy.clone())))
        .redirect(build_redirect_policy(shared_policy))
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(60))
        .build()
        .context("构建 Watchtower HTTP 客户端失败")?;

    let mut req = client.post(validated);
    let token = cfg.update.watchtower_token.trim();
    if !token.is_empty() {
        req = req.header("Authorization", format!("Bearer {}", token));
    }
    let resp = req
        .send()
        .await
        .map_err(|e| super::client::format_request_error("调用 Watchtower 更新接口失败", e))?;
    if !resp.status().is_success() {
        bail!("Watchtower 返回异常状态 HTTP {}", resp.status().as_u16());
    }
    Ok("已通过 Watchtower API 触发镜像拉取与容器滚动更新".to_string())
}
