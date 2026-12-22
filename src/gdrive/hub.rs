use super::abort::{AbortReason, RequestAbortCtx};
use super::admin::GdriveAdminClient;
use super::auth::{AuthBackoffState, CachedSigningKey, CachedToken, GdriveAuthClient};
use super::drive::GdriveDriveClient;
use super::http;
use super::pool::{self, GdrivePoolClient, DEFAULT_DRIVE_DENIAL_TTL};
use super::transport::{build_http_client, build_transfer_http_client, TransportState};
use super::tree::GdriveTreeClient;
use crate::outbound::OutboundPolicy;
use anyhow::Result;
use parking_lot::{Mutex, RwLock};
use reqwest::Client;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

pub const DEFAULT_API_BASE_URL: &str = "https://www.googleapis.com";
pub const DEFAULT_OAUTH_BASE_URL: &str = "https://oauth2.googleapis.com";
pub const DEFAULT_CALIBRATION_INTERVAL: Duration = Duration::from_secs(4);
pub(in crate::gdrive) const MIN_CALIBRATION_INTERVAL: Duration = Duration::from_millis(10);

#[derive(Clone)]
pub struct GoogleDriveHub {
    pub(in crate::gdrive) inner: Arc<HubInner>,
}

#[derive(Debug, Default, Clone)]
pub(in crate::gdrive) struct AccountRuntimeState {
    pub(in crate::gdrive) inflight: usize,
    pub(in crate::gdrive) total_requests: u64,
    pub(in crate::gdrive) total_errors: u64,
    pub(in crate::gdrive) avg_latency_ms: f64,
    pub(in crate::gdrive) consecutive_failures: u32,
    pub(in crate::gdrive) cooldown_until: Option<Instant>,
    pub(in crate::gdrive) dead_reason: Option<String>,
    pub(in crate::gdrive) read_denied_drives: HashMap<String, Instant>,
    pub(in crate::gdrive) write_denied_drives: HashMap<String, Instant>,
}

#[derive(Default)]
pub(in crate::gdrive) struct PoolState {
    pub(in crate::gdrive) health: HashMap<String, AccountRuntimeState>,
    pub(in crate::gdrive) rr_cursors: HashMap<String, usize>,
}

#[cfg(test)]
#[derive(Default)]
pub(in crate::gdrive) struct TestOverrides {
    pub(in crate::gdrive) drive_api_base: Option<String>,
    pub(in crate::gdrive) token_uri_override: Option<String>,
    pub(in crate::gdrive) iam_api_base: Option<String>,
    pub(in crate::gdrive) admin_api_base: Option<String>,
    pub(in crate::gdrive) cloud_identity_api_base: Option<String>,
    pub(in crate::gdrive) cloud_resource_manager_api_base: Option<String>,
    pub(in crate::gdrive) service_usage_api_base: Option<String>,
    pub(in crate::gdrive) rate_limit_cooldown_override: Option<Duration>,
}

pub(in crate::gdrive) struct HubInner {
    // Immutable base URLs (zero locks on hot path)
    api_base_url: String,
    oauth_base_url: String,
    // Transport subsystem
    pub(in crate::gdrive) outbound_policy: Arc<RwLock<OutboundPolicy>>,
    pub(in crate::gdrive) transport: RwLock<TransportState>,
    pub(in crate::gdrive) qps_limit: AtomicU64,
    pub(in crate::gdrive) list_delay_ms: AtomicU64,
    pub(in crate::gdrive) calibration_interval: RwLock<Duration>,
    pub(in crate::gdrive) drive_denial_ttl: RwLock<Duration>,
    pub(in crate::gdrive) retry_backoff_override_ms: RwLock<Option<u64>>,
    pub(in crate::gdrive) retry_after_cap: RwLock<Duration>,
    pub(in crate::gdrive) max_pool_cooldown_wait: RwLock<Duration>,
    pub(in crate::gdrive) reconfigure_lock: Mutex<()>,
    // Auth subsystem
    pub(in crate::gdrive) tokens: RwLock<HashMap<String, CachedToken>>,
    pub(in crate::gdrive) auth_backoffs: RwLock<HashMap<String, AuthBackoffState>>,
    pub(in crate::gdrive) sa_signing_keys: RwLock<HashMap<String, CachedSigningKey>>,
    pub(in crate::gdrive) token_locks: Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>,
    // Rate pacing subsystem
    pub(in crate::gdrive) account_slots: Mutex<HashMap<String, Arc<tokio::sync::Mutex<Instant>>>>,
    // Pool scheduling and health subsystem
    pub(in crate::gdrive) pool: Arc<Mutex<PoolState>>,
    pub(in crate::gdrive) clock_offset_ns: Arc<AtomicU64>,
    #[cfg(test)]
    pub(in crate::gdrive) test_overrides: RwLock<TestOverrides>,
}

pub(in crate::gdrive) fn clock_now(clock_offset_ns: &AtomicU64) -> Instant {
    let offset_ns = clock_offset_ns.load(Ordering::Acquire);
    let base = Instant::now();
    if offset_ns == 0 {
        base
    } else {
        base.checked_add(Duration::from_nanos(offset_ns))
            .unwrap_or(base)
    }
}

impl HubInner {
    pub(in crate::gdrive) fn auth(&self) -> GdriveAuthClient<'_> {
        GdriveAuthClient { inner: self }
    }

    pub(in crate::gdrive) fn drive(&self) -> GdriveDriveClient<'_> {
        GdriveDriveClient { inner: self }
    }

    pub(in crate::gdrive) fn api_url(&self, path: &str) -> String {
        let base = &self.api_base_url;
        if path.starts_with('/') {
            format!("{}{}", base, path)
        } else {
            format!("{}/{}", base, path)
        }
    }

    pub(in crate::gdrive) fn oauth_url(&self, path: &str) -> String {
        let base = &self.oauth_base_url;
        if path.starts_with('/') {
            format!("{}{}", base, path)
        } else {
            format!("{}/{}", base, path)
        }
    }

    pub(in crate::gdrive) fn drive_v3_url(&self, path: &str) -> String {
        #[cfg(test)]
        if let Some(base) = self.test_overrides.read().drive_api_base.as_deref() {
            return format!("{}{}", base.trim_end_matches('/'), path);
        }
        self.api_url(&format!("/drive/v3{}", path))
    }

    pub(in crate::gdrive) fn iam_v1_url(&self, path: &str) -> String {
        #[cfg(test)]
        if let Some(base) = self.test_overrides.read().iam_api_base.as_deref() {
            return format!("{}/v1{}", base.trim_end_matches('/'), path);
        }
        format!("https://iam.googleapis.com/v1{}", path)
    }

    pub(in crate::gdrive) fn admin_directory_v1_url(&self, path: &str) -> String {
        #[cfg(test)]
        if let Some(base) = self.test_overrides.read().admin_api_base.as_deref() {
            return format!("{}/admin/directory/v1{}", base.trim_end_matches('/'), path);
        }
        format!("https://admin.googleapis.com/admin/directory/v1{}", path)
    }

    pub(in crate::gdrive) fn cloud_identity_v1_url(&self, path: &str) -> String {
        #[cfg(test)]
        if let Some(base) = self
            .test_overrides
            .read()
            .cloud_identity_api_base
            .as_deref()
        {
            return format!("{}/v1{}", base.trim_end_matches('/'), path);
        }
        format!("https://cloudidentity.googleapis.com/v1{}", path)
    }

    pub(in crate::gdrive) fn cloud_resource_manager_v1_url(&self, path: &str) -> String {
        #[cfg(test)]
        if let Some(base) = self
            .test_overrides
            .read()
            .cloud_resource_manager_api_base
            .as_deref()
        {
            return format!("{}/v1{}", base.trim_end_matches('/'), path);
        }
        format!("https://cloudresourcemanager.googleapis.com/v1{}", path)
    }

    pub(in crate::gdrive) fn service_usage_v1_url(&self, path: &str) -> String {
        #[cfg(test)]
        if let Some(base) = self.test_overrides.read().service_usage_api_base.as_deref() {
            return format!("{}/v1{}", base.trim_end_matches('/'), path);
        }
        format!("https://serviceusage.googleapis.com/v1{}", path)
    }

    pub(in crate::gdrive) fn get_client(&self) -> Client {
        self.transport.read().client.clone()
    }

    pub(in crate::gdrive) fn get_transfer_client(&self) -> Client {
        self.transport.read().transfer_client.clone()
    }

    pub(in crate::gdrive) fn list_delay_ms(&self) -> u64 {
        self.list_delay_ms.load(Ordering::Acquire)
    }

    pub(in crate::gdrive) async fn sleep_list_delay(
        &self,
        abort_ctx: Option<RequestAbortCtx<'_>>,
    ) -> Option<AbortReason> {
        let delay_ms = self.list_delay_ms();
        if delay_ms == 0 {
            return abort_ctx.and_then(|ctx| ctx.check_aborted());
        }
        let dur = Duration::from_millis(delay_ms);
        if let Some(ctx) = abort_ctx {
            ctx.sleep_interruptible(dur).await
        } else {
            tokio::time::sleep(dur).await;
            None
        }
    }

    pub(in crate::gdrive) fn retry_after_cap(&self) -> Duration {
        *self.retry_after_cap.read()
    }

    pub(in crate::gdrive) fn max_pool_cooldown_wait(&self) -> Duration {
        *self.max_pool_cooldown_wait.read()
    }

    pub(in crate::gdrive) fn now(&self) -> Instant {
        clock_now(&self.clock_offset_ns)
    }

    pub(in crate::gdrive) fn reset_all_account_slots(&self) {
        let mut slots = self.account_slots.lock();
        let now = self.now();
        for pacer in slots.values() {
            if let Ok(mut next_slot) = pacer.try_lock() {
                if *next_slot > now {
                    *next_slot = now;
                }
            }
        }
        slots.clear();
    }

    pub(in crate::gdrive) fn reset_account_slots(&self, account_ids: &[&str]) {
        let mut slots = self.account_slots.lock();
        let now = self.now();
        for id in account_ids {
            if let Some(pacer) = slots.remove(*id) {
                if let Ok(mut next_slot) = pacer.try_lock() {
                    if *next_slot > now {
                        *next_slot = now;
                    }
                }
            }
        }
    }

    #[cfg(test)]
    pub(in crate::gdrive) fn test_rate_limit_cooldown(&self) -> Option<Duration> {
        self.test_overrides.read().rate_limit_cooldown_override
    }
}

impl GoogleDriveHub {
    #[allow(dead_code)]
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
                qps_limit: AtomicU64::new(qps_limit.max(0.5).to_bits()),
                list_delay_ms: AtomicU64::new(0),
                calibration_interval: RwLock::new(DEFAULT_CALIBRATION_INTERVAL),
                drive_denial_ttl: RwLock::new(DEFAULT_DRIVE_DENIAL_TTL),
                retry_backoff_override_ms: RwLock::new(None),
                retry_after_cap: RwLock::new(http::DEFAULT_MAX_RETRY_AFTER),
                max_pool_cooldown_wait: RwLock::new(pool::DEFAULT_MAX_POOL_COOLDOWN_WAIT),
                reconfigure_lock: Mutex::new(()),
                tokens: RwLock::new(HashMap::new()),
                auth_backoffs: RwLock::new(HashMap::new()),
                sa_signing_keys: RwLock::new(HashMap::new()),
                token_locks: Mutex::new(HashMap::new()),
                account_slots: Mutex::new(HashMap::new()),
                pool: Arc::new(Mutex::new(PoolState::default())),
                clock_offset_ns: Arc::new(AtomicU64::new(0)),
                #[cfg(test)]
                test_overrides: RwLock::new(TestOverrides::default()),
            }),
        })
    }

    /// Returns a zero-cost borrowed client for GCP IAM, Org Group, and Shared Drive admin APIs.
    pub fn admin(&self) -> GdriveAdminClient<'_> {
        GdriveAdminClient { inner: &self.inner }
    }

    /// Returns a zero-cost borrowed client for OAuth2 / Service Account authentication APIs.
    pub fn auth(&self) -> GdriveAuthClient<'_> {
        GdriveAuthClient { inner: &self.inner }
    }

    /// Returns a zero-cost borrowed client for single-account Google Drive APIs.
    pub fn drive(&self) -> GdriveDriveClient<'_> {
        GdriveDriveClient { inner: &self.inner }
    }

    /// Returns a zero-cost borrowed client for multi-account pool scheduling and pooled Drive APIs.
    pub fn pool(&self) -> GdrivePoolClient<'_> {
        GdrivePoolClient { inner: &self.inner }
    }

    /// Returns a zero-cost borrowed client for full-drive and sharded tree pull APIs.
    pub fn tree(&self) -> GdriveTreeClient<'_> {
        GdriveTreeClient { hub: self }
    }

    pub fn list_delay_ms(&self) -> u64 {
        self.inner.list_delay_ms()
    }

    pub fn set_list_delay_ms(&self, delay_ms: u64) {
        self.inner
            .list_delay_ms
            .store(delay_ms.min(60_000), Ordering::Release);
    }

    pub fn invalidate_account_cache(&self, account_id: &str) {
        self.inner.tokens.write().remove(account_id);
        self.inner.auth_backoffs.write().remove(account_id);
        self.inner.sa_signing_keys.write().remove(account_id);
        self.inner.reset_account_slots(&[account_id]);
        let mut pool = self.inner.pool.lock();
        if let Some(st) = pool.health.get_mut(account_id) {
            st.cooldown_until = None;
            st.dead_reason = None;
            st.consecutive_failures = 0;
            st.read_denied_drives.clear();
            st.write_denied_drives.clear();
        }
    }

    pub fn reset_accounts_health(&self, account_ids: &[String]) {
        {
            let mut tokens = self.inner.tokens.write();
            for id in account_ids {
                tokens.remove(id);
            }
        }
        {
            let mut backoffs = self.inner.auth_backoffs.write();
            for id in account_ids {
                backoffs.remove(id);
            }
        }
        {
            let mut keys = self.inner.sa_signing_keys.write();
            for id in account_ids {
                keys.remove(id);
            }
        }
        {
            let id_refs: Vec<&str> = account_ids.iter().map(String::as_str).collect();
            self.inner.reset_account_slots(&id_refs);
        }
        {
            let mut pool = self.inner.pool.lock();
            for id in account_ids {
                if let Some(st) = pool.health.get_mut(id) {
                    st.cooldown_until = None;
                    st.dead_reason = None;
                    st.consecutive_failures = 0;
                    st.read_denied_drives.clear();
                    st.write_denied_drives.clear();
                }
            }
        }
    }

    pub fn get_client(&self) -> Client {
        self.inner.get_client()
    }

    #[doc(hidden)]
    pub fn advance_clock(&self, delta: Duration) {
        let add_ns = u64::try_from(delta.as_nanos()).unwrap_or(u64::MAX);
        let _ = self
            .inner
            .clock_offset_ns
            .try_update(Ordering::AcqRel, Ordering::Acquire, |cur| {
                Some(cur.saturating_add(add_ns))
            });
    }

    #[doc(hidden)]
    pub fn set_retry_backoff_ms(&self, ms: u64) {
        *self.inner.retry_backoff_override_ms.write() = Some(ms);
    }
}
