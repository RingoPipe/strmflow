mod admin;
mod auth;
mod calibration;
mod drive;
mod http;
mod pool;
mod tree;

#[allow(unused_imports)]
pub use auth::ParsedServiceAccountJson;
#[allow(unused_imports)]
pub use calibration::{
    auto_cloud_write_streams, auto_meta_download_streams, count_distinct_projects,
    hard_cloud_write_stream_cap, hard_meta_download_stream_cap, hard_tree_stream_cap,
    recommended_cloud_write_stream_cap, recommended_meta_download_stream_cap,
    recommended_tree_stream_cap, RampDecision, RampUpCalibrator,
};
#[allow(unused_imports)]
pub use drive::{DriveChangeEntry, SharedDriveBrief, WatchRegistration};
#[allow(unused_imports)]
pub use pool::{AccountCallGuard, PoolCallCtx, PoolErrorKind};
#[allow(unused_imports)]
pub use tree::{PooledPullPlan, PooledPullResult, TimeShard};

use crate::models::{AccountHealthSnapshot, GoogleAccount};
use crate::outbound::{build_redirect_policy, OutboundPolicy, ValidatingDnsResolver};
use anyhow::{Context, Result};
use parking_lot::{Mutex, RwLock};
use reqwest::{Client, Proxy};
use rsa::pkcs1v15::SigningKey;
use sha2::Sha256;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

pub const DEFAULT_API_BASE_URL: &str = "https://www.googleapis.com";
pub const DEFAULT_OAUTH_BASE_URL: &str = "https://oauth2.googleapis.com";

#[derive(Clone)]
pub struct GoogleDriveHub {
    state: Arc<Mutex<HubInner>>,
}

#[derive(Debug, Default, Clone)]
struct AccountRuntimeState {
    inflight: usize,
    total_requests: u64,
    total_errors: u64,
    avg_latency_ms: f64,
    consecutive_failures: u32,
    cooldown_until: Option<Instant>,
    dead_reason: Option<String>,
    denied_drives: HashSet<String>,
}

struct CachedSigningKey {
    key_hash: [u8; 32],
    signing_key: Arc<SigningKey<Sha256>>,
}

struct HubInner {
    proxy_url: String,
    qps_limit: f64,
    api_base_url: String,
    oauth_base_url: String,
    outbound_policy: Arc<RwLock<OutboundPolicy>>,
    account_slots: HashMap<String, Instant>,
    client: Client,
    transfer_client: Client,
    tokens: HashMap<String, CachedToken>,
    token_locks: HashMap<String, Arc<tokio::sync::Mutex<()>>>,
    sa_signing_keys: HashMap<String, CachedSigningKey>,
    health: HashMap<String, AccountRuntimeState>,
    rr_cursors: HashMap<String, usize>,
    #[cfg(test)]
    retry_backoff_override_ms: Option<u64>,
    #[cfg(test)]
    test_drive_api_base: Option<String>,
    #[cfg(test)]
    test_token_uri_override: Option<String>,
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
}

enum ControlledJsonOutcome {
    Value(serde_json::Value),
    Aborted(AbortReason),
}

#[derive(Clone)]
struct CachedToken {
    access_token: String,
    obtained_at: Instant,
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
        let client = Self::build_http_client(trimmed_proxy, outbound_policy.clone())?;
        let transfer_client =
            Self::build_transfer_http_client(trimmed_proxy, outbound_policy.clone())?;
        let api_base = api_base_url.trim().trim_end_matches('/');
        let oauth_base = oauth_base_url.trim().trim_end_matches('/');
        Ok(Self {
            state: Arc::new(Mutex::new(HubInner {
                proxy_url: trimmed_proxy.to_string(),
                qps_limit: qps_limit.max(0.5),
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
                account_slots: HashMap::new(),
                client,
                transfer_client,
                tokens: HashMap::new(),
                token_locks: HashMap::new(),
                sa_signing_keys: HashMap::new(),
                health: HashMap::new(),
                rr_cursors: HashMap::new(),
                #[cfg(test)]
                retry_backoff_override_ms: None,
                #[cfg(test)]
                test_drive_api_base: None,
                #[cfg(test)]
                test_token_uri_override: None,
            })),
        })
    }

    pub(in crate::gdrive) fn api_url(&self, path: &str) -> String {
        let base = self.state.lock().api_base_url.clone();
        if path.starts_with('/') {
            format!("{}{}", base, path)
        } else {
            format!("{}/{}", base, path)
        }
    }

    pub(in crate::gdrive) fn oauth_url(&self, path: &str) -> String {
        let base = self.state.lock().oauth_base_url.clone();
        if path.starts_with('/') {
            format!("{}{}", base, path)
        } else {
            format!("{}/{}", base, path)
        }
    }

    pub(in crate::gdrive) fn drive_v3_url(&self, path: &str) -> String {
        #[cfg(test)]
        if let Some(base) = self.state.lock().test_drive_api_base.as_deref() {
            return format!("{}{}", base.trim_end_matches('/'), path);
        }
        self.api_url(&format!("/drive/v3{}", path))
    }

    /// Pre-seeds a cached OAuth access token for an account so integration tests can exercise
    /// Drive HTTP serialization, pagination, and retry paths without external OAuth signing.
    pub fn seed_access_token(&self, account_id: &str, access_token: &str) {
        self.state.lock().tokens.insert(
            account_id.to_string(),
            CachedToken {
                access_token: access_token.to_string(),
                obtained_at: Instant::now(),
            },
        );
    }

    #[cfg(test)]
    pub fn set_test_drive_api_base(&self, base_url: impl Into<String>) {
        self.state.lock().test_drive_api_base = Some(base_url.into());
    }

    #[cfg(test)]
    pub fn set_test_token_uri_override(&self, token_uri: impl Into<String>) {
        self.state.lock().test_token_uri_override = Some(token_uri.into());
    }

    #[cfg(test)]
    pub fn seed_test_access_token(&self, account_id: &str, token: &str) {
        self.seed_access_token(account_id, token);
    }

    #[cfg(test)]
    pub fn has_cached_access_token(&self, account_id: &str) -> bool {
        self.state.lock().tokens.contains_key(account_id)
    }

    fn build_http_client(
        proxy_url: &str,
        outbound_policy: Arc<RwLock<OutboundPolicy>>,
    ) -> Result<Client> {
        let resolver = Arc::new(ValidatingDnsResolver::new(outbound_policy.clone()));
        let mut builder = Client::builder()
            .gzip(true)
            .redirect(build_redirect_policy(outbound_policy.clone()))
            .dns_resolver(resolver)
            .pool_idle_timeout(Duration::from_secs(90))
            .pool_max_idle_per_host(256)
            .timeout(Duration::from_secs(60))
            .user_agent("StrmFlow/0.2.0 (Rust; Keep-Alive; Gzip)");
        let trimmed = proxy_url.trim();
        if !trimmed.is_empty() {
            outbound_policy
                .read()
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
    ) -> Result<Client> {
        let resolver = Arc::new(ValidatingDnsResolver::new(outbound_policy.clone()));
        let mut builder = Client::builder()
            .redirect(build_redirect_policy(outbound_policy.clone()))
            .dns_resolver(resolver)
            .connect_timeout(Duration::from_secs(30))
            .read_timeout(Duration::from_secs(120))
            .pool_idle_timeout(Duration::from_secs(90))
            .pool_max_idle_per_host(64)
            .user_agent("StrmFlow/0.2.0 (Rust; Keep-Alive; Streaming)");
        let trimmed = proxy_url.trim();
        if !trimmed.is_empty() {
            outbound_policy
                .read()
                .validate_proxy_url(trimmed)
                .with_context(|| format!("Invalid Google proxy URL: {}", trimmed))?;
            let proxy = Proxy::all(trimmed)
                .with_context(|| format!("Invalid Google proxy URL: {}", trimmed))?;
            builder = builder.proxy(proxy);
        }
        Ok(builder.build()?)
    }

    pub fn reconfigure(
        &self,
        proxy_url: &str,
        qps_limit: f64,
        block_private_outbound: bool,
        allowlist: &[String],
    ) -> Result<()> {
        let new_policy = OutboundPolicy::from_config_and_env(block_private_outbound, allowlist);
        let trimmed = proxy_url.trim();
        if !trimmed.is_empty() {
            new_policy
                .validate_proxy_url(trimmed)
                .with_context(|| format!("Invalid Google proxy URL: {}", trimmed))?;
        }

        let mut guard = self.state.lock();
        let prev_policy = {
            let mut policy_guard = guard.outbound_policy.write();
            std::mem::replace(&mut *policy_guard, new_policy)
        };
        if guard.proxy_url != trimmed {
            let rebuilt = (|| -> Result<(Client, Client)> {
                let client = Self::build_http_client(trimmed, guard.outbound_policy.clone())?;
                let transfer_client =
                    Self::build_transfer_http_client(trimmed, guard.outbound_policy.clone())?;
                Ok((client, transfer_client))
            })();
            match rebuilt {
                Ok((client, transfer_client)) => {
                    guard.client = client;
                    guard.transfer_client = transfer_client;
                    guard.proxy_url = trimmed.to_string();
                }
                Err(err) => {
                    *guard.outbound_policy.write() = prev_policy;
                    return Err(err);
                }
            }
        }
        guard.qps_limit = qps_limit.max(0.5);
        Ok(())
    }

    pub fn invalidate_account_cache(&self, account_id: &str) {
        let mut guard = self.state.lock();
        guard.tokens.remove(account_id);
        guard.sa_signing_keys.remove(account_id);
        if let Some(st) = guard.health.get_mut(account_id) {
            st.cooldown_until = None;
            st.dead_reason = None;
            st.consecutive_failures = 0;
            st.denied_drives.clear();
        }
    }

    pub fn reset_accounts_health(&self, account_ids: &[String]) {
        let mut guard = self.state.lock();
        for id in account_ids {
            guard.tokens.remove(id);
            guard.sa_signing_keys.remove(id);
            if let Some(st) = guard.health.get_mut(id) {
                st.cooldown_until = None;
                st.dead_reason = None;
                st.consecutive_failures = 0;
                st.denied_drives.clear();
            }
        }
    }

    pub fn get_account_health_snapshots(
        &self,
        accounts: &[GoogleAccount],
    ) -> Vec<AccountHealthSnapshot> {
        let guard = self.state.lock();
        let now = Instant::now();
        accounts
            .iter()
            .map(|acc| {
                let st = guard.health.get(&acc.id);
                let cooldown_remaining_secs = st
                    .and_then(|s| s.cooldown_until)
                    .and_then(|until| until.checked_duration_since(now))
                    .map(|d| d.as_secs().max(1))
                    .unwrap_or(0);
                let dead_reason = st.and_then(|s| s.dead_reason.clone());
                let status = if !acc.enabled {
                    "disabled".to_string()
                } else if dead_reason.is_some() {
                    "dead".to_string()
                } else if cooldown_remaining_secs > 0 {
                    "cooling".to_string()
                } else {
                    "healthy".to_string()
                };
                let mut denied: Vec<String> = st
                    .map(|s| s.denied_drives.iter().cloned().collect())
                    .unwrap_or_default();
                denied.sort();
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
                }
            })
            .collect()
    }

    pub fn begin_account_call(&self, account_id: &str) -> AccountCallGuard {
        {
            let mut guard = self.state.lock();
            let st = guard.health.entry(account_id.to_string()).or_default();
            st.inflight += 1;
        }
        AccountCallGuard {
            state: self.state.clone(),
            account_id: account_id.to_string(),
            started_at: Instant::now(),
            completed: false,
        }
    }

    pub fn get_client(&self) -> Client {
        self.state.lock().client.clone()
    }

    pub fn get_transfer_client(&self) -> Client {
        self.state.lock().transfer_client.clone()
    }

    #[cfg(test)]
    pub(in crate::gdrive) fn set_test_retry_backoff_ms(&self, ms: u64) {
        self.state.lock().retry_backoff_override_ms = Some(ms);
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

#[cfg(test)]
mod tests;
