use super::types::current_version;
use crate::models::AppConfig;
use crate::outbound::{build_redirect_policy, OutboundPolicy, ValidatingDnsResolver};
use anyhow::{anyhow, Context, Result};
use parking_lot::RwLock;
use std::sync::Arc;
use std::time::Duration;

const BINARY_DOWNLOAD_TOTAL_TIMEOUT: Duration = Duration::from_secs(600);

pub(crate) fn format_request_error(context_msg: &str, err: reqwest::Error) -> anyhow::Error {
    let sanitized = err.without_url();
    let mut chain = sanitized.to_string();
    let mut source = std::error::Error::source(&sanitized);
    while let Some(cause) = source {
        chain.push_str(": ");
        chain.push_str(&cause.to_string());
        source = cause.source();
    }
    anyhow!("{}: {}", context_msg, chain)
}

#[cfg(test)]
pub(super) fn build_github_client(cfg: &AppConfig) -> Result<reqwest::Client> {
    let policy = OutboundPolicy::from_config_and_env(
        cfg.server.block_private_outbound,
        &cfg.server.outbound_allowlist,
    );
    build_github_client_with_policy(cfg, policy)
}

fn build_outbound_client_builder(
    cfg: &AppConfig,
    policy: OutboundPolicy,
) -> Result<reqwest::ClientBuilder> {
    let proxy_url = cfg.google.proxy_url.trim();
    if !proxy_url.is_empty() {
        policy
            .validate_proxy_url(proxy_url)
            .map_err(|e| anyhow!("代理地址无效: {}", e))?;
    }
    let shared_policy = Arc::new(RwLock::new(policy));
    let mut builder = reqwest::Client::builder()
        .user_agent(format!("StrmFlow/{}", current_version()))
        .dns_resolver(Arc::new(ValidatingDnsResolver::new(shared_policy.clone())))
        .redirect(build_redirect_policy(shared_policy))
        .connect_timeout(Duration::from_secs(10));
    if !proxy_url.is_empty() {
        builder = builder.proxy(
            reqwest::Proxy::all(proxy_url)
                .map_err(|e| anyhow!("代理地址无效: {}", e.without_url()))?,
        );
    }
    Ok(builder)
}

pub(super) fn build_github_client_with_policy(
    cfg: &AppConfig,
    policy: OutboundPolicy,
) -> Result<reqwest::Client> {
    build_outbound_client_builder(cfg, policy)?
        .timeout(Duration::from_secs(60))
        .build()
        .context("初始化更新 HTTP 客户端失败")
}

pub(super) fn build_binary_download_client_with_policy(
    cfg: &AppConfig,
    policy: OutboundPolicy,
) -> Result<reqwest::Client> {
    build_outbound_client_builder(cfg, policy)?
        .read_timeout(Duration::from_secs(30))
        .timeout(BINARY_DOWNLOAD_TOTAL_TIMEOUT)
        .build()
        .context("初始化二进制下载 HTTP 客户端失败")
}
