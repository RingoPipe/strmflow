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

    pub(super) fn api_url(&self, path: &str) -> String {
        let base = self.state.lock().api_base_url.clone();
        if path.starts_with('/') {
            format!("{}{}", base, path)
        } else {
            format!("{}/{}", base, path)
        }
    }

    pub(super) fn oauth_url(&self, path: &str) -> String {
        let base = self.state.lock().oauth_base_url.clone();
        if path.starts_with('/') {
            format!("{}{}", base, path)
        } else {
            format!("{}/{}", base, path)
        }
    }

    pub(super) fn drive_v3_url(&self, path: &str) -> String {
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
    pub(super) fn set_test_retry_backoff_ms(&self, ms: u64) {
        self.state.lock().retry_backoff_override_ms = Some(ms);
    }
}

#[cfg(test)]
mod tests {
    use super::tree::ShardPullOutcome;
    use super::*;
    use crate::models::GoogleAuthType;
    use crate::models::{DrivePermissionBrief, PoolScheduleStrategy};
    use anyhow::anyhow;
    use base64::engine::general_purpose::URL_SAFE_NO_PAD;
    use base64::Engine as _;
    use chrono::Utc;
    use rsa::pkcs8::EncodePrivateKey;
    use rsa::RsaPrivateKey;
    use serde_json::json;
    use std::sync::atomic::AtomicUsize;

    fn make_acc(id: &str, read_only: bool) -> GoogleAccount {
        GoogleAccount {
            id: id.into(),
            name: id.into(),
            email: format!("{}@example.com", id),
            auth_type: GoogleAuthType::OAuth,
            client_id: "cid".into(),
            client_secret: "csec".into(),
            refresh_token: "rt".into(),
            sa_private_key: String::new(),
            sa_project_id: String::new(),
            sa_token_uri: String::new(),
            oauth_scopes: String::new(),
            qps_limit: Some(5.0),
            enabled: true,
            read_only_lock: read_only,
            created_at: Utc::now(),
        }
    }

    #[test]
    fn test_service_account_json_parse_and_rs256_jwt_signing() {
        let mut rng = rand::thread_rng();
        let pk = RsaPrivateKey::new(&mut rng, 2048).unwrap();
        let pem = pk
            .to_pkcs8_pem(rsa::pkcs8::LineEnding::LF)
            .unwrap()
            .to_string();

        let raw_json = serde_json::to_string(&json!([
            {
                "type": "service_account",
                "project_id": "proj-alpha",
                "client_email": "sa1@proj-alpha.iam.gserviceaccount.com",
                "private_key": pem,
                "token_uri": "https://oauth2.googleapis.com/token"
            }
        ]))
        .unwrap();

        let parsed = GoogleDriveHub::parse_service_account_jsons(&raw_json).unwrap();
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].project_id, "proj-alpha");

        let mut acc = make_acc("sa-1", true);
        acc.auth_type = GoogleAuthType::ServiceAccount;
        acc.email = parsed[0].client_email.clone();
        acc.sa_private_key = parsed[0].private_key.clone();
        acc.sa_project_id = parsed[0].project_id.clone();

        let jwt = GoogleDriveHub::sign_service_account_jwt(&acc, 1700000000).unwrap();
        let parts: Vec<&str> = jwt.split('.').collect();
        assert_eq!(parts.len(), 3);
        let claims_bytes = URL_SAFE_NO_PAD.decode(parts[1]).unwrap();
        let claims: serde_json::Value = serde_json::from_slice(&claims_bytes).unwrap();
        assert_eq!(claims["iss"], "sa1@proj-alpha.iam.gserviceaccount.com");
        assert_eq!(
            claims["scope"],
            "https://www.googleapis.com/auth/drive.readonly"
        );
        assert_eq!(claims["exp"], 1700003600);
    }

    #[test]
    fn test_pool_scheduler_strategies_cooldown_and_drive_denial() {
        let hub = GoogleDriveHub::new("", 4.0).unwrap();
        let accts = vec![
            make_acc("a1", true),
            make_acc("a2", true),
            make_acc("a3", false),
        ];
        let empty = HashSet::new();

        // Failover always picks first healthy account
        let picked = hub
            .select_from_pool(
                "p1",
                PoolScheduleStrategy::Failover,
                &accts,
                "d1",
                &empty,
                false,
            )
            .unwrap();
        assert_eq!(picked.id, "a1");

        // Require write skips read-only a1 & a2 and picks a3
        let w = hub
            .select_from_pool(
                "p1",
                PoolScheduleStrategy::Failover,
                &accts,
                "d1",
                &empty,
                true,
            )
            .unwrap();
        assert_eq!(w.id, "a3");

        // Cooling down a1 shifts failover to a2
        hub.record_pool_error("a1", "d1", PoolErrorKind::RateLimited, 15, "HTTP 429");
        let picked2 = hub
            .select_from_pool(
                "p1",
                PoolScheduleStrategy::Failover,
                &accts,
                "d1",
                &empty,
                false,
            )
            .unwrap();
        assert_eq!(picked2.id, "a2");

        // Drive denial isolates a2 only for drive d1 (still healthy for d2!)
        hub.record_pool_error("a2", "d1", PoolErrorKind::DriveDenied, 15, "HTTP 404");
        let picked_d1 = hub
            .select_from_pool(
                "p1",
                PoolScheduleStrategy::Failover,
                &accts,
                "d1",
                &empty,
                false,
            )
            .unwrap();
        assert_eq!(picked_d1.id, "a3");
        let picked_d2 = hub
            .select_from_pool(
                "p1",
                PoolScheduleStrategy::Failover,
                &accts,
                "d2",
                &empty,
                false,
            )
            .unwrap();
        assert_eq!(picked_d2.id, "a2");

        // LeastInflight picks the idle account when another is busy
        hub.reset_accounts_health(&["a1".into(), "a2".into(), "a3".into()]);
        let _busy1 = hub.begin_account_call("a1");
        let _busy2 = hub.begin_account_call("a2");
        let idle = hub
            .select_from_pool(
                "p2",
                PoolScheduleStrategy::LeastInflight,
                &accts,
                "d1",
                &empty,
                false,
            )
            .unwrap();
        assert_eq!(idle.id, "a3");
    }

    #[test]
    fn test_build_time_shards_half_open_coverage() {
        let shards = GoogleDriveHub::build_time_shards(1_700_000_000, 1_700_400_000, 4);
        assert_eq!(shards.len(), 4);
        assert!(shards[0].start_iso.is_none());
        assert_eq!(shards[0].end_iso, shards[1].start_iso);
        assert_eq!(shards[1].end_iso, shards[2].start_iso);
        assert_eq!(shards[2].end_iso, shards[3].start_iso);
        assert!(shards[3].end_iso.is_none());

        // Degenerate range collapses cleanly to single full shard
        let single = GoogleDriveHub::build_time_shards(1_700_000_000, 1_700_000_010, 6);
        assert_eq!(single.len(), 1);
        assert!(single[0].start_iso.is_none() && single[0].end_iso.is_none());

        // Dynamic work-stealing bisection of a hot shard (newest-first, lossless half-open)
        let hot = TimeShard::new(Some(1_700_000_000), None, 0);
        let subs =
            GoogleDriveHub::split_time_shard_remaining(&hot, 1_600_000_000, 1_700_300_000, 3)
                .expect("should split hot shard");
        assert_eq!(subs.len(), 3);
        // Returned newest-first: subs[0] is top [b1, cursor+1), subs[2] is bottom [start, b0)
        assert_eq!(subs[0].end_ts, Some(1_700_300_001));
        assert_eq!(subs[0].start_ts, subs[1].end_ts);
        assert_eq!(subs[1].start_ts, subs[2].end_ts);
        assert_eq!(subs[2].start_ts, Some(1_700_000_000));
        assert_eq!(subs[0].depth, 1);

        // Open-bottom shard keeps start_ts = None on its bottommost sub-shard
        let open_bottom = TimeShard::new(None, Some(1_700_400_000), 0);
        let subs_open = GoogleDriveHub::split_time_shard_remaining(
            &open_bottom,
            1_700_000_000,
            1_700_200_000,
            2,
        )
        .expect("should split open-bottom shard");
        assert_eq!(subs_open.len(), 2);
        assert!(subs_open[1].start_ts.is_none());
        assert_eq!(subs_open[0].end_ts, Some(1_700_200_001));

        // Strict upper-bound progress guard prevents infinite split when cursor didn't move below orig_end
        let tight = TimeShard::new(Some(1_700_000_000), Some(1_700_100_000), 0);
        assert!(GoogleDriveHub::split_time_shard_remaining(
            &tight,
            1_700_000_000,
            1_700_099_999,
            2
        )
        .is_none());

        // Max depth guard stops splitting at depth 16
        let deep = TimeShard::new(Some(1_700_000_000), None, 16);
        assert!(
            GoogleDriveHub::split_time_shard_remaining(&deep, 1_700_000_000, 1_700_300_000, 2)
                .is_none()
        );

        // Adaptive stream recommendations by drive scale (cold drives stay uncapped)
        assert_eq!(GoogleDriveHub::recommended_workers_for_nodes(0), None);
        assert_eq!(
            GoogleDriveHub::recommended_workers_for_nodes(15_800),
            Some(8)
        );
        assert_eq!(
            GoogleDriveHub::recommended_workers_for_nodes(58_149),
            Some(20)
        );
        assert_eq!(
            GoogleDriveHub::recommended_workers_for_nodes(200_000),
            Some(40)
        );
        assert_eq!(
            GoogleDriveHub::recommended_workers_for_nodes(418_210),
            Some(120)
        );
        assert_eq!(
            GoogleDriveHub::recommended_workers_for_nodes(800_000),
            Some(160)
        );
        assert_eq!(
            GoogleDriveHub::recommended_workers_for_nodes(1_500_000),
            Some(200)
        );
    }

    #[test]
    fn test_ramp_up_calibrator_scale_plateau_backoff_and_small_drive_fallback() {
        // 1. Scale-up with fast proportional ladder and 2-window plateau lock on a 20-stream cap
        let mut cal = RampUpCalibrator::new(20);
        assert_eq!(cal.current_workers, 2);
        assert_eq!(
            cal.evaluate_window(2_000, 5, 4.0, 0),
            RampDecision::ScaleUp(4)
        );
        assert_eq!(
            cal.evaluate_window(3_900, 9, 4.0, 0),
            RampDecision::ScaleUp(8)
        );
        assert_eq!(
            cal.evaluate_window(7_200, 16, 4.0, 0),
            RampDecision::ScaleUp(12)
        );
        // Flat window #1 holds to avoid noise false-lock
        assert_eq!(
            cal.evaluate_window(7_300, 17, 4.0, 0),
            RampDecision::KeepMeasuring
        );
        // Flat window #2 confirms plateau and locks back at best_workers = 8
        assert_eq!(
            cal.evaluate_window(7_250, 17, 4.0, 0),
            RampDecision::PlateauLock(8)
        );
        assert_eq!(cal.finalize_calibration(58_000, 22.0), (8, true));

        // 2. Meaningful rate-limit (>=3% or >=6 hits) immediately backs off one step and locks
        let mut cal_rl = RampUpCalibrator::new(20);
        assert_eq!(
            cal_rl.evaluate_window(2_000, 5, 4.0, 0),
            RampDecision::ScaleUp(4)
        );
        assert_eq!(
            cal_rl.evaluate_window(4_000, 10, 4.0, 0),
            RampDecision::ScaleUp(8)
        );
        assert_eq!(
            cal_rl.evaluate_window(3_000, 8, 4.0, 1),
            RampDecision::BackoffAndLock(4)
        );
        assert_eq!(cal_rl.finalize_calibration(200_000, 14.0), (4, true));

        // 2b. Isolated <1% transient noise at high stream counts does NOT prematurely lock
        let mut cal_hi = RampUpCalibrator::new_with_start(16, 200);
        assert_eq!(
            cal_hi.evaluate_window(50_000, 100, 4.0, 1),
            RampDecision::ScaleUp(32)
        );

        // 3. Fast/short drive finishing within <= 8.5s locks cleanly without chasing diminishing returns
        let mut cal_small = RampUpCalibrator::new_with_start(16, 200);
        assert_eq!(
            cal_small.evaluate_window(12_000, 24, 4.0, 0),
            RampDecision::ScaleUp(32)
        );
        assert_eq!(cal_small.finalize_calibration(16_000, 5.2), (32, true));

        // 3b. Medium/large drive (>8.5s) finishing mid-ramp before plateau/RL/cap returns finalized=false
        //     so baseline is saved and user can optionally trigger Round 2 from reached streams
        let mut cal_mid = RampUpCalibrator::new_with_start(16, 200);
        assert_eq!(
            cal_mid.evaluate_window(20_000, 40, 4.0, 0),
            RampDecision::ScaleUp(32)
        );
        assert_eq!(
            cal_mid.evaluate_window(38_000, 76, 4.0, 0),
            RampDecision::ScaleUp(64)
        );
        assert_eq!(cal_mid.finalize_calibration(250_000, 14.5), (64, false));

        // 4. Fast proportional ladder covers 16 -> 200 in 5 steps
        assert_eq!(RampUpCalibrator::next_ramp_step(16, 200), 32);
        assert_eq!(RampUpCalibrator::next_ramp_step(32, 200), 64);
        assert_eq!(RampUpCalibrator::next_ramp_step(64, 200), 96);
        assert_eq!(RampUpCalibrator::next_ramp_step(96, 200), 144);
        assert_eq!(RampUpCalibrator::next_ramp_step(144, 200), 200);
    }

    #[test]
    fn test_stream_carrier_calibration_formulas() {
        // Tree-list recommended caps by carrier accounts & distinct GCP projects
        assert_eq!(recommended_tree_stream_cap(1, 1), 16);
        assert_eq!(recommended_tree_stream_cap(5, 1), 40);
        assert_eq!(recommended_tree_stream_cap(10, 1), 80);
        assert_eq!(recommended_tree_stream_cap(20, 1), 160);
        assert_eq!(recommended_tree_stream_cap(50, 1), 200);
        assert_eq!(recommended_tree_stream_cap(50, 2), 400);
        assert_eq!(recommended_tree_stream_cap(100, 2), 400);
        assert_eq!(recommended_tree_stream_cap(100, 3), 512);

        // Metadata download caps & auto defaults
        assert_eq!(recommended_meta_download_stream_cap(1, 1), 24);
        assert_eq!(recommended_meta_download_stream_cap(5, 1), 40);
        assert_eq!(recommended_meta_download_stream_cap(10, 1), 80);
        assert_eq!(recommended_meta_download_stream_cap(20, 1), 128);
        assert_eq!(recommended_meta_download_stream_cap(50, 1), 128);
        assert_eq!(recommended_meta_download_stream_cap(100, 2), 256);
        assert_eq!(auto_meta_download_streams(1, 1, 0), 16);
        assert_eq!(auto_meta_download_streams(5, 1, 0), 30);
        assert_eq!(auto_meta_download_streams(50, 1, 0), 96);

        // Cloud write caps & auto defaults
        assert_eq!(recommended_cloud_write_stream_cap(1), 6);
        assert_eq!(recommended_cloud_write_stream_cap(2), 8);
        assert_eq!(recommended_cloud_write_stream_cap(5), 12);
        assert_eq!(recommended_cloud_write_stream_cap(10), 12);
        assert_eq!(auto_cloud_write_streams(1, 0), 4);
        assert_eq!(auto_cloud_write_streams(3, 0), 6);
        assert_eq!(auto_cloud_write_streams(10, 0), 8);
    }

    #[test]
    fn test_classify_drive_capabilities_all_roles() {
        // Shared Drive roles
        assert_eq!(
            GoogleDriveHub::classify_drive_capabilities(
                &json!({"canManageMembers": true, "canTrashChildren": true, "canAddChildren": true}),
                true
            ),
            ("manager".to_string(), true, true, true)
        );
        assert_eq!(
            GoogleDriveHub::classify_drive_capabilities(
                &json!({"canManageMembers": false, "canTrashChildren": true, "canMoveChildrenWithinDrive": true, "canAddChildren": true}),
                true
            ),
            ("content_manager".to_string(), true, true, true)
        );
        assert_eq!(
            GoogleDriveHub::classify_drive_capabilities(
                &json!({"canManageMembers": false, "canTrashChildren": false, "canDeleteChildren": false, "canMoveChildrenWithinDrive": false, "canAddChildren": true}),
                true
            ),
            ("contributor".to_string(), true, true, false)
        );
        assert_eq!(
            GoogleDriveHub::classify_drive_capabilities(
                &json!({"canAddChildren": false, "canComment": true}),
                true
            ),
            ("commenter".to_string(), true, false, false)
        );
        assert_eq!(
            GoogleDriveHub::classify_drive_capabilities(
                &json!({"canAddChildren": false, "canComment": false, "canListChildren": true}),
                true
            ),
            ("viewer".to_string(), true, false, false)
        );
        // Personal Drive
        assert_eq!(
            GoogleDriveHub::classify_drive_capabilities(
                &json!({"canEdit": true, "canTrashChildren": true}),
                false
            ),
            ("manager".to_string(), true, true, true)
        );
    }

    #[test]
    fn test_sa_provision_helpers_scopes_ids_headroom_and_revoke_isolation() {
        // 1. OAuth scope modes cover all 5 modes cleanly
        assert_eq!(
            GoogleDriveHub::oauth_scope_for_mode("readonly"),
            "https://www.googleapis.com/auth/drive.readonly"
        );
        assert_eq!(
            GoogleDriveHub::oauth_scope_for_mode("readwrite"),
            "https://www.googleapis.com/auth/drive"
        );
        assert!(GoogleDriveHub::oauth_scope_for_mode("gcp_sa_builder").contains("cloud-platform"));
        assert!(GoogleDriveHub::oauth_scope_for_mode("org_group_admin")
            .contains("admin.directory.group"));
        assert!(GoogleDriveHub::oauth_scope_for_mode("org_group_admin")
            .contains("cloud-identity.groups"));
        let full = GoogleDriveHub::oauth_scope_for_mode("full_admin_all");
        assert!(full.contains("/auth/drive ") && full.contains("cloud-platform"));

        // 2. SA prefix sanitization & non-colliding ID planning (6..=30 chars)
        assert_eq!(GoogleDriveHub::sanitize_sa_prefix("  My_SA!!  "), "my-sa");
        assert_eq!(GoogleDriveHub::sanitize_sa_prefix("123"), "sf-123");
        let mut existing = HashSet::new();
        existing.insert("sf-node-01@proj.iam.gserviceaccount.com".to_string());
        existing.insert("sf-node-03@proj.iam.gserviceaccount.com".to_string());
        let planned = GoogleDriveHub::plan_next_sa_ids("sf-node", 3, &existing);
        assert_eq!(planned, vec!["sf-node-02", "sf-node-04", "sf-node-05"]);
        assert!(planned.iter().all(|id| id.len() >= 6 && id.len() <= 30));

        // 3. Shared Drive 600-member headroom safety guard (safe cap 595)
        assert_eq!(
            GoogleDriveHub::check_drive_member_headroom(22, 20, 595).unwrap(),
            553
        );
        assert!(GoogleDriveHub::check_drive_member_headroom(580, 20, 595).is_err());

        // 4. Strict revoke email isolation: never touches managers or unrelated accounts
        let perms = vec![
            DrivePermissionBrief {
                id: "p_mgr".into(),
                perm_type: "user".into(),
                role: "organizer".into(),
                email_address: "owner@gmail.com".into(),
                display_name: "Manager".into(),
            },
            DrivePermissionBrief {
                id: "p_sa1".into(),
                perm_type: "user".into(),
                role: "fileOrganizer".into(),
                email_address: "sf-node-01@proj.iam.gserviceaccount.com".into(),
                display_name: "SA 1".into(),
            },
            DrivePermissionBrief {
                id: "p_grp".into(),
                perm_type: "group".into(),
                role: "reader".into(),
                email_address: "sa-pool@example.com".into(),
                display_name: "SA Group".into(),
            },
        ];
        let mut targets = HashSet::new();
        targets.insert("SF-NODE-01@PROJ.IAM.GSERVICEACCOUNT.COM".to_string());
        let matched = GoogleDriveHub::match_permissions_for_revoke(&perms, &targets);
        assert_eq!(matched.len(), 1);
        assert_eq!(matched[0].id, "p_sa1");

        // 5. Friendly Chinese error translation for GCP Scope & Service Disabled errors
        let scope_err = GoogleDriveHub::format_google_api_hard_error(
            "https://cloudresourcemanager.googleapis.com/v1/projects",
            403,
            r#"{"error":{"reason":"ACCESS_TOKEN_SCOPE_INSUFFICIENT"}}"#,
        );
        assert!(scope_err.contains("cloud-platform") && scope_err.contains("授权 GCP 建号账号"));
        let disabled_err = GoogleDriveHub::format_google_api_hard_error(
            "https://iam.googleapis.com/v1/projects/p1/serviceAccounts",
            403,
            r#"{"error":{"reason":"SERVICE_DISABLED","message":"Enable at https://console.developers.google.com/apis/api/iam.googleapis.com/overview?project=123"}}"#,
        );
        assert!(
            disabled_err.contains("尚未启用")
                && disabled_err.contains("console.developers.google.com")
        );

        // 6. Cleanup safety guards: system SAs rejected, project ID inferred, free group URL, GCP display name sanitized
        assert!(GoogleDriveHub::is_user_managed_sa_email(
            "sf-node-01@demo-sa-pool.iam.gserviceaccount.com"
        ));
        assert!(!GoogleDriveHub::is_user_managed_sa_email(
            "123456-compute@developer.gserviceaccount.com"
        ));
        assert!(!GoogleDriveHub::is_user_managed_sa_email(
            "service-123456@gcp-sa-drive.iam.gserviceaccount.com"
        ));
        assert!(!GoogleDriveHub::is_user_managed_sa_email("owner@gmail.com"));
        assert_eq!(
            GoogleDriveHub::extract_gcp_project_from_sa_email(
                "sf-node-01@demo-sa-pool.iam.gserviceaccount.com"
            ),
            Some("demo-sa-pool".to_string())
        );
        assert!(GoogleDriveHub::is_free_google_group_email(
            "My-Pool@GoogleGroups.com"
        ));
        assert!(!GoogleDriveHub::is_free_google_group_email(
            "sa-pool@example.com"
        ));
        assert_eq!(
            GoogleDriveHub::free_google_group_manage_url("my-pool@googlegroups.com"),
            "https://groups.google.com/g/my-pool/members"
        );
        assert_eq!(
            GoogleDriveHub::sanitize_gcp_project_display_name(
                "StrmFlow SA Pool [test]!",
                "strmflow-sa-pool-123"
            ),
            "StrmFlow SA Pool test !"
        );
    }

    #[test]
    fn test_incomplete_search_and_drive_change_scope_guards() {
        let complete = serde_json::json!({"incompleteSearch": false, "files": []});
        assert!(GoogleDriveHub::check_incomplete_search(&complete, "test", 1).is_ok());

        let partial = serde_json::json!({"incompleteSearch": true, "files": []});
        let err = GoogleDriveHub::check_incomplete_search(&partial, "分片全量拉树", 3).unwrap_err();
        assert!(err.to_string().contains("incompleteSearch=true"));

        // Personal My Drive ("root") must reject items carrying a Shared Drive driveId
        let team_file = serde_json::json!({"id": "f1", "driveId": "0APC_SHARED"});
        let my_file = serde_json::json!({"id": "f2"});
        assert!(!GoogleDriveHub::should_include_change_for_drive(
            "root",
            false,
            Some(&team_file)
        ));
        assert!(GoogleDriveHub::should_include_change_for_drive(
            "root",
            false,
            Some(&my_file)
        ));
        // Shared Drive accepts matching driveId and rejects another driveId
        assert!(GoogleDriveHub::should_include_change_for_drive(
            "0APC_SHARED",
            true,
            Some(&team_file)
        ));
        let other_team_file = serde_json::json!({"id": "f3", "driveId": "0APC_OTHER"});
        assert!(!GoogleDriveHub::should_include_change_for_drive(
            "0APC_SHARED",
            true,
            Some(&other_team_file)
        ));
    }

    async fn spawn_mock_http_server<F>(handler: F) -> String
    where
        F: Fn(usize) -> (u16, String, u64) + Send + Sync + 'static,
    {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let handler = Arc::new(handler);
        let counter = Arc::new(AtomicUsize::new(0));
        tokio::spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
                let h = handler.clone();
                let seq = counter.fetch_add(1, Ordering::SeqCst) + 1;
                tokio::spawn(async move {
                    let mut buf = [0u8; 4096];
                    let _ = stream.read(&mut buf).await;
                    let (status, body, delay_ms) = h(seq);
                    if delay_ms > 0 {
                        tokio::time::sleep(Duration::from_millis(delay_ms)).await;
                    }
                    let reason = match status {
                        200 => "OK",
                        429 => "Too Many Requests",
                        503 => "Service Unavailable",
                        _ => "Error",
                    };
                    let resp = format!(
                        "HTTP/1.1 {} {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        status,
                        reason,
                        body.len(),
                        body
                    );
                    let _ = stream.write_all(resp.as_bytes()).await;
                    let _ = stream.shutdown().await;
                });
            }
        });
        format!("http://{}", addr)
    }

    #[tokio::test]
    async fn test_single_flight_token_refresh_dedup_and_signing_key_cache() {
        let hits = Arc::new(AtomicUsize::new(0));
        let hits_srv = hits.clone();
        let base_url = spawn_mock_http_server(move |_| {
            let n = hits_srv.fetch_add(1, Ordering::SeqCst) + 1;
            (200, format!(r#"{{"access_token":"tok_{}"}}"#, n), 80)
        })
        .await;

        let mut rng = rand::thread_rng();
        let pk1 = RsaPrivateKey::new(&mut rng, 2048).unwrap();
        let pem1 = pk1
            .to_pkcs8_pem(rsa::pkcs8::LineEnding::LF)
            .unwrap()
            .to_string();

        let mut acc = make_acc("sa-sf-1", true);
        acc.auth_type = GoogleAuthType::ServiceAccount;
        acc.email = "sa-sf-1@demo.iam.gserviceaccount.com".into();
        acc.sa_private_key = pem1;

        let hub = GoogleDriveHub::new("", 20.0).unwrap();
        hub.set_test_token_uri_override(format!("{}/token", base_url));

        // 1. Concurrent cache misses must deduplicate to a single OAuth POST
        let mut tasks = Vec::new();
        for _ in 0..8 {
            let h = hub.clone();
            let a = acc.clone();
            tasks.push(tokio::spawn(async move {
                h.get_access_token(&a, false).await.unwrap()
            }));
        }
        for t in tasks {
            assert_eq!(t.await.unwrap(), "tok_1");
        }
        assert_eq!(
            hits.load(Ordering::SeqCst),
            1,
            "concurrent cache misses should trigger only 1 token POST"
        );
        assert!(
            hub.state.lock().sa_signing_keys.contains_key(&acc.id),
            "RSA signing key should be cached after first SA refresh"
        );

        // 2. Concurrent forced refreshes (e.g. simultaneous 401s) must also deduplicate
        let mut force_tasks = Vec::new();
        for _ in 0..8 {
            let h = hub.clone();
            let a = acc.clone();
            force_tasks.push(tokio::spawn(async move {
                h.get_access_token(&a, true).await.unwrap()
            }));
        }
        for t in force_tasks {
            assert_eq!(t.await.unwrap(), "tok_2");
        }
        assert_eq!(
            hits.load(Ordering::SeqCst),
            2,
            "concurrent forced refreshes should trigger only 1 additional token POST"
        );

        // 3. Cache invalidation and health reset clear both tokens and cached signing keys
        hub.invalidate_account_cache(&acc.id);
        {
            let guard = hub.state.lock();
            assert!(!guard.tokens.contains_key(&acc.id));
            assert!(!guard.sa_signing_keys.contains_key(&acc.id));
        }

        assert_eq!(hub.get_access_token(&acc, false).await.unwrap(), "tok_3");
        assert!(hub.state.lock().sa_signing_keys.contains_key(&acc.id));

        hub.reset_accounts_health(&[acc.id.clone()]);
        {
            let guard = hub.state.lock();
            assert!(!guard.tokens.contains_key(&acc.id));
            assert!(!guard.sa_signing_keys.contains_key(&acc.id));
        }
    }

    #[tokio::test]
    async fn test_get_access_token_spawn_blocking_error_and_retry_releases_lock() {
        let attempts = Arc::new(AtomicUsize::new(0));
        let attempts_srv = attempts.clone();
        let base_url = spawn_mock_http_server(move |_| {
            let n = attempts_srv.fetch_add(1, Ordering::SeqCst) + 1;
            if n == 1 {
                (500, r#"{"error":"server_error"}"#.to_string(), 10)
            } else {
                (
                    200,
                    format!(r#"{{"access_token":"recovered_tok_{}"}}"#, n),
                    10,
                )
            }
        })
        .await;

        // 1. Invalid PKCS#8 PEM fails inside spawn_blocking, propagates error, and releases lock.
        let mut acc = make_acc("sa-err-retry", true);
        acc.auth_type = GoogleAuthType::ServiceAccount;
        acc.email = "sa-err-retry@demo.iam.gserviceaccount.com".into();
        acc.sa_private_key =
            "-----BEGIN PRIVATE KEY-----\nINVALID\n-----END PRIVATE KEY-----".into();

        let hub = GoogleDriveHub::new("", 20.0).unwrap();
        hub.set_test_token_uri_override(format!("{}/token", base_url));
        let err = hub
            .get_access_token(&acc, false)
            .await
            .expect_err("invalid PKCS#8 PEM must fail");
        assert!(
            err.to_string().contains("PKCS#8"),
            "unexpected error message: {}",
            err
        );
        assert_eq!(
            attempts.load(Ordering::SeqCst),
            0,
            "invalid PEM must fail before hitting token endpoint"
        );

        // 2. Replace with a valid RSA key; first HTTP call returns 500 and releases lock cleanly.
        let mut rng = rand::thread_rng();
        let pk = RsaPrivateKey::new(&mut rng, 2048).unwrap();
        acc.sa_private_key = pk
            .to_pkcs8_pem(rsa::pkcs8::LineEnding::LF)
            .unwrap()
            .to_string();

        let http_err = hub
            .get_access_token(&acc, false)
            .await
            .expect_err("500 token endpoint response must return Err");
        assert!(
            http_err.to_string().contains("500"),
            "expected HTTP 500 error, got: {}",
            http_err
        );
        assert_eq!(attempts.load(Ordering::SeqCst), 1);

        // 3. Subsequent retry acquires the released lock and succeeds.
        let tok = hub
            .get_access_token(&acc, false)
            .await
            .expect("retry after transient error must succeed");
        assert_eq!(tok, "recovered_tok_2");
        assert_eq!(attempts.load(Ordering::SeqCst), 2);
    }

    #[tokio::test]
    async fn test_rate_slot_wait_cancellable_by_control_and_done_flag() {
        let hub = GoogleDriveHub::new("", 0.2).unwrap();

        // 1. Interruptible by JobControl::cancel()
        let mut acc1 = make_acc("rate-acc-1", true);
        acc1.qps_limit = Some(0.2); // 5s interval between slots
        assert!(hub
            .acquire_rate_slot_for_controlled(&acc1, None)
            .await
            .is_ok());

        let ctrl = Arc::new(crate::job_control::JobControl::new());
        let ctrl_trigger = ctrl.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(30)).await;
            ctrl_trigger.cancel();
        });
        let started = Instant::now();
        let res = hub
            .acquire_rate_slot_for_controlled(
                &acc1,
                Some(RequestAbortCtx::from_control(Some(&ctrl))),
            )
            .await;
        assert_eq!(res, Err(AbortReason::UserCancelled));
        assert!(
            started.elapsed() < Duration::from_millis(500),
            "rate-slot wait should abort promptly on JobControl::cancel()"
        );

        // 2. Interruptible by done_flag + done_notify
        let mut acc2 = make_acc("rate-acc-2", true);
        acc2.qps_limit = Some(0.2);
        assert!(hub
            .acquire_rate_slot_for_controlled(&acc2, None)
            .await
            .is_ok());

        let done_flag = Arc::new(AtomicBool::new(false));
        let done_notify = Arc::new(tokio::sync::Notify::new());
        let df_trigger = done_flag.clone();
        let dn_trigger = done_notify.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(30)).await;
            df_trigger.store(true, Ordering::SeqCst);
            dn_trigger.notify_waiters();
        });
        let started2 = Instant::now();
        let res2 = hub
            .acquire_rate_slot_for_controlled(
                &acc2,
                Some(RequestAbortCtx::new(
                    None,
                    Some(&done_flag),
                    Some(&done_notify),
                )),
            )
            .await;
        assert_eq!(res2, Err(AbortReason::PeerAborted));
        assert!(
            started2.elapsed() < Duration::from_millis(500),
            "rate-slot wait should abort promptly on done_flag"
        );
    }

    #[tokio::test]
    async fn test_retry_backoff_cancellable_by_control_and_done_flag() {
        let base_url = spawn_mock_http_server(|_| {
            (
                429,
                r#"{"error":{"message":"rateLimitExceeded"}}"#.to_string(),
                0,
            )
        })
        .await;
        let url = format!("{}/drive/v3/files", base_url);

        let hub = GoogleDriveHub::new("", 50.0).unwrap();
        let mut acc = make_acc("retry-acc-1", true);
        acc.qps_limit = Some(50.0);
        hub.state.lock().tokens.insert(
            acc.id.clone(),
            CachedToken {
                access_token: "cached_tok".into(),
                obtained_at: Instant::now(),
            },
        );

        // 1. User cancel aborts during 429 retry backoff (>1.2s)
        let ctrl = Arc::new(crate::job_control::JobControl::new());
        let ctrl_trigger = ctrl.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(40)).await;
            ctrl_trigger.cancel();
        });
        let started = Instant::now();
        let outcome = hub
            .get_json_with_retry_controlled(
                &acc,
                &url,
                &[],
                Some(RequestAbortCtx::from_control(Some(&ctrl))),
            )
            .await
            .unwrap();
        assert!(matches!(
            outcome,
            ControlledJsonOutcome::Aborted(AbortReason::UserCancelled)
        ));
        assert!(
            started.elapsed() < Duration::from_millis(500),
            "retry backoff should abort promptly on JobControl::cancel()"
        );

        // 2. Sibling done_flag aborts during 429 retry backoff (>1.2s)
        let done_flag = Arc::new(AtomicBool::new(false));
        let done_notify = Arc::new(tokio::sync::Notify::new());
        let df_trigger = done_flag.clone();
        let dn_trigger = done_notify.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(40)).await;
            df_trigger.store(true, Ordering::SeqCst);
            dn_trigger.notify_waiters();
        });
        let started2 = Instant::now();
        let outcome2 = hub
            .get_json_with_retry_controlled(
                &acc,
                &url,
                &[],
                Some(RequestAbortCtx::new(
                    None,
                    Some(&done_flag),
                    Some(&done_notify),
                )),
            )
            .await
            .unwrap();
        assert!(matches!(
            outcome2,
            ControlledJsonOutcome::Aborted(AbortReason::PeerAborted)
        ));
        assert!(
            started2.elapsed() < Duration::from_millis(500),
            "retry backoff should abort promptly on done_flag"
        );
    }

    #[tokio::test]
    async fn test_shard_peer_abort_preserves_first_err_without_setting_cancelled_flag() {
        let hub = GoogleDriveHub::new("", 20.0).unwrap();
        let acc = make_acc("shard-acc-1", true);
        let shard = TimeShard {
            start_ts: None,
            end_ts: None,
            start_iso: None,
            end_iso: None,
            depth: 0,
        };
        let pages_counter = AtomicUsize::new(0);
        let nodes_counter = AtomicUsize::new(0);
        let ctrl = crate::job_control::JobControl::new();
        let done_flag = AtomicBool::new(true);
        let done_notify = tokio::sync::Notify::new();
        let cancelled_flag = AtomicBool::new(false);
        let first_err: Mutex<Option<anyhow::Error>> =
            Mutex::new(Some(anyhow!("sibling shard fatal error")));

        // Sibling shard sees done_flag=true while JobControl is NOT cancelled
        let outcome = hub
            .pull_single_time_shard(
                &acc,
                "drv1",
                true,
                &shard,
                Some(&ctrl),
                Some(&done_flag),
                Some(&done_notify),
                &pages_counter,
                &nodes_counter,
                None,
                &|_, _| {},
            )
            .await
            .unwrap();

        match outcome {
            ShardPullOutcome::PeerAborted => {
                // Must NOT set cancelled_flag when peer-aborted
            }
            ShardPullOutcome::Cancelled => {
                cancelled_flag.store(true, Ordering::Relaxed);
                panic!("expected PeerAborted, got Cancelled");
            }
            ShardPullOutcome::Completed(_, _) => {
                panic!("expected PeerAborted, got Completed");
            }
        }

        // Verify pull_full_drive_tree_pooled finalizer logic preserves Err(first_err)
        assert!(!cancelled_flag.load(Ordering::Relaxed));
        assert!(!ctrl.is_cancelled());
        let final_res: Result<Option<()>> =
            if cancelled_flag.load(Ordering::Relaxed) || ctrl.is_cancelled() {
                Ok(None)
            } else if let Some(err) = first_err.lock().take() {
                Err(err)
            } else {
                Ok(Some(()))
            };
        let err = final_res.expect_err("first_err must not be masked as Ok(None)");
        assert!(err.to_string().contains("sibling shard fatal error"));

        // When JobControl IS cancelled, pull_single_time_shard must return Cancelled even if done_flag is also set
        ctrl.cancel();
        let cancel_outcome = hub
            .pull_single_time_shard(
                &acc,
                "drv1",
                true,
                &shard,
                Some(&ctrl),
                Some(&done_flag),
                Some(&done_notify),
                &pages_counter,
                &nodes_counter,
                None,
                &|_, _| {},
            )
            .await
            .unwrap();
        assert!(matches!(cancel_outcome, ShardPullOutcome::Cancelled));
    }

    async fn spawn_axum_mock_server(router: axum::Router) -> String {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let _ = axum::serve(listener, router).await;
        });
        format!("http://{}", addr)
    }

    fn make_sa_account_with_token_uri(
        id: &str,
        read_only: bool,
        token_uri: String,
    ) -> GoogleAccount {
        let mut rng = rand::thread_rng();
        let pk = RsaPrivateKey::new(&mut rng, 2048).unwrap();
        let pem = pk
            .to_pkcs8_pem(rsa::pkcs8::LineEnding::LF)
            .unwrap()
            .to_string();
        let mut acc = make_acc(id, read_only);
        acc.auth_type = GoogleAuthType::ServiceAccount;
        acc.email = format!("{}@demo.iam.gserviceaccount.com", id);
        acc.sa_private_key = pem;
        acc.sa_token_uri = token_uri;
        acc.qps_limit = Some(100.0);
        acc
    }

    #[tokio::test]
    async fn test_http_retry_401_refreshes_token_across_verbs_and_stops_after_limit() {
        use axum::http::{HeaderMap, StatusCode as AxumStatus};
        use axum::routing::{get, post};

        let token_hits = Arc::new(AtomicUsize::new(0));
        let token_hits_srv = token_hits.clone();
        let api_hits = Arc::new(AtomicUsize::new(0));
        let api_hits_srv = api_hits.clone();
        let always_401_hits = Arc::new(AtomicUsize::new(0));
        let always_401_srv = always_401_hits.clone();

        let router = axum::Router::new()
            .route(
                "/token",
                post(move || {
                    let c = token_hits_srv.clone();
                    async move {
                        let n = c.fetch_add(1, Ordering::SeqCst) + 1;
                        (
                            AxumStatus::OK,
                            format!(r#"{{"access_token":"fresh_tok_{}"}}"#, n),
                        )
                    }
                }),
            )
            .route(
                "/api/resource",
                get({
                    let c = api_hits_srv.clone();
                    move |headers: HeaderMap| {
                        let c = c.clone();
                        async move {
                            c.fetch_add(1, Ordering::SeqCst);
                            let auth = headers
                                .get("authorization")
                                .and_then(|v| v.to_str().ok())
                                .unwrap_or("");
                            if auth == "Bearer stale_tok" {
                                (
                                    AxumStatus::UNAUTHORIZED,
                                    r#"{"error":"expired"}"#.to_string(),
                                )
                            } else {
                                (
                                    AxumStatus::OK,
                                    format!(r#"{{"ok":true,"auth":"{}"}}"#, auth),
                                )
                            }
                        }
                    }
                })
                .patch({
                    let c = api_hits_srv.clone();
                    move |headers: HeaderMap| {
                        let c = c.clone();
                        async move {
                            c.fetch_add(1, Ordering::SeqCst);
                            let auth = headers
                                .get("authorization")
                                .and_then(|v| v.to_str().ok())
                                .unwrap_or("");
                            if auth == "Bearer stale_tok" {
                                (
                                    AxumStatus::UNAUTHORIZED,
                                    r#"{"error":"expired"}"#.to_string(),
                                )
                            } else {
                                (AxumStatus::OK, r#"{"patched":true}"#.to_string())
                            }
                        }
                    }
                })
                .post({
                    let c = api_hits_srv.clone();
                    move |headers: HeaderMap| {
                        let c = c.clone();
                        async move {
                            c.fetch_add(1, Ordering::SeqCst);
                            let auth = headers
                                .get("authorization")
                                .and_then(|v| v.to_str().ok())
                                .unwrap_or("");
                            if auth == "Bearer stale_tok" {
                                (
                                    AxumStatus::UNAUTHORIZED,
                                    r#"{"error":"expired"}"#.to_string(),
                                )
                            } else {
                                (AxumStatus::OK, r#"{"posted":true}"#.to_string())
                            }
                        }
                    }
                })
                .delete({
                    let c = api_hits_srv.clone();
                    move |headers: HeaderMap| {
                        let c = c.clone();
                        async move {
                            c.fetch_add(1, Ordering::SeqCst);
                            let auth = headers
                                .get("authorization")
                                .and_then(|v| v.to_str().ok())
                                .unwrap_or("");
                            if auth == "Bearer stale_tok" {
                                (
                                    AxumStatus::UNAUTHORIZED,
                                    r#"{"error":"expired"}"#.to_string(),
                                )
                            } else {
                                (AxumStatus::NO_CONTENT, String::new())
                            }
                        }
                    }
                }),
            )
            .route(
                "/api/always-401",
                get(move || {
                    let c = always_401_srv.clone();
                    async move {
                        c.fetch_add(1, Ordering::SeqCst);
                        (
                            AxumStatus::UNAUTHORIZED,
                            r#"{"error":"invalid_credentials"}"#,
                        )
                    }
                }),
            );

        let base_url = spawn_axum_mock_server(router).await;
        let hub = GoogleDriveHub::new("", 100.0).unwrap();
        hub.set_test_token_uri_override(format!("{}/token", base_url));
        let acc = make_sa_account_with_token_uri("sa-401", false, String::new());
        let url = format!("{}/api/resource", base_url);

        // Seed stale token and verify GET refreshes on 401
        hub.state.lock().tokens.insert(
            acc.id.clone(),
            CachedToken {
                access_token: "stale_tok".into(),
                obtained_at: Instant::now(),
            },
        );
        let get_val = hub.get_json_with_retry(&acc, &url, &[]).await.unwrap();
        assert_eq!(get_val["ok"], true);
        assert_eq!(get_val["auth"], "Bearer fresh_tok_1");

        // Re-seed stale token and verify PATCH (drive), POST, generic PATCH, DELETE all refresh on 401
        for op in ["patch", "post", "patch_generic", "delete"] {
            hub.state.lock().tokens.insert(
                acc.id.clone(),
                CachedToken {
                    access_token: "stale_tok".into(),
                    obtained_at: Instant::now(),
                },
            );
            match op {
                "patch" => {
                    let v = hub
                        .patch_json_with_retry(&acc, &url, &[], &json!({"name": "x"}))
                        .await
                        .unwrap();
                    assert_eq!(v["patched"], true);
                }
                "post" => {
                    let v = hub
                        .post_json_with_retry(&acc, &url, &[], &json!({"name": "x"}))
                        .await
                        .unwrap();
                    assert_eq!(v["posted"], true);
                }
                "patch_generic" => {
                    let v = hub
                        .patch_json_generic_with_retry(&acc, &url, &[], &json!({"role": "reader"}))
                        .await
                        .unwrap();
                    assert_eq!(v["patched"], true);
                }
                "delete" => {
                    hub.delete_generic_with_retry(&acc, &url, &[])
                        .await
                        .unwrap();
                }
                _ => unreachable!(),
            }
        }
        assert_eq!(token_hits.load(Ordering::SeqCst), 5);
        assert_eq!(api_hits.load(Ordering::SeqCst), 10);

        // Persistent 401 must stop refreshing at attempt == 2 (3 total requests: attempts 0, 1, 2)
        let err = hub
            .get_json_with_retry(&acc, &format!("{}/api/always-401", base_url), &[])
            .await
            .expect_err("persistent 401 should fail with hard error");
        assert!(err.to_string().contains("401"));
        assert_eq!(always_401_hits.load(Ordering::SeqCst), 3);
    }

    #[tokio::test]
    async fn test_http_retry_429_and_5xx_recovery() {
        use axum::http::StatusCode as AxumStatus;
        use axum::routing::get;

        let rl_hits = Arc::new(AtomicUsize::new(0));
        let rl_hits_srv = rl_hits.clone();
        let err5xx_hits = Arc::new(AtomicUsize::new(0));
        let err5xx_srv = err5xx_hits.clone();

        let router = axum::Router::new()
            .route(
                "/rl",
                get(move || {
                    let c = rl_hits_srv.clone();
                    async move {
                        let n = c.fetch_add(1, Ordering::SeqCst);
                        if n == 0 {
                            (
                                AxumStatus::TOO_MANY_REQUESTS,
                                r#"{"error":{"message":"rateLimitExceeded"}}"#,
                            )
                        } else {
                            (AxumStatus::OK, r#"{"recovered":"429"}"#)
                        }
                    }
                }),
            )
            .route(
                "/503",
                get(move || {
                    let c = err5xx_srv.clone();
                    async move {
                        let n = c.fetch_add(1, Ordering::SeqCst);
                        if n == 0 {
                            (AxumStatus::SERVICE_UNAVAILABLE, "backend unavailable")
                        } else {
                            (AxumStatus::OK, r#"{"recovered":"503"}"#)
                        }
                    }
                }),
            );

        let base_url = spawn_axum_mock_server(router).await;
        let hub = GoogleDriveHub::new("", 100.0).unwrap();
        let mut acc = make_acc("retry-rec-1", false);
        acc.qps_limit = Some(100.0);
        hub.state.lock().tokens.insert(
            acc.id.clone(),
            CachedToken {
                access_token: "tok".into(),
                obtained_at: Instant::now(),
            },
        );

        let v429 = hub
            .get_json_with_retry(&acc, &format!("{}/rl", base_url), &[])
            .await
            .unwrap();
        assert_eq!(v429["recovered"], "429");
        assert_eq!(rl_hits.load(Ordering::SeqCst), 2);

        let v503 = hub
            .get_json_with_retry(&acc, &format!("{}/503", base_url), &[])
            .await
            .unwrap();
        assert_eq!(v503["recovered"], "503");
        assert_eq!(err5xx_hits.load(Ordering::SeqCst), 2);
    }

    #[tokio::test]
    async fn test_read_only_lock_404_delete_idempotency_and_empty_json_fallback() {
        use axum::http::StatusCode as AxumStatus;
        use axum::routing::{delete, patch, post};

        let router = axum::Router::new()
            .route(
                "/not-found",
                delete(|| async { (AxumStatus::NOT_FOUND, "gone") }),
            )
            .route(
                "/empty-patch",
                patch(|| async { (AxumStatus::NO_CONTENT, "") }),
            )
            .route(
                "/non-json-post",
                post(|| async { (AxumStatus::OK, "plain text ok") }),
            );

        let base_url = spawn_axum_mock_server(router).await;
        let hub = GoogleDriveHub::new("", 100.0).unwrap();

        let mut ro_acc = make_acc("ro-1", true);
        ro_acc.qps_limit = Some(100.0);
        hub.state.lock().tokens.insert(
            ro_acc.id.clone(),
            CachedToken {
                access_token: "tok".into(),
                obtained_at: Instant::now(),
            },
        );

        // 1. patch_json_with_retry unconditionally rejects read_only_lock accounts
        let patch_err = hub
            .patch_json_with_retry(
                &ro_acc,
                &format!("{}/empty-patch", base_url),
                &[],
                &json!({}),
            )
            .await
            .expect_err("read_only_lock must block patch_json_with_retry");
        assert!(patch_err.to_string().contains("只读保护"));
        assert!(!patch_err.to_string().contains("read_only_lock"));

        // 2. post_json_with_retry blocks Google Drive URLs when read_only_lock is true
        let drive_post_err = hub
            .post_json_with_retry(
                &ro_acc,
                "https://www.googleapis.com/drive/v3/files",
                &[],
                &json!({}),
            )
            .await
            .expect_err("read_only_lock must block Drive POST");
        assert!(drive_post_err.to_string().contains("只读保护"));

        // 3. post_json_with_retry allows non-Drive endpoints (e.g. GCP IAM / loopback) even with read_only_lock
        let non_json_val = hub
            .post_json_with_retry(
                &ro_acc,
                &format!("{}/non-json-post", base_url),
                &[],
                &json!({}),
            )
            .await
            .unwrap();
        assert_eq!(non_json_val, json!({}));

        // 4. Empty 204 body on PATCH falls back to {}
        let mut rw_acc = make_acc("rw-1", false);
        rw_acc.qps_limit = Some(100.0);
        hub.state.lock().tokens.insert(
            rw_acc.id.clone(),
            CachedToken {
                access_token: "tok".into(),
                obtained_at: Instant::now(),
            },
        );
        let empty_patch_val = hub
            .patch_json_with_retry(
                &rw_acc,
                &format!("{}/empty-patch", base_url),
                &[],
                &json!({}),
            )
            .await
            .unwrap();
        assert_eq!(empty_patch_val, json!({}));

        // 5. 404 Not Found on DELETE is treated as idempotent success
        hub.delete_generic_with_retry(&rw_acc, &format!("{}/not-found", base_url), &[])
            .await
            .expect("404 DELETE should succeed idempotently");
    }

    #[test]
    fn test_format_google_api_hard_error_messages() {
        let gcp_scope = GoogleDriveHub::format_google_api_hard_error(
            "https://iam.googleapis.com/v1/projects/p1/serviceAccounts",
            403,
            "ACCESS_TOKEN_SCOPE_INSUFFICIENT",
        );
        assert!(gcp_scope.contains("cloud-platform"));

        let org_scope = GoogleDriveHub::format_google_api_hard_error(
            "https://admin.googleapis.com/admin/directory/v1/groups",
            403,
            "insufficient authentication scopes",
        );
        assert!(org_scope.contains("域名组织群组管理权限"));

        let perm_scope = GoogleDriveHub::format_google_api_hard_error(
            "https://www.googleapis.com/drive/v3/files/drv1/permissions",
            403,
            "ACCESS_TOKEN_SCOPE_INSUFFICIENT",
        );
        assert!(perm_scope.contains("共享盘管理员"));

        let disabled_with_link = GoogleDriveHub::format_google_api_hard_error(
            "https://cloudresourcemanager.googleapis.com/v1/projects",
            403,
            "SERVICE_DISABLED please enable at https://console.developers.google.com/apis/api/iam.googleapis.com/overview",
        );
        assert!(disabled_with_link.contains(
            "https://console.developers.google.com/apis/api/iam.googleapis.com/overview"
        ));

        let non_google = GoogleDriveHub::format_google_api_hard_error(
            "https://www.googleapis.com/drive/v3/files/drv1/permissions",
            400,
            "cannotShareTeamDriveWithNonGoogleAccounts",
        );
        assert!(non_google.contains("找不到该账号/SA"));

        let generic_drive = GoogleDriveHub::format_google_api_hard_error(
            "https://www.googleapis.com/drive/v3/files/abc",
            404,
            "File not found",
        );
        assert!(generic_drive.starts_with("Google Drive API 返回错误 (HTTP 404)"));

        let json_drive = GoogleDriveHub::format_google_api_hard_error(
            "https://www.googleapis.com/drive/v3/files/abc",
            403,
            r#"{"error":{"code":403,"message":"The user does not have sufficient permissions.","errors":[{"reason":"insufficientFilePermissions"}]}}"#,
        );
        assert!(json_drive.starts_with("Google Drive API 返回错误 (HTTP 403)"));
        assert!(json_drive.contains("insufficientFilePermissions"));
        assert!(!json_drive.contains("{\"error\""));
    }

    #[tokio::test]
    async fn test_pooled_wrappers_empty_pool_and_writable_guards() {
        let hub = GoogleDriveHub::new("", 20.0).unwrap();
        let ro = make_acc("ro-only", true);

        let dl_err = hub
            .download_file_bytes_pooled(&[], "p1", PoolScheduleStrategy::RoundRobin, 60, "d1", "f1")
            .await
            .expect_err("empty pool should fail");
        assert!(dl_err.to_string().contains("号池内无可用账号"));

        let trash_err = hub
            .trash_file_pooled(
                std::slice::from_ref(&ro),
                "p1",
                PoolScheduleStrategy::RoundRobin,
                60,
                "d1",
                "f1",
            )
            .await
            .expect_err("read-only account must be skipped for trash_file_pooled");
        assert!(trash_err.to_string().contains("无可用可写账号执行回收操作"));

        let ro_ctx = PoolCallCtx {
            candidates: std::slice::from_ref(&ro),
            pool_key: "p1",
            strategy: PoolScheduleStrategy::RoundRobin,
            cooldown_base_secs: 60,
        };
        let rename_err = hub
            .rename_file_pooled(ro_ctx, "d1", "f1", "n")
            .await
            .expect_err("read-only account must be skipped for rename_file_pooled");
        assert!(rename_err
            .to_string()
            .contains("无可用可写账号执行改名操作"));

        let move_err = hub
            .move_file_parent_pooled(ro_ctx, "d1", "f1", "p0", "p1")
            .await
            .expect_err("read-only account must be skipped for move_file_parent_pooled");
        assert!(move_err.to_string().contains("无可用可写账号执行移动操作"));

        let upload_err = hub
            .upload_metadata_file_pooled(
                std::slice::from_ref(&ro),
                "p1",
                PoolScheduleStrategy::RoundRobin,
                60,
                "d1",
                "p0",
                None,
                "a.nfo",
                b"hi",
            )
            .await
            .expect_err("read-only account must be skipped for upload_metadata_file_pooled");
        assert!(upload_err
            .to_string()
            .contains("无可用可写账号执行元数据上传"));
    }

    #[tokio::test]
    async fn test_http_retry_429_and_5xx_exhaustion_and_unified_patch_hard_error() {
        use axum::http::StatusCode as AxumStatus;
        use axum::routing::{get, patch};

        let rl_hits = Arc::new(AtomicUsize::new(0));
        let rl_srv = rl_hits.clone();
        let err5xx_hits = Arc::new(AtomicUsize::new(0));
        let err5xx_srv = err5xx_hits.clone();
        let del_5xx_hits = Arc::new(AtomicUsize::new(0));
        let del_5xx_srv = del_5xx_hits.clone();

        let router = axum::Router::new()
            .route(
                "/always-429",
                get(move || {
                    let c = rl_srv.clone();
                    async move {
                        c.fetch_add(1, Ordering::SeqCst);
                        (
                            AxumStatus::TOO_MANY_REQUESTS,
                            r#"{"error":{"message":"rateLimitExceeded"}}"#,
                        )
                    }
                }),
            )
            .route(
                "/always-503",
                get(move || {
                    let c = err5xx_srv.clone();
                    async move {
                        c.fetch_add(1, Ordering::SeqCst);
                        (AxumStatus::SERVICE_UNAVAILABLE, "unavailable")
                    }
                })
                .delete(move || {
                    let c = del_5xx_srv.clone();
                    async move {
                        c.fetch_add(1, Ordering::SeqCst);
                        (AxumStatus::BAD_GATEWAY, "bad gateway")
                    }
                }),
            )
            .route(
                "/patch-hard-err",
                patch(|| async { (AxumStatus::FORBIDDEN, "insufficientFilePermissions") }),
            );

        let base_url = spawn_axum_mock_server(router).await;
        let hub = GoogleDriveHub::new("", 500.0).unwrap();
        hub.set_test_retry_backoff_ms(1);
        let mut acc = make_acc("exh-1", false);
        acc.qps_limit = Some(500.0);
        hub.state.lock().tokens.insert(
            acc.id.clone(),
            CachedToken {
                access_token: "tok".into(),
                obtained_at: Instant::now(),
            },
        );

        // 1. GET 429 exhaustion after 7 attempts
        let err_429 = hub
            .get_json_with_retry(&acc, &format!("{}/always-429", base_url), &[])
            .await
            .expect_err("persistent 429 must exhaust retries");
        assert!(err_429.to_string().contains("max retries exceeded"));
        assert_eq!(rl_hits.load(Ordering::SeqCst), 7);

        // 2. GET 503 exhaustion after 7 attempts
        let err_503 = hub
            .get_json_with_retry(&acc, &format!("{}/always-503", base_url), &[])
            .await
            .expect_err("persistent 503 must exhaust retries");
        assert!(err_503.to_string().contains("max retries exceeded"));
        assert_eq!(err5xx_hits.load(Ordering::SeqCst), 7);

        // 3. DELETE 502 exhaustion after 6 attempts (generic retry cap preserved)
        let err_del = hub
            .delete_generic_with_retry(&acc, &format!("{}/always-503", base_url), &[])
            .await
            .expect_err("persistent DELETE 502 must exhaust retries");
        assert!(err_del
            .to_string()
            .contains("Google API DELETE max retries exceeded"));
        assert_eq!(del_5xx_hits.load(Ordering::SeqCst), 6);

        // 4. patch_json_with_retry now uses unified format_google_api_hard_error
        let err_patch = hub
            .patch_json_with_retry(
                &acc,
                &format!("{}/patch-hard-err", base_url),
                &[],
                &json!({"name": "x"}),
            )
            .await
            .expect_err("403 non-rate-limit PATCH should fail loudly");
        assert!(
            err_patch
                .to_string()
                .starts_with("Google Drive API 返回错误 (HTTP 403)"),
            "unexpected patch hard error format: {}",
            err_patch
        );
    }

    #[tokio::test]
    async fn test_execute_pooled_failover_cooldown_fatal_and_download_quota_confirmation() {
        use super::pool::PooledCallOptions;

        let hub = GoogleDriveHub::new("", 20.0).unwrap();
        let a1 = make_acc("p-a1", false);
        let a2 = make_acc("p-a2", false);
        let a3 = make_acc("p-a3", false);
        let candidates = vec![a1.clone(), a2.clone(), a3.clone()];

        // 1. RateLimited on a1 puts a1 on cooldown and fails over to a2
        let tried_ids = Arc::new(Mutex::new(Vec::<String>::new()));
        let tried_clone = tried_ids.clone();
        let res = hub
            .execute_pooled(
                &candidates,
                PooledCallOptions {
                    pool_key: "test-rl",
                    strategy: PoolScheduleStrategy::Failover,
                    cooldown_base_secs: 30,
                    drive_id: "drv1",
                    max_attempt_cap: 5,
                    require_writable: false,
                    record_drive_denied: true,
                    empty_pool_msg: "empty",
                    download_quota_file_id: None,
                },
                move |acc| {
                    let tried = tried_clone.clone();
                    async move {
                        tried.lock().push(acc.id.clone());
                        if acc.id == "p-a1" {
                            Err(anyhow!(
                                "Google Drive API hard error HTTP 429: rateLimitExceeded"
                            ))
                        } else {
                            Ok(acc.id)
                        }
                    }
                },
            )
            .await
            .unwrap();
        assert_eq!(res, "p-a2");
        assert_eq!(
            *tried_ids.lock(),
            vec!["p-a1".to_string(), "p-a2".to_string()]
        );
        let snaps = hub.get_account_health_snapshots(&candidates);
        let snap_a1 = snaps.iter().find(|s| s.account_id == "p-a1").unwrap();
        assert_eq!(
            snap_a1.status, "cooling",
            "a1 must be cooling down after RateLimited"
        );
        assert!(snap_a1.cooldown_remaining_secs > 0);

        // 2. Fatal fast-fails on first account without trying second account
        hub.reset_accounts_health(&["p-a1".into(), "p-a2".into(), "p-a3".into()]);
        let fatal_tried = Arc::new(Mutex::new(Vec::<String>::new()));
        let fatal_clone = fatal_tried.clone();
        let fatal_err = hub
            .execute_pooled::<String, _, _>(
                &candidates,
                PooledCallOptions {
                    pool_key: "test-fatal",
                    strategy: PoolScheduleStrategy::Failover,
                    cooldown_base_secs: 30,
                    drive_id: "drv1",
                    max_attempt_cap: 5,
                    require_writable: false,
                    record_drive_denied: true,
                    empty_pool_msg: "empty",
                    download_quota_file_id: None,
                },
                move |acc| {
                    let tried = fatal_clone.clone();
                    async move {
                        tried.lock().push(acc.id.clone());
                        Err(anyhow!("unexpected fatal parse error"))
                    }
                },
            )
            .await
            .expect_err("Fatal error should fast-fail");
        assert!(fatal_err
            .to_string()
            .contains("unexpected fatal parse error"));
        assert_eq!(
            fatal_tried.lock().len(),
            1,
            "Fatal must not fail over to other accounts"
        );

        // 3. DownloadQuota stops after 2 accounts confirm (does NOT try 3rd account)
        hub.reset_accounts_health(&["p-a1".into(), "p-a2".into(), "p-a3".into()]);
        let dq_tried = Arc::new(Mutex::new(Vec::<String>::new()));
        let dq_clone = dq_tried.clone();
        let dq_err = hub
            .execute_pooled::<Vec<u8>, _, _>(
                &candidates,
                PooledCallOptions {
                    pool_key: "test-dq",
                    strategy: PoolScheduleStrategy::Failover,
                    cooldown_base_secs: 30,
                    drive_id: "drv1",
                    max_attempt_cap: 5,
                    require_writable: false,
                    record_drive_denied: true,
                    empty_pool_msg: "empty",
                    download_quota_file_id: Some("file-999"),
                },
                move |acc| {
                    let tried = dq_clone.clone();
                    async move {
                        tried.lock().push(acc.id.clone());
                        Err(anyhow!("HTTP 403 downloadQuotaExceeded"))
                    }
                },
            )
            .await
            .expect_err("DownloadQuota confirmed by 2 accounts must bail");
        assert!(dq_err.to_string().contains("file-999"));
        assert!(dq_err.to_string().contains("已由 2 个账号确认"));
        assert_eq!(
            dq_tried.lock().len(),
            2,
            "DownloadQuota threshold must stop after 2 accounts without trying 3rd"
        );
    }

    #[test]
    fn test_injectable_base_urls_default_and_override() {
        let default_hub = GoogleDriveHub::new("", 10.0).unwrap();
        assert_eq!(
            default_hub.api_url("/drive/v3/changes"),
            "https://www.googleapis.com/drive/v3/changes"
        );
        assert_eq!(
            default_hub.oauth_url("/token"),
            "https://oauth2.googleapis.com/token"
        );

        let custom_hub = GoogleDriveHub::new_with_base_urls(
            "",
            10.0,
            "http://127.0.0.1:9999/",
            "http://127.0.0.1:8888/",
        )
        .unwrap();
        assert_eq!(
            custom_hub.api_url("/drive/v3/files"),
            "http://127.0.0.1:9999/drive/v3/files"
        );
        assert_eq!(
            custom_hub.oauth_url("/token"),
            "http://127.0.0.1:8888/token"
        );

        // Empty overrides fall back to production defaults.
        let fallback_hub = GoogleDriveHub::new_with_base_urls("", 10.0, "  ", "").unwrap();
        assert_eq!(
            fallback_hub.api_url("/drive/v3/changes"),
            "https://www.googleapis.com/drive/v3/changes"
        );
        assert_eq!(
            fallback_hub.oauth_url("/token"),
            "https://oauth2.googleapis.com/token"
        );
    }

    #[tokio::test]
    async fn test_oauth_refresh_without_test_token_uri_override_does_not_deadlock() {
        use axum::routing::post;
        use axum::Router;

        let token_app = Router::new().route(
            "/token",
            post(|| async {
                axum::Json(serde_json::json!({
                    "access_token": "oauth-base-token",
                    "expires_in": 3600
                }))
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let _ = axum::serve(listener, token_app).await;
        });

        // Do NOT call set_test_token_uri_override so test_token_uri_override remains None
        // and the fallback path calls self.oauth_url("/token") after releasing self.state.lock().
        let hub =
            GoogleDriveHub::new_with_base_urls("", 10.0, "", &format!("http://{}", addr)).unwrap();
        let mut acc = make_acc("oauth-no-override", true);
        acc.client_id = "test-client-id".to_string();
        acc.client_secret = "test-client-secret".to_string();
        acc.refresh_token = "test-refresh-token".to_string();

        let token = tokio::time::timeout(Duration::from_secs(5), hub.get_access_token(&acc, true))
            .await
            .expect(
                "OAuth token refresh must not self-deadlock when test_token_uri_override is None",
            )
            .expect("OAuth token refresh against injected oauth_base_url should succeed");
        assert_eq!(token, "oauth-base-token");
    }

    #[tokio::test]
    async fn test_streaming_download_to_path_and_part_cleanup_on_failure_and_cancel() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let payload: Vec<u8> = (0..(256 * 1024)).map(|i| (i % 251) as u8).collect();
        let payload_srv = Arc::new(payload.clone());
        let slow_started = Arc::new(tokio::sync::Notify::new());
        let slow_started_srv = slow_started.clone();

        tokio::spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
                let p = payload_srv.clone();
                let notify = slow_started_srv.clone();
                tokio::spawn(async move {
                    let mut req_buf = [0u8; 4096];
                    let n = stream.read(&mut req_buf).await.unwrap_or(0);
                    let req_head = String::from_utf8_lossy(&req_buf[..n]);
                    if req_head.starts_with("GET /ok") {
                        let hdr = format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            p.len()
                        );
                        let _ = stream.write_all(hdr.as_bytes()).await;
                        for chunk in p.chunks(32 * 1024) {
                            let _ = stream.write_all(chunk).await;
                        }
                        let _ = stream.shutdown().await;
                    } else if req_head.starts_with("GET /truncated") {
                        let hdr = "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Length: 65536\r\nConnection: close\r\n\r\n";
                        let _ = stream.write_all(hdr.as_bytes()).await;
                        let _ = stream.write_all(&vec![0xABu8; 1024]).await;
                        let _ = stream.shutdown().await;
                    } else if req_head.starts_with("GET /http_error") {
                        let body = r#"{"error":"boom"}"#;
                        let hdr = format!(
                            "HTTP/1.1 500 Internal Server Error\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                            body.len(),
                            body
                        );
                        let _ = stream.write_all(hdr.as_bytes()).await;
                        let _ = stream.shutdown().await;
                    } else if req_head.starts_with("GET /slow_cancel") {
                        let hdr = "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Length: 1048576\r\nConnection: close\r\n\r\n";
                        let _ = stream.write_all(hdr.as_bytes()).await;
                        let _ = stream.write_all(&vec![0x42u8; 4096]).await;
                        let _ = stream.flush().await;
                        notify.notify_one();
                        tokio::time::sleep(Duration::from_secs(30)).await;
                    }
                });
            }
        });

        let hub = GoogleDriveHub::new("", 50.0).unwrap();
        hub.set_test_retry_backoff_ms(5);
        let acc = make_acc("dl-acc", true);
        hub.state.lock().tokens.insert(
            acc.id.clone(),
            CachedToken {
                access_token: "test-tok".into(),
                obtained_at: Instant::now(),
            },
        );

        let tmp = tempfile::tempdir().unwrap();

        // 1. Successful multi-chunk streaming download with atomic rename and zero leftover .part files
        let ok_target = tmp.path().join("nested").join("movie.bin");
        let written = hub
            .download_file_to_path_from_url(
                &acc,
                &format!("http://{}/ok", addr),
                "f-ok",
                &ok_target,
            )
            .await
            .unwrap();
        assert_eq!(written as usize, payload.len());
        assert_eq!(std::fs::read(&ok_target).unwrap(), payload);
        let nested_entries: Vec<String> = std::fs::read_dir(ok_target.parent().unwrap())
            .unwrap()
            .filter_map(|e| e.ok())
            .map(|e| e.file_name().to_string_lossy().to_string())
            .collect();
        assert_eq!(nested_entries, vec!["movie.bin"]);

        // 2. Truncated stream fails, cleans up .part file, and preserves pre-existing target file
        let trunc_dir = tmp.path().join("trunc");
        std::fs::create_dir_all(&trunc_dir).unwrap();
        let trunc_target = trunc_dir.join("broken.bin");
        let sentinel = b"pre-existing-good-content-must-survive";
        std::fs::write(&trunc_target, sentinel).unwrap();
        let err = hub
            .download_file_to_path_from_url(
                &acc,
                &format!("http://{}/truncated", addr),
                "f-trunc",
                &trunc_target,
            )
            .await
            .expect_err("truncated stream must fail");
        assert!(
            GoogleDriveHub::classify_error(&format!("{:#}", err)) == PoolErrorKind::Transient,
            "mid-stream truncation must classify as Transient, got: {:#}",
            err
        );
        assert_eq!(
            std::fs::read(&trunc_target).unwrap(),
            sentinel,
            "pre-existing target must remain untouched when overwrite download fails mid-stream"
        );
        let trunc_leftovers: Vec<String> = std::fs::read_dir(&trunc_dir)
            .unwrap()
            .filter_map(|e| e.ok())
            .map(|e| e.file_name().to_string_lossy().to_string())
            .collect();
        assert_eq!(
            trunc_leftovers,
            vec!["broken.bin"],
            "failed download must leave no .part files: {:?}",
            trunc_leftovers
        );

        // 3. HTTP error fails before creating target or .part
        let err_target = tmp.path().join("err_case").join("fail.bin");
        let http_err = hub
            .download_file_to_path_from_url(
                &acc,
                &format!("http://{}/http_error", addr),
                "f-500",
                &err_target,
            )
            .await
            .expect_err("HTTP 500 must fail");
        assert!(http_err.to_string().contains("500"));
        assert!(!err_target.exists());

        // 4. Task cancellation waits deterministically for .part creation, then verifies offloaded Drop guard cleanup
        let cancel_dir = tmp.path().join("cancel");
        let cancel_target = cancel_dir.join("aborted.bin");
        let hub_c = hub.clone();
        let acc_c = acc.clone();
        let url_c = format!("http://{}/slow_cancel", addr);
        let cancel_target_c = cancel_target.clone();
        let handle = tokio::spawn(async move {
            let _ = hub_c
                .download_file_to_path_from_url(&acc_c, &url_c, "f-cancel", &cancel_target_c)
                .await;
        });
        slow_started.notified().await;
        let part_created = tokio::time::timeout(Duration::from_secs(2), async {
            loop {
                if let Ok(rd) = std::fs::read_dir(&cancel_dir) {
                    if rd
                        .filter_map(|e| e.ok())
                        .any(|e| e.file_name().to_string_lossy().ends_with(".part"))
                    {
                        return true;
                    }
                }
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await
        .unwrap_or(false);
        assert!(
            part_created,
            "expected .part file to be created before abort"
        );

        handle.abort();
        let _ = handle.await;
        assert!(!cancel_target.exists());
        let cleaned = tokio::time::timeout(Duration::from_secs(2), async {
            loop {
                let empty = std::fs::read_dir(&cancel_dir)
                    .map(|rd| rd.filter_map(|e| e.ok()).next().is_none())
                    .unwrap_or(true);
                if empty {
                    return true;
                }
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await
        .unwrap_or(false);
        assert!(cleaned, "cancelled download must clean up .part file");
    }

    #[tokio::test]
    async fn test_classify_error_401_and_midstream_transient_errors() {
        assert_eq!(
            GoogleDriveHub::classify_error("Download file f1 failed (401 Unauthorized): invalid"),
            PoolErrorKind::AuthDead
        );
        assert_eq!(
            GoogleDriveHub::classify_error(
                "Resumable upload initiation failed (401 Unauthorized): expired"
            ),
            PoolErrorKind::AuthDead
        );
        assert_eq!(
            GoogleDriveHub::classify_error("Google Drive API hard error HTTP 401: revoked"),
            PoolErrorKind::AuthDead
        );
        assert_eq!(
            GoogleDriveHub::classify_error(
                "Streaming download interrupted for file f1: error reading a body from connection"
            ),
            PoolErrorKind::Transient
        );
        assert_eq!(
            GoogleDriveHub::classify_error(
                "Streaming download incomplete for file f1: received 1024 of 65536 bytes (unexpected eof)"
            ),
            PoolErrorKind::Transient
        );
        assert_eq!(
            GoogleDriveHub::classify_error(
                "Download file f1 network error: error sending request for url (https://www.googleapis.com/drive/v3/files/f1)"
            ),
            PoolErrorKind::Transient
        );
        assert_eq!(
            GoogleDriveHub::classify_error(
                "error sending request for url (https://www.googleapis.com/upload/drive/v3/files)"
            ),
            PoolErrorKind::Transient
        );
    }

    #[tokio::test]
    async fn test_transport_network_error_preserves_source_and_final_attempt_401_is_auth_dead() {
        // 1. Transport error against a closed loopback port preserves reqwest::Error source chain
        //    and classifies as Transient rather than Fatal.
        let closed_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let closed_addr = closed_listener.local_addr().unwrap();
        drop(closed_listener);

        let hub = GoogleDriveHub::new("", 50.0).unwrap();
        hub.set_test_retry_backoff_ms(1);
        let acc = make_acc("acc-net-err", true);
        hub.seed_test_access_token(&acc.id, "tok");

        let net_err = hub
            .download_file_stream_from_url(&acc, &format!("http://{}/file", closed_addr), "f-net")
            .await
            .expect_err("closed port must fail with transport error");
        assert!(
            net_err.source().is_some(),
            "transport error must preserve underlying reqwest::Error source"
        );
        assert!(
            net_err.chain().any(|cause| cause.is::<reqwest::Error>()),
            "error chain must retain reqwest::Error"
        );
        let formatted = format!("{:#}", net_err);
        assert_eq!(
            GoogleDriveHub::classify_error(&formatted),
            PoolErrorKind::Transient,
            "transport error must classify as Transient, got: {}",
            formatted
        );

        // 2. Final-attempt 401 (after 3 transient 503s) must return 401 -> AuthDead
        //    instead of continuing past the loop to "max retries exceeded" -> Fatal.
        let attempt_counter = Arc::new(AtomicUsize::new(0));
        let attempt_counter_srv = attempt_counter.clone();
        let base_url = spawn_mock_http_server(move |_| {
            let n = attempt_counter_srv.fetch_add(1, Ordering::SeqCst);
            if n < 3 {
                (503, "service unavailable".to_string(), 0)
            } else {
                (401, r#"{"error":"unauthorized"}"#.to_string(), 0)
            }
        })
        .await;

        let auth_err = hub
            .download_file_stream_from_url(&acc, &format!("{}/files/f-401", base_url), "f-401")
            .await
            .expect_err("final-attempt 401 must fail");
        let auth_msg = format!("{:#}", auth_err);
        assert!(
            !auth_msg.contains("max retries exceeded"),
            "final-attempt 401 must not fall through to max retries exceeded: {}",
            auth_msg
        );
        assert_eq!(
            GoogleDriveHub::classify_error(&auth_msg),
            PoolErrorKind::AuthDead,
            "final-attempt 401 must classify as AuthDead, got: {}",
            auth_msg
        );
    }

    #[tokio::test]
    async fn test_streaming_download_401_refresh_and_range_resume() {
        use axum::routing::post;
        use axum::Router;
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        // Local SA token server that issues "fresh-tok" on force refresh
        let token_hits = Arc::new(AtomicUsize::new(0));
        let token_hits_srv = token_hits.clone();
        let token_app = Router::new().route(
            "/token",
            post(move || {
                let hits = token_hits_srv.clone();
                async move {
                    hits.fetch_add(1, Ordering::SeqCst);
                    axum::Json(
                        serde_json::json!({ "access_token": "fresh-tok", "expires_in": 3600 }),
                    )
                }
            }),
        );
        let tok_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let tok_addr = tok_listener.local_addr().unwrap();
        tokio::spawn(async move {
            let _ = axum::serve(tok_listener, token_app).await;
        });

        // Build SA account with real ephemeral RSA key pointing at local token server
        let mut rng = rand::thread_rng();
        let pk = RsaPrivateKey::new(&mut rng, 2048).unwrap();
        let pem = pk
            .to_pkcs8_pem(rsa::pkcs8::LineEnding::LF)
            .unwrap()
            .to_string();
        let mut acc = make_acc("sa-dl-refresh", true);
        acc.auth_type = GoogleAuthType::ServiceAccount;
        acc.sa_private_key = pem;
        acc.sa_token_uri = String::new();

        let payload: Vec<u8> = (0..(64 * 1024)).map(|i| ((i * 13) % 251) as u8).collect();
        let split_at = 24 * 1024usize;
        let payload_srv = Arc::new(payload.clone());
        let range_seen = Arc::new(Mutex::new(Vec::<String>::new()));
        let range_seen_srv = range_seen.clone();

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
                let p = payload_srv.clone();
                let ranges = range_seen_srv.clone();
                tokio::spawn(async move {
                    let mut req_buf = [0u8; 4096];
                    let n = stream.read(&mut req_buf).await.unwrap_or(0);
                    let req_head = String::from_utf8_lossy(&req_buf[..n]);
                    if !req_head.contains("authorization: Bearer fresh-tok")
                        && !req_head.contains("Authorization: Bearer fresh-tok")
                    {
                        let body = r#"{"error":"unauthorized"}"#;
                        let hdr = format!(
                            "HTTP/1.1 401 Unauthorized\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                            body.len(),
                            body
                        );
                        let _ = stream.write_all(hdr.as_bytes()).await;
                        let _ = stream.shutdown().await;
                        return;
                    }
                    if let Some(range_line) = req_head
                        .lines()
                        .find(|l| l.to_ascii_lowercase().starts_with("range:"))
                    {
                        ranges.lock().push(range_line.trim().to_string());
                        let rest = &p[split_at..];
                        let hdr = format!(
                            "HTTP/1.1 206 Partial Content\r\nContent-Type: application/octet-stream\r\nContent-Range: bytes {}-{}/{}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            split_at,
                            p.len() - 1,
                            p.len(),
                            rest.len()
                        );
                        let _ = stream.write_all(hdr.as_bytes()).await;
                        let _ = stream.write_all(rest).await;
                        let _ = stream.shutdown().await;
                    } else {
                        // First authenticated attempt: send full Content-Length but drop after split_at bytes
                        let hdr = format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            p.len()
                        );
                        let _ = stream.write_all(hdr.as_bytes()).await;
                        let _ = stream.write_all(&p[..split_at]).await;
                        let _ = stream.shutdown().await;
                    }
                });
            }
        });

        let hub = GoogleDriveHub::new("", 50.0).unwrap();
        hub.set_test_retry_backoff_ms(5);
        hub.set_test_token_uri_override(format!("http://{}/token", tok_addr));
        hub.seed_test_access_token(&acc.id, "stale-tok");

        let tmp = tempfile::tempdir().unwrap();
        let target = tmp.path().join("resumed.bin");
        let written = hub
            .download_file_to_path_from_url(
                &acc,
                &format!("http://{}/file", addr),
                "f-resume",
                &target,
            )
            .await
            .unwrap();

        assert_eq!(written as usize, payload.len());
        assert_eq!(std::fs::read(&target).unwrap(), payload);
        assert_eq!(
            token_hits.load(Ordering::SeqCst),
            1,
            "401 must trigger exactly one force-refresh token exchange"
        );
        assert_eq!(
            range_seen.lock().len(),
            1,
            "mid-stream drop must resume with a Range request"
        );
        assert!(range_seen.lock()[0].contains(&format!("bytes={}-", split_at)));
    }

    #[tokio::test]
    async fn test_resumable_upload_401_refresh_offset_recovery_and_308_guards() {
        use axum::body::Bytes;
        use axum::extract::State as AxState;
        use axum::http::{HeaderMap, StatusCode};
        use axum::response::IntoResponse;
        use axum::routing::{post, put};
        use axum::Router;

        let token_hits = Arc::new(AtomicUsize::new(0));
        let token_hits_srv = token_hits.clone();
        let token_app = Router::new().route(
            "/token",
            post(move || {
                let hits = token_hits_srv.clone();
                async move {
                    hits.fetch_add(1, Ordering::SeqCst);
                    axum::Json(
                        serde_json::json!({ "access_token": "fresh-up-tok", "expires_in": 3600 }),
                    )
                }
            }),
        );
        let tok_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let tok_addr = tok_listener.local_addr().unwrap();
        tokio::spawn(async move {
            let _ = axum::serve(tok_listener, token_app).await;
        });

        let mut rng = rand::thread_rng();
        let pk = RsaPrivateKey::new(&mut rng, 2048).unwrap();
        let pem = pk
            .to_pkcs8_pem(rsa::pkcs8::LineEnding::LF)
            .unwrap()
            .to_string();
        let mut rw_acc = make_acc("sa-up-refresh", false);
        rw_acc.auth_type = GoogleAuthType::ServiceAccount;
        rw_acc.sa_private_key = pem;
        rw_acc.sa_token_uri = String::new();

        #[derive(Clone, Default)]
        struct RecoveryState {
            committed: Arc<Mutex<Vec<u8>>>,
            injected_503: Arc<AtomicBool>,
            status_queries: Arc<AtomicUsize>,
            stall_puts: Arc<AtomicUsize>,
        }

        async fn init_recovery(headers: HeaderMap) -> impl IntoResponse {
            let auth = headers
                .get(axum::http::header::AUTHORIZATION)
                .and_then(|v| v.to_str().ok())
                .unwrap_or("");
            if auth != "Bearer fresh-up-tok" {
                return (
                    StatusCode::UNAUTHORIZED,
                    HeaderMap::new(),
                    "expired token".to_string(),
                );
            }
            let mut hdrs = HeaderMap::new();
            hdrs.insert(
                axum::http::header::LOCATION,
                "/session/recover".parse().unwrap(),
            );
            (StatusCode::OK, hdrs, String::new())
        }

        async fn put_recovery(
            AxState(st): AxState<RecoveryState>,
            headers: HeaderMap,
            body: Bytes,
        ) -> impl IntoResponse {
            let cr = headers
                .get("content-range")
                .and_then(|v| v.to_str().ok())
                .unwrap_or("");
            if cr.starts_with("bytes */") {
                st.status_queries.fetch_add(1, Ordering::SeqCst);
                let len = st.committed.lock().len();
                let mut hdrs = HeaderMap::new();
                if len > 0 {
                    hdrs.insert(
                        axum::http::header::RANGE,
                        format!("bytes=0-{}", len - 1).parse().unwrap(),
                    );
                }
                return (StatusCode::PERMANENT_REDIRECT, hdrs, String::new());
            }

            let rest = cr.strip_prefix("bytes ").unwrap();
            let (range_part, total_part) = rest.split_once('/').unwrap();
            let (start_s, end_s) = range_part.split_once('-').unwrap();
            let start: usize = start_s.parse().unwrap();
            let end: usize = end_s.parse().unwrap();
            let total: usize = total_part.parse().unwrap();

            // Inject a transient 503 on the second chunk AFTER partially committing half of it
            if start > 0 && !st.injected_503.swap(true, Ordering::SeqCst) {
                let half = body.len() / 2;
                let mut buf = st.committed.lock();
                if buf.len() == start {
                    buf.extend_from_slice(&body[..half]);
                }
                return (
                    StatusCode::SERVICE_UNAVAILABLE,
                    HeaderMap::new(),
                    "transient 503".to_string(),
                );
            }

            {
                let mut buf = st.committed.lock();
                assert_eq!(
                    buf.len(),
                    start,
                    "client must resume from exact committed offset"
                );
                buf.extend_from_slice(&body);
            }

            if end + 1 < total {
                let mut hdrs = HeaderMap::new();
                hdrs.insert(
                    axum::http::header::RANGE,
                    format!("bytes=0-{}", end).parse().unwrap(),
                );
                (StatusCode::PERMANENT_REDIRECT, hdrs, String::new())
            } else {
                let json_body = serde_json::json!({
                    "id": "up-recovered",
                    "name": "recover.bin",
                    "parents": ["p1"],
                    "mimeType": "application/octet-stream",
                    "size": total.to_string(),
                    "md5Checksum": "ok"
                })
                .to_string();
                (StatusCode::OK, HeaderMap::new(), json_body)
            }
        }

        async fn init_stall() -> impl IntoResponse {
            (
                StatusCode::OK,
                [(axum::http::header::LOCATION, "/session/stall")],
                "",
            )
        }

        async fn put_stall_no_range(AxState(st): AxState<RecoveryState>) -> impl IntoResponse {
            st.stall_puts.fetch_add(1, Ordering::SeqCst);
            // 308 without Range header => 0 bytes committed => must not skip ahead or infinite loop
            (
                StatusCode::PERMANENT_REDIRECT,
                HeaderMap::new(),
                String::new(),
            )
        }

        let state = RecoveryState::default();
        let app = Router::new()
            .route("/init_recover", post(init_recovery))
            .route("/session/recover", put(put_recovery))
            .route("/init_stall", post(init_stall))
            .route("/session/stall", put(put_stall_no_range))
            .with_state(state.clone());

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let hub = GoogleDriveHub::new("", 50.0).unwrap();
        hub.set_test_retry_backoff_ms(5);
        hub.set_test_token_uri_override(format!("http://{}/token", tok_addr));
        hub.seed_test_access_token(&rw_acc.id, "stale-up-tok");

        let tmp = tempfile::tempdir().unwrap();
        let src_path = tmp.path().join("recover.bin");
        let data: Vec<u8> = (0..(80 * 1024)).map(|i| ((i * 11) % 251) as u8).collect();
        std::fs::write(&src_path, &data).unwrap();

        // 1. Initiation 401 refresh + chunk 503 offset recovery via `Content-Range: bytes */total`
        let node = hub
            .upload_file_resumable_to_url(
                &rw_acc,
                &format!("http://{}/init_recover", addr),
                "drv1",
                "p1",
                None,
                "recover.bin",
                &src_path,
                32 * 1024,
            )
            .await
            .unwrap();
        assert_eq!(node.id, "up-recovered");
        assert_eq!(*state.committed.lock(), data);
        assert_eq!(
            token_hits.load(Ordering::SeqCst),
            1,
            "initiation 401 must trigger force-refresh"
        );
        assert_eq!(
            state.status_queries.load(Ordering::SeqCst),
            1,
            "503 must trigger PUT bytes */total status query"
        );

        // 2. 308 without Range header must treat committed offset as 0 and bail on stall limit
        let stall_err = hub
            .upload_file_resumable_to_url(
                &rw_acc,
                &format!("http://{}/init_stall", addr),
                "drv1",
                "p1",
                None,
                "recover.bin",
                &src_path,
                32 * 1024,
            )
            .await
            .expect_err("308 without Range header must not advance or loop forever");
        assert!(
            stall_err.to_string().contains("stalled"),
            "expected stall error, got: {}",
            stall_err
        );
        assert_eq!(
            state.stall_puts.load(Ordering::SeqCst),
            4,
            "should abort cleanly after RESUMABLE_MAX_STALL_RETRIES + 1 attempts"
        );
    }

    #[tokio::test]
    async fn test_resumable_chunked_upload_multi_chunk_empty_and_readonly_guard() {
        use axum::body::Bytes;
        use axum::extract::State as AxState;
        use axum::http::{HeaderMap, StatusCode};
        use axum::response::IntoResponse;
        use axum::routing::{patch, post, put};
        use axum::Router;

        #[derive(Clone, Default)]
        struct UploadMockState {
            received: Arc<Mutex<Vec<u8>>>,
            ranges: Arc<Mutex<Vec<String>>>,
            init_methods: Arc<Mutex<Vec<String>>>,
        }

        async fn init_post(
            AxState(st): AxState<UploadMockState>,
            headers: HeaderMap,
        ) -> impl IntoResponse {
            st.init_methods.lock().push("POST".into());
            assert!(headers.contains_key("x-upload-content-type"));
            assert!(headers.contains_key("x-upload-content-length"));
            (
                StatusCode::OK,
                [(axum::http::header::LOCATION, "/upload/session-1")],
                "",
            )
        }

        async fn init_patch(
            AxState(st): AxState<UploadMockState>,
            headers: HeaderMap,
        ) -> impl IntoResponse {
            st.init_methods.lock().push("PATCH".into());
            assert!(headers.contains_key("x-upload-content-length"));
            (
                StatusCode::OK,
                [(axum::http::header::LOCATION, "/upload/session-patch")],
                "",
            )
        }

        async fn put_chunk(
            AxState(st): AxState<UploadMockState>,
            headers: HeaderMap,
            body: Bytes,
        ) -> impl IntoResponse {
            let cr = headers
                .get("content-range")
                .and_then(|v| v.to_str().ok())
                .unwrap_or("")
                .to_string();
            st.ranges.lock().push(cr.clone());
            if cr == "bytes */0" {
                let json_body = serde_json::json!({
                    "id": "up-empty",
                    "name": "empty.txt",
                    "parents": ["parent-1"],
                    "mimeType": "text/plain",
                    "size": "0",
                    "md5Checksum": "d41d8cd98f00b204e9800998ecf8427e"
                })
                .to_string();
                return (StatusCode::OK, HeaderMap::new(), json_body);
            }
            st.received.lock().extend_from_slice(&body);
            // Parse "bytes start-end/total"
            let rest = cr.strip_prefix("bytes ").unwrap();
            let (range_part, total_part) = rest.split_once('/').unwrap();
            let (_start_s, end_s) = range_part.split_once('-').unwrap();
            let end: u64 = end_s.parse().unwrap();
            let total: u64 = total_part.parse().unwrap();
            if end + 1 < total {
                let mut hdrs = HeaderMap::new();
                hdrs.insert(
                    axum::http::header::RANGE,
                    format!("bytes=0-{}", end).parse().unwrap(),
                );
                (StatusCode::PERMANENT_REDIRECT, hdrs, String::new())
            } else {
                let json_body = serde_json::json!({
                    "id": "up-multi",
                    "name": "large.bin",
                    "parents": ["parent-1"],
                    "mimeType": "application/octet-stream",
                    "size": total.to_string(),
                    "md5Checksum": "abc123"
                })
                .to_string();
                (StatusCode::OK, HeaderMap::new(), json_body)
            }
        }

        let state = UploadMockState::default();
        let app = Router::new()
            .route("/init", post(init_post))
            .route("/init_patch", patch(init_patch))
            .route("/upload/session-1", put(put_chunk))
            .route("/upload/session-patch", put(put_chunk))
            .with_state(state.clone());

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let hub = GoogleDriveHub::new("", 50.0).unwrap();
        let rw_acc = make_acc("up-rw", false);
        let ro_acc = make_acc("up-ro", true);
        hub.state.lock().tokens.insert(
            rw_acc.id.clone(),
            CachedToken {
                access_token: "test-tok".into(),
                obtained_at: Instant::now(),
            },
        );

        let tmp = tempfile::tempdir().unwrap();
        let src_path = tmp.path().join("large.bin");
        // 100 KiB payload uploaded in 32 KiB chunks -> 4 chunks (32K, 32K, 32K, 4K)
        let data: Vec<u8> = (0..(100 * 1024)).map(|i| ((i * 7) % 256) as u8).collect();
        std::fs::write(&src_path, &data).unwrap();

        // 1. Read-only account is rejected before any network call
        let ro_err = hub
            .upload_file_resumable_to_url(
                &ro_acc,
                &format!("http://{}/init", addr),
                "drv1",
                "parent-1",
                None,
                "large.bin",
                &src_path,
                32 * 1024,
            )
            .await
            .expect_err("read_only_lock account must be rejected");
        assert!(ro_err.to_string().contains("Read-Only Lock"));
        assert!(state.init_methods.lock().is_empty());

        // 2. Multi-chunk POST resumable upload reassembles exact bytes
        let node = hub
            .upload_file_resumable_to_url(
                &rw_acc,
                &format!("http://{}/init", addr),
                "drv1",
                "parent-1",
                None,
                "large.bin",
                &src_path,
                32 * 1024,
            )
            .await
            .unwrap();
        assert_eq!(node.id, "up-multi");
        assert_eq!(node.size, data.len() as i64);
        assert_eq!(*state.received.lock(), data);
        assert_eq!(
            *state.ranges.lock(),
            vec![
                "bytes 0-32767/102400",
                "bytes 32768-65535/102400",
                "bytes 65536-98303/102400",
                "bytes 98304-102399/102400",
            ]
        );
        assert_eq!(*state.init_methods.lock(), vec!["POST"]);

        // 3. Overwrite existing file uses PATCH
        state.received.lock().clear();
        state.ranges.lock().clear();
        let updated = hub
            .upload_file_resumable_to_url(
                &rw_acc,
                &format!("http://{}/init_patch", addr),
                "drv1",
                "parent-1",
                Some("existing-id"),
                "large.bin",
                &src_path,
                64 * 1024,
            )
            .await
            .unwrap();
        assert_eq!(updated.id, "up-multi");
        assert_eq!(*state.received.lock(), data);
        assert_eq!(state.ranges.lock().len(), 2);
        assert_eq!(
            state.init_methods.lock().last().map(String::as_str),
            Some("PATCH")
        );

        // 4. 0-byte empty file uses Content-Range: bytes */0
        let empty_path = tmp.path().join("empty.txt");
        std::fs::write(&empty_path, b"").unwrap();
        state.ranges.lock().clear();
        let empty_node = hub
            .upload_file_resumable_to_url(
                &rw_acc,
                &format!("http://{}/init", addr),
                "drv1",
                "parent-1",
                None,
                "empty.txt",
                &empty_path,
                32 * 1024,
            )
            .await
            .unwrap();
        assert_eq!(empty_node.id, "up-empty");
        assert_eq!(*state.ranges.lock(), vec!["bytes */0"]);

        // 5. Dedicated transfer client survives reconfigure
        let _tc1 = hub.get_transfer_client();
        hub.reconfigure("http://127.0.0.1:8888", 10.0, false, &[])
            .unwrap();
        let _tc2 = hub.get_transfer_client();
        hub.reconfigure("", 10.0, false, &[]).unwrap();
    }

    #[tokio::test]
    async fn test_get_access_token_rejects_disallowed_token_uri_and_redacts_upstream_error_body() {
        // 1. Direct validator checks
        assert_eq!(
            crate::models::validate_google_token_uri("").unwrap(),
            "https://oauth2.googleapis.com/token"
        );
        assert_eq!(
            crate::models::validate_google_token_uri("https://oauth2.googleapis.com/token")
                .unwrap(),
            "https://oauth2.googleapis.com/token"
        );
        assert_eq!(
            crate::models::validate_google_token_uri("https://accounts.google.com/o/oauth2/token")
                .unwrap(),
            "https://accounts.google.com/o/oauth2/token"
        );
        for bad in [
            "http://oauth2.googleapis.com/token",
            "https://oauth2.googleapis.com/token?extra=1",
            "https://oauth2.googleapis.com.evil.example/token",
            "http://127.0.0.1:8080/token",
            "https://127.0.0.1/token",
            "http://10.0.0.1/token",
            "http://192.168.1.10/token",
            "http://169.254.169.254/latest/meta-data/",
            "http://metadata.google.internal/computeMetadata/v1/",
        ] {
            assert!(
                crate::models::validate_google_token_uri(bad).is_err(),
                "expected token_uri to be rejected: {}",
                bad
            );
        }

        // 2. Runtime re-validation in get_access_token blocks persisted malicious sa_token_uri
        // without touching the mock server.
        let hits = Arc::new(AtomicUsize::new(0));
        let hits_srv = hits.clone();
        let base_url = spawn_mock_http_server(move |_| {
            hits_srv.fetch_add(1, Ordering::SeqCst);
            (
                400,
                r#"{"error":"invalid_grant","secret":"INTERNAL_METADATA_SECRET_LEAK_MARKER"}"#
                    .to_string(),
                0,
            )
        })
        .await;

        let hub = GoogleDriveHub::new("", 20.0).unwrap();
        for disallowed_uri in [
            format!("{}/token", base_url),
            "http://10.0.0.5:8080/token".to_string(),
            "http://169.254.169.254/latest/meta-data/".to_string(),
            "http://metadata.google.internal/computeMetadata/v1/".to_string(),
        ] {
            let acc = make_sa_account_with_token_uri("sa-disallowed", true, disallowed_uri.clone());
            let err = hub
                .get_access_token(&acc, true)
                .await
                .expect_err("disallowed sa_token_uri must be rejected at runtime");
            assert!(
                err.to_string()
                    .contains("Disallowed Service Account token_uri"),
                "unexpected error for {}: {}",
                disallowed_uri,
                err
            );
        }
        assert_eq!(
            hits.load(Ordering::SeqCst),
            0,
            "disallowed sa_token_uri must never reach outbound HTTP server"
        );

        // 3. Upstream non-success response bodies must NOT be echoed in returned errors,
        // while still preserving HTTP status and AuthDead classification.
        hub.set_test_token_uri_override(format!("{}/token", base_url));
        let valid_acc = make_sa_account_with_token_uri("sa-redact", true, String::new());
        let err = hub
            .get_access_token(&valid_acc, true)
            .await
            .expect_err("400 response must fail");
        let err_msg = err.to_string();
        assert!(
            err_msg.contains("400"),
            "error should retain HTTP status code, got: {}",
            err_msg
        );
        assert!(
            !err_msg.contains("INTERNAL_METADATA_SECRET_LEAK_MARKER"),
            "raw upstream body must not be echoed in token error: {}",
            err_msg
        );
        assert!(
            !err_msg.contains("invalid_grant"),
            "raw upstream JSON must not be echoed in token error: {}",
            err_msg
        );
        assert_eq!(
            GoogleDriveHub::classify_error(&err_msg),
            PoolErrorKind::AuthDead,
            "400 token refresh failure must still classify as AuthDead"
        );
        assert_eq!(hits.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn test_gdrive_hub_enforces_outbound_policy_on_proxy_and_reconfigure() {
        // Cloud metadata proxy is blocked unconditionally even in default mode
        assert!(
            GoogleDriveHub::new_with_policy("http://169.254.169.254:80", 4.0, false, &[],).is_err()
        );
        assert!(GoogleDriveHub::new_with_policy(
            "http://metadata.google.internal:80",
            4.0,
            false,
            &[],
        )
        .is_err());

        // Loopback/private proxy is blocked in strict mode unless allowlisted
        assert!(GoogleDriveHub::new_with_policy("http://127.0.0.1:7890", 4.0, true, &[],).is_err());
        assert!(GoogleDriveHub::new_with_policy("http://10.0.0.1:7890", 4.0, true, &[],).is_err());
        assert!(GoogleDriveHub::new_with_policy(
            "http://10.0.0.1:7890",
            4.0,
            true,
            &["10.0.0.1".to_string()],
        )
        .is_ok());

        // reconfigure rejects disallowed proxy URLs without mutating existing state
        let hub = GoogleDriveHub::new_with_policy("", 4.0, true, &[]).unwrap();
        assert!(hub
            .reconfigure("http://127.0.0.1:7890", 8.0, true, &[])
            .is_err());
        assert!(hub
            .reconfigure("http://169.254.169.254:80", 8.0, false, &[])
            .is_err());
        assert!(hub
            .reconfigure(
                "http://192.168.1.5:7890",
                8.0,
                true,
                &["192.168.1.5".to_string()]
            )
            .is_ok());
    }
}
