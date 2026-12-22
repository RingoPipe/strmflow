mod admin;
mod auth;
mod calibration;
mod drive;
mod http;
mod pool;
mod tree;

#[allow(unused_imports)]
pub use admin::{
    check_drive_member_headroom, extract_gcp_project_from_sa_email, free_google_group_manage_url,
    is_free_google_group_email, is_user_managed_sa_email, match_permissions_for_revoke,
    plan_next_sa_ids, sanitize_gcp_project_display_name, sanitize_sa_prefix, GdriveAdminClient,
};
#[allow(unused_imports)]
pub use auth::{
    build_oauth_authorize_url, build_oauth_authorize_url_with_options, oauth_scope_for_mode,
    parse_service_account_jsons, resolve_oauth_scopes, sign_service_account_jwt, GdriveAuthClient,
    ParsedServiceAccountJson,
};
#[allow(unused_imports)]
pub use calibration::{
    auto_cloud_write_streams, auto_meta_download_streams, count_distinct_projects,
    hard_cloud_write_stream_cap, hard_meta_download_stream_cap, hard_tree_stream_cap,
    recommended_cloud_write_stream_cap, recommended_meta_download_stream_cap,
    recommended_tree_stream_cap, RampDecision, RampUpCalibrator,
};
#[allow(unused_imports)]
pub use drive::{
    classify_drive_capabilities, watch_register_http_error, DriveChangeEntry, GdriveDriveClient,
    SharedDriveBrief, WatchRegistration,
};
#[allow(unused_imports)]
pub use http::format_google_api_hard_error;
#[allow(unused_imports)]
pub use pool::{
    classify_drive_scoped_error, classify_error, classify_error_for_op, AccountCallGuard,
    CopyFileRequest, GdrivePoolClient, PoolCallCtx, PoolErrorKind, UploadFileRequest,
    DEFAULT_DRIVE_DENIAL_TTL,
};
#[allow(unused_imports)]
pub use tree::{
    build_time_shards, recommended_workers_for_nodes, split_time_shard_remaining, GdriveTreeClient,
    PooledPullPlan, PooledPullResult, ShardedPullCallbacks, ShardedPullConfig, TimeShard,
};

use crate::models::{AccountHealthSnapshot, GoogleAccount};
use crate::outbound::{build_redirect_policy, OutboundPolicy, ValidatingDnsResolver};
use anyhow::{Context, Result};
use parking_lot::{Mutex, RwLock};
use reqwest::{Client, Proxy};
use rsa::pkcs1v15::SigningKey;
use sha2::Sha256;
use std::collections::HashMap;
#[cfg(test)]
use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

pub const DEFAULT_API_BASE_URL: &str = "https://www.googleapis.com";
pub const DEFAULT_OAUTH_BASE_URL: &str = "https://oauth2.googleapis.com";
pub const DEFAULT_CALIBRATION_INTERVAL: Duration = Duration::from_secs(4);
const MIN_CALIBRATION_INTERVAL: Duration = Duration::from_millis(10);

#[derive(Clone)]
pub struct GoogleDriveHub {
    inner: Arc<HubInner>,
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

struct CachedSigningKey {
    key_hash: [u8; 32],
    signing_key: Arc<SigningKey<Sha256>>,
}

pub struct PreparedGDriveReconfigure {
    outbound_policy: OutboundPolicy,
    proxy_url: String,
    qps_limit: f64,
    rebuilt_clients: Option<(Client, Client)>,
}

struct TransportState {
    proxy_url: String,
    client: Client,
    transfer_client: Client,
}

#[derive(Default)]
pub(in crate::gdrive) struct PoolState {
    pub(in crate::gdrive) health: HashMap<String, AccountRuntimeState>,
    pub(in crate::gdrive) rr_cursors: HashMap<String, usize>,
}

#[cfg(test)]
#[derive(Default)]
struct TestOverrides {
    drive_api_base: Option<String>,
    token_uri_override: Option<String>,
    iam_api_base: Option<String>,
    admin_api_base: Option<String>,
    cloud_identity_api_base: Option<String>,
    cloud_resource_manager_api_base: Option<String>,
    service_usage_api_base: Option<String>,
    rate_limit_cooldown_override: Option<Duration>,
}

pub(in crate::gdrive) struct HubInner {
    // Immutable base URLs (zero locks on hot path)
    api_base_url: String,
    oauth_base_url: String,
    // Transport subsystem
    outbound_policy: Arc<RwLock<OutboundPolicy>>,
    transport: RwLock<TransportState>,
    qps_limit: AtomicU64,
    list_delay_ms: AtomicU64,
    calibration_interval: RwLock<Duration>,
    drive_denial_ttl: RwLock<Duration>,
    retry_backoff_override_ms: RwLock<Option<u64>>,
    retry_after_cap: RwLock<Duration>,
    max_pool_cooldown_wait: RwLock<Duration>,
    reconfigure_lock: Mutex<()>,
    // Auth subsystem
    tokens: RwLock<HashMap<String, CachedToken>>,
    auth_backoffs: RwLock<HashMap<String, AuthBackoffState>>,
    sa_signing_keys: RwLock<HashMap<String, CachedSigningKey>>,
    token_locks: Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>,
    // Rate pacing subsystem
    account_slots: Mutex<HashMap<String, Arc<tokio::sync::Mutex<Instant>>>>,
    // Pool scheduling and health subsystem
    pool: Arc<Mutex<PoolState>>,
    #[cfg(test)]
    test_overrides: RwLock<TestOverrides>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AbortReason {
    UserCancelled,
    PeerAborted,
}

#[derive(Clone, Copy, Default)]
struct RequestAbortCtx<'a> {
    control: Option<&'a crate::job_control::JobControl>,
    done_flag: Option<&'a AtomicBool>,
    done_notify: Option<&'a tokio::sync::Notify>,
}

impl<'a> RequestAbortCtx<'a> {
    fn from_control(control: Option<&'a crate::job_control::JobControl>) -> Self {
        Self {
            control,
            done_flag: None,
            done_notify: None,
        }
    }

    fn new(
        control: Option<&'a crate::job_control::JobControl>,
        done_flag: Option<&'a AtomicBool>,
        done_notify: Option<&'a tokio::sync::Notify>,
    ) -> Self {
        Self {
            control,
            done_flag,
            done_notify,
        }
    }

    fn is_active(&self) -> bool {
        self.control.is_some() || self.done_flag.is_some()
    }

    fn check_aborted(&self) -> Option<AbortReason> {
        if self.control.is_some_and(|c| c.is_cancelled()) {
            return Some(AbortReason::UserCancelled);
        }
        if self.done_flag.is_some_and(|f| f.load(Ordering::SeqCst)) {
            return Some(AbortReason::PeerAborted);
        }
        None
    }

    async fn wait_done_flag(flag: &AtomicBool, notify: Option<&tokio::sync::Notify>) {
        loop {
            if flag.load(Ordering::SeqCst) {
                return;
            }
            if let Some(n) = notify {
                let notified = n.notified();
                tokio::pin!(notified);
                notified.as_mut().enable();
                if flag.load(Ordering::SeqCst) {
                    return;
                }
                notified.await;
            } else {
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        }
    }

    async fn wait_aborted(&self) -> AbortReason {
        if let Some(reason) = self.check_aborted() {
            return reason;
        }
        match (self.control, self.done_flag) {
            (Some(ctrl), Some(flag)) => {
                tokio::select! {
                    biased;
                    _ = ctrl.cancelled() => AbortReason::UserCancelled,
                    _ = Self::wait_done_flag(flag, self.done_notify) => {
                        if ctrl.is_cancelled() {
                            AbortReason::UserCancelled
                        } else {
                            AbortReason::PeerAborted
                        }
                    }
                }
            }
            (Some(ctrl), None) => {
                ctrl.cancelled().await;
                AbortReason::UserCancelled
            }
            (None, Some(flag)) => {
                Self::wait_done_flag(flag, self.done_notify).await;
                AbortReason::PeerAborted
            }
            (None, None) => std::future::pending().await,
        }
    }

    async fn sleep_interruptible(&self, dur: Duration) -> Option<AbortReason> {
        if let Some(reason) = self.check_aborted() {
            return Some(reason);
        }
        if dur.is_zero() {
            return None;
        }
        if !self.is_active() {
            tokio::time::sleep(dur).await;
            return None;
        }
        tokio::select! {
            biased;
            reason = self.wait_aborted() => Some(reason),
            _ = tokio::time::sleep(dur) => None,
        }
    }

    async fn sleep_until_interruptible(&self, deadline: Instant) -> Option<AbortReason> {
        if let Some(reason) = self.check_aborted() {
            return Some(reason);
        }
        if deadline <= Instant::now() {
            return None;
        }
        let target = tokio::time::Instant::from_std(deadline);
        if !self.is_active() {
            tokio::time::sleep_until(target).await;
            return None;
        }
        tokio::select! {
            biased;
            reason = self.wait_aborted() => Some(reason),
            _ = tokio::time::sleep_until(target) => None,
        }
    }
}

enum ControlledJsonOutcome {
    Value(serde_json::Value),
    Aborted(AbortReason),
}

pub(in crate::gdrive) const DEFAULT_TOKEN_TTL_SECS: u64 = 2400;
pub(in crate::gdrive) const MAX_TOKEN_TTL_SECS: u64 = 86_400;
pub(in crate::gdrive) const TOKEN_EXPIRY_SAFETY_MARGIN_SECS: u64 = 120;

#[derive(Clone, Copy)]
pub(in crate::gdrive) struct AuthBackoffState {
    pub(in crate::gdrive) until: Instant,
    pub(in crate::gdrive) rate_limited: bool,
}

#[derive(Clone)]
struct CachedToken {
    access_token: String,
    obtained_at: Instant,
    expires_at: Instant,
}

impl CachedToken {
    fn new(access_token: String, obtained_at: Instant, ttl: Duration) -> Self {
        let expires_at = obtained_at
            .checked_add(ttl)
            .or_else(|| obtained_at.checked_add(Duration::from_secs(DEFAULT_TOKEN_TTL_SECS)))
            .unwrap_or(obtained_at);
        Self {
            access_token,
            obtained_at,
            expires_at,
        }
    }

    fn is_fresh(&self, now: Instant) -> bool {
        now < self.expires_at
    }
}

impl HubInner {
    pub(in crate::gdrive) fn auth(&self) -> GdriveAuthClient<'_> {
        GdriveAuthClient { inner: self }
    }

    #[allow(dead_code)]
    pub(in crate::gdrive) fn drive(&self) -> GdriveDriveClient<'_> {
        GdriveDriveClient { inner: self }
    }

    #[allow(dead_code)]
    pub(in crate::gdrive) fn pool(&self) -> GdrivePoolClient<'_> {
        GdrivePoolClient { inner: self }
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

    pub(in crate::gdrive) fn reset_all_account_slots(&self) {
        let mut slots = self.account_slots.lock();
        let now = Instant::now();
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
        let now = Instant::now();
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

    #[cfg(test)]
    pub fn set_test_drive_api_base(&self, base_url: impl Into<String>) {
        self.inner.test_overrides.write().drive_api_base = Some(base_url.into());
    }

    #[cfg(test)]
    pub fn set_test_token_uri_override(&self, token_uri: impl Into<String>) {
        self.inner.test_overrides.write().token_uri_override = Some(token_uri.into());
    }

    #[cfg(test)]
    pub fn set_test_iam_api_base(&self, base_url: impl Into<String>) {
        self.inner.test_overrides.write().iam_api_base = Some(base_url.into());
    }

    #[cfg(test)]
    pub fn set_test_admin_api_base(&self, base_url: impl Into<String>) {
        self.inner.test_overrides.write().admin_api_base = Some(base_url.into());
    }

    #[cfg(test)]
    pub fn set_test_cloud_identity_api_base(&self, base_url: impl Into<String>) {
        self.inner.test_overrides.write().cloud_identity_api_base = Some(base_url.into());
    }

    #[cfg(test)]
    pub fn set_test_cloud_resource_manager_api_base(&self, base_url: impl Into<String>) {
        self.inner
            .test_overrides
            .write()
            .cloud_resource_manager_api_base = Some(base_url.into());
    }

    #[cfg(test)]
    pub fn set_test_service_usage_api_base(&self, base_url: impl Into<String>) {
        self.inner.test_overrides.write().service_usage_api_base = Some(base_url.into());
    }

    #[cfg(test)]
    pub fn seed_test_access_token(&self, account_id: &str, token: &str) {
        self.auth().seed_access_token(account_id, token);
    }

    #[cfg(test)]
    pub fn has_cached_access_token(&self, account_id: &str) -> bool {
        self.inner.tokens.read().contains_key(account_id)
    }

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
                .with_context(|| format!("Invalid Google proxy URL: {}", trimmed))?;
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

    pub fn get_account_health_snapshots(
        &self,
        accounts: &[GoogleAccount],
    ) -> Vec<AccountHealthSnapshot> {
        let pool = self.inner.pool.lock();
        let now = Instant::now();
        accounts
            .iter()
            .map(|acc| {
                let st = pool.health.get(&acc.id);
                let cooldown_remaining_secs = st
                    .and_then(|s| s.cooldown_until)
                    .and_then(|until| until.checked_duration_since(now))
                    .map(|d| d.as_secs().max(1))
                    .unwrap_or(0);
                let dead_reason = st.and_then(|s| s.dead_reason.clone());
                let mut denied: Vec<String> = st
                    .map(|s| {
                        s.read_denied_drives
                            .iter()
                            .filter(|(_, &until)| until > now)
                            .map(|(drive_id, _)| drive_id.clone())
                            .collect()
                    })
                    .unwrap_or_default();
                denied.sort();
                let mut write_denied: Vec<String> = st
                    .map(|s| {
                        s.write_denied_drives
                            .iter()
                            .filter(|(_, &until)| until > now)
                            .map(|(drive_id, _)| drive_id.clone())
                            .collect()
                    })
                    .unwrap_or_default();
                write_denied.sort();
                let status = if !acc.enabled {
                    "disabled".to_string()
                } else if dead_reason.is_some() {
                    "dead".to_string()
                } else if cooldown_remaining_secs > 0 {
                    "cooling".to_string()
                } else if !denied.is_empty() {
                    "restricted".to_string()
                } else {
                    "healthy".to_string()
                };
                AccountHealthSnapshot {
                    account_id: acc.id.clone(),
                    status,
                    inflight: st.map(|s| s.inflight).unwrap_or(0),
                    total_requests: st.map(|s| s.total_requests).unwrap_or(0),
                    total_errors: st.map(|s| s.total_errors).unwrap_or(0),
                    avg_latency_ms: st.map(|s| s.avg_latency_ms.round() as u64).unwrap_or(0),
                    consecutive_failures: st.map(|s| s.consecutive_failures).unwrap_or(0),
                    cooldown_remaining_secs,
                    dead_reason,
                    denied_drives: denied,
                    write_denied_drives: write_denied,
                }
            })
            .collect()
    }

    pub fn begin_account_call(&self, account_id: &str) -> AccountCallGuard {
        {
            let mut pool = self.inner.pool.lock();
            let st = pool.health.entry(account_id.to_string()).or_default();
            st.inflight += 1;
        }
        AccountCallGuard {
            pool: self.inner.pool.clone(),
            account_id: account_id.to_string(),
            started_at: Instant::now(),
            completed: false,
        }
    }

    pub fn get_client(&self) -> Client {
        self.inner.get_client()
    }

    #[cfg(test)]
    pub fn get_transfer_client(&self) -> Client {
        self.inner.get_transfer_client()
    }

    #[doc(hidden)]
    pub fn set_calibration_interval(&self, interval: Duration) {
        *self.inner.calibration_interval.write() = interval.max(MIN_CALIBRATION_INTERVAL);
    }

    pub fn calibration_interval(&self) -> Duration {
        *self.inner.calibration_interval.read()
    }

    #[doc(hidden)]
    pub fn set_drive_denial_ttl(&self, ttl: Duration) {
        *self.inner.drive_denial_ttl.write() = ttl;
    }

    pub fn drive_denial_ttl(&self) -> Duration {
        *self.inner.drive_denial_ttl.read()
    }

    #[doc(hidden)]
    pub fn set_retry_backoff_ms(&self, ms: u64) {
        *self.inner.retry_backoff_override_ms.write() = Some(ms);
    }

    #[cfg(test)]
    pub(crate) fn set_test_retry_backoff_ms(&self, ms: u64) {
        self.set_retry_backoff_ms(ms);
    }

    #[cfg(test)]
    #[doc(hidden)]
    pub fn set_retry_after_cap(&self, cap: Duration) {
        *self.inner.retry_after_cap.write() = cap;
    }

    #[doc(hidden)]
    pub fn set_max_pool_cooldown_wait(&self, wait: Duration) {
        *self.inner.max_pool_cooldown_wait.write() = wait;
    }

    #[cfg(test)]
    pub(in crate::gdrive) fn set_test_rate_limit_cooldown(&self, dur: Duration) {
        self.inner
            .test_overrides
            .write()
            .rate_limit_cooldown_override = Some(dur);
    }

    #[cfg(test)]
    pub(crate) fn current_proxy_url(&self) -> String {
        self.inner.transport.read().proxy_url.clone()
    }

    #[cfg(test)]
    pub(crate) fn current_qps_limit(&self) -> f64 {
        f64::from_bits(self.inner.qps_limit.load(Ordering::Acquire))
    }

    #[cfg(test)]
    pub(crate) fn current_outbound_policy(&self) -> OutboundPolicy {
        self.inner.outbound_policy.read().clone()
    }

    #[cfg(test)]
    pub(in crate::gdrive) fn account_cooldown_until(&self, account_id: &str) -> Option<Instant> {
        self.inner
            .pool
            .lock()
            .health
            .get(account_id)
            .and_then(|s| s.cooldown_until)
    }
}

#[cfg(test)]
pub(crate) fn test_sa_private_key_pem() -> &'static str {
    use rsa::pkcs8::EncodePrivateKey;
    use rsa::RsaPrivateKey;
    use std::sync::OnceLock;

    static TEST_RSA_PKCS8_PEM: OnceLock<String> = OnceLock::new();
    TEST_RSA_PKCS8_PEM
        .get_or_init(|| {
            let mut rng = rand::thread_rng();
            let pk = RsaPrivateKey::new(&mut rng, 2048).expect("generate 2048-bit test RSA key");
            pk.to_pkcs8_pem(rsa::pkcs8::LineEnding::LF)
                .expect("encode test RSA key as PKCS#8 PEM")
                .to_string()
        })
        .as_str()
}

fn build_http_client(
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
            .with_context(|| format!("Invalid Google proxy URL: {}", trimmed))?;
        let proxy = Proxy::all(trimmed)
            .with_context(|| format!("Invalid Google proxy URL: {}", trimmed))?;
        builder = builder.proxy(proxy);
    }
    Ok(builder.build()?)
}

fn build_transfer_http_client(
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
            .with_context(|| format!("Invalid Google proxy URL: {}", trimmed))?;
        let proxy = Proxy::all(trimmed)
            .with_context(|| format!("Invalid Google proxy URL: {}", trimmed))?;
        builder = builder.proxy(proxy);
    }
    Ok(builder.build()?)
}

#[cfg(test)]
mod tests;
