#[cfg(test)]
use super::TestOverrides;
use super::{
    GoogleDriveHub, HubInner, PoolState, DEFAULT_API_BASE_URL, DEFAULT_CALIBRATION_INTERVAL,
    DEFAULT_OAUTH_BASE_URL,
};
use crate::gdrive::http;
use crate::gdrive::pool::{self, DEFAULT_DRIVE_DENIAL_TTL};
use crate::gdrive::transport::{
    build_http_client, build_transfer_http_client, sanitize_qps_limit, TransportState,
};
use crate::outbound::OutboundPolicy;
use anyhow::Result;
use parking_lot::{Mutex, RwLock};
use std::collections::HashMap;
use std::sync::atomic::AtomicU64;
use std::sync::Arc;

impl GoogleDriveHub {
    pub fn new(proxy_url: &str, qps_limit: f64) -> Result<Self> {
        Self::new_with_policy(proxy_url, qps_limit, false, &[])
    }

    pub fn new_with_policy(
        proxy_url: &str,
        qps_limit: f64,
        block_private_outbound: bool,
        allowlist: &[String],
    ) -> Result<Self> {
        Self::new_with_policy_and_base_urls(
            proxy_url,
            qps_limit,
            block_private_outbound,
            allowlist,
            DEFAULT_API_BASE_URL,
            DEFAULT_OAUTH_BASE_URL,
        )
    }

    pub fn new_with_base_urls(
        proxy_url: &str,
        qps_limit: f64,
        api_base_url: &str,
        oauth_base_url: &str,
    ) -> Result<Self> {
        Self::new_with_policy_and_base_urls(
            proxy_url,
            qps_limit,
            false,
            &[],
            api_base_url,
            oauth_base_url,
        )
    }

    pub fn new_with_policy_and_base_urls(
        proxy_url: &str,
        qps_limit: f64,
        block_private_outbound: bool,
        allowlist: &[String],
        api_base_url: &str,
        oauth_base_url: &str,
    ) -> Result<Self> {
        let outbound_policy = Arc::new(RwLock::new(OutboundPolicy::from_config_and_env(
            block_private_outbound,
            allowlist,
        )));
        let trimmed_proxy = proxy_url.trim();
        let (client, transfer_client) = {
            let policy_ref = outbound_policy.read();
            let client = build_http_client(trimmed_proxy, outbound_policy.clone(), &policy_ref)?;
            let transfer_client =
                build_transfer_http_client(trimmed_proxy, outbound_policy.clone(), &policy_ref)?;
            (client, transfer_client)
        };
        let api_base = api_base_url.trim().trim_end_matches('/');
        let oauth_base = oauth_base_url.trim().trim_end_matches('/');
        Ok(Self {
            inner: Arc::new(HubInner {
                api_base_url: if api_base.is_empty() {
                    DEFAULT_API_BASE_URL.to_string()
                } else {
                    api_base.to_string()
                },
                oauth_base_url: if oauth_base.is_empty() {
                    DEFAULT_OAUTH_BASE_URL.to_string()
                } else {
                    oauth_base.to_string()
                },
                outbound_policy,
                transport: RwLock::new(TransportState {
                    proxy_url: trimmed_proxy.to_string(),
                    client,
                    transfer_client,
                }),
                qps_limit: AtomicU64::new(sanitize_qps_limit(qps_limit).to_bits()),
                list_delay_ms: AtomicU64::new(0),
                calibration_interval: RwLock::new(DEFAULT_CALIBRATION_INTERVAL),
                drive_denial_ttl: RwLock::new(DEFAULT_DRIVE_DENIAL_TTL),
                retry_backoff_override_ms: RwLock::new(None),
                retry_after_cap: RwLock::new(http::DEFAULT_MAX_RETRY_AFTER),
                max_pool_cooldown_wait: RwLock::new(pool::DEFAULT_MAX_POOL_COOLDOWN_WAIT),
                reconfigure_lock: Mutex::new(()),
                tokens: RwLock::new(HashMap::new()),
                token_generation: AtomicU64::new(0),
                auth_backoffs: RwLock::new(HashMap::new()),
                sa_signing_keys: RwLock::new(HashMap::new()),
                token_locks: Mutex::new(HashMap::new()),
                account_slots: Mutex::new(HashMap::new()),
                pool: Arc::new(Mutex::new(PoolState::default())),
                pool_error_hook: RwLock::new(None),
                clock_offset_ns: Arc::new(AtomicU64::new(0)),
                #[cfg(test)]
                test_overrides: RwLock::new(TestOverrides::default()),
            }),
        })
    }
}
