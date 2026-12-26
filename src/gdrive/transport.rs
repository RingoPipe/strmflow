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

pub(in crate::gdrive) fn sanitize_qps_limit(qps_limit: f64) -> f64 {
    if qps_limit.is_finite() {
        qps_limit.clamp(0.5, 500.0)
    } else {
        0.5
    }
}

/// Strips URL userinfo credentials, query parameters, and fragments before logging or
/// embedding URLs in user-facing error messages.
pub(in crate::gdrive) fn redact_url_for_display(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    if let Ok(mut parsed) = url::Url::parse(trimmed) {
        let has_userinfo = !parsed.username().is_empty() || parsed.password().is_some();
        if has_userinfo {
            let _ = parsed.set_username("***");
            let _ = parsed.set_password(None);
        }
        parsed.set_query(None);
        parsed.set_fragment(None);
        return parsed.to_string();
    }
    // Fallback for malformed URLs: strip query/fragment and mask any scheme://userinfo@host section.
    let without_query = trimmed.split(['?', '#']).next().unwrap_or(trimmed);
    if let Some(scheme_idx) = without_query.find("://") {
        let after_scheme = &without_query[scheme_idx + 3..];
        let authority_end = after_scheme.find('/').unwrap_or(after_scheme.len());
        let authority = &after_scheme[..authority_end];
        if let Some(at_idx) = authority.rfind('@') {
            return format!(
                "{}://***@{}{}",
                &without_query[..scheme_idx],
                &authority[at_idx + 1..],
                &after_scheme[authority_end..]
            );
        }
    }
    without_query.to_string()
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
            new_policy.validate_proxy_url(trimmed).with_context(|| {
                format!(
                    "无效的 Google 代理地址：{}",
                    redact_url_for_display(trimmed)
                )
            })?;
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
            .store(sanitize_qps_limit(qps_limit).to_bits(), Ordering::Release);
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
        let safe_proxy = redact_url_for_display(trimmed);
        validation_policy
            .validate_proxy_url(trimmed)
            .with_context(|| format!("无效的 Google 代理地址：{}", safe_proxy))?;
        let proxy = Proxy::all(trimmed)
            .map_err(|e| anyhow::Error::new(e.without_url()))
            .with_context(|| format!("无效的 Google 代理地址：{}", safe_proxy))?;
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
        let safe_proxy = redact_url_for_display(trimmed);
        validation_policy
            .validate_proxy_url(trimmed)
            .with_context(|| format!("无效的 Google 代理地址：{}", safe_proxy))?;
        let proxy = Proxy::all(trimmed)
            .map_err(|e| anyhow::Error::new(e.without_url()))
            .with_context(|| format!("无效的 Google 代理地址：{}", safe_proxy))?;
        builder = builder.proxy(proxy);
    }
    Ok(builder.build()?)
}
