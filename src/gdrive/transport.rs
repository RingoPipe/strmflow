use super::hub::GoogleDriveHub;
use crate::outbound::{build_redirect_policy, OutboundPolicy, ValidatingDnsResolver};
use anyhow::{Context, Result};
use parking_lot::RwLock;
use reqwest::{Client, Proxy};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;

pub struct PreparedGDriveReconfigure {
    outbound_policy: OutboundPolicy,
    proxy_url: String,
    qps_limit: f64,
    rebuilt_clients: Option<(Client, Client)>,
}

pub(in crate::gdrive) struct TransportState {
    pub(in crate::gdrive) proxy_url: String,
    pub(in crate::gdrive) client: Client,
    pub(in crate::gdrive) transfer_client: Client,
}

impl GoogleDriveHub {
    pub fn prepare_reconfigure(
        &self,
        proxy_url: &str,
        qps_limit: f64,
        block_private_outbound: bool,
        allowlist: &[String],
    ) -> Result<PreparedGDriveReconfigure> {
        let new_policy = OutboundPolicy::from_config_and_env(block_private_outbound, allowlist);
        let trimmed = proxy_url.trim();
        if !trimmed.is_empty() {
            new_policy
                .validate_proxy_url(trimmed)
                .with_context(|| format!("无效的 Google 代理地址：{}", trimmed))?;
        }

        let proxy_changed = { self.inner.transport.read().proxy_url != trimmed };
        let rebuilt_clients = if proxy_changed {
            let client =
                build_http_client(trimmed, self.inner.outbound_policy.clone(), &new_policy)?;
            let transfer_client = build_transfer_http_client(
                trimmed,
                self.inner.outbound_policy.clone(),
                &new_policy,
            )?;
            Some((client, transfer_client))
        } else {
            None
        };

        Ok(PreparedGDriveReconfigure {
            outbound_policy: new_policy,
            proxy_url: trimmed.to_string(),
            qps_limit,
            rebuilt_clients,
        })
    }

    pub fn apply_reconfigured(&self, prepared: PreparedGDriveReconfigure) {
        let _reconfig_guard = self.inner.reconfigure_lock.lock();
        let PreparedGDriveReconfigure {
            outbound_policy,
            proxy_url,
            qps_limit,
            rebuilt_clients,
        } = prepared;

        let clients_to_swap = match rebuilt_clients {
            Some(clients) => Some(clients),
            None if self.inner.transport.read().proxy_url != proxy_url => {
                // Handle ABA proxy transitions where live transport changed between prepare and apply.
                match (
                    build_http_client(
                        &proxy_url,
                        self.inner.outbound_policy.clone(),
                        &outbound_policy,
                    ),
                    build_transfer_http_client(
                        &proxy_url,
                        self.inner.outbound_policy.clone(),
                        &outbound_policy,
                    ),
                ) {
                    (Ok(client), Ok(transfer_client)) => Some((client, transfer_client)),
                    (Err(err), _) | (_, Err(err)) => {
                        tracing::warn!(
                            error = %err,
                            "Failed to rebuild GoogleDriveHub transport during post-commit apply"
                        );
                        None
                    }
                }
            }
            None => None,
        };

        *self.inner.outbound_policy.write() = outbound_policy;
        if let Some((client, transfer_client)) = clients_to_swap {
            let mut transport = self.inner.transport.write();
            transport.client = client;
            transport.transfer_client = transfer_client;
            transport.proxy_url = proxy_url;
        }
        self.inner
            .qps_limit
            .store(qps_limit.max(0.5).to_bits(), Ordering::Release);
        self.inner.reset_all_account_slots();
    }

    pub fn reconfigure(
        &self,
        proxy_url: &str,
        qps_limit: f64,
        block_private_outbound: bool,
        allowlist: &[String],
    ) -> Result<()> {
        let prepared =
            self.prepare_reconfigure(proxy_url, qps_limit, block_private_outbound, allowlist)?;
        self.apply_reconfigured(prepared);
        Ok(())
    }
}

pub(in crate::gdrive) fn build_http_client(
    proxy_url: &str,
    outbound_policy: Arc<RwLock<OutboundPolicy>>,
    validation_policy: &OutboundPolicy,
) -> Result<Client> {
    let resolver = Arc::new(ValidatingDnsResolver::new(outbound_policy.clone()));
    let mut builder = Client::builder()
        .gzip(true)
        .redirect(build_redirect_policy(outbound_policy))
        .dns_resolver(resolver)
        .pool_idle_timeout(Duration::from_secs(90))
        .pool_max_idle_per_host(256)
        .timeout(Duration::from_secs(60))
        .user_agent("StrmFlow/0.2.0 (Rust; Keep-Alive; Gzip)");
    let trimmed = proxy_url.trim();
    if !trimmed.is_empty() {
        validation_policy
            .validate_proxy_url(trimmed)
            .with_context(|| format!("无效的 Google 代理地址：{}", trimmed))?;
        let proxy =
            Proxy::all(trimmed).with_context(|| format!("无效的 Google 代理地址：{}", trimmed))?;
        builder = builder.proxy(proxy);
    }
    Ok(builder.build()?)
}

pub(in crate::gdrive) fn build_transfer_http_client(
    proxy_url: &str,
    outbound_policy: Arc<RwLock<OutboundPolicy>>,
    validation_policy: &OutboundPolicy,
) -> Result<Client> {
    let resolver = Arc::new(ValidatingDnsResolver::new(outbound_policy.clone()));
    let mut builder = Client::builder()
        .redirect(build_redirect_policy(outbound_policy))
        .dns_resolver(resolver)
        .connect_timeout(Duration::from_secs(30))
        .read_timeout(Duration::from_secs(120))
        .pool_idle_timeout(Duration::from_secs(90))
        .pool_max_idle_per_host(64)
        .user_agent("StrmFlow/0.2.0 (Rust; Keep-Alive; Streaming)");
    let trimmed = proxy_url.trim();
    if !trimmed.is_empty() {
        validation_policy
            .validate_proxy_url(trimmed)
            .with_context(|| format!("无效的 Google 代理地址：{}", trimmed))?;
        let proxy =
            Proxy::all(trimmed).with_context(|| format!("无效的 Google 代理地址：{}", trimmed))?;
        builder = builder.proxy(proxy);
    }
    Ok(builder.build()?)
}
