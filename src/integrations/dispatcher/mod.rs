mod media;
mod notify;
mod storage;
mod workflow_http;

use crate::outbound::{build_redirect_policy, OutboundPolicy, ValidatingDnsResolver};
use anyhow::Result;
use parking_lot::{Mutex, RwLock};
use reqwest::Client;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use super::emby::{CachedEmbyLibraryFolders, EmbyLibraryFoldersKey};
use super::emby_dashboard::{
    DashboardSnapshotCache, EmbyPosterCache, MAX_CONCURRENT_REMOTE_COVER_FETCHES,
};
use super::mapping::InFlightLocalProbes;
use super::moviepilot::{
    CachedMoviePilotRecognize, MoviePilotRecognizeKey, MAX_CONCURRENT_MOVIEPILOT_RECOGNIZE,
};
use super::wechat::{CachedWeChatToken, WeChatTokenKey};
use super::{alist, emby_dashboard, http, notify_queue, rclone, webhooks};

#[derive(Clone)]
pub struct IntegrationDispatcher {
    pub lan_client: Client,
    pub(in crate::integrations) in_flight_local_probes: InFlightLocalProbes,
    pub(in crate::integrations) outbound_policy: Arc<RwLock<OutboundPolicy>>,
    pub(in crate::integrations) circuit_breakers: Arc<http::CircuitBreakerRegistry>,
    pub(in crate::integrations) wechat_token_cache:
        Arc<RwLock<HashMap<WeChatTokenKey, CachedWeChatToken>>>,
    pub(in crate::integrations) wechat_token_locks:
        Arc<Mutex<HashMap<WeChatTokenKey, Arc<tokio::sync::Mutex<()>>>>>,
    pub(in crate::integrations) emby_library_folders_cache:
        Arc<RwLock<HashMap<EmbyLibraryFoldersKey, CachedEmbyLibraryFolders>>>,
    pub(in crate::integrations) emby_library_folders_locks:
        Arc<Mutex<HashMap<EmbyLibraryFoldersKey, Arc<tokio::sync::Mutex<()>>>>>,
    pub(in crate::integrations) moviepilot_recognize_cache:
        Arc<RwLock<HashMap<MoviePilotRecognizeKey, CachedMoviePilotRecognize>>>,
    pub(in crate::integrations) moviepilot_recognize_locks:
        Arc<Mutex<HashMap<MoviePilotRecognizeKey, Arc<tokio::sync::Mutex<()>>>>>,
    pub(in crate::integrations) moviepilot_recognize_semaphore: Arc<tokio::sync::Semaphore>,
    pub(in crate::integrations) poster_cache: Arc<Mutex<EmbyPosterCache>>,
    pub(in crate::integrations) poster_fetch_locks:
        Arc<Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>>,
    pub(in crate::integrations) remote_cover_semaphore: Arc<tokio::sync::Semaphore>,
    pub(in crate::integrations) dashboard_snapshot_cache: Arc<Mutex<DashboardSnapshotCache>>,
    pub(crate) notify_runtime: Arc<notify_queue::NotifyRuntime>,
    pub(in crate::integrations) deferred_subtitle_tasks: Arc<Mutex<tokio::task::JoinSet<()>>>,
    #[cfg(test)]
    pub(in crate::integrations) telegram_api_base: Option<String>,
    #[cfg(test)]
    pub(in crate::integrations) tmdb_api_base: Option<String>,
    #[cfg(test)]
    pub(in crate::integrations) tmdb_image_base: Option<String>,
    #[cfg(test)]
    pub(in crate::integrations) workflow_http_timeout: Option<Duration>,
}

impl IntegrationDispatcher {
    #[allow(dead_code)]
    pub const MAX_RCLONE_REFRESH_DIRS: usize = rclone::MAX_RCLONE_REFRESH_DIRS;
    #[allow(dead_code)]
    pub const MAX_CONCURRENT_RCLONE_TARGETS: usize = rclone::MAX_CONCURRENT_RCLONE_TARGETS;
    #[allow(dead_code)]
    pub const MAX_ALIST_REFRESH_DIRS: usize = alist::MAX_ALIST_REFRESH_DIRS;
    #[allow(dead_code)]
    pub const MAX_CONCURRENT_ALIST_TARGETS: usize = alist::MAX_CONCURRENT_ALIST_TARGETS;
    #[allow(dead_code)]
    pub const CLOUDDRIVE2_WEBHOOK_CHUNK_SIZE: usize = webhooks::CLOUDDRIVE2_WEBHOOK_CHUNK_SIZE;
    #[allow(dead_code)]
    pub const MAX_EMBY_POSTER_BYTES: usize = emby_dashboard::MAX_EMBY_POSTER_BYTES;

    #[allow(dead_code)]
    pub fn new() -> Result<Self> {
        Self::new_with_policy(false, &[])
    }

    pub fn new_with_policy(block_private_outbound: bool, allowlist: &[String]) -> Result<Self> {
        let outbound_policy = Arc::new(RwLock::new(OutboundPolicy::from_config_and_env(
            block_private_outbound,
            allowlist,
        )));
        let resolver = Arc::new(ValidatingDnsResolver::new(outbound_policy.clone()));
        let lan_client = Client::builder()
            .no_proxy()
            .redirect(build_redirect_policy(outbound_policy.clone()))
            .dns_resolver(resolver)
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(60))
            .user_agent("StrmFlow-Dispatcher/0.2.0")
            .build()?;
        Ok(Self {
            lan_client,
            in_flight_local_probes: Arc::new(Mutex::new(HashMap::new())),
            outbound_policy,
            circuit_breakers: Arc::new(http::CircuitBreakerRegistry::new()),
            wechat_token_cache: Arc::new(RwLock::new(HashMap::new())),
            wechat_token_locks: Arc::new(Mutex::new(HashMap::new())),
            emby_library_folders_cache: Arc::new(RwLock::new(HashMap::new())),
            emby_library_folders_locks: Arc::new(Mutex::new(HashMap::new())),
            moviepilot_recognize_cache: Arc::new(RwLock::new(HashMap::new())),
            moviepilot_recognize_locks: Arc::new(Mutex::new(HashMap::new())),
            moviepilot_recognize_semaphore: Arc::new(tokio::sync::Semaphore::new(
                MAX_CONCURRENT_MOVIEPILOT_RECOGNIZE,
            )),
            poster_cache: Arc::new(Mutex::new(EmbyPosterCache::default())),
            poster_fetch_locks: Arc::new(Mutex::new(HashMap::new())),
            remote_cover_semaphore: Arc::new(tokio::sync::Semaphore::new(
                MAX_CONCURRENT_REMOTE_COVER_FETCHES,
            )),
            dashboard_snapshot_cache: Arc::new(Mutex::new(DashboardSnapshotCache::default())),
            notify_runtime: Arc::new(notify_queue::NotifyRuntime::new()),
            deferred_subtitle_tasks: Arc::new(Mutex::new(tokio::task::JoinSet::new())),
            #[cfg(test)]
            telegram_api_base: None,
            #[cfg(test)]
            tmdb_api_base: None,
            #[cfg(test)]
            tmdb_image_base: None,
            #[cfg(test)]
            workflow_http_timeout: None,
        })
    }

    pub fn with_shutdown_rx(self, shutdown_rx: tokio::sync::watch::Receiver<bool>) -> Self {
        self.notify_runtime.set_shutdown_rx(shutdown_rx);
        self
    }

    pub fn set_shutdown_rx(&self, shutdown_rx: tokio::sync::watch::Receiver<bool>) {
        self.notify_runtime.set_shutdown_rx(shutdown_rx);
    }

    pub(crate) fn shutdown_rx(&self) -> tokio::sync::watch::Receiver<bool> {
        self.notify_runtime.shutdown_rx()
    }

    pub(crate) fn is_notify_closed(&self) -> bool {
        self.notify_runtime.is_closed()
    }

    /// Returns a clone sharing HTTP/cache state without holding a strong reference to the
    /// live `NotifyRuntime` or `deferred_subtitle_tasks`, preventing `Arc` / `mpsc::Sender`
    /// reference cycles in background workers.
    pub(crate) fn detached_for_delivery(&self) -> Self {
        Self {
            lan_client: self.lan_client.clone(),
            in_flight_local_probes: Arc::clone(&self.in_flight_local_probes),
            outbound_policy: Arc::clone(&self.outbound_policy),
            circuit_breakers: Arc::clone(&self.circuit_breakers),
            wechat_token_cache: Arc::clone(&self.wechat_token_cache),
            wechat_token_locks: Arc::clone(&self.wechat_token_locks),
            emby_library_folders_cache: Arc::clone(&self.emby_library_folders_cache),
            emby_library_folders_locks: Arc::clone(&self.emby_library_folders_locks),
            moviepilot_recognize_cache: Arc::clone(&self.moviepilot_recognize_cache),
            moviepilot_recognize_locks: Arc::clone(&self.moviepilot_recognize_locks),
            moviepilot_recognize_semaphore: Arc::clone(&self.moviepilot_recognize_semaphore),
            poster_cache: Arc::clone(&self.poster_cache),
            poster_fetch_locks: Arc::clone(&self.poster_fetch_locks),
            remote_cover_semaphore: Arc::clone(&self.remote_cover_semaphore),
            dashboard_snapshot_cache: Arc::clone(&self.dashboard_snapshot_cache),
            notify_runtime: Arc::new(notify_queue::NotifyRuntime::new_closed()),
            deferred_subtitle_tasks: Arc::new(Mutex::new(tokio::task::JoinSet::new())),
            #[cfg(test)]
            telegram_api_base: self.telegram_api_base.clone(),
            #[cfg(test)]
            tmdb_api_base: self.tmdb_api_base.clone(),
            #[cfg(test)]
            tmdb_image_base: self.tmdb_image_base.clone(),
            #[cfg(test)]
            workflow_http_timeout: self.workflow_http_timeout,
        }
    }

    pub(crate) fn spawn_deferred_subtitle_task<F>(&self, fut: F) -> bool
    where
        F: std::future::Future<Output = ()> + Send + 'static,
    {
        let mut tasks = self.deferred_subtitle_tasks.lock();
        crate::metrics::reap_join_set_finished(&mut tasks, "emby_subtitle_recheck", None);
        if self.notify_runtime.is_shutting_down() || self.notify_runtime.is_closed() {
            return false;
        }
        tasks.spawn(fut);
        true
    }

    pub async fn shutdown_drain(&self, timeout: Duration) -> bool {
        let notify_fut = self.notify_runtime.shutdown_drain(self, timeout);
        let subtitle_fut = async {
            let mut pending = std::mem::take(&mut *self.deferred_subtitle_tasks.lock());
            crate::metrics::drain_join_set(&mut pending, timeout, "emby_subtitle_recheck", None)
                .await
        };
        let (notify_ok, subtitle_ok) = tokio::join!(notify_fut, subtitle_fut);
        notify_ok && subtitle_ok
    }

    #[cfg(test)]
    pub(crate) fn with_telegram_api_base(mut self, base: impl Into<String>) -> Self {
        self.telegram_api_base = Some(base.into());
        self
    }

    #[cfg(test)]
    pub(crate) fn with_tmdb_bases(
        mut self,
        api_base: impl Into<String>,
        image_base: impl Into<String>,
    ) -> Self {
        self.tmdb_api_base = Some(api_base.into());
        self.tmdb_image_base = Some(image_base.into());
        self
    }

    #[cfg(test)]
    pub(crate) fn with_notify_queue_capacity(mut self, capacity: usize) -> Self {
        self.notify_runtime = Arc::new(notify_queue::NotifyRuntime::with_capacity(capacity));
        self
    }

    #[cfg(test)]
    pub(crate) fn with_workflow_http_timeout(mut self, timeout: Duration) -> Self {
        self.workflow_http_timeout = Some(timeout);
        self
    }

    pub fn update_outbound_policy(&self, block_private_outbound: bool, allowlist: &[String]) {
        *self.outbound_policy.write() =
            OutboundPolicy::from_config_and_env(block_private_outbound, allowlist);
        self.poster_cache.lock().clear();
        self.dashboard_snapshot_cache.lock().clear();
        self.emby_library_folders_cache.write().clear();
        self.moviepilot_recognize_cache.write().clear();
        self.circuit_breakers.clear();
    }

    pub fn validate_outbound_url(&self, raw_url: &str) -> Result<url::Url> {
        self.outbound_policy.read().validate_url(raw_url)
    }

    #[cfg(test)]
    pub(crate) fn current_outbound_policy(&self) -> OutboundPolicy {
        self.outbound_policy.read().clone()
    }
}
