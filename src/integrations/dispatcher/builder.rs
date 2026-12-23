use super::IntegrationDispatcher;
use crate::integrations::emby_dashboard::{
    DashboardSnapshotCache, EmbyPosterCache, MAX_CONCURRENT_REMOTE_COVER_FETCHES,
};
use crate::integrations::moviepilot::MAX_CONCURRENT_MOVIEPILOT_RECOGNIZE;
use crate::integrations::{http, notify_queue};
use crate::outbound::{build_redirect_policy, OutboundPolicy, ValidatingDnsResolver};
use anyhow::Result;
use parking_lot::{Mutex, RwLock};
use reqwest::Client;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

impl IntegrationDispatcher {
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
}
