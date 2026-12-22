mod alist;
mod emby;
mod emby_dashboard;
mod events;
mod http;
mod mapping;
mod moviepilot;
mod notifications;
mod notify_queue;
mod rclone;
mod telegram_client;
mod telegram_fmt;
mod telegram_rich_validator;
mod webhooks;
mod wechat;

#[cfg(test)]
mod tests;

#[allow(unused_imports)]
pub use crate::path_utils::{is_strict_descendant_path, norm_slash_path, parent_slash_path};
pub(crate) use emby::{
    parse_emby_media_card_from_payload_with_mp, select_emby_public_link_for_webhook,
};
pub use emby::{
    EmbyCoverFetchOptions, EmbyForceRefreshEntry, EmbyForceRefreshReport, EmbyLibraryBrief,
    EmbyManualRefreshOptions, EmbyTestResult,
};
#[allow(unused_imports)]
pub use events::{optimize_deep_refresh_paths, optimize_downstream_events};
pub(crate) use mapping::{
    extract_emby_webhook_server_hints, resolve_emby_aggregate_server_key,
    resolve_emby_enrichment_server, resolve_emby_webhook_server, reverse_map_emby_path,
    EmbyServerResolution,
};
pub use moviepilot::MoviePilotTestResult;
pub use notifications::EmbyMediaNotifyCard;
pub(crate) use notify_queue::{resolve_emby_local_roots, DeferredEmbyBatchInput};
pub use rclone::RcloneRefreshHint;
pub use telegram_fmt::{
    transpile_standard_to_rich_html, validate_telegram_template_draft,
    TelegramTemplateValidationResult,
};

use crate::models::*;
use crate::outbound::{build_redirect_policy, OutboundPolicy, ValidatingDnsResolver};
use anyhow::Result;
use emby::{CachedEmbyLibraryFolders, EmbyLibraryFoldersKey};
use emby_dashboard::{
    DashboardSnapshotCache, EmbyPosterCache, MAX_CONCURRENT_REMOTE_COVER_FETCHES,
};
use mapping::InFlightLocalProbes;
use moviepilot::{
    CachedMoviePilotRecognize, MoviePilotRecognizeKey, MAX_CONCURRENT_MOVIEPILOT_RECOGNIZE,
};
use parking_lot::{Mutex, RwLock};
use reqwest::Client;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;
use wechat::{CachedWeChatToken, WeChatTokenKey};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DispatchReport {
    pub logs: Vec<String>,
    pub succeeded: usize,
    pub failed: Vec<String>,
}

impl DispatchReport {
    pub fn record_success(&mut self, msg: String) {
        self.succeeded += 1;
        self.logs.push(msg);
    }

    pub fn record_failure(&mut self, msg: String) {
        self.failed.push(msg.clone());
        self.logs.push(msg);
    }

    pub fn merge(&mut self, other: Self) {
        self.succeeded += other.succeeded;
        self.logs.extend(other.logs);
        self.failed.extend(other.failed);
    }

    pub fn has_failures(&self) -> bool {
        !self.failed.is_empty()
    }

    pub fn is_empty(&self) -> bool {
        self.logs.is_empty()
    }

    pub fn into_logs(self) -> Vec<String> {
        self.logs
    }

    pub fn into_classified_logs(self) -> Vec<(bool, String)> {
        let mut failed_counts: HashMap<String, usize> = HashMap::new();
        for msg in self.failed {
            *failed_counts.entry(msg).or_insert(0) += 1;
        }
        self.logs
            .into_iter()
            .map(|msg| {
                let is_failure = if let Some(count) = failed_counts.get_mut(&msg) {
                    if *count > 0 {
                        *count -= 1;
                        true
                    } else {
                        false
                    }
                } else {
                    false
                };
                (is_failure, msg)
            })
            .collect()
    }
}

#[derive(Clone)]
pub struct IntegrationDispatcher {
    pub lan_client: Client,
    in_flight_local_probes: InFlightLocalProbes,
    outbound_policy: Arc<RwLock<OutboundPolicy>>,
    circuit_breakers: Arc<http::CircuitBreakerRegistry>,
    wechat_token_cache: Arc<RwLock<HashMap<WeChatTokenKey, CachedWeChatToken>>>,
    wechat_token_locks: Arc<Mutex<HashMap<WeChatTokenKey, Arc<tokio::sync::Mutex<()>>>>>,
    emby_library_folders_cache:
        Arc<RwLock<HashMap<EmbyLibraryFoldersKey, CachedEmbyLibraryFolders>>>,
    emby_library_folders_locks:
        Arc<Mutex<HashMap<EmbyLibraryFoldersKey, Arc<tokio::sync::Mutex<()>>>>>,
    moviepilot_recognize_cache:
        Arc<RwLock<HashMap<MoviePilotRecognizeKey, CachedMoviePilotRecognize>>>,
    moviepilot_recognize_locks:
        Arc<Mutex<HashMap<MoviePilotRecognizeKey, Arc<tokio::sync::Mutex<()>>>>>,
    moviepilot_recognize_semaphore: Arc<tokio::sync::Semaphore>,
    poster_cache: Arc<Mutex<EmbyPosterCache>>,
    poster_fetch_locks: Arc<Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>>,
    remote_cover_semaphore: Arc<tokio::sync::Semaphore>,
    dashboard_snapshot_cache: Arc<Mutex<DashboardSnapshotCache>>,
    pub(crate) notify_runtime: Arc<notify_queue::NotifyRuntime>,
    deferred_subtitle_tasks: Arc<Mutex<tokio::task::JoinSet<()>>>,
    #[cfg(test)]
    telegram_api_base: Option<String>,
    #[cfg(test)]
    tmdb_api_base: Option<String>,
    #[cfg(test)]
    tmdb_image_base: Option<String>,
    #[cfg(test)]
    workflow_http_timeout: Option<Duration>,
}

const DEFAULT_WORKFLOW_HTTP_TIMEOUT: Duration = Duration::from_secs(30);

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
    pub(super) fn with_telegram_api_base(mut self, base: impl Into<String>) -> Self {
        self.telegram_api_base = Some(base.into());
        self
    }

    #[cfg(test)]
    pub(super) fn with_tmdb_bases(
        mut self,
        api_base: impl Into<String>,
        image_base: impl Into<String>,
    ) -> Self {
        self.tmdb_api_base = Some(api_base.into());
        self.tmdb_image_base = Some(image_base.into());
        self
    }

    #[cfg(test)]
    pub(super) fn with_notify_queue_capacity(mut self, capacity: usize) -> Self {
        self.notify_runtime = Arc::new(notify_queue::NotifyRuntime::with_capacity(capacity));
        self
    }

    #[cfg(test)]
    pub(super) fn with_workflow_http_timeout(mut self, timeout: Duration) -> Self {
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

    pub async fn send_workflow_http_request(
        &self,
        method: &str,
        url: &str,
        headers: &[(&str, &str)],
        body: Option<String>,
    ) -> Result<(reqwest::StatusCode, String)> {
        http::validate_target_url(self, http::IntegrationTarget::WorkflowHttp, url).inspect_err(
            |e| {
                tracing::warn!(
                    method = %method,
                    error = %e,
                    "Workflow HTTP request blocked by outbound policy"
                );
            },
        )?;
        #[cfg(test)]
        let req_timeout = self
            .workflow_http_timeout
            .unwrap_or(DEFAULT_WORKFLOW_HTTP_TIMEOUT);
        #[cfg(not(test))]
        let req_timeout = DEFAULT_WORKFLOW_HTTP_TIMEOUT;
        let mut req = match method {
            "GET" => self.lan_client.get(url),
            "PUT" => self.lan_client.put(url),
            "DELETE" => self.lan_client.delete(url),
            _ => self.lan_client.post(url),
        }
        .timeout(req_timeout);
        for &(k, v) in headers {
            req = req.header(k, v);
        }
        if let Some(b) = body {
            if method != "GET" && !b.trim().is_empty() {
                req = req.header("Content-Type", "application/json").body(b);
            }
        }
        let (resp, mut pending_metric) =
            http::send_measured_deferred(http::IntegrationTarget::WorkflowHttp, req)
                .await
                .map_err(|e| {
                    let sanitized = e.without_url();
                    tracing::warn!(
                        method = %method,
                        error = %sanitized,
                        "Workflow HTTP request failed"
                    );
                    sanitized
                })?;
        let status = resp.status();
        let text = match http::read_bounded_text(resp, http::MAX_WORKFLOW_RESPONSE_BYTES).await {
            Ok(text) => {
                if let Some(m) = pending_metric.take() {
                    m.record(http::IntegrationOutcome::Success);
                }
                text
            }
            Err(e) => {
                if let Some(m) = pending_metric.take() {
                    m.record(http::classify_reqwest_error(&e));
                }
                tracing::warn!(
                    method = %method,
                    status = status.as_u16(),
                    error = %e,
                    "Workflow HTTP response body read failed"
                );
                return Err(e.into());
            }
        };
        Ok((status, text))
    }

    #[allow(dead_code)]
    pub fn apply_prefix_rules(input: &str, rules: &[PathRule]) -> String {
        mapping::apply_prefix_rules(input, rules)
    }

    #[allow(dead_code)]
    pub fn apply_regex_rules(input: &str, rules: &[RegexMappingRule]) -> (String, bool) {
        mapping::apply_regex_rules(input, rules)
    }

    pub fn apply_combined_mappings(
        input: &str,
        shared_regex: &[RegexMappingRule],
        own_regex: &[RegexMappingRule],
        prefix_rules: &[PathRule],
    ) -> (String, bool) {
        mapping::apply_combined_mappings(input, shared_regex, own_regex, prefix_rules)
    }

    #[allow(dead_code)]
    pub async fn check_mount_rule(&self, rule: &CloudStatusRule) -> Result<String> {
        self.check_mount_rule_with_timeout(rule, Duration::from_secs(12))
            .await
    }

    pub async fn check_mount_rule_with_policy(
        &self,
        rule: &CloudStatusRule,
        policy: crate::path_confinement::MountSignFilePolicy,
    ) -> Result<String> {
        self.check_mount_rule_with_policy_and_timeout(rule, policy, Duration::from_secs(12))
            .await
    }

    pub(crate) async fn check_mount_rule_with_timeout(
        &self,
        rule: &CloudStatusRule,
        local_timeout: Duration,
    ) -> Result<String> {
        mapping::check_mount_rule_with_timeout(self, rule, local_timeout).await
    }

    pub(crate) async fn check_mount_rule_with_policy_and_timeout(
        &self,
        rule: &CloudStatusRule,
        policy: crate::path_confinement::MountSignFilePolicy,
        local_timeout: Duration,
    ) -> Result<String> {
        mapping::check_mount_rule_with_policy_and_timeout(self, rule, Some(policy), local_timeout)
            .await
    }

    #[allow(dead_code)]
    pub fn plan_rclone_refreshes(
        shared_regex: &[RegexMappingRule],
        target: &RcloneTarget,
        hints: &[RcloneRefreshHint],
    ) -> Vec<(String, bool)> {
        rclone::plan_rclone_refreshes(shared_regex, target, hints)
    }

    pub async fn notify_rclone_report(
        &self,
        shared_regex: &[RegexMappingRule],
        targets: &[RcloneTarget],
        hints: &[RcloneRefreshHint],
        force_sync_wait: bool,
    ) -> DispatchReport {
        rclone::notify_rclone_report_with_control(
            self,
            shared_regex,
            targets,
            hints,
            force_sync_wait,
            None,
        )
        .await
    }

    pub async fn notify_rclone_report_with_control(
        &self,
        shared_regex: &[RegexMappingRule],
        targets: &[RcloneTarget],
        hints: &[RcloneRefreshHint],
        force_sync_wait: bool,
        ctrl: Option<&crate::job_control::JobControl>,
    ) -> DispatchReport {
        rclone::notify_rclone_report_with_control(
            self,
            shared_regex,
            targets,
            hints,
            force_sync_wait,
            ctrl,
        )
        .await
    }

    pub async fn notify_rclone(
        &self,
        shared_regex: &[RegexMappingRule],
        targets: &[RcloneTarget],
        hints: &[RcloneRefreshHint],
        force_sync_wait: bool,
    ) -> Vec<String> {
        rclone::notify_rclone(self, shared_regex, targets, hints, force_sync_wait).await
    }

    pub async fn test_or_full_refresh_rclone(
        &self,
        target: &RcloneTarget,
        full_refresh: bool,
    ) -> Result<String> {
        rclone::test_or_full_refresh_rclone(self, target, full_refresh).await
    }

    pub async fn full_refresh_rclone_targets_report(
        &self,
        targets: &[RcloneTarget],
    ) -> DispatchReport {
        rclone::full_refresh_rclone_targets_report(self, targets).await
    }

    pub async fn full_refresh_rclone_targets(&self, targets: &[RcloneTarget]) -> Vec<String> {
        rclone::full_refresh_rclone_targets(self, targets).await
    }

    #[allow(dead_code)]
    pub fn plan_alist_refreshes(
        target: &AlistTarget,
        cloud_full_paths: &[(String, bool)],
    ) -> Vec<String> {
        alist::plan_alist_refreshes(target, cloud_full_paths)
    }

    pub async fn notify_alist(
        &self,
        targets: &[AlistTarget],
        cloud_full_paths: &[(String, bool)],
    ) -> Vec<String> {
        alist::notify_alist(self, targets, cloud_full_paths).await
    }

    pub async fn test_alist(&self, target: &AlistTarget) -> Result<String> {
        alist::test_alist(self, target).await
    }

    pub async fn test_emby_server(&self, srv: &EmbyServerConfig) -> Result<EmbyTestResult> {
        emby::test_emby_server(self, srv).await
    }

    pub async fn notify_emby_changes(
        &self,
        servers: &[EmbyServerConfig],
        events: &[DownstreamChangeEvent],
        protected_roots: &[String],
    ) -> Vec<String> {
        emby::notify_emby_changes(self, servers, events, protected_roots).await
    }

    pub(crate) async fn notify_emby_changes_preoptimized(
        &self,
        servers: &[EmbyServerConfig],
        optimized: &[DownstreamChangeEvent],
        raw_events: &[DownstreamChangeEvent],
        protected_roots: &[String],
    ) -> Vec<String> {
        emby::notify_emby_changes_preoptimized(
            self,
            servers,
            optimized,
            raw_events,
            protected_roots,
        )
        .await
    }

    pub async fn manual_force_refresh_emby(
        &self,
        servers: &[EmbyServerConfig],
        server_id: Option<&str>,
        target_path: &str,
        replace_all_metadata: bool,
        replace_all_images: bool,
    ) -> Result<Vec<String>> {
        emby::manual_force_refresh_emby(
            self,
            servers,
            server_id,
            target_path,
            replace_all_metadata,
            replace_all_images,
        )
        .await
    }

    pub async fn manual_force_refresh_emby_report(
        &self,
        servers: &[EmbyServerConfig],
        server_id: Option<&str>,
        target_path: &str,
        opts: EmbyManualRefreshOptions,
    ) -> Result<EmbyForceRefreshReport> {
        emby::manual_force_refresh_emby_report(self, servers, server_id, target_path, opts).await
    }

    pub async fn manual_force_refresh_emby_with_options(
        &self,
        servers: &[EmbyServerConfig],
        server_id: Option<&str>,
        target_path: &str,
        opts: EmbyManualRefreshOptions,
    ) -> Result<Vec<String>> {
        emby::manual_force_refresh_emby_with_options(self, servers, server_id, target_path, opts)
            .await
    }

    pub async fn fetch_emby_dashboard_snapshot(
        &self,
        servers: &[EmbyServerConfig],
        limit_per_server: usize,
    ) -> (
        Vec<EmbyLibrarySummary>,
        Vec<EmbyPosterItem>,
        HashMap<String, (String, Option<String>)>,
    ) {
        emby_dashboard::fetch_emby_dashboard_snapshot(self, servers, limit_per_server).await
    }

    pub fn peek_cached_emby_title_posters(
        &self,
        servers: &[EmbyServerConfig],
        limit_per_server: usize,
    ) -> Option<HashMap<String, (String, Option<String>)>> {
        emby_dashboard::peek_cached_emby_title_posters(self, servers, limit_per_server)
    }

    pub async fn fetch_emby_dashboard_snapshot_cached(
        &self,
        servers: &[EmbyServerConfig],
        limit_per_server: usize,
        force_refresh: bool,
    ) -> (
        Vec<EmbyLibrarySummary>,
        Vec<EmbyPosterItem>,
        HashMap<String, (String, Option<String>)>,
    ) {
        emby_dashboard::fetch_emby_dashboard_snapshot_cached(
            self,
            servers,
            limit_per_server,
            force_refresh,
        )
        .await
    }

    #[allow(dead_code)]
    pub fn validate_poster_content_type(raw: Option<&str>) -> Result<&'static str> {
        emby_dashboard::validate_poster_content_type(raw)
    }

    pub async fn proxy_emby_poster(
        &self,
        srv: &EmbyServerConfig,
        item_id: &str,
    ) -> Result<(Vec<u8>, &'static str)> {
        emby_dashboard::proxy_emby_poster(self, srv, item_id).await
    }

    pub async fn proxy_emby_poster_cached(
        &self,
        srv: &EmbyServerConfig,
        item_id: &str,
        tag: Option<&str>,
        prefer_webp: bool,
    ) -> Result<(Vec<u8>, &'static str)> {
        emby_dashboard::proxy_emby_poster_cached(self, srv, item_id, tag, prefer_webp).await
    }

    pub fn is_valid_poster_tag(tag: &str) -> bool {
        emby_dashboard::is_valid_poster_tag(tag)
    }

    pub fn normalize_media_title_key(raw: &str) -> String {
        emby_dashboard::normalize_media_title_key(raw)
    }

    #[allow(dead_code)]
    pub fn build_clouddrive2_compat_payload(
        events: &[DownstreamChangeEvent],
    ) -> Option<serde_json::Value> {
        webhooks::build_clouddrive2_compat_payload(events)
    }

    pub async fn notify_outbound_webhooks(
        &self,
        hooks: &[OutboundWebhookConfig],
        task_name: &str,
        drive_id: &str,
        events: &[DownstreamChangeEvent],
        protected_roots: &[String],
    ) -> Vec<String> {
        webhooks::notify_outbound_webhooks(
            self,
            hooks,
            task_name,
            drive_id,
            events,
            protected_roots,
        )
        .await
    }

    pub(crate) async fn notify_outbound_webhooks_preoptimized(
        &self,
        hooks: &[OutboundWebhookConfig],
        task_name: &str,
        drive_id: &str,
        optimized: &[DownstreamChangeEvent],
    ) -> Vec<String> {
        webhooks::notify_outbound_webhooks_preoptimized(self, hooks, task_name, drive_id, optimized)
            .await
    }

    pub fn format_tree_summary(
        title: &str,
        stats: &SyncExecutionStats,
        events: &[DownstreamChangeEvent],
    ) -> String {
        notifications::format_tree_summary(title, stats, events)
    }

    pub async fn broadcast_notification_report(
        &self,
        cfg: &AppConfig,
        proxy_client: &Client,
        category: &str,
        title: &str,
        content: &str,
    ) -> DispatchReport {
        notifications::broadcast_notification_report(
            self,
            cfg,
            proxy_client,
            category,
            title,
            content,
        )
        .await
    }

    pub async fn broadcast_notification(
        &self,
        cfg: &AppConfig,
        proxy_client: &Client,
        category: &str,
        title: &str,
        content: &str,
    ) -> Vec<String> {
        notifications::broadcast_notification(self, cfg, proxy_client, category, title, content)
            .await
    }

    pub async fn broadcast_sync_notification(
        &self,
        cfg: &AppConfig,
        proxy_client: &Client,
        category: &str,
        title: &str,
        stats: &SyncExecutionStats,
        events: &[DownstreamChangeEvent],
    ) -> Vec<String> {
        notifications::broadcast_sync_notification(
            self,
            cfg,
            proxy_client,
            category,
            title,
            stats,
            events,
        )
        .await
    }

    pub fn enqueue_emby_media_notification(
        &self,
        cfg: AppConfig,
        proxy_client: Client,
        card: EmbyMediaNotifyCard,
    ) {
        notify_queue::enqueue_emby_media_with_debounce(self, cfg, proxy_client, card);
    }

    pub(crate) fn enqueue_deferred_emby_media_notification(&self, input: DeferredEmbyBatchInput) {
        notify_queue::enqueue_deferred_emby_media_with_debounce(self, input);
    }

    #[allow(dead_code)]
    pub fn enqueue_notification(
        &self,
        cfg: AppConfig,
        proxy_client: Client,
        category: String,
        title: String,
        content: String,
    ) {
        notify_queue::enqueue_notify_job(
            self,
            notify_queue::QueuedNotifyJob::Generic {
                cfg,
                proxy_client,
                category,
                title,
                content,
            },
        );
    }

    #[allow(dead_code)]
    pub fn enqueue_sync_notification(
        &self,
        cfg: AppConfig,
        proxy_client: Client,
        category: String,
        title: String,
        stats: SyncExecutionStats,
        events: Vec<DownstreamChangeEvent>,
    ) {
        notify_queue::enqueue_notify_job(
            self,
            notify_queue::QueuedNotifyJob::Sync {
                cfg,
                proxy_client,
                category,
                title,
                stats: Box::new(stats),
                events,
            },
        );
    }

    pub async fn send_telegram_test(
        &self,
        client: &Client,
        tg: &TelegramChannelConfig,
        title: &str,
        content: &str,
    ) -> Result<String> {
        notifications::send_telegram_test(self, client, tg, title, content).await
    }

    pub async fn send_telegram_studio_test(
        &self,
        client: &Client,
        tg: &TelegramChannelConfig,
        event: &str,
        scenario: &str,
        mode_override: Option<&str>,
    ) -> Result<String> {
        notifications::send_telegram_studio_test(self, client, tg, event, scenario, mode_override)
            .await
    }

    pub async fn enrich_emby_media_card(
        &self,
        servers: &[EmbyServerConfig],
        payload: &serde_json::Value,
        uploaded_image: Option<(Vec<u8>, &'static str)>,
    ) -> EmbyMediaNotifyCard {
        emby::enrich_emby_media_card(self, servers, payload, uploaded_image).await
    }

    pub async fn enrich_emby_media_card_with_options(
        &self,
        servers: &[EmbyServerConfig],
        payload: &serde_json::Value,
        uploaded_image: Option<(Vec<u8>, &'static str)>,
        http_client: Option<&Client>,
        cover_opts: Option<&emby::EmbyCoverFetchOptions<'_>>,
        server_id_hint: Option<&str>,
    ) -> EmbyMediaNotifyCard {
        emby::enrich_emby_media_card_with_options(
            self,
            servers,
            payload,
            uploaded_image,
            http_client,
            cover_opts,
            server_id_hint,
        )
        .await
    }

    pub async fn broadcast_emby_media_notification(
        &self,
        cfg: &AppConfig,
        proxy_client: &Client,
        card: &EmbyMediaNotifyCard,
    ) -> Vec<String> {
        notifications::broadcast_emby_media_notification(self, cfg, proxy_client, card).await
    }

    pub async fn send_telegram(
        &self,
        client: &Client,
        tg: &TelegramChannelConfig,
        text: &str,
    ) -> Result<String> {
        notifications::send_telegram(self, client, tg, text).await
    }

    pub async fn send_wechat(&self, wc: &WeChatChannelConfig, text: &str) -> Result<String> {
        wechat::send_wechat(self, wc, text).await
    }

    pub async fn send_wechat_test(
        &self,
        wc: &WeChatChannelConfig,
        title: &str,
        content: &str,
    ) -> Result<String> {
        let plain = format!("{}\n{}", title, content);
        let payload = wechat::build_wechat_generic_payload(wc, "test", title, content, &plain);
        wechat::send_wechat_payload_with_policy(self, wc, &payload, http::RetryPolicy::no_retry())
            .await
    }

    pub async fn send_custom_notify(
        &self,
        cm: &CustomMessageNotifyConfig,
        title: &str,
        content: &str,
    ) -> Result<String> {
        notifications::send_custom_notify(self, cm, title, content).await
    }

    pub async fn test_moviepilot_connection(
        &self,
        cfg: &MoviePilotConfig,
    ) -> Result<MoviePilotTestResult> {
        moviepilot::fetch_rename_formats(self, cfg).await
    }
}
