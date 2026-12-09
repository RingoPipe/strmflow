use crate::engine::SyncCoordinator;
use crate::filemanager;
use crate::gdrive::GoogleDriveHub;
use crate::integrations::{EmbyTestResult, IntegrationDispatcher};
use crate::metadata::gc_after_strm_deleted;
use crate::metrics::MetricsRuntimeOverrides;
use crate::models::*;
use axum::{
    body::Body,
    extract::{ConnectInfo, MatchedPath, Path as AxumPath, Query, State},
    http::{header, HeaderMap, HeaderValue, Request, StatusCode, Uri},
    middleware::{self, Next},
    response::{
        sse::{Event, KeepAlive, Sse},
        Html, IntoResponse, Response,
    },
    routing::{delete, get, post, put},
    Json, Router,
};
use chrono::Utc;
use metrics_exporter_prometheus::PrometheusHandle;
use parking_lot::Mutex;
use rust_embed::RustEmbed;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::{HashMap, VecDeque};
use std::convert::Infallible;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;
use tokio::time::Instant;
use tokio_stream::wrappers::BroadcastStream;
use tokio_stream::StreamExt;
use uuid::Uuid;

#[derive(RustEmbed)]
#[folder = "$STRMFLOW_UI_DIST"]
struct EmbeddedUiAssets;

#[derive(Debug, Clone)]
pub struct DriveDebounceState {
    pub first_seen: Instant,
    pub last_seen: Instant,
    pub dirty: bool,
    pub worker_active: bool,
}

const OAUTH_STATE_TTL_SECS: i64 = 10 * 60;
const MAX_OAUTH_STATES: usize = 128;
const POOL_ACCOUNT_TEST_CONCURRENCY: usize = 16;
pub const SYNC_ALL_INCREMENTAL_CONCURRENCY: usize = 8;
#[allow(dead_code)]
pub const WORKFLOW_WEBHOOK_ASYNC_CONCURRENCY: usize =
    crate::engine::DEFAULT_WORKFLOW_EXECUTION_CONCURRENCY;
pub const BLOCKING_FS_CONCURRENCY: usize = 8;
const SESSION_COOKIE_NAME: &str = "strmflow_session";
const SESSION_TTL_SECS: i64 = 7 * 24 * 60 * 60;
const MAX_ACTIVE_SESSIONS: usize = 128;
pub const LOGIN_VERIFY_CONCURRENCY: usize = 4;
const LOGIN_PER_IP_WINDOW: Duration = Duration::from_secs(300);
const LOGIN_PER_IP_MAX_FAILURES: usize = 5;
const LOGIN_BASE_LOCKOUT_SECS: u64 = 15;
const LOGIN_MAX_LOCKOUT_SECS: u64 = 900;
const LOGIN_GLOBAL_WINDOW: Duration = Duration::from_secs(60);
const LOGIN_GLOBAL_MAX_FAILURES: usize = 30;
const LOGIN_GLOBAL_LOCKOUT_SECS: u64 = 30;
const LOGIN_MAX_TRACKED_IPS: usize = 4096;
const LOGIN_PRUNE_INTERVAL: Duration = Duration::from_secs(60);

#[derive(Debug, Clone)]
struct LoginAttemptState {
    failures: VecDeque<Instant>,
    locked_until: Option<Instant>,
    last_seen: Instant,
}

impl LoginAttemptState {
    fn prune_failures(&mut self, now: Instant, window: Duration) {
        while let Some(&oldest) = self.failures.front() {
            if now.saturating_duration_since(oldest) >= window {
                self.failures.pop_front();
            } else {
                break;
            }
        }
        if self.locked_until.is_some_and(|until| until <= now) {
            self.locked_until = None;
        }
    }

    fn is_expired(&self, now: Instant, window: Duration) -> bool {
        let locked = self.locked_until.is_some_and(|until| until > now);
        if locked {
            return false;
        }
        self.failures
            .back()
            .is_none_or(|&latest| now.saturating_duration_since(latest) >= window)
    }
}

#[derive(Debug)]
pub struct LoginRateLimiter {
    per_ip: HashMap<IpAddr, LoginAttemptState>,
    global_failures: VecDeque<Instant>,
    global_locked_until: Option<Instant>,
    last_pruned: Instant,
    per_ip_window: Duration,
    per_ip_max_failures: usize,
    base_lockout_secs: u64,
    max_lockout_secs: u64,
    global_window: Duration,
    global_max_failures: usize,
    global_lockout_secs: u64,
    max_entries: usize,
    prune_interval: Duration,
}

impl LoginRateLimiter {
    pub fn new() -> Self {
        Self::with_limits(
            LOGIN_PER_IP_WINDOW,
            LOGIN_PER_IP_MAX_FAILURES,
            LOGIN_BASE_LOCKOUT_SECS,
            LOGIN_MAX_LOCKOUT_SECS,
            LOGIN_GLOBAL_WINDOW,
            LOGIN_GLOBAL_MAX_FAILURES,
            LOGIN_GLOBAL_LOCKOUT_SECS,
            LOGIN_MAX_TRACKED_IPS,
            LOGIN_PRUNE_INTERVAL,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn with_limits(
        per_ip_window: Duration,
        per_ip_max_failures: usize,
        base_lockout_secs: u64,
        max_lockout_secs: u64,
        global_window: Duration,
        global_max_failures: usize,
        global_lockout_secs: u64,
        max_entries: usize,
        prune_interval: Duration,
    ) -> Self {
        Self {
            per_ip: HashMap::new(),
            global_failures: VecDeque::new(),
            global_locked_until: None,
            last_pruned: Instant::now(),
            per_ip_window,
            per_ip_max_failures,
            base_lockout_secs,
            max_lockout_secs,
            global_window,
            global_max_failures,
            global_lockout_secs,
            max_entries: max_entries.max(1),
            prune_interval,
        }
    }

    fn remaining_retry_after_secs(until: Instant, now: Instant) -> Option<u64> {
        if until <= now {
            return None;
        }
        let rem = until.saturating_duration_since(now);
        let secs = rem.as_secs() + u64::from(rem.subsec_nanos() > 0);
        Some(secs.max(1))
    }

    fn prune_global(&mut self, now: Instant) {
        while let Some(&oldest) = self.global_failures.front() {
            if now.saturating_duration_since(oldest) >= self.global_window {
                self.global_failures.pop_front();
            } else {
                break;
            }
        }
        if self.global_locked_until.is_some_and(|until| until <= now) {
            self.global_locked_until = None;
        }
    }

    fn prune_expired(&mut self, now: Instant) {
        let window = self.per_ip_window;
        self.per_ip.retain(|_, state| {
            state.prune_failures(now, window);
            !state.is_expired(now, window)
        });
        self.prune_global(now);
        self.last_pruned = now;
    }

    fn maybe_prune(&mut self, now: Instant) {
        if now.saturating_duration_since(self.last_pruned) >= self.prune_interval {
            self.prune_expired(now);
        }
    }

    fn evict_to_capacity(&mut self, now: Instant, target_cap: usize) {
        if self.per_ip.len() <= target_cap {
            return;
        }
        self.prune_expired(now);
        while self.per_ip.len() > target_cap {
            // Prefer evicting the oldest unlocked entry so distributed noise cannot flush locked IPs.
            let victim = self
                .per_ip
                .iter()
                .min_by(|(ip_a, state_a), (ip_b, state_b)| {
                    let locked_a = state_a.locked_until.is_some_and(|u| u > now);
                    let locked_b = state_b.locked_until.is_some_and(|u| u > now);
                    locked_a
                        .cmp(&locked_b)
                        .then_with(|| state_a.last_seen.cmp(&state_b.last_seen))
                        .then_with(|| ip_a.cmp(ip_b))
                })
                .map(|(ip, _)| *ip);
            let Some(ip) = victim else {
                break;
            };
            self.per_ip.remove(&ip);
        }
    }

    pub fn check_throttled(&mut self, ip: IpAddr, now: Instant) -> Option<u64> {
        self.maybe_prune(now);
        self.prune_global(now);

        let global_wait = self
            .global_locked_until
            .and_then(|until| Self::remaining_retry_after_secs(until, now));

        let ip_wait = self.per_ip.get_mut(&ip).and_then(|state| {
            state.prune_failures(now, self.per_ip_window);
            state
                .locked_until
                .and_then(|until| Self::remaining_retry_after_secs(until, now))
        });

        match (global_wait, ip_wait) {
            (Some(g), Some(i)) => Some(g.max(i)),
            (Some(g), None) => Some(g),
            (None, Some(i)) => Some(i),
            (None, None) => None,
        }
    }

    pub fn record_failure(&mut self, ip: IpAddr, now: Instant) {
        self.maybe_prune(now);
        if !self.per_ip.contains_key(&ip) && self.per_ip.len() >= self.max_entries {
            self.evict_to_capacity(now, self.max_entries.saturating_sub(1));
        }

        let per_ip_window = self.per_ip_window;
        let per_ip_max_failures = self.per_ip_max_failures;
        let base_lockout_secs = self.base_lockout_secs;
        let max_lockout_secs = self.max_lockout_secs;

        let entry = self.per_ip.entry(ip).or_insert_with(|| LoginAttemptState {
            failures: VecDeque::new(),
            locked_until: None,
            last_seen: now,
        });
        entry.prune_failures(now, per_ip_window);
        entry.failures.push_back(now);
        entry.last_seen = now;

        if entry.failures.len() >= per_ip_max_failures {
            let excess = (entry.failures.len() - per_ip_max_failures).min(10) as u32;
            let lockout_secs = base_lockout_secs
                .saturating_mul(1u64 << excess)
                .min(max_lockout_secs);
            let new_until = now + Duration::from_secs(lockout_secs);
            entry.locked_until = Some(
                entry
                    .locked_until
                    .map_or(new_until, |existing| existing.max(new_until)),
            );
        }

        self.prune_global(now);
        self.global_failures.push_back(now);
        if self.global_failures.len() >= self.global_max_failures {
            let new_global_until = now + Duration::from_secs(self.global_lockout_secs);
            self.global_locked_until = Some(
                self.global_locked_until
                    .map_or(new_global_until, |existing| existing.max(new_global_until)),
            );
        }
    }

    pub fn record_success(&mut self, ip: IpAddr) {
        self.per_ip.remove(&ip);
    }
}

impl Default for LoginRateLimiter {
    fn default() -> Self {
        Self::new()
    }
}

fn normalize_peer_ip(connect_info: Option<ConnectInfo<SocketAddr>>) -> IpAddr {
    match connect_info {
        Some(ConnectInfo(addr)) => match addr.ip() {
            IpAddr::V4(v4) => IpAddr::V4(v4),
            IpAddr::V6(v6) => v6
                .to_ipv4_mapped()
                .map(IpAddr::V4)
                .unwrap_or(IpAddr::V6(v6)),
        },
        None => IpAddr::V4(Ipv4Addr::UNSPECIFIED),
    }
}

fn login_rate_limited_response(retry_after_secs: u64) -> Response {
    let retry_after = retry_after_secs.max(1);
    let mut resp = (
        StatusCode::TOO_MANY_REQUESTS,
        Json(json!({
            "error": "Too many login attempts; please try again later",
            "retry_after_seconds": retry_after
        })),
    )
        .into_response();
    if let Ok(val) = HeaderValue::from_str(&retry_after.to_string()) {
        resp.headers_mut().insert(header::RETRY_AFTER, val);
    }
    resp
}

#[derive(Debug, Clone)]
pub struct AuthSession {
    pub auth_fingerprint: [u8; 32],
    pub created_at: chrono::DateTime<Utc>,
    pub expires_at: chrono::DateTime<Utc>,
}

impl AuthSession {
    fn is_expired(&self, now: chrono::DateTime<Utc>) -> bool {
        now >= self.expires_at
    }
}

struct DebounceWorkerGuard {
    webhook_debouncer: Arc<Mutex<HashMap<String, DriveDebounceState>>>,
    drive_id: String,
    armed: bool,
}

impl DebounceWorkerGuard {
    fn new(
        webhook_debouncer: Arc<Mutex<HashMap<String, DriveDebounceState>>>,
        drive_id: String,
    ) -> Self {
        Self {
            webhook_debouncer,
            drive_id,
            armed: true,
        }
    }

    fn disarm(&mut self) {
        self.armed = false;
    }
}

impl Drop for DebounceWorkerGuard {
    fn drop(&mut self) {
        if self.armed {
            self.webhook_debouncer.lock().remove(&self.drive_id);
        }
    }
}

#[derive(Debug, Clone)]
pub struct PendingOAuthState {
    pub draft: OAuthAppDraft,
    pub created_at: chrono::DateTime<Utc>,
}

impl PendingOAuthState {
    fn is_expired(&self, now: chrono::DateTime<Utc>) -> bool {
        now.signed_duration_since(self.created_at)
            >= chrono::Duration::seconds(OAUTH_STATE_TTL_SECS)
    }
}

fn prune_oauth_states(
    states: &mut HashMap<String, PendingOAuthState>,
    now: chrono::DateTime<Utc>,
    max_entries: usize,
) {
    states.retain(|_, entry| !entry.is_expired(now));
    while states.len() > max_entries {
        let Some(oldest_key) = states
            .iter()
            .min_by(|(k1, v1), (k2, v2)| v1.created_at.cmp(&v2.created_at).then_with(|| k1.cmp(k2)))
            .map(|(k, _)| k.clone())
        else {
            break;
        };
        states.remove(&oldest_key);
    }
}

fn insert_oauth_state(
    states: &mut HashMap<String, PendingOAuthState>,
    state_token: String,
    draft: OAuthAppDraft,
    now: chrono::DateTime<Utc>,
) {
    let target_cap = if states.contains_key(&state_token) {
        MAX_OAUTH_STATES
    } else {
        MAX_OAUTH_STATES.saturating_sub(1)
    };
    prune_oauth_states(states, now, target_cap);
    states.insert(
        state_token,
        PendingOAuthState {
            draft,
            created_at: now,
        },
    );
}

#[derive(Clone)]
pub struct ApiState {
    pub coord: SyncCoordinator,
    pub webhook_debouncer: Arc<Mutex<HashMap<String, DriveDebounceState>>>,
    pub webhook_tasks: Arc<Mutex<tokio::task::JoinSet<()>>>,
    pub oauth_states: Arc<Mutex<HashMap<String, PendingOAuthState>>>,
    pub allowed_local_roots: Vec<PathBuf>,
    pub auth_sessions: Arc<Mutex<HashMap<String, AuthSession>>>,
    pub login_rate_limiter: Arc<Mutex<LoginRateLimiter>>,
    pub login_verify_semaphore: Arc<tokio::sync::Semaphore>,
    pub metrics_handle: PrometheusHandle,
    pub metrics_overrides: MetricsRuntimeOverrides,
    pub import_root: PathBuf,
    pub sync_all_semaphore: Arc<tokio::sync::Semaphore>,
    pub workflow_webhook_semaphore: Arc<tokio::sync::Semaphore>,
    pub blocking_fs_semaphore: Arc<tokio::sync::Semaphore>,
    pub shutdown_rx: tokio::sync::watch::Receiver<bool>,
}

type ApiResult<T> = Result<Json<T>, (StatusCode, Json<serde_json::Value>)>;

fn err_resp(code: StatusCode, msg: impl ToString) -> (StatusCode, Json<serde_json::Value>) {
    (code, Json(json!({ "error": msg.to_string() })))
}

fn internal_err(e: impl std::fmt::Display) -> (StatusCode, Json<serde_json::Value>) {
    err_resp(StatusCode::BAD_REQUEST, e.to_string())
}

fn fm_err(e: impl std::fmt::Display) -> (StatusCode, Json<serde_json::Value>) {
    let msg = e.to_string();
    if filemanager::is_access_denied_error(&msg) {
        err_resp(StatusCode::FORBIDDEN, msg)
    } else {
        err_resp(StatusCode::BAD_REQUEST, msg)
    }
}

pub fn build_router(mut state: ApiState) -> Router {
    if state.coord.allowed_local_roots.is_empty() && !state.allowed_local_roots.is_empty() {
        state.coord.allowed_local_roots = state.allowed_local_roots.clone();
        state.coord.refresh_validated_log_dir();
    }
    let protected_api = Router::new()
        .route("/overview", get(get_overview))
        .route("/jobs/active", get(list_active_jobs))
        .route("/jobs/:id/pause", post(pause_active_job))
        .route("/jobs/:id/resume", post(resume_active_job))
        .route("/jobs/:id/cancel", post(cancel_active_job))
        .route("/system/status", get(get_system_status))
        .route("/config", get(get_config).put(put_config))
        // OAuth Studio (`gdwatcher` online auth tool + manual code exchange + rclone.conf import)
        .route("/oauth/url", post(generate_oauth_url))
        .route("/oauth/exchange", post(exchange_oauth_code_manual))
        .route("/accounts/import-rclone", post(import_rclone_conf))
        .route("/accounts/import-sa", post(import_service_accounts))
        .route("/accounts/health", get(list_account_health))
        .route("/accounts/audit", post(audit_accounts))
        .route("/accounts/cleanup-invalid", post(cleanup_invalid_accounts))
        .route("/accounts", get(list_accounts).post(upsert_account))
        .route("/accounts/:id", delete(delete_account))
        .route("/accounts/:id/discover-drives", post(discover_drives))
        .route(
            "/accounts/:id/reset-health",
            post(reset_single_account_health),
        )
        .route(
            "/accounts/:id/drive-roles",
            post(update_account_drive_roles),
        )
        // Account Pools & API Scheduler
        .route("/pools", get(list_pools).post(upsert_pool))
        .route("/pools/:id", put(upsert_pool_by_id).delete(delete_pool))
        .route("/pools/:id/reset-health", post(reset_pool_health))
        .route("/pools/:id/test", post(test_pool_accounts))
        .route("/pools/:id/probe-roles", post(probe_pool_drive_roles))
        .route("/pools/:id/sa-emails", get(get_pool_sa_emails))
        // Auto SA Provisioning & Shared Drive Permission Manager
        .route(
            "/sa-provision/gcp-projects",
            get(sa_provision_list_gcp_projects),
        )
        .route(
            "/sa-provision/check-drives",
            post(sa_provision_check_drives),
        )
        .route("/sa-provision/run", post(sa_provision_run))
        .route("/sa-provision/revoke", post(sa_provision_revoke))
        .route(
            "/sa-provision/org-groups",
            get(sa_provision_list_org_groups),
        )
        .route(
            "/sa-provision/free-groups",
            get(sa_provision_list_free_groups),
        )
        .route("/sa-provision/cleanup", post(sa_provision_cleanup))
        // Drives & Tree
        .route("/drives", get(list_drives).post(upsert_drive))
        .route("/drives/import-bench-db", post(import_existing_sqlite_tree))
        .route("/drives/:id", put(update_drive_remark).delete(delete_drive))
        .route("/drives/:id/pull-tree", post(trigger_pull_tree))
        .route("/drives/:id/recalibrate", post(recalibrate_drive))
        .route("/drives/:id/incremental", post(trigger_drive_incremental))
        .route(
            "/drives/:id/watch",
            post(register_drive_watch).delete(stop_drive_watch),
        )
        .route("/drives/:id/browse", get(browse_drive_tree))
        .route("/drives/:id/duplicates", get(inspect_drive_duplicates))
        .route("/drives/:id/dedupe", post(run_drive_dedupe))
        .route("/drives/:id/dedupe/start", post(start_drive_dedupe))
        // Tasks & Approvals & Workflows
        .route("/tasks", get(list_tasks).post(create_task))
        .route("/tasks/:id", put(update_task).delete(delete_task))
        .route("/tasks/:id/run", post(run_task_now))
        .route("/approvals", get(list_approvals))
        .route("/approvals/:id/approve", post(approve_batch))
        .route("/approvals/:id", delete(reject_batch))
        .route("/workflows", get(list_workflows).post(create_workflow))
        .route(
            "/workflows/:id",
            put(update_workflow).delete(delete_workflow),
        )
        .route("/workflows/:id/rotate-token", post(rotate_workflow_token))
        .route("/workflows/:id/run", post(run_workflow_manual))
        .route("/workflows/:id/runs", get(list_workflow_runs_api))
        // Emby Plugin & Force Refresh & Dashboard Media Wall
        .route("/dashboard/media", get(get_dashboard_media))
        .route("/emby/poster/:server_id/:item_id", get(proxy_emby_poster))
        .route("/emby/test", post(test_emby_connection))
        .route("/emby/force-refresh", post(emby_force_refresh))
        // Notification Pipelines & Mount Probes & Quick Actions
        .route("/test/rclone", post(test_rclone_target))
        .route(
            "/actions/rclone-full-refresh",
            post(action_rclone_full_refresh),
        )
        .route(
            "/actions/sync-all-incremental",
            post(action_sync_all_incremental),
        )
        .route("/test/alist", post(test_alist_target))
        .route("/test/mount-check", post(test_mount_rule))
        .route("/test/notify", post(test_message_notify))
        .route("/test/outbound-webhook", post(test_outbound_webhook))
        .route("/test/regex-preview", post(preview_regex_rules))
        // Logs & History
        .route("/logs", get(get_logs))
        .route("/logs/clear-mem", post(clear_mem_logs))
        .route("/logs/clear-files", post(clear_file_logs))
        .route("/history", get(list_history))
        .route("/events", get(sse_events))
        // Multi-medium File Manager
        .route("/fm/media", get(fm_list_media))
        .route("/fm/roots", post(fm_add_root))
        .route("/fm/roots/init", post(fm_init_root))
        .route("/fm/roots/:id", delete(fm_delete_root))
        .route("/fm/list", get(fm_list_dir))
        .route("/fm/search", get(fm_search))
        .route("/fm/mkdir", post(fm_mkdir))
        .route("/fm/rename", post(fm_rename))
        .route("/fm/batch-rename/preview", post(fm_batch_rename_preview))
        .route("/fm/batch-rename/execute", post(fm_batch_rename_execute))
        .route("/fm/delete", post(fm_delete))
        .route("/fm/copy", post(fm_copy))
        .route("/fm/move", post(fm_move))
        .route("/fm/preview", get(fm_preview))
        .route("/fm/file-content", put(fm_save_content))
        .route("/fm/raw", get(fm_raw_file))
        .route("/fm/sync", post(fm_sync_selected))
        .route("/fm/generate-strm", post(fm_sync_selected))
        .route("/fm/compare-strm", post(fm_compare_strm))
        .route("/fm/notify-refresh", post(fm_notify_refresh))
        .route("/fm/local-organize", post(fm_local_organize))
        .route_layer(middleware::from_fn_with_state(
            state.clone(),
            auth_guard_middleware,
        ));

    Router::new()
        .route("/healthz", get(healthz))
        .route("/readyz", get(readyz))
        .route("/metrics", get(get_metrics))
        .route("/api/auth/login", post(auth_login))
        .route("/api/auth/logout", post(auth_logout))
        .route("/api/auth/status", get(auth_status))
        .route("/api/oauth/callback", get(handle_oauth_callback))
        .route("/api/webhook/emby", post(handle_emby_inbound_webhook))
        .route("/api/workflows/:id/trigger", post(trigger_workflow_webhook))
        .nest("/api", protected_api)
        .route("/gd-webhook", post(handle_gd_webhook))
        .route_layer(middleware::from_fn(http_metrics_middleware))
        .fallback(fallback_router)
        .with_state(state)
}

async fn healthz() -> impl IntoResponse {
    (StatusCode::OK, Json(json!({ "status": "ok" })))
}

async fn readyz(State(st): State<ApiState>) -> impl IntoResponse {
    if *st.shutdown_rx.borrow() {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({ "status": "draining" })),
        );
    }
    match st.coord.db.health_check().await {
        Ok(()) => (StatusCode::OK, Json(json!({ "status": "ready" }))),
        Err(err) => {
            tracing::warn!("Readiness probe SQLite check failed: {}", err);
            (
                StatusCode::SERVICE_UNAVAILABLE,
                Json(json!({ "status": "unready" })),
            )
        }
    }
}

async fn http_metrics_middleware(req: Request<Body>, next: Next) -> Response {
    let route = req
        .extensions()
        .get::<MatchedPath>()
        .map(|m| m.as_str().to_string())
        .unwrap_or_else(|| "unmatched".to_string());

    // Exclude Prometheus self-scrapes from HTTP request metrics to avoid feedback loops.
    if route == "/metrics" {
        return next.run(req).await;
    }

    let method = crate::metrics::normalize_http_method(req.method().as_str());
    let started = std::time::Instant::now();
    let resp = next.run(req).await;
    let status_class = crate::metrics::http_status_class(resp.status().as_u16());
    crate::metrics::record_http_request(method, route, status_class, started.elapsed());
    resp
}

async fn get_metrics(
    State(st): State<ApiState>,
    headers: HeaderMap,
    connect_info: Option<ConnectInfo<SocketAddr>>,
) -> Response {
    // Non-blocking read from in-memory RwLock config cache (never touches SQLite writer Mutex).
    let cfg = match st.coord.db.load_config() {
        Ok(cfg) => cfg,
        Err(err) => {
            tracing::error!(
                "Metrics endpoint failed to load configuration; rejecting request fail-closed: {}",
                err
            );
            return StatusCode::SERVICE_UNAVAILABLE.into_response();
        }
    };

    let enabled = st
        .metrics_overrides
        .enabled
        .unwrap_or(cfg.server.metrics_enabled);
    if !enabled {
        return StatusCode::NOT_FOUND.into_response();
    }

    let is_loopback = connect_info
        .map(|ConnectInfo(addr)| match addr.ip() {
            std::net::IpAddr::V4(v4) => v4.is_loopback(),
            std::net::IpAddr::V6(v6) => {
                v6.is_loopback() || v6.to_ipv4_mapped().is_some_and(|v4| v4.is_loopback())
            }
        })
        .unwrap_or(false);

    let loopback_only = st
        .metrics_overrides
        .loopback_only
        .unwrap_or(cfg.server.metrics_loopback_only);
    if loopback_only && !is_loopback {
        return StatusCode::UNAUTHORIZED.into_response();
    }

    let configured_metrics_token = st
        .metrics_overrides
        .token
        .as_deref()
        .unwrap_or(cfg.server.metrics_token.as_str())
        .trim();
    let required_token: Option<&str> = if !configured_metrics_token.is_empty() {
        Some(configured_metrics_token)
    } else if cfg.auth.enabled {
        // When no dedicated metrics_token is configured and auth is enabled,
        // require auth.api_token on all interfaces including loopback so local
        // reverse proxies (127.0.0.1/::1) cannot expose /metrics unauthenticated
        // (fails closed if auth.api_token is empty).
        Some(cfg.auth.api_token.as_str())
    } else {
        None
    };

    if let Some(expected_token) = required_token {
        let provided = headers
            .get(header::AUTHORIZATION)
            .and_then(|v| v.to_str().ok())
            .and_then(|s| s.strip_prefix("Bearer "))
            .unwrap_or("");
        if expected_token.is_empty()
            || !constant_time_eq(provided.as_bytes(), expected_token.as_bytes())
        {
            return (
                StatusCode::UNAUTHORIZED,
                [(header::WWW_AUTHENTICATE, "Bearer")],
                "Unauthorized",
            )
                .into_response();
        }
    }

    crate::metrics::refresh_scrape_gauges(st.coord.started_at, st.coord.db.wal_size_bytes());
    let body = st.metrics_handle.render();
    (
        StatusCode::OK,
        [(
            header::CONTENT_TYPE,
            "text/plain; version=0.0.4; charset=utf-8",
        )],
        body,
    )
        .into_response()
}

fn generate_session_token() -> String {
    use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
    use rand::{rngs::OsRng, RngCore};

    let mut bytes = [0u8; 32];
    OsRng.fill_bytes(&mut bytes);
    URL_SAFE_NO_PAD.encode(bytes)
}

fn auth_credentials_fingerprint(auth: &AuthConfig) -> [u8; 32] {
    use sha2::{Digest, Sha256};

    let mut hasher = Sha256::new();
    for field in [&auth.username, &auth.password, &auth.api_token] {
        hasher.update((field.len() as u64).to_be_bytes());
        hasher.update(field.as_bytes());
    }
    hasher.finalize().into()
}

fn is_https_request(headers: &HeaderMap, uri: &Uri) -> bool {
    if uri
        .scheme_str()
        .is_some_and(|scheme| scheme.eq_ignore_ascii_case("https"))
    {
        return true;
    }
    if let Some(proto) = headers
        .get("x-forwarded-proto")
        .and_then(|v| v.to_str().ok())
    {
        if proto
            .split(',')
            .next()
            .is_some_and(|first| first.trim().eq_ignore_ascii_case("https"))
        {
            return true;
        }
    }
    if let Some(forwarded) = headers.get(header::FORWARDED).and_then(|v| v.to_str().ok()) {
        if let Some(outermost_hop) = forwarded.split(',').next() {
            for part in outermost_hop.split(';') {
                if let Some((k, v)) = part.trim().split_once('=') {
                    if k.trim().eq_ignore_ascii_case("proto")
                        && v.trim().trim_matches('"').eq_ignore_ascii_case("https")
                    {
                        return true;
                    }
                }
            }
        }
    }
    false
}

fn build_session_cookie(value: &str, max_age_secs: i64, secure: bool) -> header::HeaderValue {
    let mut cookie = format!(
        "{}={}; HttpOnly; SameSite=Lax; Path=/; Max-Age={}",
        SESSION_COOKIE_NAME, value, max_age_secs
    );
    if secure {
        cookie.push_str("; Secure");
    }
    header::HeaderValue::from_str(&cookie).expect("valid Set-Cookie header value")
}

fn extract_session_cookie(headers: &HeaderMap) -> Option<String> {
    for raw in headers.get_all(header::COOKIE) {
        let Ok(cookie_str) = raw.to_str() else {
            continue;
        };
        for pair in cookie_str.split(';') {
            let Some((name, val)) = pair.trim().split_once('=') else {
                continue;
            };
            if name.trim() == SESSION_COOKIE_NAME {
                let token = val.trim();
                if !token.is_empty() {
                    return Some(token.to_string());
                }
            }
        }
    }
    None
}

fn is_state_changing_method(method: &axum::http::Method) -> bool {
    matches!(
        *method,
        axum::http::Method::POST
            | axum::http::Method::PUT
            | axum::http::Method::DELETE
            | axum::http::Method::PATCH
    )
}

fn normalize_host_for_scheme(host: &str, scheme: &str) -> String {
    let trimmed = host.trim();
    if scheme.eq_ignore_ascii_case("http") {
        trimmed
            .strip_suffix(":80")
            .unwrap_or(trimmed)
            .to_ascii_lowercase()
    } else if scheme.eq_ignore_ascii_case("https") {
        trimmed
            .strip_suffix(":443")
            .unwrap_or(trimmed)
            .to_ascii_lowercase()
    } else {
        trimmed.to_ascii_lowercase()
    }
}

fn url_matches_request_origin(
    raw_url: &str,
    request_host: &str,
    expected_scheme: Option<&str>,
) -> bool {
    let Ok(parsed) = url::Url::parse(raw_url.trim()) else {
        return false;
    };
    let scheme = parsed.scheme();
    if !scheme.eq_ignore_ascii_case("http") && !scheme.eq_ignore_ascii_case("https") {
        return false;
    }
    if let Some(expected) = expected_scheme {
        if !scheme.eq_ignore_ascii_case(expected) {
            return false;
        }
    }
    let Some(host) = parsed.host_str() else {
        return false;
    };
    let origin_authority = match parsed.port() {
        Some(port) => format!("{}:{}", host, port),
        None => host.to_string(),
    };
    normalize_host_for_scheme(&origin_authority, scheme)
        == normalize_host_for_scheme(request_host, scheme)
}

fn effective_request_host(headers: &HeaderMap) -> Option<&str> {
    if let Some(xfh) = headers
        .get("x-forwarded-host")
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.split(',').next())
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        return Some(xfh);
    }
    headers
        .get(header::HOST)
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

fn validate_csrf_same_origin(headers: &HeaderMap, uri: &Uri) -> bool {
    let sec_fetch_site = headers
        .get("sec-fetch-site")
        .and_then(|v| v.to_str().ok())
        .map(str::trim);
    if let Some(site) = sec_fetch_site {
        if !site.eq_ignore_ascii_case("same-origin") && !site.eq_ignore_ascii_case("none") {
            return false;
        }
    }

    let expected_scheme = if sec_fetch_site.is_none() {
        Some(if is_https_request(headers, uri) {
            "https"
        } else {
            "http"
        })
    } else {
        None
    };

    if let Some(origin) = headers.get(header::ORIGIN).and_then(|v| v.to_str().ok()) {
        let Some(host) = effective_request_host(headers) else {
            return false;
        };
        return url_matches_request_origin(origin, host, expected_scheme);
    }

    if sec_fetch_site.is_some() {
        return true;
    }

    if let Some(referer) = headers.get(header::REFERER).and_then(|v| v.to_str().ok()) {
        let Some(host) = effective_request_host(headers) else {
            return false;
        };
        return url_matches_request_origin(referer, host, expected_scheme);
    }

    false
}

fn verify_session_cookie(st: &ApiState, headers: &HeaderMap, auth_cfg: &AuthConfig) -> bool {
    let Some(token) = extract_session_cookie(headers) else {
        return false;
    };
    let expected_fp = auth_credentials_fingerprint(auth_cfg);
    let now = Utc::now();
    let mut sessions = st.auth_sessions.lock();
    let Some(session) = sessions.get(&token) else {
        return false;
    };
    if session.is_expired(now) || !constant_time_eq(&session.auth_fingerprint, &expected_fp) {
        sessions.remove(&token);
        return false;
    }
    true
}

async fn auth_guard_middleware(
    State(st): State<ApiState>,
    req: Request<Body>,
    next: Next,
) -> Response {
    let cfg = match st.coord.db.load_config() {
        Ok(cfg) => cfg,
        Err(err) => {
            tracing::error!(
                "Authentication guard failed to load configuration; rejecting request fail-closed: {}",
                err
            );
            return err_resp(
                StatusCode::SERVICE_UNAVAILABLE,
                "Authentication configuration unavailable",
            )
            .into_response();
        }
    };
    if !cfg.auth.enabled {
        return next.run(req).await;
    }
    if cfg.auth.api_token.is_empty() {
        return err_resp(StatusCode::UNAUTHORIZED, "Unauthorized").into_response();
    }
    let expected_token = cfg.auth.api_token.as_bytes();
    let header_ok = req
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.strip_prefix("Bearer "))
        .map(|t| constant_time_eq(t.as_bytes(), expected_token))
        .unwrap_or(false);

    if header_ok {
        return next.run(req).await;
    }

    let cookie_ok = verify_session_cookie(&st, req.headers(), &cfg.auth);
    if cookie_ok {
        if is_state_changing_method(req.method())
            && !validate_csrf_same_origin(req.headers(), req.uri())
        {
            return err_resp(StatusCode::FORBIDDEN, "CSRF validation failed").into_response();
        }
        return next.run(req).await;
    }

    err_resp(StatusCode::UNAUTHORIZED, "Unauthorized").into_response()
}

#[derive(Deserialize)]
struct LoginReq {
    username: String,
    password: String,
}

async fn auth_status(
    State(st): State<ApiState>,
    headers: HeaderMap,
) -> ApiResult<serde_json::Value> {
    let cfg = st.coord.db.load_config().map_err(|err| {
        tracing::error!("Failed to load configuration in auth_status: {}", err);
        err_resp(
            StatusCode::SERVICE_UNAVAILABLE,
            "Authentication configuration unavailable",
        )
    })?;
    let include_username = if !cfg.auth.enabled {
        true
    } else if cfg.auth.api_token.is_empty() {
        false
    } else {
        let expected_token = cfg.auth.api_token.as_bytes();
        let header_ok = headers
            .get(header::AUTHORIZATION)
            .and_then(|v| v.to_str().ok())
            .and_then(|s| s.strip_prefix("Bearer "))
            .map(|t| constant_time_eq(t.as_bytes(), expected_token))
            .unwrap_or(false);
        header_ok || verify_session_cookie(&st, &headers, &cfg.auth)
    };
    if include_username {
        Ok(Json(json!({
            "auth_enabled": cfg.auth.enabled,
            "username": cfg.auth.username
        })))
    } else {
        Ok(Json(json!({ "auth_enabled": cfg.auth.enabled })))
    }
}

async fn auth_login(
    State(st): State<ApiState>,
    connect_info: Option<ConnectInfo<SocketAddr>>,
    headers: HeaderMap,
    uri: Uri,
    Json(req): Json<LoginReq>,
) -> Response {
    let peer_ip = normalize_peer_ip(connect_info);
    if let Some(retry_after) = st
        .login_rate_limiter
        .lock()
        .check_throttled(peer_ip, Instant::now())
    {
        return login_rate_limited_response(retry_after);
    }

    let permit = match Arc::clone(&st.login_verify_semaphore).try_acquire_owned() {
        Ok(permit) => permit,
        Err(_) => {
            return login_rate_limited_response(1);
        }
    };

    let cfg = match st.coord.db.load_config() {
        Ok(cfg) => cfg,
        Err(err) => {
            tracing::error!("Failed to load configuration in auth_login: {}", err);
            return err_resp(
                StatusCode::SERVICE_UNAVAILABLE,
                "Authentication configuration unavailable",
            )
            .into_response();
        }
    };

    let username_ok = !req.username.is_empty()
        && !cfg.auth.username.is_empty()
        && constant_time_eq(req.username.as_bytes(), cfg.auth.username.as_bytes());
    let candidate_password = req.password;
    let stored_password = cfg.auth.password.clone();
    let password_ok = match tokio::task::spawn_blocking(move || {
        let _permit = permit;
        verify_password(&candidate_password, &stored_password)
    })
    .await
    {
        Ok(ok) => ok,
        Err(err) => {
            tracing::error!("Password verification task failed in auth_login: {}", err);
            return err_resp(
                StatusCode::INTERNAL_SERVER_ERROR,
                "Authentication verification failed",
            )
            .into_response();
        }
    };

    if username_ok && password_ok && !cfg.auth.api_token.is_empty() {
        st.login_rate_limiter.lock().record_success(peer_ip);
        let session_token = generate_session_token();
        let now = Utc::now();
        let session = AuthSession {
            auth_fingerprint: auth_credentials_fingerprint(&cfg.auth),
            created_at: now,
            expires_at: now + chrono::Duration::seconds(SESSION_TTL_SECS),
        };
        {
            let mut sessions = st.auth_sessions.lock();
            sessions.retain(|_, existing| !existing.is_expired(now));
            if sessions.len() >= MAX_ACTIVE_SESSIONS {
                if let Some(oldest_key) = sessions
                    .iter()
                    .min_by_key(|(_, entry)| entry.created_at)
                    .map(|(k, _)| k.clone())
                {
                    sessions.remove(&oldest_key);
                }
            }
            sessions.insert(session_token.clone(), session);
        }
        let secure = is_https_request(&headers, &uri);
        let mut resp = Json(json!({
            "ok": true,
            "username": cfg.auth.username
        }))
        .into_response();
        resp.headers_mut().append(
            header::SET_COOKIE,
            build_session_cookie(&session_token, SESSION_TTL_SECS, secure),
        );
        resp
    } else {
        st.login_rate_limiter
            .lock()
            .record_failure(peer_ip, Instant::now());
        err_resp(StatusCode::UNAUTHORIZED, "用户名或密码错误").into_response()
    }
}

async fn auth_logout(State(st): State<ApiState>, headers: HeaderMap, uri: Uri) -> Response {
    if let Some(token) = extract_session_cookie(&headers) {
        if !validate_csrf_same_origin(&headers, &uri) {
            return err_resp(StatusCode::FORBIDDEN, "CSRF validation failed").into_response();
        }
        st.auth_sessions.lock().remove(&token);
    }
    let secure = is_https_request(&headers, &uri);
    let mut resp = Json(json!({ "ok": true })).into_response();
    resp.headers_mut()
        .append(header::SET_COOKIE, build_session_cookie("", 0, secure));
    resp
}

#[derive(Serialize)]
struct OverviewResp {
    total_accounts: usize,
    total_drives: usize,
    total_indexed_nodes: i64,
    total_tasks: usize,
    enabled_tasks: usize,
    active_watches: usize,
    pending_approvals: usize,
    today_completed_tasks: usize,
    history_completed_tasks: usize,
    uptime_seconds: u64,
    uptime_display: String,
    recent_history: Vec<(String, SyncExecutionStats)>,
    active_jobs: Vec<ActiveJob>,
}

async fn list_active_jobs(State(st): State<ApiState>) -> ApiResult<Vec<ActiveJob>> {
    Ok(Json(st.coord.list_active_jobs()))
}

async fn pause_active_job(
    State(st): State<ApiState>,
    AxumPath(id): AxumPath<String>,
) -> ApiResult<serde_json::Value> {
    st.coord.pause_job(&id).map_err(internal_err)?;
    Ok(Json(json!({ "ok": true, "state": "paused" })))
}

async fn resume_active_job(
    State(st): State<ApiState>,
    AxumPath(id): AxumPath<String>,
) -> ApiResult<serde_json::Value> {
    st.coord.resume_job(&id).map_err(internal_err)?;
    Ok(Json(json!({ "ok": true, "state": "running" })))
}

async fn cancel_active_job(
    State(st): State<ApiState>,
    AxumPath(id): AxumPath<String>,
) -> ApiResult<serde_json::Value> {
    st.coord.cancel_job(&id).map_err(internal_err)?;
    Ok(Json(json!({ "ok": true, "state": "cancelling" })))
}

fn format_uptime(secs: u64) -> String {
    let d = secs / 86400;
    let h = (secs % 86400) / 3600;
    let m = (secs % 3600) / 60;
    let s = secs % 60;
    if d > 0 {
        format!("{}天 {}小时 {}分", d, h, m)
    } else if h > 0 {
        format!("{}小时 {}分", h, m)
    } else if m > 0 {
        format!("{}分 {}秒", m, s)
    } else {
        format!("{}秒", s)
    }
}

async fn get_overview(State(st): State<ApiState>) -> ApiResult<OverviewResp> {
    let (accounts, drives, tasks, approvals, history, (today_cnt, hist_cnt)) = st
        .coord
        .db
        .run_blocking(|db| {
            let accounts = db.list_accounts()?;
            let drives = db.list_drives()?;
            let tasks = db.list_tasks()?;
            let approvals = db.list_pending_approvals()?;
            let history = db.list_history(15)?;
            let completed = db.count_completed_runs().unwrap_or((0, 0));
            Ok((accounts, drives, tasks, approvals, history, completed))
        })
        .await
        .map_err(internal_err)?;
    let up_secs = st.coord.started_at.elapsed().as_secs();

    Ok(Json(OverviewResp {
        total_accounts: accounts.len(),
        total_drives: drives.len(),
        total_indexed_nodes: drives.iter().map(|d| d.total_nodes).sum(),
        total_tasks: tasks.len(),
        enabled_tasks: tasks.iter().filter(|t| t.enabled).count(),
        active_watches: drives
            .iter()
            .filter(|d| !d.watch_channel_id.is_empty())
            .count(),
        pending_approvals: approvals.len(),
        today_completed_tasks: today_cnt,
        history_completed_tasks: hist_cnt,
        uptime_seconds: up_secs,
        uptime_display: format_uptime(up_secs),
        recent_history: history,
        active_jobs: st.coord.list_active_jobs(),
    }))
}

async fn get_dashboard_media(State(st): State<ApiState>) -> ApiResult<DashboardMediaResp> {
    let cfg = st.coord.db.load_config().map_err(internal_err)?;
    let (emby_summaries, latest_items, title_poster_map) = st
        .coord
        .dispatcher
        .fetch_emby_dashboard_snapshot(&cfg.emby_servers, 16)
        .await;

    let (mut recent_added, mut recent_deleted, (today_added_count, today_deleted_count)) = st
        .coord
        .db
        .run_blocking(|db| {
            let recent_added = db.list_media_activities(&["added", "updated"], 20)?;
            let recent_deleted =
                db.list_media_activities(&["deleted", "folder_deleted", "spared"], 20)?;
            let counts = db.count_today_media_activities()?;
            Ok((recent_added, recent_deleted, counts))
        })
        .await
        .map_err(internal_err)?;

    for rec in recent_added.iter_mut().chain(recent_deleted.iter_mut()) {
        let key = IntegrationDispatcher::normalize_media_title_key(&rec.media_title);
        if let Some((poster, web_url)) = title_poster_map.get(&key) {
            rec.poster_url = Some(poster.clone());
            rec.emby_web_url = web_url.clone();
        }
    }

    Ok(Json(DashboardMediaResp {
        emby_connected: !emby_summaries.is_empty(),
        emby_summaries,
        latest_items,
        recent_added,
        recent_deleted,
        today_added_count,
        today_deleted_count,
    }))
}

async fn proxy_emby_poster(
    State(st): State<ApiState>,
    AxumPath((server_id, item_id)): AxumPath<(String, String)>,
) -> Response {
    let cfg = match st.coord.db.load_config() {
        Ok(c) => c,
        Err(_) => return StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    };
    let Some(srv) = cfg.emby_servers.iter().find(|s| s.id == server_id) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    match st.coord.dispatcher.proxy_emby_poster(srv, &item_id).await {
        Ok((bytes, ctype)) => (
            [
                (header::CONTENT_TYPE, ctype),
                (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
                (
                    header::CACHE_CONTROL,
                    "private, max-age=3600, stale-while-revalidate=600",
                ),
            ],
            bytes,
        )
            .into_response(),
        Err(_) => StatusCode::NOT_FOUND.into_response(),
    }
}

async fn get_system_status(State(st): State<ApiState>) -> ApiResult<serde_json::Value> {
    let up_secs = st.coord.started_at.elapsed().as_secs();
    let buffered_logs = st.coord.get_buffered_logs().len();
    match st.coord.db.count_completed_runs().await {
        Ok((today_cnt, hist_cnt)) => Ok(Json(json!({
            "status": "online",
            "db_ok": true,
            "version": env!("CARGO_PKG_VERSION"),
            "uptime_seconds": up_secs,
            "uptime_display": format_uptime(up_secs),
            "today_completed_tasks": today_cnt,
            "history_completed_tasks": hist_cnt,
            "buffered_logs": buffered_logs,
        }))),
        Err(err) => {
            tracing::error!("get_system_status failed to query SQLite: {}", err);
            Err((
                StatusCode::SERVICE_UNAVAILABLE,
                Json(json!({
                    "status": "degraded",
                    "db_ok": false,
                    "error": "Database unavailable",
                    "version": env!("CARGO_PKG_VERSION"),
                    "uptime_seconds": up_secs,
                    "uptime_display": format_uptime(up_secs),
                    "today_completed_tasks": 0,
                    "history_completed_tasks": 0,
                    "buffered_logs": buffered_logs,
                })),
            ))
        }
    }
}

fn redact_account(mut acc: GoogleAccount) -> GoogleAccount {
    acc.email = mask_email(&acc.email);
    acc.client_id.clear();
    acc.client_secret.clear();
    acc.refresh_token.clear();
    acc.sa_private_key.clear();
    acc
}

fn is_sensitive_header_name(name: &str) -> bool {
    let lower = name.trim().to_ascii_lowercase();
    matches!(
        lower.as_str(),
        "authorization" | "proxy-authorization" | "cookie" | "set-cookie"
    ) || lower.contains("token")
        || lower.contains("secret")
        || lower.contains("key")
        || lower.contains("auth")
        || lower.contains("password")
        || lower.contains("passwd")
        || lower.contains("credential")
        || lower.contains("bearer")
        || lower.contains("signature")
}

fn redact_sensitive_headers(headers: &mut HashMap<String, String>) {
    for (k, v) in headers.iter_mut() {
        if is_sensitive_header_name(k) {
            v.clear();
        }
    }
}

fn merge_preserved_headers(
    incoming: &mut HashMap<String, String>,
    existing: &HashMap<String, String>,
) {
    for (k, v) in incoming.iter_mut() {
        if is_sensitive_header_name(k) && v.trim().is_empty() {
            if let Some(prev) = existing.get(k).or_else(|| {
                existing
                    .iter()
                    .find(|(ek, _)| ek.eq_ignore_ascii_case(k))
                    .map(|(_, ev)| ev)
            }) {
                *v = prev.clone();
            }
        }
    }
}

fn redact_proxy_url(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    match url::Url::parse(trimmed) {
        Ok(mut parsed) => {
            if parsed.password().is_none() && parsed.username().is_empty() {
                return trimmed.to_string();
            }
            let _ = parsed.set_password(None);
            let _ = parsed.set_username("");
            let mut out = parsed.to_string();
            if !trimmed.ends_with('/')
                && parsed.path() == "/"
                && parsed.query().is_none()
                && parsed.fragment().is_none()
                && out.ends_with('/')
            {
                out.pop();
            }
            out
        }
        Err(_) => {
            if trimmed.contains('@') {
                String::new()
            } else {
                trimmed.to_string()
            }
        }
    }
}

fn merge_preserved_proxy_url(incoming: &str, existing: &str) -> String {
    let inc_trimmed = incoming.trim();
    if inc_trimmed.is_empty() {
        return String::new();
    }
    if !existing.trim().is_empty() && inc_trimmed == redact_proxy_url(existing).trim() {
        return existing.to_string();
    }
    incoming.to_string()
}

const DEFAULT_WECHAT_PROXY_URL: &str = "https://qyapi.weixin.qq.com";

fn normalized_http_origin(raw: &str) -> Option<(String, String, u16)> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.chars().any(|c| c.is_control()) {
        return None;
    }
    let parsed = url::Url::parse(trimmed).ok()?;
    let scheme = parsed.scheme();
    if !matches!(scheme, "http" | "https") {
        return None;
    }
    let host = parsed.host_str()?.trim();
    if host.is_empty() {
        return None;
    }
    let port = parsed
        .port()
        .unwrap_or(if scheme == "https" { 443 } else { 80 });
    Some((scheme.to_string(), host.to_ascii_lowercase(), port))
}

fn target_origin_matches(incoming: &str, existing: &str) -> bool {
    match (
        normalized_http_origin(incoming),
        normalized_http_origin(existing),
    ) {
        (Some(inc), Some(ext)) => inc == ext,
        _ => false,
    }
}

fn effective_wechat_proxy_url(raw: &str) -> &str {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        DEFAULT_WECHAT_PROXY_URL
    } else {
        trimmed
    }
}

fn wechat_origin_matches(incoming_proxy_url: &str, existing_proxy_url: &str) -> bool {
    target_origin_matches(
        effective_wechat_proxy_url(incoming_proxy_url),
        effective_wechat_proxy_url(existing_proxy_url),
    )
}

fn redact_workflow_node_headers(wf: &mut WorkflowDefinition) {
    for node in &mut wf.nodes {
        if let Some(headers) = node
            .config
            .get_mut("headers")
            .and_then(|v| v.as_object_mut())
        {
            for (k, v) in headers.iter_mut() {
                if is_sensitive_header_name(k) {
                    *v = serde_json::Value::String(String::new());
                }
            }
        }
    }
}

fn workflow_node_same_origin(
    incoming_cfg: &serde_json::Value,
    existing_cfg: &serde_json::Value,
) -> bool {
    let Some(inc_url) = incoming_cfg.get("url").and_then(|v| v.as_str()) else {
        return false;
    };
    let Some(prev_url) = existing_cfg.get("url").and_then(|v| v.as_str()) else {
        return false;
    };
    target_origin_matches(inc_url, prev_url)
}

fn merge_preserved_workflow_node_headers(
    incoming: &mut WorkflowDefinition,
    existing: &WorkflowDefinition,
) {
    for node in &mut incoming.nodes {
        let Some(prev) = existing.nodes.iter().find(|n| n.id == node.id) else {
            continue;
        };
        if !workflow_node_same_origin(&node.config, &prev.config) {
            continue;
        }
        let Some(prev_headers) = prev.config.get("headers").and_then(|v| v.as_object()) else {
            continue;
        };
        let Some(inc_headers) = node
            .config
            .get_mut("headers")
            .and_then(|v| v.as_object_mut())
        else {
            continue;
        };
        for (k, v) in inc_headers.iter_mut() {
            if is_sensitive_header_name(k) && v.as_str().is_some_and(|s| s.trim().is_empty()) {
                if let Some(prev_val) =
                    prev_headers.get(k).and_then(|ev| ev.as_str()).or_else(|| {
                        prev_headers
                            .iter()
                            .find(|(ek, _)| ek.eq_ignore_ascii_case(k))
                            .and_then(|(_, ev)| ev.as_str())
                    })
                {
                    *v = serde_json::Value::String(prev_val.to_string());
                }
            }
        }
    }
}

fn redact_workflow(mut wf: WorkflowDefinition) -> WorkflowDefinition {
    wf.webhook_token.clear();
    redact_workflow_node_headers(&mut wf);
    wf
}

fn redact_config(mut cfg: AppConfig) -> AppConfig {
    cfg.auth.password.clear();
    cfg.auth.api_token.clear();
    cfg.oauth_draft.client_id.clear();
    cfg.oauth_draft.client_secret.clear();
    cfg.server.metrics_token.clear();
    cfg.server.gd_webhook_secret.clear();
    cfg.google.proxy_url = redact_proxy_url(&cfg.google.proxy_url);
    cfg.emby_webhook.callback_secret.clear();
    cfg.telegram.bot_token.clear();
    cfg.wechat.appsecret.clear();
    cfg.wechat.bot_webhook_key.clear();
    redact_sensitive_headers(&mut cfg.custom_notify.headers);
    for srv in &mut cfg.emby_servers {
        srv.api_key.clear();
    }
    for rc in &mut cfg.rclone_targets {
        rc.password.clear();
        rc.clear_password = false;
    }
    for al in &mut cfg.alist_targets {
        al.token.clear();
    }
    for wh in &mut cfg.outbound_webhooks {
        wh.secret.clear();
        wh.clear_secret = false;
        redact_sensitive_headers(&mut wh.headers);
    }
    cfg
}

fn merge_oauth_draft_secrets(mut draft: OAuthAppDraft, existing: &OAuthAppDraft) -> OAuthAppDraft {
    if draft.client_id.trim().is_empty() {
        draft.client_id = existing.client_id.clone();
    }
    if draft.client_secret.trim().is_empty() {
        draft.client_secret = existing.client_secret.clone();
    }
    draft
}

async fn resolve_oauth_draft_secrets(
    st: &ApiState,
    mut draft: OAuthAppDraft,
    existing: &OAuthAppDraft,
) -> OAuthAppDraft {
    let target_id = draft.target_account_id.trim().to_string();
    let source_id = if !target_id.is_empty() {
        target_id.clone()
    } else {
        draft.reuse_account_id.trim().to_string()
    };
    if !source_id.is_empty() {
        if let Ok(Some(src)) = st.coord.db.get_account(&source_id).await {
            if !src.is_service_account() {
                if draft.client_id.trim().is_empty() && !src.client_id.trim().is_empty() {
                    draft.client_id = src.client_id;
                }
                if draft.client_secret.trim().is_empty() && !src.client_secret.trim().is_empty() {
                    draft.client_secret = src.client_secret;
                }
                if !target_id.is_empty()
                    && draft.login_hint.trim().is_empty()
                    && !src.email.trim().is_empty()
                {
                    draft.login_hint = src.email;
                }
            }
        }
    }
    merge_oauth_draft_secrets(draft, existing)
}

fn merge_preserved_config_secrets(mut incoming: AppConfig, existing: &AppConfig) -> AppConfig {
    let auth_enabled_transition = !existing.auth.enabled && incoming.auth.enabled;
    let username_changed = incoming.auth.username != existing.auth.username;
    let password_changed = if incoming.auth.password.trim().is_empty() {
        incoming.auth.password = existing.auth.password.clone();
        false
    } else if is_password_hashed(&incoming.auth.password)
        && incoming.auth.password == existing.auth.password
    {
        false
    } else {
        incoming.auth.password = hash_password(&incoming.auth.password);
        true
    };

    let should_rotate_token = auth_enabled_transition || username_changed || password_changed;
    if should_rotate_token {
        if incoming.auth.api_token.trim().is_empty()
            || incoming.auth.api_token == existing.auth.api_token
        {
            incoming.auth.api_token = Uuid::new_v4().to_string();
        }
    } else {
        if incoming.auth.api_token.trim().is_empty() {
            incoming.auth.api_token = existing.auth.api_token.clone();
        }
        if incoming.auth.api_token.trim().is_empty() {
            incoming.auth.api_token = Uuid::new_v4().to_string();
        }
    }
    incoming.oauth_draft = merge_oauth_draft_secrets(incoming.oauth_draft, &existing.oauth_draft);
    if incoming.server.gd_webhook_secret.trim().is_empty() {
        incoming.server.gd_webhook_secret = existing.server.gd_webhook_secret.clone();
    }
    if incoming.server.gd_webhook_secret.trim().is_empty() {
        incoming.server.gd_webhook_secret = Uuid::new_v4().simple().to_string();
    }
    incoming.google.proxy_url =
        merge_preserved_proxy_url(&incoming.google.proxy_url, &existing.google.proxy_url);
    if incoming.emby_webhook.callback_secret.trim().is_empty() {
        incoming.emby_webhook.callback_secret = existing.emby_webhook.callback_secret.clone();
    }
    if incoming.emby_webhook.callback_secret.trim().is_empty() {
        incoming.emby_webhook.callback_secret = Uuid::new_v4().simple().to_string();
    }
    if incoming.server.metrics_token.trim().is_empty() {
        incoming.server.metrics_token = existing.server.metrics_token.clone();
    }
    if incoming.telegram.bot_token.trim().is_empty() {
        incoming.telegram.bot_token = existing.telegram.bot_token.clone();
    }
    if wechat_origin_matches(&incoming.wechat.proxy_url, &existing.wechat.proxy_url) {
        if incoming.wechat.appsecret.trim().is_empty() {
            incoming.wechat.appsecret = existing.wechat.appsecret.clone();
        }
        if incoming.wechat.bot_webhook_key.trim().is_empty() {
            incoming.wechat.bot_webhook_key = existing.wechat.bot_webhook_key.clone();
        }
    }
    if target_origin_matches(&incoming.custom_notify.url, &existing.custom_notify.url) {
        merge_preserved_headers(
            &mut incoming.custom_notify.headers,
            &existing.custom_notify.headers,
        );
    }

    for srv in &mut incoming.emby_servers {
        if srv.api_key.trim().is_empty() {
            if let Some(prev) = existing.emby_servers.iter().find(|e| e.id == srv.id) {
                if target_origin_matches(&srv.host, &prev.host) {
                    srv.api_key = prev.api_key.clone();
                }
            }
        }
    }
    for rc in &mut incoming.rclone_targets {
        if rc.clear_password {
            rc.password.clear();
        } else if rc.password.trim().is_empty() {
            if let Some(prev) = existing.rclone_targets.iter().find(|e| e.id == rc.id) {
                if target_origin_matches(&rc.host, &prev.host) {
                    rc.password = prev.password.clone();
                }
            }
        }
        rc.clear_password = false;
    }
    for al in &mut incoming.alist_targets {
        if al.token.trim().is_empty() {
            if let Some(prev) = existing.alist_targets.iter().find(|e| e.id == al.id) {
                if target_origin_matches(&al.host, &prev.host) {
                    al.token = prev.token.clone();
                }
            }
        }
    }
    for wh in &mut incoming.outbound_webhooks {
        if wh.clear_secret {
            wh.secret.clear();
        }
        if let Some(prev) = existing.outbound_webhooks.iter().find(|e| e.id == wh.id) {
            if target_origin_matches(&wh.url, &prev.url) {
                if !wh.clear_secret && wh.secret.trim().is_empty() {
                    wh.secret = prev.secret.clone();
                }
                merge_preserved_headers(&mut wh.headers, &prev.headers);
            }
        }
        wh.clear_secret = false;
    }
    incoming
}

fn validate_http_url_optional(field: &str, raw: &str) -> Result<(), String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(());
    }
    if trimmed.chars().any(|c| c.is_control()) {
        return Err(format!("{} contains invalid control characters", field));
    }
    let parsed = url::Url::parse(trimmed)
        .map_err(|_| format!("{} must be a valid http:// or https:// URL", field))?;
    match parsed.scheme() {
        "http" | "https" => {}
        scheme => {
            return Err(format!(
                "{} has unsupported URL scheme '{}' (only http and https are permitted)",
                field, scheme
            ));
        }
    }
    if parsed
        .host_str()
        .map(|h| h.trim().is_empty())
        .unwrap_or(true)
    {
        return Err(format!("{} must include a valid host", field));
    }
    Ok(())
}

fn validate_proxy_url_optional(
    field: &str,
    raw: &str,
    policy: &crate::outbound::OutboundPolicy,
) -> Result<(), String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(());
    }
    policy
        .validate_proxy_url(trimmed)
        .map(|_| ())
        .map_err(|e| format!("{}: {}", field, e))
}

fn validate_safe_path_no_traversal(
    field: &str,
    raw: &str,
    allow_empty: bool,
) -> Result<(), String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        if allow_empty {
            return Ok(());
        }
        return Err(format!("{} must not be empty", field));
    }
    if trimmed.contains('\0') || trimmed.chars().any(|c| c.is_control()) {
        return Err(format!("{} contains invalid control characters", field));
    }
    let normalized = trimmed.replace('\\', "/");
    for comp in Path::new(&normalized).components() {
        if matches!(comp, std::path::Component::ParentDir) {
            return Err(format!("{} must not contain '..' path traversal", field));
        }
    }
    Ok(())
}

fn validate_strm_base_url_optional(field: &str, raw: &str) -> Result<(), String> {
    if raw.trim().is_empty() {
        return Ok(());
    }
    if raw.contains('\0') || raw.chars().any(|c| c.is_control()) {
        return Err(format!("{} contains invalid control characters", field));
    }
    Ok(())
}

fn validate_app_config(cfg: &AppConfig) -> Result<(), String> {
    if !cfg.google.qps_limit.is_finite()
        || cfg.google.qps_limit < 0.1
        || cfg.google.qps_limit > 1000.0
    {
        return Err("google.qps_limit must be between 0.1 and 1000.0".to_string());
    }
    if cfg.google.list_delay_ms > 60_000 {
        return Err("google.list_delay_ms must be <= 60000".to_string());
    }
    if cfg.server.debounce_seconds > 86_400 {
        return Err("server.debounce_seconds must be <= 86400".to_string());
    }
    if cfg.server.rclone_wait_seconds > 3_600 {
        return Err("server.rclone_wait_seconds must be <= 3600".to_string());
    }
    if cfg.server.fallback_poll_minutes > 43_200 {
        return Err("server.fallback_poll_minutes must be <= 43200".to_string());
    }
    if cfg.logging.log_max_size_mb > 10_240
        || (cfg.logging.log_save_enabled && cfg.logging.log_max_size_mb == 0)
    {
        return Err(
            "logging.log_max_size_mb must be between 1 and 10240 when log_save_enabled is true"
                .to_string(),
        );
    }
    if cfg.logging.retention_days > 3_650
        || (cfg.logging.cleanup_enabled && cfg.logging.retention_days == 0)
    {
        return Err(
            "logging.retention_days must be between 1 and 3650 when cleanup_enabled is true"
                .to_string(),
        );
    }
    let cleanup_cron = cfg.logging.cleanup_cron.trim();
    if cfg.logging.cleanup_enabled || !cleanup_cron.is_empty() {
        crate::workflow::validate_cron_expr(cleanup_cron)
            .map_err(|e| format!("日志清理 Cron 表达式无效: {}", e))?;
    }
    if cfg.strm_defaults.default_min_video_size_mb > 1_048_576 {
        return Err("strm_defaults.default_min_video_size_mb must be <= 1048576".to_string());
    }

    let outbound_policy = crate::outbound::OutboundPolicy::from_config_and_env(
        cfg.server.block_private_outbound,
        &cfg.server.outbound_allowlist,
    );
    validate_http_url_optional("server.public_url", &cfg.server.public_url)?;
    validate_proxy_url_optional("google.proxy_url", &cfg.google.proxy_url, &outbound_policy)?;
    validate_strm_base_url_optional(
        "strm_defaults.default_cloud_base_url",
        &cfg.strm_defaults.default_cloud_base_url,
    )?;
    validate_http_url_optional("wechat.proxy_url", &cfg.wechat.proxy_url)?;
    validate_http_url_optional("custom_notify.url", &cfg.custom_notify.url)?;

    for (idx, srv) in cfg.emby_servers.iter().enumerate() {
        validate_http_url_optional(&format!("emby_servers[{}].host", idx), &srv.host)?;
        validate_http_url_optional(
            &format!("emby_servers[{}].public_host", idx),
            &srv.public_host,
        )?;
    }
    for (idx, rc) in cfg.rclone_targets.iter().enumerate() {
        validate_http_url_optional(&format!("rclone_targets[{}].host", idx), &rc.host)?;
    }
    for (idx, al) in cfg.alist_targets.iter().enumerate() {
        validate_http_url_optional(&format!("alist_targets[{}].host", idx), &al.host)?;
    }
    for (idx, wh) in cfg.outbound_webhooks.iter().enumerate() {
        validate_http_url_optional(&format!("outbound_webhooks[{}].url", idx), &wh.url)?;
    }
    for (idx, rule) in cfg.mount_checks.iter().enumerate() {
        validate_safe_path_no_traversal(
            &format!("mount_checks[{}].sign_file", idx),
            &rule.sign_file,
            true,
        )?;
        validate_http_url_optional(
            &format!("mount_checks[{}].sign_file_url", idx),
            &rule.sign_file_url,
        )?;
    }

    validate_safe_path_no_traversal(
        "strm_defaults.default_strm_output_root",
        &cfg.strm_defaults.default_strm_output_root,
        true,
    )?;
    validate_safe_path_no_traversal("logging.log_dir", &cfg.logging.log_dir, true)?;
    for (idx, root) in cfg.file_manager_roots.iter().enumerate() {
        validate_safe_path_no_traversal(
            &format!("file_manager_roots[{}].path", idx),
            &root.path,
            false,
        )?;
    }

    Ok(())
}

fn validate_sync_task(task: &SyncTask) -> Result<(), String> {
    if !task.max_delete_ratio.is_finite()
        || task.max_delete_ratio < 0.0
        || task.max_delete_ratio > 1.0
    {
        return Err("max_delete_ratio must be between 0.0 and 1.0".to_string());
    }
    if task.max_delete_count > 1_000_000 {
        return Err("max_delete_count must be <= 1000000".to_string());
    }
    if task.num_threads > 512 {
        return Err("num_threads must be <= 512".to_string());
    }
    if task.meta_download_cap > 512 {
        return Err("meta_download_cap must be <= 512".to_string());
    }
    if task.meta_upload_streams > 512 {
        return Err("meta_upload_streams must be <= 512".to_string());
    }
    if task.meta_upload_cap > 512 {
        return Err("meta_upload_cap must be <= 512".to_string());
    }
    if task.poll_interval_seconds > 2_592_000 {
        return Err("poll_interval_seconds must be <= 2592000".to_string());
    }
    if task.full_sync_interval_hours > 8_760 {
        return Err("full_sync_interval_hours must be <= 8760".to_string());
    }
    if task.min_video_size_mb > 1_048_576 {
        return Err("min_video_size_mb must be <= 1048576".to_string());
    }

    validate_safe_path_no_traversal("strm_output_dir", &task.strm_output_dir, false)?;
    validate_safe_path_no_traversal("local_mount_root", &task.local_mount_root, true)?;
    validate_safe_path_no_traversal("cloud_monitor_path", &task.cloud_monitor_path, true)?;
    validate_strm_base_url_optional("cloud_base_url", &task.cloud_base_url)?;

    for (idx, m) in task.folder_mappings.iter().enumerate() {
        validate_safe_path_no_traversal(
            &format!("folder_mappings[{}].cloud_path", idx),
            &m.cloud_path,
            true,
        )?;
        validate_safe_path_no_traversal(
            &format!("folder_mappings[{}].strm_sub_dir", idx),
            &m.strm_sub_dir,
            true,
        )?;
        validate_safe_path_no_traversal(
            &format!("folder_mappings[{}].local_mount_path", idx),
            &m.local_mount_path,
            true,
        )?;
    }

    Ok(())
}

async fn get_config(State(st): State<ApiState>) -> ApiResult<AppConfig> {
    let cfg = st.coord.db.load_config().map_err(internal_err)?;
    Ok(Json(redact_config(cfg)))
}

async fn put_config(
    State(st): State<ApiState>,
    Json(incoming): Json<AppConfig>,
) -> ApiResult<AppConfig> {
    let existing = st.coord.db.load_config().map_err(internal_err)?;
    let cfg = merge_preserved_config_secrets(incoming, &existing);
    validate_app_config(&cfg).map_err(|msg| err_resp(StatusCode::BAD_REQUEST, msg))?;

    for root in &cfg.file_manager_roots {
        if !root.path.trim().is_empty() {
            filemanager::validate_configured_local_root(&st.coord, &root.path, false)
                .map_err(fm_err)?;
        }
    }
    let new_default_strm = cfg.strm_defaults.default_strm_output_root.trim();
    if !new_default_strm.is_empty() {
        let unchanged_default =
            new_default_strm == existing.strm_defaults.default_strm_output_root.trim();
        if !unchanged_default {
            filemanager::validate_configured_local_root(&st.coord, new_default_strm, false)
                .map_err(fm_err)?;
        } else {
            let p = std::path::Path::new(new_default_strm);
            if filemanager::is_protected_system_path(p) || filemanager::is_in_data_dir(&st.coord, p)
            {
                return Err(err_resp(
                    StatusCode::FORBIDDEN,
                    format!(
                        "{}禁止将受保护的系统目录或数据目录 '{}' 设为默认 STRM 输出目录",
                        filemanager::ACCESS_DENIED_PREFIX,
                        new_default_strm
                    ),
                ));
            }
        }
    }
    let new_log_dir = cfg.logging.log_dir.trim();
    if !new_log_dir.is_empty() {
        let unchanged_log_dir = new_log_dir == existing.logging.log_dir.trim();
        if !unchanged_log_dir {
            filemanager::validate_log_dir(&st.coord, new_log_dir).map_err(fm_err)?;
        } else {
            let p = std::path::Path::new(new_log_dir);
            if filemanager::is_direct_symlink(p)
                || filemanager::is_protected_system_path(p)
                || filemanager::is_in_data_dir(&st.coord, p)
            {
                return Err(err_resp(
                    StatusCode::FORBIDDEN,
                    format!(
                        "{}禁止将受保护的系统目录、数据目录或符号链接 '{}' 设为日志目录",
                        filemanager::ACCESS_DENIED_PREFIX,
                        new_log_dir
                    ),
                ));
            }
        }
    }
    let mount_policy = filemanager::MountSignFilePolicy::from_coordinator(&st.coord);
    let mut mount_sign_files_to_probe: Vec<String> = Vec::new();
    for rule in &cfg.mount_checks {
        let sign_file = rule.sign_file.trim();
        if sign_file.is_empty() {
            continue;
        }
        filemanager::validate_mount_sign_file_lexical(&mount_policy, sign_file).map_err(fm_err)?;
        if !rule.enabled {
            continue;
        }
        let unchanged_enabled = existing
            .mount_checks
            .iter()
            .any(|prev| prev.enabled && prev.sign_file.trim() == sign_file);
        if !unchanged_enabled && !mount_sign_files_to_probe.iter().any(|p| p == sign_file) {
            mount_sign_files_to_probe.push(sign_file.to_string());
        }
    }
    if !mount_sign_files_to_probe.is_empty() {
        let policy_bg = mount_policy.clone();
        let validation_res = tokio::time::timeout(
            std::time::Duration::from_secs(12),
            tokio::task::spawn_blocking(move || -> anyhow::Result<()> {
                for sf in &mount_sign_files_to_probe {
                    filemanager::validate_mount_sign_file_with_policy(&policy_bg, sf)?;
                }
                Ok(())
            }),
        )
        .await;
        match validation_res {
            Ok(Ok(Ok(()))) => {}
            Ok(Ok(Err(e))) => return Err(fm_err(e)),
            Ok(Err(join_err)) => {
                return Err(internal_err(anyhow::anyhow!(
                    "挂载标志文件校验任务异常: {}",
                    join_err
                )));
            }
            Err(_) => {
                return Err(err_resp(
                    StatusCode::BAD_REQUEST,
                    "挂载标志文件校验超时（12s，疑似挂载卡死）",
                ));
            }
        }
    }

    st.coord
        .gdrive
        .reconfigure(
            &cfg.google.proxy_url,
            cfg.google.qps_limit,
            cfg.server.block_private_outbound,
            &cfg.server.outbound_allowlist,
        )
        .map_err(internal_err)?;
    st.coord.dispatcher.update_outbound_policy(
        cfg.server.block_private_outbound,
        &cfg.server.outbound_allowlist,
    );
    st.coord.db.save_config(&cfg).await.map_err(internal_err)?;
    st.coord.update_logging_config(cfg.logging.clone());
    if cfg.auth.api_token != existing.auth.api_token
        || cfg.auth.password != existing.auth.password
        || cfg.auth.username != existing.auth.username
        || (!existing.auth.enabled && cfg.auth.enabled)
    {
        st.auth_sessions.lock().clear();
    }
    st.coord
        .emit_log("INFO", "Config", "系统配置与插件参数已保存生效");
    Ok(Json(redact_config(cfg)))
}

// ---------------- OAuth Online Authorization Studio ----------------
async fn generate_oauth_url(
    State(st): State<ApiState>,
    Json(draft): Json<OAuthAppDraft>,
) -> ApiResult<serde_json::Value> {
    let mut cfg = st.coord.db.load_config().map_err(internal_err)?;
    let draft = resolve_oauth_draft_secrets(&st, draft, &cfg.oauth_draft).await;
    if draft.client_id.trim().is_empty() || draft.client_secret.trim().is_empty() {
        return Err(err_resp(
            StatusCode::BAD_REQUEST,
            "请先填写 Google OAuth Client ID 与 Client Secret（或选择复用已有 OAuth 账号凭证）",
        ));
    }
    let is_reauth = !draft.target_account_id.trim().is_empty();
    // Only persist global draft for normal "Add new OAuth account" flow; never pollute it with target_account_id
    if !is_reauth {
        cfg.oauth_draft = draft.clone();
        st.coord.db.save_config(&cfg).await.map_err(internal_err)?;
    }

    let state_token = Uuid::new_v4().simple().to_string();
    let now = Utc::now();
    {
        let mut states = st.oauth_states.lock();
        insert_oauth_state(&mut states, state_token.clone(), draft.clone(), now);
    }

    let resolved_scope =
        GoogleDriveHub::resolve_oauth_scopes(&draft.scope_mode, &draft.custom_scopes);
    let url = GoogleDriveHub::build_oauth_authorize_url_with_options(
        &draft.client_id,
        &draft.redirect_uri,
        &draft.scope_mode,
        &draft.custom_scopes,
        &draft.login_hint,
        &state_token,
    )
    .map_err(internal_err)?;

    st.coord.emit_log(
        "INFO",
        "OAuth",
        if is_reauth {
            format!(
                "已为账号 {} 生成原位重新授权链接 (scopes={})",
                draft.target_account_id, resolved_scope
            )
        } else {
            format!(
                "已生成 Google OAuth 在线授权跳转链接 (scope={})",
                draft.scope_mode
            )
        },
    );
    Ok(Json(json!({
        "url": url,
        "state": state_token,
        "resolved_scope": resolved_scope
    })))
}

#[derive(Deserialize)]
struct OAuthCallbackQuery {
    #[serde(default)]
    code: String,
    #[serde(default)]
    state: String,
    #[serde(default)]
    error: String,
}

const OAUTH_CALLBACK_CSP: &str =
    "default-src 'none'; style-src 'unsafe-inline'; base-uri 'none'; frame-ancestors 'none'";

fn escape_html(input: &str) -> String {
    let mut escaped = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            '"' => escaped.push_str("&quot;"),
            '\'' => escaped.push_str("&#x27;"),
            _ => escaped.push(ch),
        }
    }
    escaped
}

fn oauth_callback_html_response(status: StatusCode, body: impl Into<String>) -> Response {
    (
        status,
        [
            (header::CONTENT_SECURITY_POLICY, OAUTH_CALLBACK_CSP),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        ],
        Html(body.into()),
    )
        .into_response()
}

fn render_oauth_success_html(is_reauth: bool, name: &str, email: &str) -> String {
    format!(
        "<!doctype html><html><head><meta charset='utf-8'><meta http-equiv=\"refresh\" content=\"2;url=/\"><title>授权成功</title></head>
            <body style='font-family:system-ui;background:#09090b;color:#f4f4f5;display:flex;align-items:center;justify-content:center;height:100vh;margin:0'>
              <div style='background:#18181b;border:1px solid #27272a;padding:32px;border-radius:16px;max-width:440px;text-align:center'>
                <div style='font-size:38px;margin-bottom:12px'>🎉</div>
                <h2 style='margin:0 0 8px;font-size:18px'>{}</h2>
                <p style='color:#a1a1aa;font-size:13px;margin:0 0 20px'>{}：<b>{}</b> ({})</p>
                <a href='/' style='display:inline-block;background:#4f46e5;color:#fff;text-decoration:none;padding:10px 24px;border-radius:8px;font-size:13px'>正在自动返回 StrmFlow 控制台...</a>
              </div>
            </body></html>",
        if is_reauth {
            "Google 重新授权成功！"
        } else {
            "Google 在线授权成功！"
        },
        if is_reauth {
            "已原位更新账号权限与令牌"
        } else {
            "已保存账号"
        },
        escape_html(name),
        escape_html(email)
    )
}

async fn handle_oauth_callback(
    State(st): State<ApiState>,
    Query(q): Query<OAuthCallbackQuery>,
) -> Response {
    if !q.error.is_empty() {
        return oauth_callback_html_response(
            StatusCode::OK,
            format!(
                "<html><body style='font-family:sans-serif;padding:40px'><h2>❌ Google 授权被拒绝: {}</h2><a href='/'>返回控制台</a></body></html>",
                escape_html(&q.error)
            ),
        );
    }
    if q.code.is_empty() {
        return oauth_callback_html_response(
            StatusCode::BAD_REQUEST,
            "<html><head><meta charset='utf-8'></head><body style='font-family:sans-serif;padding:40px'><h2>❌ 缺少授权码 code 参数</h2><a href='/'>返回控制台</a></body></html>",
        );
    }

    let state_key = q.state.trim();
    if state_key.is_empty() {
        return oauth_callback_html_response(
            StatusCode::BAD_REQUEST,
            "<html><head><meta charset='utf-8'></head><body style='font-family:sans-serif;padding:40px'><h2>❌ 无效或缺少 OAuth state 参数</h2><p>请返回 StrmFlow 控制台重新发起授权。</p><a href='/'>返回控制台</a></body></html>",
        );
    }

    let now = Utc::now();
    let pending = {
        let mut states = st.oauth_states.lock();
        prune_oauth_states(&mut states, now, MAX_OAUTH_STATES);
        states.remove(state_key)
    };

    let Some(pending) = pending else {
        return oauth_callback_html_response(
            StatusCode::BAD_REQUEST,
            "<html><head><meta charset='utf-8'></head><body style='font-family:sans-serif;padding:40px'><h2>❌ OAuth 授权状态无效、已过期或已被使用</h2><p>请返回 StrmFlow 控制台重新发起授权。</p><a href='/'>返回控制台</a></body></html>",
        );
    };
    let draft = pending.draft;

    let is_reauth = !draft.target_account_id.trim().is_empty();
    match finish_oauth_exchange(&st, &draft, &q.code).await {
        Ok(acc) => oauth_callback_html_response(
            StatusCode::OK,
            render_oauth_success_html(is_reauth, &acc.name, &acc.email),
        ),
        Err(e) => oauth_callback_html_response(
            StatusCode::OK,
            format!(
                "<html><head><meta charset='utf-8'></head><body style='font-family:sans-serif;padding:40px'><h2>❌ OAuth 令牌交换失败</h2><pre>{}</pre><a href='/'>返回控制台重试</a></body></html>",
                escape_html(&e.to_string())
            ),
        ),
    }
}

#[derive(Deserialize)]
struct ManualCodeExchangeReq {
    pub code_or_url: String,
    pub draft: Option<OAuthAppDraft>,
}

fn parse_manual_oauth_code_and_state(
    raw: &str,
) -> Result<(String, Option<String>), (StatusCode, Json<serde_json::Value>)> {
    if raw.starts_with("http://") || raw.starts_with("https://") {
        let u = url::Url::parse(raw).map_err(internal_err)?;
        let code = u
            .query_pairs()
            .find(|(k, _)| k == "code")
            .map(|(_, v)| v.to_string())
            .ok_or_else(|| err_resp(StatusCode::BAD_REQUEST, "回调 URL 中未找到 code= 参数"))?;
        let state = u
            .query_pairs()
            .find(|(k, _)| k == "state")
            .map(|(_, v)| v.trim().to_string())
            .filter(|s| !s.is_empty());
        Ok((code, state))
    } else {
        Ok((raw.to_string(), None))
    }
}

async fn exchange_oauth_code_manual(
    State(st): State<ApiState>,
    Json(req): Json<ManualCodeExchangeReq>,
) -> ApiResult<GoogleAccount> {
    let raw = req.code_or_url.trim();
    let (extracted_code, extracted_state) = parse_manual_oauth_code_and_state(raw)?;

    if let Some(state_key) = extracted_state.as_deref() {
        let now = Utc::now();
        let mut states = st.oauth_states.lock();
        prune_oauth_states(&mut states, now, MAX_OAUTH_STATES);
        states.remove(state_key);
    }

    let existing_draft = st.coord.db.load_config().map_err(internal_err)?.oauth_draft;
    let draft = match req.draft {
        Some(d) => resolve_oauth_draft_secrets(&st, d, &existing_draft).await,
        None => existing_draft,
    };
    let acc = finish_oauth_exchange(&st, &draft, &extracted_code)
        .await
        .map_err(internal_err)?;
    Ok(Json(redact_account(acc)))
}

fn scope_has_drive_write(scope_str: &str, scope_mode: &str, custom_scopes: &[String]) -> bool {
    let has_full_drive = |s: &str| {
        s.split_whitespace()
            .any(|tok| tok.eq_ignore_ascii_case("https://www.googleapis.com/auth/drive"))
    };
    if !scope_str.trim().is_empty() {
        return has_full_drive(scope_str);
    }
    if !custom_scopes.is_empty() {
        return custom_scopes.iter().any(|s| has_full_drive(s));
    }
    matches!(scope_mode, "readwrite" | "full_admin_all")
}

fn apply_oauth_exchange_to_account(
    existing: Option<GoogleAccount>,
    draft: &OAuthAppDraft,
    refresh: String,
    granted_scope: String,
) -> GoogleAccount {
    let effective_scope = if granted_scope.trim().is_empty() && !draft.custom_scopes.is_empty() {
        GoogleDriveHub::resolve_oauth_scopes(&draft.scope_mode, &draft.custom_scopes)
    } else {
        granted_scope
    };
    let read_only_lock =
        !scope_has_drive_write(&effective_scope, &draft.scope_mode, &draft.custom_scopes);

    if let Some(mut prev) = existing {
        if !draft.account_remark.trim().is_empty() {
            prev.name = draft.account_remark.trim().to_string();
        }
        prev.auth_type = GoogleAuthType::OAuth;
        prev.client_id = draft.client_id.trim().to_string();
        prev.client_secret = draft.client_secret.trim().to_string();
        prev.refresh_token = refresh;
        prev.oauth_scopes = effective_scope;
        prev.read_only_lock = read_only_lock;
        return prev;
    }

    GoogleAccount {
        id: Uuid::new_v4().to_string(),
        name: if draft.account_remark.trim().is_empty() {
            "Google 授权账号".to_string()
        } else {
            draft.account_remark.trim().to_string()
        },
        email: String::new(),
        auth_type: GoogleAuthType::OAuth,
        client_id: draft.client_id.trim().to_string(),
        client_secret: draft.client_secret.trim().to_string(),
        refresh_token: refresh,
        sa_private_key: String::new(),
        sa_project_id: String::new(),
        sa_token_uri: String::new(),
        oauth_scopes: effective_scope,
        qps_limit: None,
        enabled: true,
        read_only_lock,
        created_at: Utc::now(),
    }
}

async fn finish_oauth_exchange(
    st: &ApiState,
    draft: &OAuthAppDraft,
    code: &str,
) -> anyhow::Result<GoogleAccount> {
    let (_access, refresh, granted_scope) = st
        .coord
        .gdrive
        .exchange_oauth_code(
            &draft.client_id,
            &draft.client_secret,
            &draft.redirect_uri,
            code,
        )
        .await?;

    let target_id = draft.target_account_id.trim();
    let existing = if !target_id.is_empty() {
        st.coord
            .db
            .get_account(target_id)
            .await?
            .filter(|a| !a.is_service_account())
    } else {
        None
    };
    let is_reauth = existing.is_some();

    let mut acc = apply_oauth_exchange_to_account(existing, draft, refresh, granted_scope);
    if let Ok(email) = st.coord.gdrive.fetch_account_email(&acc).await {
        if !email.trim().is_empty() {
            acc.email = email;
        }
    }
    st.coord.db.upsert_account(&acc).await?;
    st.coord.gdrive.invalidate_account_cache(&acc.id);
    st.coord.emit_log(
        "SUCCESS",
        "OAuth",
        if is_reauth {
            format!(
                "在线重新授权完成，账号 '{}' ({}) 权限与令牌已原位更新",
                acc.name, acc.email
            )
        } else {
            format!("在线授权完成，账号 '{}' ({}) 已落库", acc.name, acc.email)
        },
    );
    Ok(acc)
}

#[derive(Deserialize)]
struct ImportRcloneConfReq {
    pub rclone_conf: String,
    #[serde(default = "default_true_fn")]
    pub read_only_lock: bool,
    #[serde(default = "default_true_fn")]
    pub auto_add_team_drives: bool,
}

async fn import_rclone_conf(
    State(st): State<ApiState>,
    Json(req): Json<ImportRcloneConfReq>,
) -> ApiResult<serde_json::Value> {
    let mut sections: Vec<(String, HashMap<String, String>)> = Vec::new();
    let mut cur_name = String::new();
    let mut cur_map: HashMap<String, String> = HashMap::new();

    for line in req.rclone_conf.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with(';') {
            continue;
        }
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            if !cur_name.is_empty() {
                sections.push((cur_name.clone(), cur_map.clone()));
                cur_map.clear();
            }
            cur_name = trimmed[1..trimmed.len() - 1].trim().to_string();
        } else if let Some((k, v)) = trimmed.split_once('=') {
            cur_map.insert(k.trim().to_string(), v.trim().to_string());
        }
    }
    if !cur_name.is_empty() {
        sections.push((cur_name, cur_map));
    }
    if sections.is_empty() {
        return Err(err_resp(
            StatusCode::BAD_REQUEST,
            "未解析到有效的 [remote] 配置段",
        ));
    }

    let mut accounts_added = 0usize;
    let mut drives_added = 0usize;
    let mut reuse_by_refresh: HashMap<String, String> = HashMap::new();

    for (sec_name, kv) in sections {
        let cid = kv.get("client_id").cloned().unwrap_or_default();
        let csec = kv.get("client_secret").cloned().unwrap_or_default();
        let tok_raw = kv.get("token").cloned().unwrap_or_default();
        if cid.is_empty() || csec.is_empty() || tok_raw.is_empty() {
            continue;
        }
        let Ok(tok_json) = serde_json::from_str::<serde_json::Value>(&tok_raw) else {
            continue;
        };
        let Some(rt) = tok_json.get("refresh_token").and_then(|v| v.as_str()) else {
            continue;
        };

        let acc_id = if let Some(existing_id) = reuse_by_refresh.get(rt) {
            existing_id.clone()
        } else {
            let mut acc = GoogleAccount {
                id: Uuid::new_v4().to_string(),
                name: format!("Rclone导入 ({})", sec_name),
                email: String::new(),
                auth_type: GoogleAuthType::OAuth,
                client_id: cid,
                client_secret: csec,
                refresh_token: rt.to_string(),
                sa_private_key: String::new(),
                sa_project_id: String::new(),
                sa_token_uri: String::new(),
                oauth_scopes: String::new(),
                qps_limit: None,
                enabled: true,
                read_only_lock: req.read_only_lock,
                created_at: Utc::now(),
            };
            if let Ok(email) = st.coord.gdrive.fetch_account_email(&acc).await {
                acc.email = email;
            }
            st.coord
                .db
                .upsert_account(&acc)
                .await
                .map_err(internal_err)?;
            reuse_by_refresh.insert(rt.to_string(), acc.id.clone());
            accounts_added += 1;
            acc.id
        };

        if req.auto_add_team_drives {
            if let Some(td) = kv.get("team_drive").filter(|s| !s.is_empty()) {
                let rec = DriveRecord {
                    drive_id: td.clone(),
                    account_id: acc_id,
                    watch_account_id: String::new(),
                    pool_id: String::new(),
                    pull_concurrency_mode: "auto".into(),
                    pull_concurrency: 0,
                    pull_stream_cap: 0,
                    pull_calibrated_at: None,
                    drive_name: sec_name.clone(),
                    remark: format!("来自 rclone [{}]", sec_name),
                    is_team_drive: true,
                    start_page_token: String::new(),
                    watch_channel_id: String::new(),
                    watch_resource_id: String::new(),
                    watch_expiration: None,
                    total_nodes: 0,
                    last_full_sync_at: None,
                    last_inc_sync_at: None,
                };
                st.coord.db.upsert_drive(&rec).await.map_err(internal_err)?;
                drives_added += 1;
            }
        }
    }

    Ok(Json(json!({
        "accounts_added": accounts_added,
        "drives_added": drives_added
    })))
}

// ---------------- Accounts, Service Accounts & Pools ----------------
#[derive(Deserialize)]
struct UpsertAccountReq {
    pub id: Option<String>,
    pub name: String,
    #[serde(default)]
    pub auth_type: Option<GoogleAuthType>,
    #[serde(default)]
    pub client_id: String,
    #[serde(default)]
    pub client_secret: String,
    #[serde(default)]
    pub refresh_token: String,
    #[serde(default)]
    pub sa_private_key: String,
    #[serde(default)]
    pub qps_limit: Option<f64>,
    #[serde(default = "default_true_fn")]
    pub enabled: bool,
    #[serde(default = "default_true_fn")]
    pub read_only_lock: bool,
}
fn default_true_fn() -> bool {
    true
}

async fn list_accounts(State(st): State<ApiState>) -> ApiResult<Vec<GoogleAccount>> {
    let list = st
        .coord
        .db
        .list_accounts()
        .await
        .map_err(internal_err)?
        .into_iter()
        .map(redact_account)
        .collect();
    Ok(Json(list))
}

async fn upsert_account(
    State(st): State<ApiState>,
    Json(req): Json<UpsertAccountReq>,
) -> ApiResult<GoogleAccount> {
    let existing = if let Some(id) = req.id.as_ref().map(|s| s.trim()).filter(|s| !s.is_empty()) {
        st.coord.db.get_account(id).await.map_err(internal_err)?
    } else {
        None
    };

    let auth_type = req
        .auth_type
        .or_else(|| existing.as_ref().map(|e| e.auth_type))
        .unwrap_or(GoogleAuthType::OAuth);

    let (client_id, client_secret, refresh_token, sa_private_key, sa_project_id, sa_token_uri) =
        if auth_type == GoogleAuthType::ServiceAccount {
            let pk = if !req.sa_private_key.trim().is_empty() {
                req.sa_private_key.trim().to_string()
            } else if let Some(ref ex) = existing {
                ex.sa_private_key.clone()
            } else {
                return Err(err_resp(
                    StatusCode::BAD_REQUEST,
                    "请通过批量导入 SA 或提供私钥",
                ));
            };
            (
                existing
                    .as_ref()
                    .map(|e| e.client_id.clone())
                    .unwrap_or_default(),
                String::new(),
                String::new(),
                pk,
                existing
                    .as_ref()
                    .map(|e| e.sa_project_id.clone())
                    .unwrap_or_default(),
                existing
                    .as_ref()
                    .map(|e| e.sa_token_uri.clone())
                    .unwrap_or_default(),
            )
        } else {
            let cid = if !req.client_id.trim().is_empty() {
                req.client_id.trim().to_string()
            } else if let Some(ref ex) = existing {
                ex.client_id.clone()
            } else {
                return Err(err_resp(StatusCode::BAD_REQUEST, "请填写 Client ID"));
            };
            let csec = if !req.client_secret.trim().is_empty() {
                req.client_secret.trim().to_string()
            } else if let Some(ref ex) = existing {
                ex.client_secret.clone()
            } else {
                return Err(err_resp(StatusCode::BAD_REQUEST, "请填写 Client Secret"));
            };
            let rtok = if !req.refresh_token.trim().is_empty() {
                req.refresh_token.trim().to_string()
            } else if let Some(ref ex) = existing {
                ex.refresh_token.clone()
            } else {
                return Err(err_resp(StatusCode::BAD_REQUEST, "请填写 Refresh Token"));
            };
            (cid, csec, rtok, String::new(), String::new(), String::new())
        };

    let mut acc = GoogleAccount {
        id: existing
            .as_ref()
            .map(|e| e.id.clone())
            .or_else(|| {
                req.id
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
            })
            .unwrap_or_else(|| Uuid::new_v4().to_string()),
        name: req.name.trim().to_string(),
        email: existing
            .as_ref()
            .map(|e| e.email.clone())
            .unwrap_or_default(),
        auth_type,
        client_id,
        client_secret,
        refresh_token,
        sa_private_key,
        sa_project_id,
        sa_token_uri,
        oauth_scopes: existing
            .as_ref()
            .map(|e| e.oauth_scopes.clone())
            .unwrap_or_default(),
        qps_limit: req.qps_limit.filter(|q| *q > 0.0),
        enabled: req.enabled,
        read_only_lock: req.read_only_lock,
        created_at: existing
            .as_ref()
            .map(|e| e.created_at)
            .unwrap_or_else(Utc::now),
    };
    st.coord.gdrive.invalidate_account_cache(&acc.id);
    if !acc.is_service_account() {
        if let Ok(email) = st.coord.gdrive.fetch_account_email(&acc).await {
            acc.email = email;
        }
    }
    st.coord
        .db
        .upsert_account(&acc)
        .await
        .map_err(internal_err)?;
    st.coord.emit_log(
        "SUCCESS",
        "Account",
        format!(
            "已保存 Google 凭证 '{}' ({})",
            acc.name,
            mask_email(&acc.email)
        ),
    );
    Ok(Json(redact_account(acc)))
}

#[derive(Deserialize)]
struct ImportSaReq {
    pub sa_json_text: String,
    #[serde(default)]
    pub name_prefix: String,
    #[serde(default = "default_true_fn")]
    pub read_only_lock: bool,
    #[serde(default)]
    pub qps_limit: Option<f64>,
    #[serde(default)]
    pub pool_id: String,
    #[serde(default)]
    pub new_pool_name: String,
}

async fn import_service_accounts(
    State(st): State<ApiState>,
    Json(req): Json<ImportSaReq>,
) -> ApiResult<serde_json::Value> {
    let parsed =
        GoogleDriveHub::parse_service_account_jsons(&req.sa_json_text).map_err(internal_err)?;
    for item in &parsed {
        crate::models::validate_google_token_uri(&item.token_uri)
            .map_err(|msg| err_resp(StatusCode::BAD_REQUEST, msg))?;
    }
    let prefix = req.name_prefix.trim().to_string();
    let qps_limit = req.qps_limit.filter(|q| *q > 0.0);
    let read_only_lock = req.read_only_lock;

    let items: Vec<crate::db::ServiceAccountImportItem> = parsed
        .iter()
        .enumerate()
        .map(|(idx, item)| {
            let email = item.client_email.trim().to_string();
            let default_label = if !prefix.is_empty() {
                format!("{} #{}", prefix, idx + 1)
            } else if !item.project_id.trim().is_empty() {
                let short = email.split('@').next().unwrap_or("sa");
                format!("SA · {} ({})", short, item.project_id.trim())
            } else {
                format!("SA · {}", email.split('@').next().unwrap_or("account"))
            };
            crate::db::ServiceAccountImportItem {
                email,
                default_label,
                client_id: item.client_id.trim().to_string(),
                sa_private_key: item.private_key.trim().to_string(),
                sa_project_id: item.project_id.trim().to_string(),
                sa_token_uri: item.token_uri.trim().to_string(),
                qps_limit,
                read_only_lock,
            }
        })
        .collect();

    // Validate every PKCS#8 private key on the blocking pool before writing anything to SQLite.
    let items_to_validate = items.clone();
    tokio::task::spawn_blocking(move || -> anyhow::Result<()> {
        let now_ts = Utc::now().timestamp();
        for item in &items_to_validate {
            let dry_acc = GoogleAccount {
                id: String::new(),
                name: String::new(),
                email: item.email.clone(),
                auth_type: GoogleAuthType::ServiceAccount,
                client_id: item.client_id.clone(),
                client_secret: String::new(),
                refresh_token: String::new(),
                sa_private_key: item.sa_private_key.clone(),
                sa_project_id: item.sa_project_id.clone(),
                sa_token_uri: item.sa_token_uri.clone(),
                oauth_scopes: String::new(),
                qps_limit: item.qps_limit,
                enabled: true,
                read_only_lock: item.read_only_lock,
                created_at: Utc::now(),
            };
            GoogleDriveHub::sign_service_account_jwt(&dry_acc, now_ts)?;
        }
        Ok(())
    })
    .await
    .map_err(|e| {
        internal_err(anyhow::anyhow!(
            "Service Account key validation task failed: {}",
            e
        ))
    })?
    .map_err(internal_err)?;

    let pool_id = req.pool_id.trim().to_string();
    let new_pool_name = req.new_pool_name.trim().to_string();
    let (created_count, updated_count, added_ids, attached_pool_id) = st
        .coord
        .db
        .run_blocking_write(move |db| {
            db.import_service_accounts_tx(&items, &pool_id, &new_pool_name)
        })
        .await
        .map_err(internal_err)?;

    for aid in &added_ids {
        st.coord.gdrive.invalidate_account_cache(aid);
    }

    st.coord.emit_log(
        "SUCCESS",
        "Account",
        format!(
            "批量导入 Service Account 完成：新增 {}，更新 {}",
            created_count, updated_count
        ),
    );
    Ok(Json(json!({
        "created": created_count,
        "updated": updated_count,
        "account_ids": added_ids,
        "pool_id": attached_pool_id,
    })))
}

async fn list_account_health(State(st): State<ApiState>) -> ApiResult<Vec<AccountHealthSnapshot>> {
    let accts = st.coord.db.list_accounts().await.map_err(internal_err)?;
    Ok(Json(st.coord.gdrive.get_account_health_snapshots(&accts)))
}

async fn reset_single_account_health(
    State(st): State<ApiState>,
    AxumPath(id): AxumPath<String>,
) -> ApiResult<serde_json::Value> {
    st.coord.gdrive.reset_accounts_health(&[id]);
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
struct UpdateAccountDriveRolesReq {
    pub admin_account_id: String,
    pub drive_ids: Vec<String>,
    /// "reader" | "commenter" | "writer" | "fileOrganizer" | "organizer" | "remove"
    pub role: String,
}

#[derive(Serialize)]
struct AccountDriveRoleUpdateItem {
    pub drive_id: String,
    pub drive_name: String,
    pub ok: bool,
    pub action: String, // "created" | "updated" | "unchanged" | "removed" | "not_direct" | "error"
    pub effective_role: String,
    pub note: String,
    pub error: String,
}

use crate::drive_role::{drive_role_cn_label, drive_role_rank, normalize_drive_role_target};

async fn update_account_drive_roles(
    State(st): State<ApiState>,
    AxumPath(target_id): AxumPath<String>,
    Json(req): Json<UpdateAccountDriveRolesReq>,
) -> ApiResult<serde_json::Value> {
    let norm_role = normalize_drive_role_target(&req.role).ok_or_else(|| {
        err_resp(
            StatusCode::BAD_REQUEST,
            "无效的目标角色，仅支持 reader / commenter / writer / fileOrganizer / organizer / remove",
        )
    })?;

    if req.drive_ids.is_empty() {
        return Err(err_resp(
            StatusCode::BAD_REQUEST,
            "请至少选择一个目标共享盘",
        ));
    }

    let target_id_trimmed = target_id.trim().to_string();
    let admin_id_trimmed = req.admin_account_id.trim().to_string();
    let (target_acc_opt, admin_acc_opt, all_drives) = st
        .coord
        .db
        .run_blocking(move |db| {
            let target_acc = db.get_account(&target_id_trimmed)?;
            let admin_acc = db.get_account(&admin_id_trimmed)?;
            let all_drives = db.list_drives()?;
            Ok((target_acc, admin_acc, all_drives))
        })
        .await
        .map_err(internal_err)?;

    let target_acc =
        target_acc_opt.ok_or_else(|| err_resp(StatusCode::NOT_FOUND, "未找到目标账号"))?;
    let target_email = target_acc.email.trim().to_string();
    if target_email.is_empty() {
        return Err(err_resp(
            StatusCode::BAD_REQUEST,
            "目标账号缺少邮箱地址，无法在共享盘中配置权限",
        ));
    }

    let admin_acc = admin_acc_opt
        .ok_or_else(|| err_resp(StatusCode::BAD_REQUEST, "未找到指定的共享盘管理员账号"))?;
    if !admin_acc.enabled {
        return Err(err_resp(
            StatusCode::BAD_REQUEST,
            "指定的共享盘管理员账号已禁用，请先启用或更换其他管理员",
        ));
    }
    if admin_acc.read_only_lock {
        return Err(err_resp(
            StatusCode::BAD_REQUEST,
            format!(
                "管理员账号「{}」当前已开启只读保护，请先关闭其只读保护或更换读写管理员",
                admin_acc.name
            ),
        ));
    }
    if target_acc.id == admin_acc.id && norm_role != "organizer" {
        return Err(err_resp(
            StatusCode::BAD_REQUEST,
            "不能使用账号自身降级或移除自己的管理员权限，请改选其他共享盘管理员操作",
        ));
    }

    let drive_map: HashMap<String, DriveRecord> = all_drives
        .into_iter()
        .map(|d| (d.drive_id.clone(), d))
        .collect();

    let mut seen_ids = std::collections::HashSet::new();
    let mut results: Vec<AccountDriveRoleUpdateItem> = Vec::new();
    let target_email_low = target_email.to_lowercase();

    for raw_did in &req.drive_ids {
        let did = raw_did.trim();
        if did.is_empty() || !seen_ids.insert(did.to_string()) {
            continue;
        }
        let Some(drv) = drive_map.get(did) else {
            results.push(AccountDriveRoleUpdateItem {
                drive_id: did.to_string(),
                drive_name: did.to_string(),
                ok: false,
                action: "error".into(),
                effective_role: String::new(),
                note: String::new(),
                error: "共享盘不存在".into(),
            });
            continue;
        };
        if !drv.is_team_drive {
            results.push(AccountDriveRoleUpdateItem {
                drive_id: drv.drive_id.clone(),
                drive_name: drv.drive_name.clone(),
                ok: false,
                action: "error".into(),
                effective_role: String::new(),
                note: String::new(),
                error: "仅共享云端硬盘支持调整成员角色".into(),
            });
            continue;
        }

        let perms = match st
            .coord
            .gdrive
            .list_drive_permissions(&admin_acc, &drv.drive_id)
            .await
        {
            Ok(p) => p,
            Err(e) => {
                results.push(AccountDriveRoleUpdateItem {
                    drive_id: drv.drive_id.clone(),
                    drive_name: drv.drive_name.clone(),
                    ok: false,
                    action: "error".into(),
                    effective_role: String::new(),
                    note: String::new(),
                    error: format!(
                        "读取共享盘成员失败（请确认管理员拥有 organizer 权限）: {}",
                        e
                    ),
                });
                continue;
            }
        };

        let direct_perm = perms.iter().find(|p| {
            p.perm_type.eq_ignore_ascii_case("user")
                && p.email_address.trim().to_lowercase() == target_email_low
        });

        let mut action = String::new();
        let mut op_err = String::new();
        let mut note = String::new();

        if norm_role == "remove" {
            if let Some(perm) = direct_perm {
                match st
                    .coord
                    .gdrive
                    .delete_drive_permission(&admin_acc, &drv.drive_id, &perm.id)
                    .await
                {
                    Ok(()) => action = "removed".into(),
                    Err(e) => op_err = format!("移除直加权限失败: {}", e),
                }
            } else {
                action = "not_direct".into();
                note =
                    "未找到该账号的个人直加记录（如仍有访问权，说明权限继承自 Google 群组）".into();
            }
        } else if let Some(perm) = direct_perm {
            if perm.role.eq_ignore_ascii_case(norm_role) {
                action = "unchanged".into();
            } else {
                match st
                    .coord
                    .gdrive
                    .update_drive_permission(&admin_acc, &drv.drive_id, &perm.id, norm_role)
                    .await
                {
                    Ok(()) => action = "updated".into(),
                    Err(e) => op_err = format!("更新共享盘角色失败: {}", e),
                }
            }
        } else {
            match st
                .coord
                .gdrive
                .create_drive_permission(
                    &admin_acc,
                    &drv.drive_id,
                    "user",
                    &target_email,
                    norm_role,
                )
                .await
            {
                Ok(()) => action = "created".into(),
                Err(e) => op_err = format!("直加到共享盘失败: {}", e),
            }
        }

        if !op_err.is_empty() {
            results.push(AccountDriveRoleUpdateItem {
                drive_id: drv.drive_id.clone(),
                drive_name: drv.drive_name.clone(),
                ok: false,
                action: "error".into(),
                effective_role: String::new(),
                note: String::new(),
                error: op_err,
            });
            continue;
        }

        if matches!(action.as_str(), "created" | "updated" | "removed") {
            tokio::time::sleep(std::time::Duration::from_millis(600)).await;
        }

        let probed = st
            .coord
            .gdrive
            .probe_account_drive_role(&target_acc, &drv.drive_id, true)
            .await;
        let _ = st.coord.db.upsert_account_drive_role(&probed).await;

        if drive_role_rank(&probed.role) > drive_role_rank(norm_role) {
            note = format!(
                "云端实际生效角色为 {}（高于目标角色，可能继承自所属 Google 群组，Google Drive 按个人与群组取最高权限）",
                drive_role_cn_label(&probed.role)
            );
        }

        results.push(AccountDriveRoleUpdateItem {
            drive_id: drv.drive_id.clone(),
            drive_name: drv.drive_name.clone(),
            ok: true,
            action,
            effective_role: probed.role,
            note,
            error: String::new(),
        });
    }

    let ok_count = results.iter().filter(|r| r.ok).count();
    st.coord.emit_log(
        if ok_count == results.len() {
            "SUCCESS"
        } else {
            "WARN"
        },
        "DrivePerm",
        format!(
            "管理员「{}」调整账号「{}」在 {} 个共享盘的云端角色为 {}（成功 {}/{}）",
            admin_acc.name,
            target_acc.name,
            results.len(),
            norm_role,
            ok_count,
            results.len()
        ),
    );

    Ok(Json(json!({
        "target_account_id": target_acc.id,
        "target_email": mask_email(&target_acc.email),
        "role": norm_role,
        "results": results,
    })))
}

#[derive(Deserialize)]
struct AuditAccountsReq {
    #[serde(default)]
    pub pool_id: String,
}

#[derive(Serialize)]
struct AccountAuditItem {
    pub account_id: String,
    pub name: String,
    pub email: String,
    pub auth_type: GoogleAuthType,
    pub sa_project_id: String,
    pub enabled: bool,
    /// "ok" | "dead" | "no_drive_access" | "transient_error"
    pub status: String,
    pub latency_ms: u64,
    pub reason: String,
    pub pool_names: Vec<String>,
    pub bound_drives: Vec<String>,
    pub is_drive_primary: bool,
}

fn classify_audit_token_error(is_sa: bool, err_msg: &str) -> (&'static str, String) {
    let low = err_msg.to_ascii_lowercase();
    let is_permanent = low.contains("invalid_grant")
        || low.contains("account not found")
        || low.contains("invalid jwt signature")
        || low.contains("invalid_client")
        || low.contains("deleted_client")
        || low.contains("unauthorized_client")
        || low.contains("token has been expired or revoked")
        || low.contains("pkcs8")
        || low.contains("private_key")
        || low.contains("缺少 client_email")
        || low.contains("缺少 refresh_token")
        || low.contains("http 400")
        || low.contains("http 401")
        || low.contains("status 400")
        || low.contains("status 401")
        || low.contains("(400)")
        || low.contains("(401)")
        || low.contains("400 bad request")
        || low.contains("401 unauthorized");

    let snippet: String = err_msg.chars().take(180).collect();
    if is_permanent {
        let prefix = if is_sa {
            "SA 凭证永久失效（云端 SA 可能已被删除或私钥吊销）"
        } else {
            "OAuth 凭证永久失效（令牌已过期、被撤销或客户端无效）"
        };
        ("dead", format!("{}：{}", prefix, snippet))
    } else {
        (
            "transient_error",
            format!("临时网络或限流波动（建议稍后复测，请勿误删）：{}", snippet),
        )
    }
}

fn account_is_drive_scoped(acc: &GoogleAccount) -> bool {
    if acc.is_service_account() {
        return true;
    }
    let scopes = acc.oauth_scopes.trim().to_ascii_lowercase();
    scopes.is_empty() || scopes.contains("/auth/drive")
}

async fn audit_accounts(
    State(st): State<ApiState>,
    Json(req): Json<AuditAccountsReq>,
) -> ApiResult<serde_json::Value> {
    let (all_accounts, all_pools, all_drives, all_roles) = st
        .coord
        .db
        .run_blocking(|db| {
            let all_accounts = db.list_accounts()?;
            let all_pools = db.list_pools()?;
            let all_drives = db.list_drives()?;
            let all_roles = db.list_account_drive_roles()?;
            Ok((all_accounts, all_pools, all_drives, all_roles))
        })
        .await
        .map_err(internal_err)?;

    let acc_by_id: HashMap<String, GoogleAccount> = all_accounts
        .iter()
        .cloned()
        .map(|a| (a.id.clone(), a))
        .collect();

    let pool_id_trim = req.pool_id.trim().to_string();
    let mut dangling_account_ids: Vec<String> = Vec::new();
    let mut pool_name = String::new();
    let targets: Vec<GoogleAccount> = if !pool_id_trim.is_empty() {
        let pool = all_pools
            .iter()
            .find(|p| p.id == pool_id_trim)
            .ok_or_else(|| err_resp(StatusCode::NOT_FOUND, "号池不存在"))?;
        pool_name = pool.name.clone();
        let mut list = Vec::new();
        for aid in &pool.account_ids {
            if let Some(a) = acc_by_id.get(aid) {
                list.push(a.clone());
            } else {
                dangling_account_ids.push(aid.clone());
            }
        }
        list
    } else {
        // Also detect any dangling references across all pools
        for p in &all_pools {
            for aid in &p.account_ids {
                if !acc_by_id.contains_key(aid) && !dangling_account_ids.contains(aid) {
                    dangling_account_ids.push(aid.clone());
                }
            }
        }
        all_accounts.clone()
    };

    let shared_drive_ids: std::collections::HashSet<String> = all_drives
        .iter()
        .filter(|d| d.is_team_drive)
        .map(|d| d.drive_id.clone())
        .collect();

    let mut pools_by_acc: HashMap<String, Vec<String>> = HashMap::new();
    for p in &all_pools {
        for aid in &p.account_ids {
            pools_by_acc
                .entry(aid.clone())
                .or_default()
                .push(p.name.clone());
        }
    }

    let mut bound_by_acc: HashMap<String, (Vec<String>, bool)> = HashMap::new();
    for d in &all_drives {
        if !d.account_id.trim().is_empty() {
            let entry = bound_by_acc.entry(d.account_id.clone()).or_default();
            entry.0.push(format!("{} (主账号)", d.drive_name));
            entry.1 = true;
        }
        if !d.watch_account_id.trim().is_empty() {
            let entry = bound_by_acc.entry(d.watch_account_id.clone()).or_default();
            entry.0.push(format!("{} (Watch)", d.drive_name));
        }
    }

    let mut roles_by_acc: HashMap<String, Vec<AccountDriveRole>> = HashMap::new();
    for r in all_roles {
        if shared_drive_ids.contains(&r.drive_id) {
            roles_by_acc
                .entry(r.account_id.clone())
                .or_default()
                .push(r);
        }
    }

    let sem = Arc::new(tokio::sync::Semaphore::new(12));
    let mut handles = Vec::with_capacity(targets.len());

    for (idx, acc) in targets.into_iter().enumerate() {
        let permit = sem.clone().acquire_owned().await.map_err(internal_err)?;
        let hub = st.coord.gdrive.clone();
        let pool_names = pools_by_acc.get(&acc.id).cloned().unwrap_or_default();
        let (bound_drives, is_drive_primary) = bound_by_acc
            .get(&acc.id)
            .cloned()
            .unwrap_or_else(|| (Vec::new(), false));
        let acc_roles = roles_by_acc.get(&acc.id).cloned().unwrap_or_default();
        let has_shared_drives = !shared_drive_ids.is_empty();

        handles.push(tokio::spawn(async move {
            let _permit = permit;
            let started = Instant::now();
            let guard = hub.begin_account_call(&acc.id);
            let is_sa = acc.is_service_account();
            let (status, reason) = match hub.get_access_token(&acc, true).await {
                Ok(_) => {
                    guard.mark_success();
                    if has_shared_drives
                        && account_is_drive_scoped(&acc)
                        && !acc_roles.is_empty()
                        && acc_roles.iter().all(|r| !r.can_read && r.role == "no_access")
                    {
                        (
                            "no_drive_access".to_string(),
                            format!(
                                "令牌有效，但在已检测的 {} 个共享盘中均无可读权限（可能未入盘/未加群）",
                                acc_roles.len()
                            ),
                        )
                    } else {
                        ("ok".to_string(), "令牌签发正常".to_string())
                    }
                }
                Err(e) => {
                    let msg = e.to_string();
                    let kind = GoogleDriveHub::classify_error(&msg);
                    guard.mark_error();
                    hub.record_pool_error(&acc.id, "", kind, 60, &msg);
                    let (st_str, friendly) = classify_audit_token_error(is_sa, &msg);
                    (st_str.to_string(), friendly)
                }
            };
            (
                idx,
                AccountAuditItem {
                    account_id: acc.id,
                    name: acc.name,
                    email: mask_email(&acc.email),
                    auth_type: acc.auth_type,
                    sa_project_id: acc.sa_project_id,
                    enabled: acc.enabled,
                    status,
                    latency_ms: started.elapsed().as_millis() as u64,
                    reason,
                    pool_names,
                    bound_drives,
                    is_drive_primary,
                },
            )
        }));
    }

    let mut indexed: Vec<(usize, AccountAuditItem)> = Vec::new();
    for h in handles {
        if let Ok(item) = h.await {
            indexed.push(item);
        }
    }
    indexed.sort_by_key(|(idx, _)| *idx);
    let items: Vec<AccountAuditItem> = indexed.into_iter().map(|(_, it)| it).collect();

    let total = items.len();
    let ok_count = items.iter().filter(|i| i.status == "ok").count();
    let dead_count = items.iter().filter(|i| i.status == "dead").count();
    let no_drive_count = items
        .iter()
        .filter(|i| i.status == "no_drive_access")
        .count();
    let transient_count = items
        .iter()
        .filter(|i| i.status == "transient_error")
        .count();

    st.coord.emit_log(
        if dead_count > 0 || !dangling_account_ids.is_empty() {
            "WARN"
        } else {
            "INFO"
        },
        "AccountAudit",
        format!(
            "无效账号巡检完成（{}）：共 {} 个，正常 {}，确定失效 {}，无网盘权限 {}，临时异常 {}，悬空池引用 {}",
            if pool_name.is_empty() {
                "全部账号".to_string()
            } else {
                format!("号池「{}」", pool_name)
            },
            total,
            ok_count,
            dead_count,
            no_drive_count,
            transient_count,
            dangling_account_ids.len()
        ),
    );

    Ok(Json(json!({
        "pool_id": pool_id_trim,
        "pool_name": pool_name,
        "total": total,
        "ok_count": ok_count,
        "dead_count": dead_count,
        "no_drive_count": no_drive_count,
        "transient_count": transient_count,
        "dangling_account_ids": dangling_account_ids,
        "items": items,
    })))
}

#[derive(Deserialize)]
struct CleanupInvalidAccountsReq {
    #[serde(default)]
    pub account_ids: Vec<String>,
    #[serde(default)]
    pub pool_id: String,
    /// "delete_accounts" | "remove_from_pool"
    #[serde(default = "default_cleanup_mode")]
    pub mode: String,
    #[serde(default = "default_true_fn")]
    pub prune_dangling_refs: bool,
    #[serde(default)]
    pub allow_bound_drives: bool,
}

fn default_cleanup_mode() -> String {
    "delete_accounts".to_string()
}

async fn cleanup_invalid_accounts(
    State(st): State<ApiState>,
    Json(req): Json<CleanupInvalidAccountsReq>,
) -> ApiResult<serde_json::Value> {
    let mode = req.mode.trim();
    if mode != "delete_accounts" && mode != "remove_from_pool" {
        return Err(err_resp(
            StatusCode::BAD_REQUEST,
            "无效的清理模式，仅支持 delete_accounts 或 remove_from_pool",
        ));
    }
    let target_set: std::collections::HashSet<String> = req
        .account_ids
        .iter()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();

    let mut deleted_accounts: Vec<String> = Vec::new();
    let mut removed_from_pool = 0usize;
    let dangling_pruned;
    let mut skipped_bound: Vec<serde_json::Value> = Vec::new();

    if mode == "remove_from_pool" {
        let pid = req.pool_id.trim().to_string();
        if pid.is_empty() {
            return Err(err_resp(
                StatusCode::BAD_REQUEST,
                "remove_from_pool 模式必须指定 pool_id",
            ));
        }
        let prune_dangling = req.prune_dangling_refs;
        let targets_for_db = target_set.clone();
        let outcome = st
            .coord
            .db
            .run_blocking_write(move |db| {
                db.cleanup_remove_from_pool_tx(&pid, &targets_for_db, prune_dangling)
            })
            .await
            .map_err(internal_err)?;
        let (removed, pruned) =
            outcome.ok_or_else(|| err_resp(StatusCode::NOT_FOUND, "号池不存在"))?;
        removed_from_pool = removed;
        dangling_pruned = pruned;
    } else {
        let allow_bound = req.allow_bound_drives;
        let prune_dangling = req.prune_dangling_refs;
        let target_pid = req.pool_id.trim().to_string();
        let targets_for_db = target_set.clone();
        let (deleted_acc, pruned, skipped) = st
            .coord
            .db
            .run_blocking_write(move |db| {
                db.cleanup_delete_accounts_tx(
                    &targets_for_db,
                    allow_bound,
                    prune_dangling,
                    &target_pid,
                )
            })
            .await
            .map_err(internal_err)?;

        for aid in &deleted_acc {
            st.coord.gdrive.invalidate_account_cache(aid);
        }
        deleted_accounts = deleted_acc;
        dangling_pruned = pruned;
        skipped_bound = skipped;
    }

    st.coord.emit_log(
        "SUCCESS",
        "AccountAudit",
        format!(
            "无效账号清理完成 (mode={}): 删除本地账号 {}，移出号池 {}，清理悬空引用 {}，受保护跳过 {}",
            mode,
            deleted_accounts.len(),
            removed_from_pool,
            dangling_pruned,
            skipped_bound.len()
        ),
    );

    Ok(Json(json!({
        "ok": true,
        "mode": mode,
        "deleted_count": deleted_accounts.len(),
        "removed_from_pool": removed_from_pool,
        "dangling_pruned": dangling_pruned,
        "skipped_bound": skipped_bound,
    })))
}

#[derive(Deserialize)]
struct UpsertPoolReq {
    pub id: Option<String>,
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub account_ids: Vec<String>,
    #[serde(default)]
    pub strategy: PoolScheduleStrategy,
    #[serde(default = "default_pool_conc_api")]
    pub max_concurrency: usize,
    #[serde(default = "default_pool_cd_api")]
    pub cooldown_base_secs: u64,
}
fn default_pool_conc_api() -> usize {
    4
}
fn default_pool_cd_api() -> u64 {
    15
}

async fn list_pools(State(st): State<ApiState>) -> ApiResult<serde_json::Value> {
    let (pools, accts, drive_roles) = st
        .coord
        .db
        .run_blocking(|db| {
            let pools = db.list_pools()?;
            let accts = db.list_accounts()?;
            let drive_roles = db.list_account_drive_roles().unwrap_or_default();
            Ok((pools, accts, drive_roles))
        })
        .await
        .map_err(internal_err)?;
    let health = st.coord.gdrive.get_account_health_snapshots(&accts);
    Ok(Json(json!({
        "pools": pools,
        "health": health,
        "drive_roles": drive_roles,
    })))
}

async fn save_pool_inner(
    st: &ApiState,
    id_opt: Option<String>,
    req: UpsertPoolReq,
) -> ApiResult<AccountPool> {
    let name = req.name.trim();
    if name.is_empty() {
        return Err(err_resp(StatusCode::BAD_REQUEST, "请填写号池名称"));
    }
    let existing = if let Some(pid) = id_opt.as_ref().map(|s| s.trim()).filter(|s| !s.is_empty()) {
        st.coord.db.get_pool(pid).await.map_err(internal_err)?
    } else {
        None
    };
    let mut dedup_ids = Vec::new();
    for aid in req.account_ids {
        let a = aid.trim().to_string();
        if !a.is_empty() && !dedup_ids.contains(&a) {
            dedup_ids.push(a);
        }
    }
    let pool = AccountPool {
        id: existing
            .as_ref()
            .map(|e| e.id.clone())
            .or_else(|| {
                id_opt
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
            })
            .unwrap_or_else(|| format!("pool-{}", Uuid::new_v4().simple())),
        name: name.to_string(),
        description: req.description.trim().to_string(),
        account_ids: dedup_ids,
        strategy: req.strategy,
        max_concurrency: req.max_concurrency,
        cooldown_base_secs: req.cooldown_base_secs.clamp(5, 600),
        created_at: existing.map(|e| e.created_at).unwrap_or_else(Utc::now),
    };
    st.coord.db.upsert_pool(&pool).await.map_err(internal_err)?;
    st.coord.emit_log(
        "INFO",
        "AccountPool",
        format!(
            "已保存号池 '{}'（{} 个账号，策略 {:?}）",
            pool.name,
            pool.account_ids.len(),
            pool.strategy
        ),
    );
    Ok(Json(pool))
}

async fn upsert_pool(
    State(st): State<ApiState>,
    Json(req): Json<UpsertPoolReq>,
) -> ApiResult<AccountPool> {
    let id = req.id.clone();
    save_pool_inner(&st, id, req).await
}

async fn upsert_pool_by_id(
    State(st): State<ApiState>,
    AxumPath(id): AxumPath<String>,
    Json(req): Json<UpsertPoolReq>,
) -> ApiResult<AccountPool> {
    save_pool_inner(&st, Some(id), req).await
}

#[derive(Deserialize, Default)]
struct DeletePoolQuery {
    #[serde(default)]
    pub delete_sa_members: bool,
}

async fn delete_pool(
    State(st): State<ApiState>,
    AxumPath(id): AxumPath<String>,
    Query(q): Query<DeletePoolQuery>,
) -> ApiResult<serde_json::Value> {
    let (deleted_sa_count, unbound_drives) = st
        .coord
        .delete_pool_with_options(&id, q.delete_sa_members)
        .await
        .map_err(internal_err)?;
    Ok(Json(json!({
        "ok": true,
        "deleted_sa_count": deleted_sa_count,
        "unbound_drives": unbound_drives,
    })))
}

async fn reset_pool_health(
    State(st): State<ApiState>,
    AxumPath(id): AxumPath<String>,
) -> ApiResult<serde_json::Value> {
    let pool = st
        .coord
        .db
        .get_pool(&id)
        .await
        .map_err(internal_err)?
        .ok_or_else(|| err_resp(StatusCode::NOT_FOUND, "号池不存在"))?;
    st.coord.gdrive.reset_accounts_health(&pool.account_ids);
    Ok(Json(
        json!({ "ok": true, "reset_count": pool.account_ids.len() }),
    ))
}

async fn test_pool_accounts(
    State(st): State<ApiState>,
    AxumPath(id): AxumPath<String>,
) -> ApiResult<serde_json::Value> {
    let (pool, members) = st
        .coord
        .db
        .run_blocking(move |db| {
            let Some(pool) = db.get_pool(&id)? else {
                return Ok(None);
            };
            let mut members = Vec::new();
            for aid in &pool.account_ids {
                if let Some(acc) = db.get_account(aid)? {
                    members.push(acc);
                }
            }
            Ok(Some((pool, members)))
        })
        .await
        .map_err(internal_err)?
        .ok_or_else(|| err_resp(StatusCode::NOT_FOUND, "号池不存在"))?;

    let sem = Arc::new(tokio::sync::Semaphore::new(POOL_ACCOUNT_TEST_CONCURRENCY));
    let mut tasks = Vec::new();
    for acc in members {
        let permit = sem.clone().acquire_owned().await.map_err(internal_err)?;
        let hub = st.coord.gdrive.clone();
        tasks.push(tokio::spawn(async move {
            let _permit = permit;
            let started = Instant::now();
            let guard = hub.begin_account_call(&acc.id);
            match hub.get_access_token(&acc, true).await {
                Ok(_) => {
                    guard.mark_success();
                    json!({
                        "account_id": acc.id,
                        "name": acc.name,
                        "email": mask_email(&acc.email),
                        "ok": true,
                        "latency_ms": started.elapsed().as_millis() as u64,
                        "message": "令牌签发正常",
                    })
                }
                Err(e) => {
                    let msg = e.to_string();
                    let kind = GoogleDriveHub::classify_error(&msg);
                    guard.mark_error();
                    hub.record_pool_error(&acc.id, "", kind, pool.cooldown_base_secs, &msg);
                    json!({
                        "account_id": acc.id,
                        "name": acc.name,
                        "email": mask_email(&acc.email),
                        "ok": false,
                        "latency_ms": started.elapsed().as_millis() as u64,
                        "message": msg.chars().take(180).collect::<String>(),
                    })
                }
            }
        }));
    }

    let mut results = Vec::new();
    let mut ok_count = 0usize;
    for t in tasks {
        if let Ok(v) = t.await {
            if v.get("ok").and_then(|x| x.as_bool()).unwrap_or(false) {
                ok_count += 1;
            }
            results.push(v);
        }
    }
    Ok(Json(json!({
        "pool_id": pool.id,
        "total": results.len(),
        "ok_count": ok_count,
        "results": results,
    })))
}

#[derive(Deserialize, Default)]
struct ProbePoolRolesReq {
    #[serde(default)]
    pub drive_id: String,
}

async fn probe_pool_drive_roles(
    State(st): State<ApiState>,
    AxumPath(id): AxumPath<String>,
    body: Option<Json<ProbePoolRolesReq>>,
) -> ApiResult<serde_json::Value> {
    let (pool, all_drives, members) = st
        .coord
        .db
        .run_blocking(move |db| {
            let Some(pool) = db.get_pool(&id)? else {
                return Ok(None);
            };
            let all_drives = db.list_drives()?;
            let mut members = Vec::new();
            for aid in &pool.account_ids {
                if let Some(acc) = db.get_account(aid)? {
                    members.push(acc);
                }
            }
            Ok(Some((pool, all_drives, members)))
        })
        .await
        .map_err(internal_err)?
        .ok_or_else(|| err_resp(StatusCode::NOT_FOUND, "号池不存在"))?;
    let req_drive_id = body
        .map(|Json(b)| b.drive_id.trim().to_string())
        .unwrap_or_default();

    let target_drives: Vec<DriveRecord> = if !req_drive_id.is_empty() {
        all_drives
            .into_iter()
            .filter(|d| d.drive_id == req_drive_id)
            .collect()
    } else {
        let bound: Vec<DriveRecord> = all_drives
            .iter()
            .filter(|d| d.pool_id == pool.id)
            .cloned()
            .collect();
        if !bound.is_empty() {
            bound
        } else {
            all_drives
        }
    };

    if target_drives.is_empty() {
        return Err(err_resp(
            StatusCode::BAD_REQUEST,
            "暂无可检测的目标网盘，请先在「网盘与目录树」添加网盘",
        ));
    }

    let sem = Arc::new(tokio::sync::Semaphore::new(16));
    let mut handles = Vec::new();
    for drv in &target_drives {
        for acc in &members {
            let permit = sem.clone().acquire_owned().await.map_err(internal_err)?;
            let hub = st.coord.gdrive.clone();
            let db = st.coord.db.clone();
            let acc_c = acc.clone();
            let did = drv.drive_id.clone();
            let is_td = drv.is_team_drive;
            handles.push(tokio::spawn(async move {
                let _permit = permit;
                let role = hub.probe_account_drive_role(&acc_c, &did, is_td).await;
                let _ = db.upsert_account_drive_role(&role).await;
                role
            }));
        }
    }

    let mut roles = Vec::new();
    for h in handles {
        if let Ok(r) = h.await {
            roles.push(r);
        }
    }

    // Build per-drive summary counts for quick toast & UI display
    let mut summary_by_drive = Vec::new();
    for drv in &target_drives {
        let mut manager = 0usize;
        let mut content_manager = 0usize;
        let mut contributor = 0usize;
        let mut commenter = 0usize;
        let mut viewer = 0usize;
        let mut no_access = 0usize;
        let mut error = 0usize;
        for r in roles.iter().filter(|x| x.drive_id == drv.drive_id) {
            match r.role.as_str() {
                "manager" => manager += 1,
                "content_manager" => content_manager += 1,
                "contributor" => contributor += 1,
                "commenter" => commenter += 1,
                "viewer" => viewer += 1,
                "no_access" => no_access += 1,
                _ => error += 1,
            }
        }
        summary_by_drive.push(json!({
            "drive_id": drv.drive_id,
            "drive_name": drv.drive_name,
            "manager": manager,
            "content_manager": content_manager,
            "contributor": contributor,
            "commenter": commenter,
            "viewer": viewer,
            "no_access": no_access,
            "error": error,
        }));
    }

    st.coord.emit_log(
        "INFO",
        "AccountPool",
        format!(
            "号池 '{}' 网盘权限检测完成：共检测 {} 个网盘 × {} 个成员",
            pool.name,
            target_drives.len(),
            members.len()
        ),
    );

    Ok(Json(json!({
        "pool_id": pool.id,
        "drives_probed": target_drives.len(),
        "roles": roles,
        "summary_by_drive": summary_by_drive,
    })))
}

async fn get_pool_sa_emails(
    State(st): State<ApiState>,
    AxumPath(id): AxumPath<String>,
) -> ApiResult<serde_json::Value> {
    let (pool, emails) = st
        .coord
        .db
        .run_blocking(move |db| {
            let Some(pool) = db.get_pool(&id)? else {
                return Ok(None);
            };
            let mut emails = Vec::new();
            for aid in &pool.account_ids {
                if let Some(acc) = db.get_account(aid)? {
                    // Strictly export Service Account emails only (never personal OAuth emails or secrets)
                    if acc.is_service_account() && !acc.email.trim().is_empty() {
                        emails.push(acc.email.trim().to_string());
                    }
                }
            }
            Ok(Some((pool, emails)))
        })
        .await
        .map_err(internal_err)?
        .ok_or_else(|| err_resp(StatusCode::NOT_FOUND, "号池不存在"))?;
    let chunks: Vec<Vec<String>> = emails.chunks(10).map(|c| c.to_vec()).collect();
    Ok(Json(json!({
        "pool_id": pool.id,
        "pool_name": pool.name,
        "count": emails.len(),
        "emails": emails,
        "chunks": chunks,
    })))
}

#[derive(Deserialize)]
struct GcpProjectsQuery {
    pub account_id: String,
    #[serde(default)]
    pub project_id: String,
}

async fn sa_provision_list_gcp_projects(
    State(st): State<ApiState>,
    Query(q): Query<GcpProjectsQuery>,
) -> ApiResult<Vec<GcpProjectBrief>> {
    let inspect = if q.project_id.trim().is_empty() {
        None
    } else {
        Some(q.project_id.trim())
    };
    let projects = st
        .coord
        .list_gcp_projects_with_stats(&q.account_id, inspect)
        .await
        .map_err(|e| {
            st.coord
                .emit_log("ERROR", "AutoSA", format!("读取 GCP 项目失败: {}", e));
            internal_err(e)
        })?;
    Ok(Json(projects))
}

#[derive(Deserialize)]
struct CheckDrivesProvisionReq {
    pub drive_admin_account_id: String,
    #[serde(default)]
    pub drive_ids: Vec<String>,
    #[serde(default)]
    pub pool_id: String,
    #[serde(default)]
    pub candidate_emails: Vec<String>,
}

async fn sa_provision_check_drives(
    State(st): State<ApiState>,
    Json(req): Json<CheckDrivesProvisionReq>,
) -> ApiResult<Vec<DriveAdminCheckItem>> {
    let mut cands = req.candidate_emails;
    if !req.pool_id.trim().is_empty() {
        let pool_id = req.pool_id.trim().to_string();
        let pool_emails = st
            .coord
            .db
            .run_blocking(move |db| {
                let mut found = Vec::new();
                if let Some(pool) = db.get_pool(&pool_id)? {
                    for aid in &pool.account_ids {
                        if let Some(acc) = db.get_account(aid)? {
                            if acc.is_service_account() && !acc.email.trim().is_empty() {
                                found.push(acc.email);
                            }
                        }
                    }
                }
                Ok(found)
            })
            .await
            .map_err(internal_err)?;
        cands.extend(pool_emails);
    }
    let items = st
        .coord
        .check_drives_for_sa_provision(&req.drive_admin_account_id, &req.drive_ids, &cands)
        .await
        .map_err(|e| {
            st.coord
                .emit_log("ERROR", "AutoSA", format!("预检共享盘水位失败: {}", e));
            internal_err(e)
        })?;
    Ok(Json(items))
}

async fn sa_provision_run(
    State(st): State<ApiState>,
    Json(req): Json<SaProvisionRunReq>,
) -> ApiResult<SaProvisionRunReport> {
    let report = st.coord.run_sa_provision(&req).await.map_err(|e| {
        st.coord
            .emit_log("ERROR", "AutoSA", format!("自动签发/授权 SA 失败: {}", e));
        internal_err(e)
    })?;
    Ok(Json(report))
}

async fn sa_provision_revoke(
    State(st): State<ApiState>,
    Json(req): Json<SaProvisionRevokeReq>,
) -> ApiResult<SaProvisionRevokeReport> {
    let report = st
        .coord
        .revoke_sa_drive_permissions(&req)
        .await
        .map_err(|e| {
            st.coord
                .emit_log("ERROR", "AutoSA", format!("收回共享盘权限失败: {}", e));
            internal_err(e)
        })?;
    Ok(Json(report))
}

#[derive(Deserialize)]
struct OrgGroupsQuery {
    pub account_id: String,
}

async fn sa_provision_list_org_groups(
    State(st): State<ApiState>,
    Query(q): Query<OrgGroupsQuery>,
) -> ApiResult<Vec<OrgGroupBrief>> {
    let groups = st
        .coord
        .list_org_groups_for_account(&q.account_id)
        .await
        .map_err(|e| {
            st.coord
                .emit_log("ERROR", "AutoSA", format!("读取域名群组列表失败: {}", e));
            internal_err(e)
        })?;
    Ok(Json(groups))
}

#[derive(Deserialize)]
struct FreeGroupsQuery {
    #[serde(default)]
    pub drive_admin_account_id: String,
}

async fn sa_provision_list_free_groups(
    State(st): State<ApiState>,
    Query(q): Query<FreeGroupsQuery>,
) -> ApiResult<Vec<serde_json::Value>> {
    let admin = if q.drive_admin_account_id.trim().is_empty() {
        None
    } else {
        Some(q.drive_admin_account_id.trim())
    };
    let groups = st
        .coord
        .list_free_groups_for_account(admin)
        .await
        .map_err(internal_err)?;
    Ok(Json(groups))
}

async fn sa_provision_cleanup(
    State(st): State<ApiState>,
    Json(req): Json<SaCleanupReq>,
) -> ApiResult<SaCleanupReport> {
    let report = st.coord.run_sa_cleanup(&req).await.map_err(|e| {
        st.coord
            .emit_log("ERROR", "AutoSA", format!("全链路清理 SA 失败: {}", e));
        internal_err(e)
    })?;
    Ok(Json(report))
}

async fn delete_account(
    State(st): State<ApiState>,
    AxumPath(id): AxumPath<String>,
) -> ApiResult<serde_json::Value> {
    st.coord
        .db
        .delete_account(&id)
        .await
        .map_err(internal_err)?;
    Ok(Json(json!({ "ok": true })))
}

async fn discover_drives(
    State(st): State<ApiState>,
    AxumPath(id): AxumPath<String>,
) -> ApiResult<serde_json::Value> {
    let acc = st
        .coord
        .db
        .get_account(&id)
        .await
        .map_err(internal_err)?
        .ok_or_else(|| err_resp(StatusCode::NOT_FOUND, "Account not found"))?;
    let email = st
        .coord
        .gdrive
        .fetch_account_email(&acc)
        .await
        .map_err(internal_err)?;
    let shared_drives = st
        .coord
        .gdrive
        .list_accessible_shared_drives(&acc)
        .await
        .map_err(internal_err)?;
    Ok(Json(json!({
        "email": mask_email(&email),
        "shared_drives": shared_drives
    })))
}

#[derive(Deserialize)]
struct CreateDriveReq {
    pub drive_id: String,
    pub account_id: String,
    #[serde(default)]
    pub watch_account_id: String,
    #[serde(default)]
    pub pool_id: String,
    pub drive_name: String,
    #[serde(default)]
    pub remark: String,
    #[serde(default = "default_true_fn")]
    pub is_team_drive: bool,
}

async fn list_drives(State(st): State<ApiState>) -> ApiResult<Vec<DriveRecord>> {
    Ok(Json(st.coord.db.list_drives().await.map_err(internal_err)?))
}

async fn upsert_drive(
    State(st): State<ApiState>,
    Json(req): Json<CreateDriveReq>,
) -> ApiResult<DriveRecord> {
    let existing = st
        .coord
        .db
        .get_drive(req.drive_id.trim())
        .await
        .map_err(internal_err)?;
    let rec = DriveRecord {
        drive_id: req.drive_id.trim().to_string(),
        account_id: req.account_id.trim().to_string(),
        watch_account_id: if !req.watch_account_id.trim().is_empty() {
            req.watch_account_id.trim().to_string()
        } else {
            existing
                .as_ref()
                .map(|e| e.watch_account_id.clone())
                .unwrap_or_default()
        },
        pool_id: if !req.pool_id.trim().is_empty() {
            req.pool_id.trim().to_string()
        } else {
            existing
                .as_ref()
                .map(|e| e.pool_id.clone())
                .unwrap_or_default()
        },
        pull_concurrency_mode: existing
            .as_ref()
            .map(|e| e.pull_concurrency_mode.clone())
            .unwrap_or_else(|| "auto".to_string()),
        pull_concurrency: existing.as_ref().map(|e| e.pull_concurrency).unwrap_or(0),
        pull_stream_cap: existing.as_ref().map(|e| e.pull_stream_cap).unwrap_or(0),
        pull_calibrated_at: existing.as_ref().and_then(|e| e.pull_calibrated_at),
        drive_name: req.drive_name.trim().to_string(),
        remark: req.remark.trim().to_string(),
        is_team_drive: req.is_team_drive,
        start_page_token: existing
            .as_ref()
            .map(|e| e.start_page_token.clone())
            .unwrap_or_default(),
        watch_channel_id: existing
            .as_ref()
            .map(|e| e.watch_channel_id.clone())
            .unwrap_or_default(),
        watch_resource_id: existing
            .as_ref()
            .map(|e| e.watch_resource_id.clone())
            .unwrap_or_default(),
        watch_expiration: existing.as_ref().and_then(|e| e.watch_expiration),
        total_nodes: existing.as_ref().map(|e| e.total_nodes).unwrap_or(0),
        last_full_sync_at: existing.as_ref().and_then(|e| e.last_full_sync_at),
        last_inc_sync_at: existing.as_ref().and_then(|e| e.last_inc_sync_at),
    };
    st.coord.db.upsert_drive(&rec).await.map_err(internal_err)?;
    Ok(Json(rec))
}

#[derive(Deserialize)]
struct UpdateDriveRemarkReq {
    pub account_id: Option<String>,
    pub watch_account_id: Option<String>,
    pub pool_id: Option<String>,
    pub pull_concurrency_mode: Option<String>,
    pub pull_concurrency: Option<usize>,
    pub pull_stream_cap: Option<usize>,
    pub drive_name: Option<String>,
    pub remark: String,
}

async fn update_drive_remark(
    State(st): State<ApiState>,
    AxumPath(id): AxumPath<String>,
    Json(req): Json<UpdateDriveRemarkReq>,
) -> ApiResult<serde_json::Value> {
    let mut drive = st
        .coord
        .db
        .get_drive(&id)
        .await
        .map_err(internal_err)?
        .ok_or_else(|| err_resp(StatusCode::NOT_FOUND, "Drive not found"))?;

    let mut notice: Option<String> = None;
    let old_eff_watch_id = drive.effective_watch_account_id().to_string();

    if let Some(new_acc_id) = req
        .account_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        if new_acc_id != drive.account_id {
            let new_acc = st
                .coord
                .db
                .get_account(new_acc_id)
                .await
                .map_err(internal_err)?
                .ok_or_else(|| err_resp(StatusCode::BAD_REQUEST, "目标 Google 账号不存在"))?;
            drive.account_id = new_acc.id;
            st.coord.emit_log(
                "INFO",
                "Drive",
                format!(
                    "网盘 '{}' ({}) 已换绑主账号 -> '{}'",
                    drive.drive_name, drive.drive_id, new_acc.name
                ),
            );
        }
    }

    if let Some(ref wid_raw) = req.watch_account_id {
        let wid = wid_raw.trim();
        if wid.is_empty() {
            if !drive.watch_account_id.is_empty() {
                drive.watch_account_id.clear();
                st.coord.emit_log(
                    "INFO",
                    "Drive",
                    format!(
                        "网盘 '{}' 已清除独立 Push 通知账号（回落跟随主账号）",
                        drive.drive_name
                    ),
                );
            }
        } else if wid != drive.watch_account_id {
            let watch_acc = st
                .coord
                .db
                .get_account(wid)
                .await
                .map_err(internal_err)?
                .ok_or_else(|| err_resp(StatusCode::BAD_REQUEST, "目标 Webhook 通知账号不存在"))?;
            drive.watch_account_id = watch_acc.id;
            st.coord.emit_log(
                "INFO",
                "Drive",
                format!(
                    "网盘 '{}' ({}) 已切换 Webhook/增量通知账号 -> '{}'",
                    drive.drive_name, drive.drive_id, watch_acc.name
                ),
            );
        }
    }

    // Stop the active Push channel ONLY if the effective watch account actually changed
    let new_eff_watch_id = drive.effective_watch_account_id().to_string();
    if new_eff_watch_id != old_eff_watch_id && !drive.watch_channel_id.is_empty() {
        if let Ok(Some(old_watch_acc)) = st.coord.db.get_account(&old_eff_watch_id).await {
            let _ = st
                .coord
                .gdrive
                .stop_watch_channel(
                    &old_watch_acc,
                    &drive.watch_channel_id,
                    &drive.watch_resource_id,
                )
                .await;
        }
        drive.watch_channel_id.clear();
        drive.watch_resource_id.clear();
        drive.watch_expiration = None;
        let new_label = st
            .coord
            .db
            .get_account(&new_eff_watch_id)
            .await
            .ok()
            .flatten()
            .map(|a| a.name)
            .unwrap_or(new_eff_watch_id);
        notice = Some(format!(
            "Push 通知账号已变更为「{}」，原有 Push 通道已停用，请点击「注册Push」以新通知账号重新开启",
            new_label
        ));
    }

    if let Some(ref pid_raw) = req.pool_id {
        let pid = pid_raw.trim();
        if pid.is_empty() {
            drive.pool_id.clear();
        } else {
            let pool = st
                .coord
                .db
                .get_pool(pid)
                .await
                .map_err(internal_err)?
                .ok_or_else(|| err_resp(StatusCode::BAD_REQUEST, "目标号池不存在"))?;
            drive.pool_id = pool.id;
        }
    }

    if let Some(ref mode_raw) = req.pull_concurrency_mode {
        let mode = mode_raw.trim().to_ascii_lowercase();
        if mode == "manual" {
            drive.pull_concurrency_mode = "manual".to_string();
            if let Some(c) = req.pull_concurrency {
                drive.pull_concurrency = c.max(1);
            } else if drive.pull_concurrency == 0 {
                drive.pull_concurrency = 4;
            }
        } else {
            drive.pull_concurrency_mode = "auto".to_string();
            if let Some(c) = req.pull_concurrency {
                drive.pull_concurrency = c;
                if c == 0 {
                    drive.pull_calibrated_at = None;
                }
            }
        }
    } else if let Some(c) = req.pull_concurrency {
        if drive.pull_concurrency_mode == "manual" {
            drive.pull_concurrency = c.max(1);
        } else {
            drive.pull_concurrency = c;
            if c == 0 {
                drive.pull_calibrated_at = None;
            }
        }
    }

    if let Some(cap) = req.pull_stream_cap {
        drive.pull_stream_cap = cap.min(512);
    }

    if let Some(n) = req
        .drive_name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        if n != drive.drive_name {
            let old_name = drive.drive_name.clone();
            drive.drive_name = n.to_string();
            st.coord.emit_log(
                "WARN",
                "Drive",
                format!(
                    "网盘名称已从 '{}' 修改为 '{}'，目录树根节点名已同步更新，请核对依赖旧前缀的同步任务与 Rclone 映射",
                    old_name, drive.drive_name
                ),
            );
        }
    }

    drive.remark = req.remark.trim().to_string();
    st.coord
        .db
        .upsert_drive(&drive)
        .await
        .map_err(internal_err)?;
    Ok(Json(json!({
        "drive": drive,
        "notice": notice
    })))
}

async fn delete_drive(
    State(st): State<ApiState>,
    AxumPath(id): AxumPath<String>,
) -> ApiResult<serde_json::Value> {
    st.coord.db.delete_drive(&id).await.map_err(internal_err)?;
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
struct PullTreeQuery {
    #[serde(default)]
    recalibrate: bool,
    #[serde(default)]
    continue_calibrate: bool,
}

async fn trigger_pull_tree(
    State(st): State<ApiState>,
    AxumPath(id): AxumPath<String>,
    Query(q): Query<PullTreeQuery>,
) -> ApiResult<serde_json::Value> {
    if q.recalibrate {
        st.coord
            .db
            .reset_drive_calibration(&id)
            .await
            .map_err(internal_err)?;
    }
    let continue_round = q.continue_calibrate && !q.recalibrate;
    let started = st
        .coord
        .spawn_pull_drive_full_tree_ex(&id, continue_round)
        .await
        .map_err(internal_err)?;
    Ok(Json(json!({
        "started": started,
        "recalibrate": q.recalibrate,
        "continue_calibrate": continue_round,
        "message": if started {
            if q.recalibrate {
                "已重置流数并在后台启动快速探顶校对拉树"
            } else if continue_round {
                "已在后台启动下一轮续探：直接从当前已验证流数起步向上探顶"
            } else {
                "全量目录树拉取已在后台启动，可在网盘页或运行日志查看实时进度"
            }
        } else {
            "该网盘已在全量拉取目录树中，请勿重复启动"
        }
    })))
}

async fn recalibrate_drive(
    State(st): State<ApiState>,
    AxumPath(id): AxumPath<String>,
) -> ApiResult<DriveRecord> {
    let drive = st
        .coord
        .db
        .run_blocking_write(move |db| {
            db.reset_drive_calibration(&id)?;
            db.get_drive(&id)
        })
        .await
        .map_err(internal_err)?
        .ok_or_else(|| err_resp(StatusCode::NOT_FOUND, "Drive not found"))?;
    st.coord.emit_log(
        "INFO",
        "Drive",
        format!(
            "已重置网盘 '{}' 的探顶锁定并发，下次全量拉树将重新自动校对",
            drive.drive_name
        ),
    );
    Ok(Json(drive))
}

#[derive(Deserialize)]
struct DryRunQuery {
    #[serde(default)]
    dry_run: bool,
}

async fn trigger_drive_incremental(
    State(st): State<ApiState>,
    AxumPath(id): AxumPath<String>,
    Query(q): Query<DryRunQuery>,
) -> ApiResult<Vec<SyncExecutionStats>> {
    let res = st
        .coord
        .run_drive_incremental_sync(&id, "ManualIncremental", q.dry_run)
        .await
        .map_err(internal_err)?;
    Ok(Json(res))
}

async fn register_drive_watch(
    State(st): State<ApiState>,
    AxumPath(id): AxumPath<String>,
) -> ApiResult<DriveRecord> {
    let cfg = st.coord.db.load_config().map_err(internal_err)?;
    if cfg.server.public_url.trim().is_empty() || !cfg.server.public_url.starts_with("https://") {
        return Err(err_resp(
            StatusCode::BAD_REQUEST,
            "注册 Google Drive Webhook 要求在「系统全局设置」填写以 https:// 开头的公网回调域名",
        ));
    }
    let id_for_db = id.clone();
    let (drive_opt, acc_opt) = st
        .coord
        .db
        .run_blocking(move |db| {
            let Some(drive) = db.get_drive(&id_for_db)? else {
                return Ok((None, None));
            };
            let watch_acc_id = drive.effective_watch_account_id().to_string();
            let acc = db.get_account(&watch_acc_id)?;
            Ok((Some(drive), acc))
        })
        .await
        .map_err(internal_err)?;
    let mut drive = drive_opt.ok_or_else(|| err_resp(StatusCode::NOT_FOUND, "Drive not found"))?;
    let acc = acc_opt.ok_or_else(|| err_resp(StatusCode::NOT_FOUND, "Webhook 通知账号不存在"))?;

    if drive.start_page_token.trim().is_empty() || drive.total_nodes <= 0 {
        return Err(err_resp(
            StatusCode::BAD_REQUEST,
            "请先执行一次「全量拉取目录树」建立本地目录索引后再注册 Google Push 实时通道（空树下开启增量会导致全部文件变成孤儿节点）",
        ));
    }
    let old_channel_id = drive.watch_channel_id.clone();
    let old_resource_id = drive.watch_resource_id.clone();
    let callback = format!(
        "{}/{}",
        cfg.server.public_url.trim_end_matches('/'),
        cfg.server.gd_webhook_path.trim_start_matches('/')
    );
    let reg = st
        .coord
        .gdrive
        .register_watch_channel(
            &acc,
            &drive.drive_id,
            drive.is_team_drive,
            &drive.start_page_token,
            &callback,
            &cfg.server.gd_webhook_secret,
        )
        .await
        .map_err(internal_err)?;

    drive.watch_channel_id = reg.channel_id;
    drive.watch_resource_id = reg.resource_id;
    drive.watch_expiration = Some(reg.expiration_ms);
    st.coord
        .db
        .update_drive_watch_channel(
            &drive.drive_id,
            &drive.watch_channel_id,
            &drive.watch_resource_id,
            drive.watch_expiration,
        )
        .await
        .map_err(internal_err)?;

    // Stop previous watch channel ONLY AFTER the new channel is registered and persisted
    if !old_channel_id.is_empty()
        && !old_resource_id.is_empty()
        && old_channel_id != drive.watch_channel_id
    {
        let _ = st
            .coord
            .gdrive
            .stop_watch_channel(&acc, &old_channel_id, &old_resource_id)
            .await;
    }

    st.coord.emit_log(
        "SUCCESS",
        "WebhookWatch",
        format!(
            "网盘 '{}' 已通过通知账号「{}」成功注册 Google Push 实时通道",
            drive.drive_name, acc.name
        ),
    );
    let drive = st
        .coord
        .db
        .get_drive(&id)
        .await
        .map_err(internal_err)?
        .unwrap_or(drive);
    Ok(Json(drive))
}

async fn stop_drive_watch(
    State(st): State<ApiState>,
    AxumPath(id): AxumPath<String>,
) -> ApiResult<DriveRecord> {
    let id_for_db = id.clone();
    let (drive_opt, acc_opt) = st
        .coord
        .db
        .run_blocking(move |db| {
            let Some(drive) = db.get_drive(&id_for_db)? else {
                return Ok((None, None));
            };
            let watch_acc_id = drive.effective_watch_account_id().to_string();
            let acc = db.get_account(&watch_acc_id).ok().flatten();
            Ok((Some(drive), acc))
        })
        .await
        .map_err(internal_err)?;
    let mut drive = drive_opt.ok_or_else(|| err_resp(StatusCode::NOT_FOUND, "Drive not found"))?;
    if let Some(acc) = acc_opt {
        let _ = st
            .coord
            .gdrive
            .stop_watch_channel(&acc, &drive.watch_channel_id, &drive.watch_resource_id)
            .await;
    }
    drive.watch_channel_id.clear();
    drive.watch_resource_id.clear();
    drive.watch_expiration = None;
    let drive_id_for_write = drive.drive_id.clone();
    let id_for_read = id.clone();
    let drive = st
        .coord
        .db
        .run_blocking_write(move |db| {
            db.update_drive_watch_channel(&drive_id_for_write, "", "", None)?;
            db.get_drive(&id_for_read)
        })
        .await
        .map_err(internal_err)?
        .unwrap_or(drive);
    Ok(Json(drive))
}

#[derive(Deserialize)]
struct BrowseQuery {
    #[serde(default)]
    parent_id: String,
}

async fn browse_drive_tree(
    State(st): State<ApiState>,
    AxumPath(id): AxumPath<String>,
    Query(q): Query<BrowseQuery>,
) -> ApiResult<serde_json::Value> {
    let target_pid = if q.parent_id.is_empty() {
        id.clone()
    } else {
        q.parent_id.clone()
    };
    let target_pid_for_db = target_pid.clone();
    let (current_path, children) = st
        .coord
        .db
        .run_blocking(move |db| {
            let current_path = db
                .resolve_node_path(&target_pid_for_db)?
                .unwrap_or_else(|| "/".to_string());
            let children = db.browse_children(&id, &target_pid_for_db)?;
            Ok((current_path, children))
        })
        .await
        .map_err(internal_err)?;
    Ok(Json(json!({
        "parent_id": target_pid,
        "current_path": current_path,
        "items": children
    })))
}

async fn inspect_drive_duplicates(
    State(st): State<ApiState>,
    AxumPath(id): AxumPath<String>,
) -> ApiResult<DriveDuplicatesSummary> {
    let summary = st
        .coord
        .db
        .run_blocking(move |db| {
            let Some(drive) = db.get_drive(&id)? else {
                return Ok(None);
            };
            let account_read_only = db
                .get_account(&drive.account_id)?
                .map(|a| a.read_only_lock)
                .unwrap_or(true);
            let summary = db.inspect_duplicate_siblings_summary(&id, account_read_only)?;
            Ok(Some(summary))
        })
        .await
        .map_err(internal_err)?
        .ok_or_else(|| err_resp(StatusCode::NOT_FOUND, "Drive not found"))?;
    Ok(Json(summary))
}

async fn run_drive_dedupe(
    State(st): State<ApiState>,
    AxumPath(id): AxumPath<String>,
    Json(opts): Json<DriveDedupeOptions>,
) -> ApiResult<DriveDedupeReport> {
    let report = st
        .coord
        .reconcile_drive_duplicates(&id, &opts)
        .await
        .map_err(internal_err)?;
    Ok(Json(report))
}

async fn start_drive_dedupe(
    State(st): State<ApiState>,
    AxumPath(id): AxumPath<String>,
    Json(opts): Json<DriveDedupeOptions>,
) -> ApiResult<serde_json::Value> {
    let started = st
        .coord
        .spawn_reconcile_drive_duplicates(&id, opts)
        .await
        .map_err(internal_err)?;
    Ok(Json(serde_json::json!({
        "started": started,
        "message": if started {
            "已启动后台一键整合去重任务，可在顶部进度条查看实时进度或随时停止"
        } else {
            "该网盘已有正在运行的一键整合去重任务"
        }
    })))
}

#[derive(Deserialize)]
struct ImportBenchDbReq {
    pub sqlite_path: String,
    pub account_id: String,
}

fn resolve_confined_sqlite_import_path(
    raw_path: &str,
    import_root: &Path,
) -> anyhow::Result<PathBuf> {
    let trimmed = raw_path.trim();
    if trimmed.is_empty() {
        anyhow::bail!("SQLite 路径不能为空");
    }
    if trimmed.contains('\0') {
        anyhow::bail!("SQLite 路径包含非法空字节");
    }

    let req_path = Path::new(trimmed);
    if req_path
        .components()
        .any(|c| matches!(c, std::path::Component::ParentDir))
    {
        anyhow::bail!("SQLite 路径不允许包含相对上级目录遍历 (..)");
    }

    let canonical_root = std::fs::canonicalize(import_root)
        .map_err(|e| anyhow::anyhow!("导入根目录不可用: {}", e))?;

    let candidate = if req_path.is_absolute() {
        req_path.to_path_buf()
    } else {
        let mut joined = canonical_root.clone();
        let mut has_normal = false;
        for component in req_path.components() {
            match component {
                std::path::Component::Normal(seg) => {
                    joined.push(seg);
                    has_normal = true;
                }
                std::path::Component::CurDir => {}
                std::path::Component::Prefix(_)
                | std::path::Component::RootDir
                | std::path::Component::ParentDir => {
                    anyhow::bail!("SQLite 相对路径包含非法路径组件");
                }
            }
        }
        if !has_normal {
            anyhow::bail!("SQLite 路径不能为空");
        }
        joined
    };

    let sym_meta = std::fs::symlink_metadata(&candidate)
        .map_err(|_| anyhow::anyhow!("SQLite 快照文件不存在或不可访问"))?;
    if sym_meta.file_type().is_symlink() || !sym_meta.is_file() {
        anyhow::bail!("仅允许导入位于允许目录内的普通 SQLite 文件（禁止符号链接或目录）");
    }

    let canonical_path = std::fs::canonicalize(&candidate)
        .map_err(|_| anyhow::anyhow!("无法解析 SQLite 快照文件路径"))?;
    if !canonical_path.starts_with(&canonical_root) || canonical_path == canonical_root {
        anyhow::bail!("SQLite 快照文件必须位于允许的导入目录内");
    }

    let meta = std::fs::metadata(&canonical_path)
        .map_err(|_| anyhow::anyhow!("无法读取 SQLite 快照文件元数据"))?;
    if !meta.is_file() {
        anyhow::bail!("SQLite 快照路径不是普通文件");
    }

    let has_valid_ext = canonical_path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| {
            e.eq_ignore_ascii_case("db")
                || e.eq_ignore_ascii_case("sqlite")
                || e.eq_ignore_ascii_case("sqlite3")
        })
        .unwrap_or(false);
    if !has_valid_ext {
        anyhow::bail!("仅支持导入 .db / .sqlite / .sqlite3 后缀的 SQLite 快照文件");
    }

    Ok(canonical_path)
}

fn validate_imported_drive_name(name: &str) -> anyhow::Result<()> {
    let trimmed = name.trim();
    if trimmed.is_empty() || matches!(trimmed, "." | "..") || name.chars().any(|c| c.is_control()) {
        anyhow::bail!(
            "名称 '{}' 不合法（不能为空、'.'/'..' 或包含 NUL/控制字符）",
            name
        );
    }
    Ok(())
}

async fn import_existing_sqlite_tree(
    State(st): State<ApiState>,
    Json(req): Json<ImportBenchDbReq>,
) -> ApiResult<serde_json::Value> {
    let raw_sqlite_path = req.sqlite_path.clone();
    let import_root = st.import_root.clone();
    let fs_permit = Arc::clone(&st.blocking_fs_semaphore)
        .acquire_owned()
        .await
        .map_err(|_| {
            err_resp(
                StatusCode::SERVICE_UNAVAILABLE,
                "blocking fs semaphore closed",
            )
        })?;
    let canonical_path = tokio::task::spawn_blocking(move || {
        let _permit = fs_permit;
        resolve_confined_sqlite_import_path(&raw_sqlite_path, &import_root)
    })
    .await
    .map_err(|e| internal_err(anyhow::anyhow!("sqlite import path check failed: {}", e)))?
    .map_err(|e| err_resp(StatusCode::BAD_REQUEST, e))?;

    let account_id = req.account_id.clone();
    type ImportedDriveBatch = (Vec<(DriveRecord, Vec<CloudNode>)>, usize);
    let (prepared, total_imported) = tokio::task::spawn_blocking(
        move || -> anyhow::Result<ImportedDriveBatch> {
            // Open strictly read-only without SQLITE_OPEN_CREATE or SQLITE_OPEN_URI.
            // Imported snapshots should be closed or in rollback journal mode so SQLite
            // does not need to create WAL/SHM sidecar files.
            let src_conn = rusqlite::Connection::open_with_flags(
                &canonical_path,
                rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY
                    | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX,
            )?;
            let mut d_stmt =
                src_conn.prepare("SELECT drive_id, drive_name, start_page_token FROM gd_drives")?;
            let drives: Vec<(String, String, String)> = d_stmt
                .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
                .collect::<Result<Vec<_>, _>>()?;

            let mut prepared: Vec<(DriveRecord, Vec<CloudNode>)> = Vec::with_capacity(drives.len());
            let mut total_imported = 0usize;
            for (did, dname, tok) in &drives {
                validate_imported_drive_name(dname)
                    .map_err(|e| anyhow::anyhow!("导入的共享盘名称不合法 ({}): {}", did, e))?;

                let mut n_stmt = src_conn.prepare(
                    "SELECT id, parent_id, name, is_dir, size FROM gd_nodes WHERE drive_id = ?1 AND id != ?1",
                )?;
                let nodes: Vec<CloudNode> = n_stmt
                    .query_map([did], |r| {
                        let is_dir = r.get::<_, i64>(3)? != 0;
                        Ok(CloudNode {
                            id: r.get(0)?,
                            drive_id: did.clone(),
                            parent_id: r.get(1)?,
                            name: r.get(2)?,
                            mime_type: if is_dir {
                                "application/vnd.google-apps.folder".into()
                            } else {
                                "application/octet-stream".into()
                            },
                            is_dir,
                            size: r.get(4)?,
                            md5_checksum: String::new(),
                            modified_time: 0,
                            shortcut_target_id: String::new(),
                            shortcut_target_mime: String::new(),
                            trashed: false,
                        })
                    })?
                    .collect::<Result<Vec<_>, _>>()?;

                for node in &nodes {
                    validate_imported_drive_name(&node.name).map_err(|e| {
                        anyhow::anyhow!("导入的节点名称不合法 (id={}): {}", node.id, e)
                    })?;
                }

                let rec = DriveRecord {
                    drive_id: did.clone(),
                    account_id: account_id.clone(),
                    watch_account_id: String::new(),
                    pool_id: String::new(),
                    pull_concurrency_mode: "auto".into(),
                    pull_concurrency: 0,
                    pull_stream_cap: 0,
                    pull_calibrated_at: None,
                    drive_name: dname.clone(),
                    remark: String::new(),
                    is_team_drive: true,
                    start_page_token: tok.clone(),
                    watch_channel_id: String::new(),
                    watch_resource_id: String::new(),
                    watch_expiration: None,
                    total_nodes: nodes.len() as i64,
                    last_full_sync_at: Some(Utc::now()),
                    last_inc_sync_at: None,
                };
                total_imported += nodes.len();
                prepared.push((rec, nodes));
            }

            Ok((prepared, total_imported))
        },
    )
    .await
    .map_err(|e| internal_err(anyhow::anyhow!("导入外部快照任务异常: {}", e)))?
    .map_err(internal_err)?;

    let drives_imported = prepared.len();
    if !prepared.is_empty() {
        st.coord
            .db
            .run_blocking_write(move |db| {
                for (rec, nodes) in &prepared {
                    db.upsert_drive(rec)?;
                    db.replace_drive_tree(rec, nodes)?;
                }
                Ok(())
            })
            .await
            .map_err(internal_err)?;
    }
    st.coord.emit_log(
        "SUCCESS",
        "Import",
        format!(
            "已从外部快照导入 {} 个共享盘、共 {} 条目录树节点",
            drives_imported, total_imported
        ),
    );
    Ok(Json(json!({
        "drives_imported": drives_imported,
        "nodes_imported": total_imported
    })))
}

// ---------------- Sync Tasks ----------------
async fn list_tasks(State(st): State<ApiState>) -> ApiResult<Vec<SyncTask>> {
    Ok(Json(st.coord.db.list_tasks().await.map_err(internal_err)?))
}

fn validate_task_local_roots(
    coord: &SyncCoordinator,
    task: &SyncTask,
) -> Result<(), (StatusCode, Json<serde_json::Value>)> {
    if !task.strm_output_dir.trim().is_empty() {
        filemanager::validate_configured_local_root(coord, &task.strm_output_dir, false)
            .map_err(fm_err)?;
    }
    if !task.local_mount_root.trim().is_empty() {
        filemanager::validate_configured_local_root(coord, &task.local_mount_root, false)
            .map_err(fm_err)?;
    }
    for m in &task.folder_mappings {
        let sub = m.strm_sub_dir.trim();
        if !sub.is_empty()
            && (Path::new(sub).is_absolute() || Path::new(sub).has_root() || sub.contains(':'))
        {
            filemanager::validate_configured_local_root(coord, sub, false).map_err(fm_err)?;
        }
    }
    Ok(())
}

async fn create_task(
    State(st): State<ApiState>,
    Json(mut task): Json<SyncTask>,
) -> ApiResult<SyncTask> {
    validate_sync_task(&task).map_err(|msg| err_resp(StatusCode::BAD_REQUEST, msg))?;
    validate_task_local_roots(&st.coord, &task)?;
    if task.id.trim().is_empty() {
        task.id = Uuid::new_v4().to_string();
    }
    st.coord.db.upsert_task(&task).await.map_err(internal_err)?;
    st.coord
        .emit_log("SUCCESS", "Task", format!("已保存同步任务 '{}'", task.name));
    Ok(Json(task))
}

async fn update_task(
    State(st): State<ApiState>,
    AxumPath(id): AxumPath<String>,
    Json(mut task): Json<SyncTask>,
) -> ApiResult<SyncTask> {
    validate_sync_task(&task).map_err(|msg| err_resp(StatusCode::BAD_REQUEST, msg))?;
    validate_task_local_roots(&st.coord, &task)?;
    task.id = id;
    st.coord.db.upsert_task(&task).await.map_err(internal_err)?;
    st.coord
        .emit_log("INFO", "Task", format!("已更新同步任务 '{}'", task.name));
    Ok(Json(task))
}

async fn delete_task(
    State(st): State<ApiState>,
    AxumPath(id): AxumPath<String>,
) -> ApiResult<serde_json::Value> {
    st.coord.db.delete_task(&id).await.map_err(internal_err)?;
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
struct RunTaskReq {
    pub mode: SyncTriggerMode,
    #[serde(default)]
    pub refresh_tree_first: bool,
    #[serde(default)]
    pub dry_run: bool,
    #[serde(default)]
    pub duplicate_policy: DuplicateStrmPolicy,
}

async fn run_task_now(
    State(st): State<ApiState>,
    AxumPath(id): AxumPath<String>,
    Json(req): Json<RunTaskReq>,
) -> ApiResult<SyncExecutionStats> {
    match req.mode {
        SyncTriggerMode::IncrementalApi | SyncTriggerMode::RealtimeWebhook => {
            let task = st
                .coord
                .db
                .get_task(&id)
                .await
                .map_err(internal_err)?
                .ok_or_else(|| err_resp(StatusCode::NOT_FOUND, "Task not found"))?;
            let mut list = st
                .coord
                .run_drive_incremental_sync(&task.drive_id, "TaskIncremental", req.dry_run)
                .await
                .map_err(internal_err)?;
            let found = list
                .iter()
                .position(|r| r.task_id == id)
                .map(|i| list.remove(i))
                .unwrap_or_else(|| SyncExecutionStats {
                    task_id: task.id,
                    task_name: task.name,
                    mode: "incremental_api".into(),
                    dry_run: req.dry_run,
                    sample_actions: vec!["网盘游标无新增变更".into()],
                    ..Default::default()
                });
            Ok(Json(found))
        }
        SyncTriggerMode::FullTree | SyncTriggerMode::FullLocal => {
            let rep = st
                .coord
                .run_task_full_sync_with_policy(
                    &id,
                    req.mode,
                    req.refresh_tree_first,
                    req.dry_run,
                    req.duplicate_policy,
                )
                .await
                .map_err(internal_err)?;
            Ok(Json(rep))
        }
    }
}

// ---------------- Approvals, Emby Plugin & Testers ----------------
async fn list_approvals(State(st): State<ApiState>) -> ApiResult<Vec<PendingApprovalBatch>> {
    Ok(Json(
        st.coord
            .db
            .list_pending_approvals()
            .await
            .map_err(internal_err)?,
    ))
}

async fn approve_batch(
    State(st): State<ApiState>,
    AxumPath(id): AxumPath<String>,
) -> ApiResult<SyncExecutionStats> {
    let rep = st
        .coord
        .approve_pending_batch(&id)
        .await
        .map_err(internal_err)?;
    Ok(Json(rep))
}

async fn reject_batch(
    State(st): State<ApiState>,
    AxumPath(id): AxumPath<String>,
) -> ApiResult<serde_json::Value> {
    let _ = st
        .coord
        .db
        .take_pending_approval(&id)
        .await
        .map_err(internal_err)?;
    st.coord
        .emit_log("INFO", "CircuitBreaker", "已丢弃挂起的批量删除批次");
    Ok(Json(json!({ "ok": true })))
}

async fn test_emby_connection(
    State(st): State<ApiState>,
    Json(mut srv): Json<EmbyServerConfig>,
) -> ApiResult<EmbyTestResult> {
    if srv.api_key.trim().is_empty() {
        if let Ok(existing) = st.coord.db.load_config() {
            if let Some(prev) = existing.emby_servers.iter().find(|e| e.id == srv.id) {
                if target_origin_matches(&srv.host, &prev.host) {
                    srv.api_key = prev.api_key.clone();
                }
            }
        }
    }
    let res = st
        .coord
        .dispatcher
        .test_emby_server(&srv)
        .await
        .map_err(internal_err)?;
    st.coord.emit_log(
        "SUCCESS",
        "EmbyTest",
        format!(
            "Emby '{}' 连接成功：{} v{}（共 {} 个媒体库）",
            srv.name,
            res.server_name,
            res.version,
            res.libraries.len()
        ),
    );
    Ok(Json(res))
}

#[derive(Deserialize)]
struct EmbyForceRefreshReq {
    pub server_id: Option<String>,
    pub target_path: String,
    #[serde(default)]
    pub replace_all_metadata: bool,
    #[serde(default = "default_true_fn")]
    pub replace_all_images: bool,
}

async fn emby_force_refresh(
    State(st): State<ApiState>,
    Json(req): Json<EmbyForceRefreshReq>,
) -> ApiResult<serde_json::Value> {
    let cfg = st.coord.db.load_config().map_err(internal_err)?;
    let msgs = st
        .coord
        .dispatcher
        .manual_force_refresh_emby(
            &cfg.emby_servers,
            req.server_id.as_deref().filter(|s| !s.is_empty()),
            req.target_path.trim(),
            req.replace_all_metadata,
            req.replace_all_images,
        )
        .await
        .map_err(internal_err)?;
    for m in &msgs {
        st.coord.emit_log("SUCCESS", "EmbyForceRefresh", m.clone());
    }
    Ok(Json(json!({ "results": msgs })))
}

#[derive(Deserialize)]
struct EmbyWebhookQuery {
    #[serde(default)]
    token: String,
}

fn verify_emby_webhook_secret(configured_secret: &str, provided_token: &str) -> bool {
    let expected = configured_secret.trim();
    if expected.is_empty() || provided_token.is_empty() {
        return false;
    }
    constant_time_eq(provided_token.as_bytes(), expected.as_bytes())
}

fn collect_canonical_strm_roots(cfg: &AppConfig, tasks: &[SyncTask]) -> Vec<PathBuf> {
    let mut roots = Vec::new();
    let mut push_root = |raw: &str| {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return;
        }
        if let Ok(canon) = std::fs::canonicalize(trimmed) {
            if canon.is_dir() && !roots.contains(&canon) {
                roots.push(canon);
            }
        }
    };
    push_root(&cfg.strm_defaults.default_strm_output_root);
    for task in tasks {
        push_root(&task.strm_output_dir);
    }
    roots
}

fn resolve_confined_strm_path(
    candidate: &Path,
    canonical_roots: &[PathBuf],
) -> Option<(PathBuf, PathBuf)> {
    let meta = std::fs::symlink_metadata(candidate).ok()?;
    if meta.file_type().is_symlink() || !meta.is_file() {
        return None;
    }
    let canonical_target = std::fs::canonicalize(candidate).ok()?;
    if !canonical_target.is_file() {
        return None;
    }
    let is_strm = canonical_target
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.eq_ignore_ascii_case("strm"))
        .unwrap_or(false);
    if !is_strm {
        return None;
    }
    let matched_root = canonical_roots
        .iter()
        .filter(|root| canonical_target.starts_with(root) && canonical_target != **root)
        .max_by_key(|root| root.components().count())?
        .clone();
    Some((matched_root, canonical_target))
}

/// Symedia-style Inbound Emby Webhook Callback (`library.new` & `library.deleted`)
async fn handle_emby_inbound_webhook(
    State(st): State<ApiState>,
    Query(q): Query<EmbyWebhookQuery>,
    Json(payload): Json<serde_json::Value>,
) -> impl IntoResponse {
    let cfg = match st.coord.db.load_config() {
        Ok(cfg) => cfg,
        Err(err) => {
            tracing::error!(
                "Emby webhook failed to load configuration; rejecting request fail-closed: {}",
                err
            );
            return StatusCode::SERVICE_UNAVAILABLE;
        }
    };
    if !verify_emby_webhook_secret(&cfg.emby_webhook.callback_secret, &q.token) {
        return StatusCode::FORBIDDEN;
    }

    let event_name = payload
        .get("Event")
        .and_then(|v| v.as_str())
        .unwrap_or_default();
    let item_name = payload
        .pointer("/Item/Name")
        .and_then(|v| v.as_str())
        .unwrap_or("未知媒体");
    let item_path = payload
        .pointer("/Item/Path")
        .and_then(|v| v.as_str())
        .unwrap_or_default();

    st.coord.emit_log(
        "INFO",
        "EmbyWebhook",
        format!(
            "收到 Emby 回调事件 '{}'：{} ({})",
            event_name, item_name, item_path
        ),
    );

    if event_name == "library.new" && cfg.emby_webhook.push_library_new_to_notify {
        let public_link = cfg
            .emby_servers
            .first()
            .map(|s| s.public_host.trim())
            .filter(|s| !s.is_empty())
            .unwrap_or("");
        let msg = if public_link.is_empty() {
            format!("名称：{}\n路径：{}", item_name, item_path)
        } else {
            format!(
                "名称：{}\n路径：{}\n播放入口：{}",
                item_name, item_path, public_link
            )
        };
        let _ = st
            .coord
            .dispatcher
            .broadcast_notification(
                &cfg,
                &st.coord.gdrive.get_client(),
                "emby_event",
                "✨ Emby 新媒体入库通知",
                &msg,
            )
            .await;
    } else if event_name.contains("deleted")
        && cfg.emby_webhook.sync_delete_enabled
        && !item_path.is_empty()
    {
        // Reverse map Emby path back to StrmFlow local STRM path
        let mut local_p = item_path.replace('\\', "/");
        if let Some(srv) = cfg.emby_servers.first() {
            for r in &srv.path_mappings {
                let to = r.to_prefix.trim().replace('\\', "/");
                let from = r.from_prefix.trim().replace('\\', "/");
                if !to.is_empty() && local_p.starts_with(&to) {
                    local_p = format!("{}{}", from.trim_end_matches('/'), &local_p[to.len()..]);
                    break;
                }
            }
        }
        let excluded = cfg
            .emby_webhook
            .sync_delete_exclude_dirs
            .replace('；', ";")
            .split(';')
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .any(|kw| local_p.contains(kw));
        if !excluded {
            let pb = PathBuf::from(&local_p);
            let is_strm_candidate = pb
                .extension()
                .and_then(|e| e.to_str())
                .map(|e| e.eq_ignore_ascii_case("strm"))
                .unwrap_or(false);
            if is_strm_candidate {
                let tasks = st.coord.db.list_tasks().await.unwrap_or_default();
                let Ok(fs_permit) = Arc::clone(&st.blocking_fs_semaphore).acquire_owned().await
                else {
                    return StatusCode::SERVICE_UNAVAILABLE;
                };
                enum EmbyDeleteOutcome {
                    Deleted(PathBuf),
                    NotFound,
                    Rejected,
                }
                let cfg_bg = cfg.clone();
                let outcome = tokio::task::spawn_blocking(move || {
                    let _permit = fs_permit;
                    let allowed_roots = collect_canonical_strm_roots(&cfg_bg, &tasks);
                    if let Some((matched_root, canonical_strm)) =
                        resolve_confined_strm_path(&pb, &allowed_roots)
                    {
                        if std::fs::remove_file(&canonical_strm).is_ok() {
                            let _ = gc_after_strm_deleted(
                                &matched_root,
                                &canonical_strm,
                                false,
                                false,
                                false,
                            );
                            EmbyDeleteOutcome::Deleted(canonical_strm)
                        } else {
                            EmbyDeleteOutcome::NotFound
                        }
                    } else {
                        EmbyDeleteOutcome::Rejected
                    }
                })
                .await;
                match outcome {
                    Ok(EmbyDeleteOutcome::Deleted(canonical_strm)) => {
                        st.coord.emit_log(
                            "INFO",
                            "EmbyDeleteSync",
                            format!(
                                "已响应 Emby 删除事件清理本地 STRM：{}",
                                canonical_strm.display()
                            ),
                        );
                    }
                    Ok(EmbyDeleteOutcome::Rejected) => {
                        st.coord.emit_log(
                            "WARN",
                            "EmbyDeleteSync",
                            format!("已拒绝删除未落在配置 STRM 根目录内的路径：{}", local_p),
                        );
                    }
                    Ok(EmbyDeleteOutcome::NotFound) | Err(_) => {}
                }
            }
        }
    }

    StatusCode::OK
}

async fn test_rclone_target(
    State(st): State<ApiState>,
    Json(mut target): Json<RcloneTarget>,
) -> ApiResult<serde_json::Value> {
    if target.clear_password {
        target.password.clear();
    } else if target.password.trim().is_empty() {
        if let Ok(existing) = st.coord.db.load_config() {
            if let Some(prev) = existing.rclone_targets.iter().find(|e| e.id == target.id) {
                if target_origin_matches(&target.host, &prev.host) {
                    target.password = prev.password.clone();
                }
            }
        }
    }
    let msg = st
        .coord
        .dispatcher
        .test_or_full_refresh_rclone(&target, false)
        .await
        .map_err(internal_err)?;
    st.coord.emit_log("SUCCESS", "RcloneTest", msg.clone());
    Ok(Json(json!({ "message": msg })))
}

async fn action_rclone_full_refresh(State(st): State<ApiState>) -> ApiResult<serde_json::Value> {
    let cfg = st.coord.db.load_config().map_err(internal_err)?;
    let results = st
        .coord
        .dispatcher
        .full_refresh_rclone_targets(&cfg.rclone_targets)
        .await;
    if results.is_empty() {
        return Err(err_resp(
            StatusCode::BAD_REQUEST,
            "未配置任何已启用的 Rclone 实例",
        ));
    }
    for r in &results {
        st.coord.emit_log("INFO", "QuickAction", r.clone());
    }
    Ok(Json(json!({ "results": results })))
}

async fn action_sync_all_incremental(State(st): State<ApiState>) -> ApiResult<serde_json::Value> {
    let drives = st.coord.db.list_drives().await.map_err(internal_err)?;
    let drives_to_sync: Vec<String> = drives
        .into_iter()
        .filter(|d| !d.start_page_token.is_empty())
        .map(|d| d.drive_id)
        .collect();
    let triggered = drives_to_sync.len();
    if triggered > 0 {
        let coord = st.coord.clone();
        let sem = Arc::clone(&st.sync_all_semaphore);
        tokio::spawn(async move {
            for did in drives_to_sync {
                let Ok(permit) = Arc::clone(&sem).acquire_owned().await else {
                    break;
                };
                let coord = coord.clone();
                tokio::spawn(async move {
                    let _permit = permit;
                    let _ = coord
                        .run_drive_incremental_sync(&did, "QuickActionSyncAll", false)
                        .await;
                });
            }
        });
    }
    Ok(Json(json!({
        "triggered_drives": triggered,
        "message": format!("已触发 {} 个网盘底座执行增量游标追赶", triggered)
    })))
}

async fn test_alist_target(
    State(st): State<ApiState>,
    Json(mut target): Json<AlistTarget>,
) -> ApiResult<serde_json::Value> {
    if target.token.trim().is_empty() {
        if let Ok(existing) = st.coord.db.load_config() {
            if let Some(prev) = existing.alist_targets.iter().find(|e| e.id == target.id) {
                if target_origin_matches(&target.host, &prev.host) {
                    target.token = prev.token.clone();
                }
            }
        }
    }
    let msg = st
        .coord
        .dispatcher
        .test_alist(&target)
        .await
        .map_err(internal_err)?;
    st.coord.emit_log("SUCCESS", "AlistTest", msg.clone());
    Ok(Json(json!({ "message": msg })))
}

async fn test_mount_rule(
    State(st): State<ApiState>,
    Json(rule): Json<CloudStatusRule>,
) -> ApiResult<serde_json::Value> {
    let policy = filemanager::MountSignFilePolicy::from_coordinator(&st.coord);
    let msg = st
        .coord
        .dispatcher
        .check_mount_rule_with_policy(&rule, policy)
        .await
        .map_err(fm_err)?;
    st.coord.emit_log("SUCCESS", "MountProbe", msg.clone());
    Ok(Json(json!({ "message": msg })))
}

#[derive(Deserialize)]
struct TestNotifyReq {
    pub channel: String, // "telegram" | "wechat" | "custom"
    pub config: AppConfig,
}

async fn test_message_notify(
    State(st): State<ApiState>,
    Json(mut req): Json<TestNotifyReq>,
) -> ApiResult<serde_json::Value> {
    if let Ok(existing) = st.coord.db.load_config() {
        if req.config.telegram.bot_token.trim().is_empty() {
            req.config.telegram.bot_token = existing.telegram.bot_token;
        }
        if wechat_origin_matches(&req.config.wechat.proxy_url, &existing.wechat.proxy_url) {
            if req.config.wechat.appsecret.trim().is_empty() {
                req.config.wechat.appsecret = existing.wechat.appsecret;
            }
            if req.config.wechat.bot_webhook_key.trim().is_empty() {
                req.config.wechat.bot_webhook_key = existing.wechat.bot_webhook_key;
            }
        }
        if target_origin_matches(&req.config.custom_notify.url, &existing.custom_notify.url) {
            merge_preserved_headers(
                &mut req.config.custom_notify.headers,
                &existing.custom_notify.headers,
            );
        }
    }
    let title = "🔔 StrmFlow 通知管道连通性测试";
    let content = format!(
        "这是一条来自 StrmFlow 控制台的测试通知。\n时间：{}",
        Utc::now().to_rfc3339()
    );
    let msg = match req.channel.as_str() {
        "telegram" => {
            let cli = if req.config.telegram.use_google_proxy {
                st.coord.gdrive.get_client()
            } else {
                st.coord.dispatcher.lan_client.clone()
            };
            st.coord
                .dispatcher
                .send_telegram(
                    &cli,
                    &req.config.telegram,
                    &format!("{}\n{}", title, content),
                )
                .await
                .map_err(internal_err)?
        }
        "wechat" => st
            .coord
            .dispatcher
            .send_wechat(&req.config.wechat, &format!("{}\n{}", title, content))
            .await
            .map_err(internal_err)?,
        _ => st
            .coord
            .dispatcher
            .send_custom_notify(&req.config.custom_notify, title, &content)
            .await
            .map_err(internal_err)?,
    };
    st.coord.emit_log("SUCCESS", "NotifyTest", msg.clone());
    Ok(Json(json!({ "message": msg })))
}

#[derive(Deserialize)]
struct TestOutboundWebhookReq {
    pub hook: OutboundWebhookConfig,
    pub test_path: String,
    #[serde(default = "default_create_action")]
    pub action: String,
}
fn default_create_action() -> String {
    "create".to_string()
}

async fn test_outbound_webhook(
    State(st): State<ApiState>,
    Json(req): Json<TestOutboundWebhookReq>,
) -> ApiResult<serde_json::Value> {
    st.coord
        .dispatcher
        .validate_outbound_url(req.hook.url.trim())
        .map_err(internal_err)?;
    let mut hook = req.hook;
    if hook.clear_secret {
        hook.secret.clear();
    }
    if let Ok(existing) = st.coord.db.load_config() {
        if let Some(prev) = existing.outbound_webhooks.iter().find(|e| e.id == hook.id) {
            if target_origin_matches(&hook.url, &prev.url) {
                if !hook.clear_secret && hook.secret.trim().is_empty() {
                    hook.secret = prev.secret.clone();
                }
                merge_preserved_headers(&mut hook.headers, &prev.headers);
            }
        }
    }
    hook.enabled = true;
    let ev = DownstreamChangeEvent {
        action: req.action,
        media_kind: "strm".into(),
        is_dir: false,
        cloud_rel_path: req.test_path.clone(),
        local_path: req.test_path,
        file_size: 1_073_741_824,
    };
    let logs = st
        .coord
        .dispatcher
        .notify_outbound_webhooks(&[hook], "Manual-Test", "test_drive", &[ev], &[])
        .await;
    for l in &logs {
        st.coord.emit_log("INFO", "WebhookTest", l.clone());
    }
    Ok(Json(json!({ "results": logs })))
}

#[derive(Deserialize)]
struct RegexPreviewReq {
    pub sample_path: String,
    #[serde(default)]
    pub shared_rules: Vec<RegexMappingRule>,
    #[serde(default)]
    pub rules: Vec<RegexMappingRule>,
    #[serde(default)]
    pub prefix_rules: Vec<PathRule>,
}

async fn preview_regex_rules(Json(req): Json<RegexPreviewReq>) -> ApiResult<serde_json::Value> {
    for (idx, r) in req.shared_rules.iter().chain(req.rules.iter()).enumerate() {
        if !r.regex.trim().is_empty() {
            if let Err(e) = regex::Regex::new(r.regex.trim()) {
                return Err(err_resp(
                    StatusCode::BAD_REQUEST,
                    format!("第 {} 条正则表达式语法错误: {}", idx + 1, e),
                ));
            }
        }
    }
    let (out, matched) = IntegrationDispatcher::apply_combined_mappings(
        &req.sample_path,
        &req.shared_rules,
        &req.rules,
        &req.prefix_rules,
    );
    Ok(Json(json!({
        "output_path": out,
        "matched": matched
    })))
}

// ---------------- Logs & History ----------------
async fn get_logs(State(st): State<ApiState>) -> ApiResult<Vec<RealtimeLogEvent>> {
    Ok(Json(st.coord.get_buffered_logs()))
}

async fn clear_mem_logs(State(st): State<ApiState>) -> ApiResult<serde_json::Value> {
    st.coord.clear_buffered_logs();
    Ok(Json(json!({ "ok": true })))
}

async fn clear_file_logs(State(st): State<ApiState>) -> ApiResult<serde_json::Value> {
    let raw_log_dir = st.coord.logging_config().log_dir;
    let validated_dir = filemanager::validate_log_dir(&st.coord, &raw_log_dir).map_err(fm_err)?;
    let removed = st.coord.clear_file_logs(validated_dir).await;
    st.coord.emit_log(
        "INFO",
        "LogCleanup",
        format!("已清理 {} 个磁盘历史日志文件", removed),
    );
    Ok(Json(json!({ "removed_files": removed })))
}

async fn list_history(State(st): State<ApiState>) -> ApiResult<Vec<(String, SyncExecutionStats)>> {
    Ok(Json(
        st.coord.db.list_history(80).await.map_err(internal_err)?,
    ))
}

async fn sse_events(
    State(st): State<ApiState>,
) -> Sse<impl tokio_stream::Stream<Item = Result<Event, Infallible>>> {
    let rx = st.coord.log_tx.subscribe();
    let mut shutdown_rx = st.shutdown_rx.clone();
    let stream = BroadcastStream::new(rx).filter_map(|res| match res {
        Ok(ev) => {
            let data = serde_json::to_string(&ev).unwrap_or_default();
            Some(Ok(Event::default().data(data)))
        }
        Err(_) => None,
    });
    let stream = futures::StreamExt::take_until(stream, async move {
        let _ = shutdown_rx.wait_for(|&shutting_down| shutting_down).await;
    });
    Sse::new(stream).keep_alive(KeepAlive::new().interval(Duration::from_secs(15)))
}

// ---------------- Google Drive Realtime Webhook Receiver ----------------
async fn handle_gd_webhook(State(st): State<ApiState>, headers: HeaderMap) -> impl IntoResponse {
    if *st.shutdown_rx.borrow() {
        return StatusCode::SERVICE_UNAVAILABLE;
    }
    let resource_state = headers
        .get("x-goog-resource-state")
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default();
    let channel_id = headers
        .get("x-goog-channel-id")
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default()
        .to_string();
    let channel_token = headers
        .get("x-goog-channel-token")
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default();

    let cfg = match st.coord.db.load_config() {
        Ok(cfg) => cfg,
        Err(err) => {
            tracing::error!(
                "Google Drive webhook failed to load configuration; rejecting request fail-closed: {}",
                err
            );
            return StatusCode::SERVICE_UNAVAILABLE;
        }
    };
    let expected_secret = cfg.server.gd_webhook_secret.trim();
    if expected_secret.is_empty()
        || channel_token.trim().is_empty()
        || !constant_time_eq(channel_token.as_bytes(), expected_secret.as_bytes())
    {
        return StatusCode::FORBIDDEN;
    }

    let Ok(Some(drive)) = st.coord.db.find_drive_by_channel(&channel_id).await else {
        // Silently ignore unknown/expired channels without flooding logs
        return StatusCode::NO_CONTENT;
    };

    if resource_state == "sync" {
        st.coord.emit_log(
            "INFO",
            "GDWebhook",
            format!(
                "收到网盘 '{}' Google Push 握手确认信号 (channel={})",
                drive.drive_name, channel_id
            ),
        );
        return StatusCode::OK;
    }

    {
        let now = Instant::now();
        let did = drive.drive_id.clone();
        let should_spawn = {
            let mut map = st.webhook_debouncer.lock();
            if let Some(entry) = map.get_mut(&did) {
                entry.last_seen = now;
                entry.dirty = true;
                if entry.worker_active {
                    false
                } else {
                    entry.first_seen = now;
                    entry.worker_active = true;
                    true
                }
            } else {
                map.insert(
                    did.clone(),
                    DriveDebounceState {
                        first_seen: now,
                        last_seen: now,
                        dirty: true,
                        worker_active: true,
                    },
                );
                true
            }
        };

        if should_spawn {
            let st_clone = st.clone();
            let mut shutdown_rx = st.shutdown_rx.clone();
            let guard = DebounceWorkerGuard::new(Arc::clone(&st.webhook_debouncer), did.clone());
            let mut tasks = st.webhook_tasks.lock();
            while tasks.try_join_next().is_some() {}
            tasks.spawn(async move {
                let mut guard = guard;
                loop {
                    if *shutdown_rx.borrow() {
                        break;
                    }
                    let cfg_now = st_clone.coord.db.load_config().unwrap_or_default();
                    let idle_secs = cfg_now.server.debounce_seconds.max(1);
                    let idle_target = Duration::from_secs(idle_secs);
                    let max_wait = Duration::from_secs(idle_secs.saturating_mul(3).clamp(30, 180));

                    let (sleep_dur, should_run) = {
                        let mut map = st_clone.webhook_debouncer.lock();
                        let Some(entry) = map.get_mut(&did) else {
                            guard.disarm();
                            break;
                        };
                        let idle_elapsed = entry.last_seen.elapsed();
                        let total_elapsed = entry.first_seen.elapsed();
                        if idle_elapsed >= idle_target || total_elapsed >= max_wait {
                            entry.dirty = false;
                            (Duration::ZERO, true)
                        } else {
                            let rem_idle = idle_target.saturating_sub(idle_elapsed);
                            let rem_max = max_wait.saturating_sub(total_elapsed);
                            (rem_idle.min(rem_max), false)
                        }
                    };

                    if !should_run {
                        let sleep = tokio::time::sleep(sleep_dur.max(Duration::from_millis(100)));
                        tokio::select! {
                            _ = sleep => {}
                            _ = shutdown_rx.wait_for(|&shutting_down| shutting_down) => {
                                break;
                            }
                        }
                        continue;
                    }

                    if *shutdown_rx.borrow() {
                        break;
                    }

                    if let Err(e) = st_clone
                        .coord
                        .run_drive_incremental_sync(&did, "RealtimeWebhook", false)
                        .await
                    {
                        st_clone.coord.emit_log(
                            "ERROR",
                            "GDWebhook",
                            format!("实时增量同步异常 ({}): {}", did, e),
                        );
                    }

                    if *shutdown_rx.borrow() {
                        break;
                    }

                    let mut map = st_clone.webhook_debouncer.lock();
                    if let Some(entry) = map.get_mut(&did) {
                        if entry.dirty {
                            entry.first_seen = Instant::now();
                            continue;
                        }
                    }
                    map.remove(&did);
                    guard.disarm();
                    break;
                }
            });
        }
    }
    StatusCode::OK
}

async fn fallback_router(
    State(st): State<ApiState>,
    headers: HeaderMap,
    uri: Uri,
    req: Request<Body>,
) -> Response {
    let path = uri.path();
    let cfg = st.coord.db.load_config().unwrap_or_default();
    if req.method() == axum::http::Method::POST && path == cfg.server.gd_webhook_path {
        return handle_gd_webhook(State(st), headers).await.into_response();
    }

    let rel = path.trim_start_matches('/');
    let asset_key = if rel.is_empty() { "index.html" } else { rel };

    if let Some(content) = EmbeddedUiAssets::get(asset_key) {
        let mime = mime_guess::from_path(asset_key)
            .first_or_octet_stream()
            .essence_str()
            .to_string();
        return ([(header::CONTENT_TYPE, mime)], content.data.into_owned()).into_response();
    }
    if let Some(index) = EmbeddedUiAssets::get("index.html") {
        return (
            [(header::CONTENT_TYPE, "text/html; charset=utf-8")],
            index.data.into_owned(),
        )
            .into_response();
    }
    (StatusCode::NOT_FOUND, "Not Found").into_response()
}

// ============================================================================
// Visual DAG Workflows API (CRUD, Manual Run, Run History, Public Webhook Trigger)
// ============================================================================

async fn list_workflows(State(st): State<ApiState>) -> ApiResult<Vec<WorkflowDefinition>> {
    let workflows = st
        .coord
        .db
        .list_workflows()
        .await
        .map_err(internal_err)?
        .into_iter()
        .map(redact_workflow)
        .collect();
    Ok(Json(workflows))
}

async fn create_workflow(
    State(st): State<ApiState>,
    Json(mut wf): Json<WorkflowDefinition>,
) -> ApiResult<WorkflowDefinition> {
    if wf.id.trim().is_empty() {
        wf.id = format!("wf-{}", &Uuid::new_v4().simple().to_string()[..10]);
    }
    if wf.webhook_token.trim().is_empty() {
        wf.webhook_token = Uuid::new_v4().simple().to_string();
    }
    wf.name = wf.name.trim().to_string();
    if wf.name.is_empty() {
        wf.name = "未命名工作流".to_string();
    }
    crate::workflow::validate_workflow_dag(&wf).map_err(internal_err)?;
    let now = Utc::now();
    wf.created_at = now;
    wf.updated_at = now;
    st.coord
        .db
        .upsert_workflow(&wf)
        .await
        .map_err(internal_err)?;
    st.coord
        .emit_log("INFO", "Workflow", format!("已创建工作流 '{}'", wf.name));
    redact_workflow_node_headers(&mut wf);
    Ok(Json(wf))
}

async fn update_workflow(
    State(st): State<ApiState>,
    AxumPath(id): AxumPath<String>,
    Json(mut wf): Json<WorkflowDefinition>,
) -> ApiResult<WorkflowDefinition> {
    wf.id = id.clone();
    let existing = st.coord.db.get_workflow(&id).await.map_err(internal_err)?;
    if wf.webhook_token.trim().is_empty() {
        wf.webhook_token = existing
            .as_ref()
            .map(|e| e.webhook_token.clone())
            .filter(|t| !t.trim().is_empty())
            .unwrap_or_else(|| Uuid::new_v4().simple().to_string());
    }
    if let Some(prev_wf) = existing.as_ref() {
        merge_preserved_workflow_node_headers(&mut wf, prev_wf);
    }
    wf.name = wf.name.trim().to_string();
    if wf.name.is_empty() {
        wf.name = "未命名工作流".to_string();
    }
    crate::workflow::validate_workflow_dag(&wf).map_err(internal_err)?;
    wf.updated_at = Utc::now();
    st.coord
        .db
        .upsert_workflow(&wf)
        .await
        .map_err(internal_err)?;
    Ok(Json(redact_workflow(wf)))
}

async fn rotate_workflow_token(
    State(st): State<ApiState>,
    AxumPath(id): AxumPath<String>,
) -> ApiResult<WorkflowDefinition> {
    let mut wf = st
        .coord
        .db
        .get_workflow(&id)
        .await
        .map_err(internal_err)?
        .ok_or_else(|| err_resp(StatusCode::NOT_FOUND, "工作流不存在"))?;
    wf.webhook_token = Uuid::new_v4().simple().to_string();
    wf.updated_at = Utc::now();
    st.coord
        .db
        .upsert_workflow(&wf)
        .await
        .map_err(internal_err)?;
    st.coord.emit_log(
        "INFO",
        "Workflow",
        format!("已重置工作流 '{}' 的 Webhook 密钥", wf.name),
    );
    redact_workflow_node_headers(&mut wf);
    Ok(Json(wf))
}

async fn delete_workflow(
    State(st): State<ApiState>,
    AxumPath(id): AxumPath<String>,
) -> ApiResult<serde_json::Value> {
    st.coord
        .db
        .delete_workflow(&id)
        .await
        .map_err(internal_err)?;
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize, Default)]
struct ManualWorkflowRunReq {
    #[serde(default)]
    pub entry_node_ids: Vec<String>,
    #[serde(default)]
    pub payload: serde_json::Value,
}

async fn run_workflow_manual(
    State(st): State<ApiState>,
    AxumPath(id): AxumPath<String>,
    body: Option<Json<ManualWorkflowRunReq>>,
) -> ApiResult<WorkflowRunRecord> {
    let wf = st
        .coord
        .db
        .get_workflow(&id)
        .await
        .map_err(internal_err)?
        .ok_or_else(|| err_resp(StatusCode::NOT_FOUND, "工作流不存在"))?;
    let req = body.map(|b| b.0).unwrap_or_default();
    let rec = crate::workflow::execute_workflow(
        &st.coord,
        &wf,
        "ManualRun",
        req.entry_node_ids,
        req.payload,
    )
    .await
    .map_err(internal_err)?;
    Ok(Json(rec))
}

async fn list_workflow_runs_api(
    State(st): State<ApiState>,
    AxumPath(id): AxumPath<String>,
) -> ApiResult<Vec<WorkflowRunRecord>> {
    Ok(Json(
        st.coord
            .db
            .list_workflow_runs(&id, 30)
            .await
            .map_err(internal_err)?,
    ))
}

#[derive(Deserialize, Default)]
struct WorkflowWebhookQuery {
    #[serde(default)]
    pub token: String,
    #[serde(default)]
    pub r#async: bool,
}

async fn trigger_workflow_webhook(
    State(st): State<ApiState>,
    AxumPath(id): AxumPath<String>,
    Query(q): Query<WorkflowWebhookQuery>,
    headers: HeaderMap,
    raw_body: axum::body::Bytes,
) -> ApiResult<serde_json::Value> {
    let wf = st
        .coord
        .db
        .get_workflow(&id)
        .await
        .map_err(internal_err)?
        .ok_or_else(|| err_resp(StatusCode::NOT_FOUND, "Workflow not found"))?;
    if !wf.enabled {
        return Err(err_resp(StatusCode::FORBIDDEN, "Workflow is disabled"));
    }

    let hdr_tok = headers
        .get("x-workflow-token")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .trim();
    let provided = if !q.token.trim().is_empty() {
        q.token.trim()
    } else {
        hdr_tok
    };
    let expected = wf.webhook_token.trim();
    if expected.is_empty() || !constant_time_eq(provided.as_bytes(), expected.as_bytes()) {
        return Err(err_resp(
            StatusCode::FORBIDDEN,
            "Invalid workflow webhook token",
        ));
    }

    let payload: serde_json::Value = if raw_body.is_empty() {
        json!({})
    } else {
        serde_json::from_slice(&raw_body)
            .unwrap_or_else(|_| json!({ "raw": String::from_utf8_lossy(&raw_body) }))
    };

    let entry_nodes: Vec<String> = wf
        .nodes
        .iter()
        .filter(|n| n.kind == "trigger_webhook")
        .map(|n| n.id.clone())
        .collect();

    if q.r#async {
        let permit = Arc::clone(&st.workflow_webhook_semaphore)
            .try_acquire_owned()
            .map_err(|_| {
                err_resp(
                    StatusCode::TOO_MANY_REQUESTS,
                    "Too many concurrent async workflow webhook runs",
                )
            })?;
        let coord = st.coord.clone();
        tokio::spawn(async move {
            let _permit = permit;
            let _ =
                crate::workflow::execute_workflow(&coord, &wf, "WebhookAPI", entry_nodes, payload)
                    .await;
        });
        return Ok(Json(json!({ "accepted": true, "mode": "async" })));
    }

    let rec = crate::workflow::execute_workflow(&st.coord, &wf, "WebhookAPI", entry_nodes, payload)
        .await
        .map_err(internal_err)?;
    Ok(Json(serde_json::to_value(rec).map_err(internal_err)?))
}

// ============================================================================
// Multi-Medium File Manager Handlers (`/api/fm/*`)
// ============================================================================

async fn fm_list_media(State(st): State<ApiState>) -> ApiResult<Vec<filemanager::FmStorageMedium>> {
    let list = filemanager::list_storage_media(&st.coord)
        .await
        .map_err(internal_err)?;
    Ok(Json(list))
}

async fn fm_add_root(
    State(st): State<ApiState>,
    Json(req): Json<filemanager::FmAddRootReq>,
) -> ApiResult<FileManagerRoot> {
    let raw_path = req.path.trim().to_string();
    if raw_path.is_empty() {
        return Err(err_resp(StatusCode::BAD_REQUEST, "目录路径不能为空"));
    }
    let coord = st.coord.clone();
    let canon = tokio::task::spawn_blocking(move || {
        filemanager::validate_configured_local_root(&coord, &raw_path, true)
    })
    .await
    .map_err(|e| internal_err(anyhow::anyhow!("校验本地根目录任务异常: {}", e)))?
    .map_err(fm_err)?;

    let norm_path = filemanager::path_to_display_slash(&canon);
    let label = if req.name.trim().is_empty() {
        canon
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| norm_path.clone())
    } else {
        req.name.trim().to_string()
    };

    let mut cfg = st.coord.db.load_config().map_err(internal_err)?;
    if cfg.file_manager_roots.iter().any(|r| {
        filemanager::strip_windows_verbatim_prefix_str(&r.path).replace('\\', "/") == norm_path
    }) {
        return Err(err_resp(
            StatusCode::BAD_REQUEST,
            "该目录已存在于收藏根目录中",
        ));
    }
    let item = FileManagerRoot {
        id: format!("fmroot-{}", Uuid::new_v4().simple()),
        name: label,
        path: norm_path,
    };
    cfg.file_manager_roots.push(item.clone());
    st.coord.db.save_config(&cfg).await.map_err(internal_err)?;
    Ok(Json(item))
}

async fn fm_init_root(
    State(st): State<ApiState>,
    Json(req): Json<filemanager::FmInitRootReq>,
) -> ApiResult<serde_json::Value> {
    let created_path = filemanager::init_local_root(&st.coord, &req.path)
        .await
        .map_err(fm_err)?;
    Ok(Json(json!({ "ok": true, "path": created_path })))
}

async fn fm_delete_root(
    State(st): State<ApiState>,
    AxumPath(id): AxumPath<String>,
) -> ApiResult<serde_json::Value> {
    let mut cfg = st.coord.db.load_config().map_err(internal_err)?;
    let before = cfg.file_manager_roots.len();
    cfg.file_manager_roots.retain(|r| r.id != id);
    if cfg.file_manager_roots.len() != before {
        st.coord.db.save_config(&cfg).await.map_err(internal_err)?;
    }
    Ok(Json(json!({ "ok": true })))
}

async fn fm_list_dir(
    State(st): State<ApiState>,
    Query(q): Query<filemanager::FmListQuery>,
) -> ApiResult<filemanager::FmListResp> {
    let resp = filemanager::list_directory(&st.coord, &q)
        .await
        .map_err(fm_err)?;
    Ok(Json(resp))
}

async fn fm_search(
    State(st): State<ApiState>,
    Query(q): Query<filemanager::FmSearchQuery>,
) -> ApiResult<filemanager::FmSearchResp> {
    let resp = filemanager::search_files(&st.coord, &q)
        .await
        .map_err(fm_err)?;
    Ok(Json(resp))
}

async fn fm_mkdir(
    State(st): State<ApiState>,
    Json(req): Json<filemanager::FmMkdirReq>,
) -> ApiResult<filemanager::FmEntry> {
    let entry = filemanager::mkdir(&st.coord, &req).await.map_err(fm_err)?;
    Ok(Json(entry))
}

async fn fm_rename(
    State(st): State<ApiState>,
    Json(req): Json<filemanager::FmRenameReq>,
) -> ApiResult<serde_json::Value> {
    filemanager::rename_item(&st.coord, &req)
        .await
        .map_err(fm_err)?;
    Ok(Json(json!({ "ok": true })))
}

async fn fm_batch_rename_preview(
    State(st): State<ApiState>,
    Json(req): Json<filemanager::FmBatchRenamePreviewReq>,
) -> ApiResult<Vec<filemanager::FmBatchRenamePreviewRow>> {
    let rows = filemanager::preview_batch_rename(&st.coord, &req)
        .await
        .map_err(fm_err)?;
    Ok(Json(rows))
}

async fn fm_batch_rename_execute(
    State(st): State<ApiState>,
    Json(req): Json<filemanager::FmBatchRenameExecuteReq>,
) -> ApiResult<filemanager::FmOpResult> {
    let res = filemanager::execute_batch_rename(&st.coord, &req)
        .await
        .map_err(fm_err)?;
    Ok(Json(res))
}

async fn fm_delete(
    State(st): State<ApiState>,
    Json(req): Json<filemanager::FmDeleteReq>,
) -> ApiResult<filemanager::FmOpResult> {
    let res = filemanager::delete_items(&st.coord, &req)
        .await
        .map_err(fm_err)?;
    Ok(Json(res))
}

async fn fm_copy(
    State(st): State<ApiState>,
    Json(req): Json<filemanager::FmTransferReq>,
) -> ApiResult<filemanager::FmOpResult> {
    let res = filemanager::transfer_items(&st.coord, &req, false)
        .await
        .map_err(fm_err)?;
    Ok(Json(res))
}

async fn fm_move(
    State(st): State<ApiState>,
    Json(req): Json<filemanager::FmTransferReq>,
) -> ApiResult<filemanager::FmOpResult> {
    let res = filemanager::transfer_items(&st.coord, &req, true)
        .await
        .map_err(fm_err)?;
    Ok(Json(res))
}

async fn fm_preview(
    State(st): State<ApiState>,
    Query(q): Query<filemanager::FmPreviewQuery>,
) -> ApiResult<filemanager::FmPreviewResp> {
    let resp = filemanager::preview_file(&st.coord, &q)
        .await
        .map_err(fm_err)?;
    Ok(Json(resp))
}

async fn fm_save_content(
    State(st): State<ApiState>,
    Json(req): Json<filemanager::FmSaveContentReq>,
) -> ApiResult<serde_json::Value> {
    filemanager::save_file_content(&st.coord, &req)
        .await
        .map_err(fm_err)?;
    Ok(Json(json!({ "ok": true })))
}

const RAW_FILE_CSP: &str = "default-src 'none'; sandbox";

fn is_safe_raster_image_content_type(ctype: &str) -> bool {
    let media_type = ctype
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    matches!(
        media_type.as_str(),
        "image/jpeg" | "image/png" | "image/webp" | "image/gif" | "image/avif"
    )
}

async fn fm_raw_file(
    State(st): State<ApiState>,
    Query(q): Query<filemanager::FmPreviewQuery>,
) -> Response {
    match filemanager::open_raw_stream(&st.coord, &q).await {
        Ok((body, ctype)) => {
            let is_raster = is_safe_raster_image_content_type(&ctype);
            let mut resp = (
                [
                    (header::CONTENT_TYPE, ctype),
                    (header::CACHE_CONTROL, "no-store".to_string()),
                    (header::X_CONTENT_TYPE_OPTIONS, "nosniff".to_string()),
                    (header::CONTENT_SECURITY_POLICY, RAW_FILE_CSP.to_string()),
                ],
                body,
            )
                .into_response();
            if !is_raster {
                resp.headers_mut().insert(
                    header::CONTENT_DISPOSITION,
                    HeaderValue::from_static("attachment"),
                );
            }
            resp
        }
        Err(e) => fm_err(e).into_response(),
    }
}

async fn fm_sync_selected(
    State(st): State<ApiState>,
    Json(req): Json<filemanager::FmSyncSelectedReq>,
) -> ApiResult<filemanager::FmSyncSelectedResp> {
    let res = filemanager::sync_selected_from_cloud(&st.coord, &req)
        .await
        .map_err(fm_err)?;
    Ok(Json(res))
}

async fn fm_compare_strm(
    State(st): State<ApiState>,
    Json(req): Json<filemanager::FmCompareStrmReq>,
) -> ApiResult<filemanager::FmCompareStrmResp> {
    let resp = filemanager::compare_cloud_vs_local_strm(&st.coord, &req)
        .await
        .map_err(fm_err)?;
    Ok(Json(resp))
}

async fn fm_notify_refresh(
    State(st): State<ApiState>,
    Json(req): Json<filemanager::FmNotifyRefreshReq>,
) -> ApiResult<filemanager::FmOpResult> {
    let res = filemanager::notify_refresh_paths(&st.coord, &req)
        .await
        .map_err(fm_err)?;
    Ok(Json(res))
}

async fn fm_local_organize(
    State(st): State<ApiState>,
    Json(req): Json<filemanager::FmLocalOrganizeReq>,
) -> ApiResult<filemanager::FmLocalOrganizeResp> {
    let resp = filemanager::organize_local_dir(&st.coord, &req)
        .await
        .map_err(fm_err)?;
    Ok(Json(resp))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_secret_redaction_and_preserve_on_blank_update() {
        let acc = GoogleAccount {
            id: "acc1".into(),
            name: "Main".into(),
            email: "user@example.com".into(),
            auth_type: GoogleAuthType::OAuth,
            client_id: "12345.apps.googleusercontent.com".into(),
            client_secret: "GOCSPX-secret".into(),
            refresh_token: "1//0refresh-secret".into(),
            sa_private_key: "-----BEGIN PRIVATE KEY-----\nSECRET\n-----END PRIVATE KEY-----".into(),
            sa_project_id: "proj-1".into(),
            sa_token_uri: String::new(),
            oauth_scopes: String::new(),
            qps_limit: Some(5.0),
            enabled: true,
            read_only_lock: true,
            created_at: Utc::now(),
        };
        let red_acc = redact_account(acc.clone());
        assert!(red_acc.client_id.is_empty());
        assert!(red_acc.client_secret.is_empty());
        assert!(red_acc.refresh_token.is_empty());
        assert!(red_acc.sa_private_key.is_empty());
        assert_eq!(red_acc.email, "u***r@example.com");
        assert_eq!(
            mask_email("alice.example99@gmail.com"),
            "ali***99@gmail.com"
        );
        assert_eq!(mask_email("ab@gmail.com"), "a***@gmail.com");

        let mut cfg = AppConfig::default();
        cfg.auth.password = "SuperSecretPwd".into();
        cfg.auth.api_token = "tok-12345".into();
        cfg.oauth_draft.client_id = "cid-abc".into();
        cfg.oauth_draft.client_secret = "csec-xyz".into();

        let red_cfg = redact_config(cfg.clone());
        assert!(red_cfg.auth.password.is_empty());
        assert!(red_cfg.auth.api_token.is_empty());
        assert!(red_cfg.oauth_draft.client_id.is_empty());
        assert!(red_cfg.oauth_draft.client_secret.is_empty());

        // Sending redacted/blank config back must preserve all existing secrets
        let merged = merge_preserved_config_secrets(red_cfg, &cfg);
        assert_eq!(merged.auth.password, "SuperSecretPwd");
        assert_eq!(merged.auth.api_token, "tok-12345");
        assert_eq!(merged.oauth_draft.client_id, "cid-abc");
        assert_eq!(merged.oauth_draft.client_secret, "csec-xyz");

        // Providing a new password hashes it and rotates api_token while keeping unrelated secrets
        let mut partial = redact_config(cfg.clone());
        partial.auth.password = "NewPwd999".into();
        let merged2 = merge_preserved_config_secrets(partial, &cfg);
        assert!(is_password_hashed(&merged2.auth.password));
        assert_ne!(merged2.auth.password, "NewPwd999");
        assert!(verify_password("NewPwd999", &merged2.auth.password));
        assert_ne!(merged2.auth.api_token, "tok-12345");
        assert!(!merged2.auth.api_token.is_empty());
        assert_eq!(merged2.oauth_draft.client_secret, "csec-xyz");
    }

    #[test]
    fn test_custom_oauth_scopes_and_inplace_reauth_preserves_identity() {
        // 1. Composable scope resolution deduplicates and appends userinfo.email
        let resolved = GoogleDriveHub::resolve_oauth_scopes(
            "readonly",
            &[
                "https://www.googleapis.com/auth/drive".to_string(),
                "https://www.googleapis.com/auth/drive".to_string(),
            ],
        );
        assert_eq!(
            resolved,
            "https://www.googleapis.com/auth/drive https://www.googleapis.com/auth/userinfo.email"
        );
        assert!(!resolved.contains("cloud-platform"));

        // 2. URL includes custom scope + login_hint
        let url = GoogleDriveHub::build_oauth_authorize_url_with_options(
            "cid-1",
            "https://strmflow.example.com/api/oauth/callback",
            "readonly",
            &[
                "https://www.googleapis.com/auth/drive.readonly".to_string(),
                "https://www.googleapis.com/auth/cloud-platform".to_string(),
            ],
            "admin@example.com",
            "st-xyz",
        )
        .unwrap();
        let parsed = url::Url::parse(&url).unwrap();
        let params: HashMap<String, String> = parsed.query_pairs().into_owned().collect();
        assert_eq!(
            params.get("login_hint").map(String::as_str),
            Some("admin@example.com")
        );
        let scope_q = params.get("scope").unwrap();
        assert!(scope_q.contains("drive.readonly"));
        assert!(scope_q.contains("cloud-platform"));
        assert!(scope_q.contains("userinfo.email"));

        // 3. In-place re-auth preserves account ID, QPS, enabled, created_at while updating token/scopes
        let orig_created = Utc::now() - chrono::Duration::days(10);
        let orig = GoogleAccount {
            id: "acc-keep-id".into(),
            name: "Admin".into(),
            email: "admin@example.com".into(),
            auth_type: GoogleAuthType::OAuth,
            client_id: "cid-1".into(),
            client_secret: "sec-1".into(),
            refresh_token: "old-refresh".into(),
            sa_private_key: String::new(),
            sa_project_id: String::new(),
            sa_token_uri: String::new(),
            oauth_scopes: "https://www.googleapis.com/auth/drive https://www.googleapis.com/auth/cloud-platform".into(),
            qps_limit: Some(8.0),
            enabled: true,
            read_only_lock: false,
            created_at: orig_created,
        };
        let draft = OAuthAppDraft {
            account_remark: "Admin 只读".into(),
            target_account_id: "acc-keep-id".into(),
            client_id: "cid-1".into(),
            client_secret: "sec-1".into(),
            redirect_uri: "https://strmflow.example.com/api/oauth/callback".into(),
            scope_mode: "readonly".into(),
            custom_scopes: vec!["https://www.googleapis.com/auth/drive.readonly".into()],
            ..Default::default()
        };
        let updated = apply_oauth_exchange_to_account(
            Some(orig),
            &draft,
            "new-refresh".into(),
            "https://www.googleapis.com/auth/drive.readonly https://www.googleapis.com/auth/userinfo.email".into(),
        );
        assert_eq!(updated.id, "acc-keep-id");
        assert_eq!(updated.name, "Admin 只读");
        assert_eq!(updated.refresh_token, "new-refresh");
        assert_eq!(updated.qps_limit, Some(8.0));
        assert_eq!(updated.created_at, orig_created);
        assert!(updated.read_only_lock);
        assert!(!updated.oauth_scopes.contains("cloud-platform"));
    }

    #[test]
    fn test_drive_role_normalization_and_hierarchy_rank() {
        assert_eq!(normalize_drive_role_target("reader"), Some("reader"));
        assert_eq!(normalize_drive_role_target("viewer"), Some("reader"));
        assert_eq!(normalize_drive_role_target("commenter"), Some("commenter"));
        assert_eq!(normalize_drive_role_target("writer"), Some("writer"));
        assert_eq!(normalize_drive_role_target("contributor"), Some("writer"));
        assert_eq!(
            normalize_drive_role_target("fileOrganizer"),
            Some("fileOrganizer")
        );
        assert_eq!(
            normalize_drive_role_target("content_manager"),
            Some("fileOrganizer")
        );
        assert_eq!(normalize_drive_role_target("organizer"), Some("organizer"));
        assert_eq!(normalize_drive_role_target("manager"), Some("organizer"));
        assert_eq!(normalize_drive_role_target("remove"), Some("remove"));
        assert_eq!(normalize_drive_role_target("owner"), None);
        assert_eq!(normalize_drive_role_target(""), None);

        assert!(drive_role_rank("manager") > drive_role_rank("fileOrganizer"));
        assert!(drive_role_rank("content_manager") > drive_role_rank("writer"));
        assert!(drive_role_rank("contributor") > drive_role_rank("commenter"));
        assert!(drive_role_rank("commenter") > drive_role_rank("viewer"));
        assert!(drive_role_rank("viewer") > drive_role_rank("remove"));
        assert_eq!(drive_role_rank("no_access"), 0);
    }

    #[test]
    fn test_classify_audit_token_error_dead_vs_transient() {
        let (st1, _) = classify_audit_token_error(
            true,
            "SA 令牌交换失败 HTTP 400: {\"error\":\"invalid_grant\",\"error_description\":\"Invalid JWT Signature.\"}",
        );
        assert_eq!(st1, "dead");

        let (st2, _) = classify_audit_token_error(
            false,
            "OAuth token refresh failed HTTP 400: {\"error\":\"invalid_grant\",\"error_description\":\"Token has been expired or revoked.\"}",
        );
        assert_eq!(st2, "dead");

        let (st3, _) = classify_audit_token_error(
            true,
            "error sending request for url (https://oauth2.googleapis.com/token): operation timed out",
        );
        assert_eq!(st3, "transient_error");

        let (st4, _) =
            classify_audit_token_error(false, "Google OAuth HTTP 503 Service Unavailable");
        assert_eq!(st4, "transient_error");
    }

    #[tokio::test]
    async fn test_api_fm_root_confinement_and_add_root_policy() {
        let tmp = tempfile::tempdir().unwrap();
        let data_dir = tmp.path().join("data");
        let allow_base = tmp.path().join("media_base");
        let allowed_root = allow_base.join("library");
        let addable_sub = allow_base.join("extra_root");
        let outside_dir = tmp.path().join("outside");
        std::fs::create_dir_all(&data_dir).unwrap();
        std::fs::create_dir_all(allowed_root.join("nested")).unwrap();
        std::fs::create_dir_all(&addable_sub).unwrap();
        std::fs::create_dir_all(&outside_dir).unwrap();

        let allowed_file = allowed_root.join("hello.txt");
        std::fs::write(&allowed_file, "hello-world").unwrap();
        let outside_file = outside_dir.join("secret.txt");
        std::fs::write(&outside_file, "host-secret").unwrap();

        #[cfg(unix)]
        let symlink_escape = {
            let p = allowed_root.join("escape_link.txt");
            std::os::unix::fs::symlink(&outside_file, &p).unwrap();
            p
        };
        #[cfg(unix)]
        let symlink_dir_escape = {
            let p = allowed_root.join("escape_dir");
            std::os::unix::fs::symlink(&outside_dir, &p).unwrap();
            p
        };

        let db_path = data_dir.join("strmflow.db");
        let db = crate::db::Database::open(&db_path).unwrap();
        let mut cfg = db.load_config().unwrap();
        cfg.auth.enabled = false;
        cfg.file_manager_roots.push(FileManagerRoot {
            id: "root-lib".into(),
            name: "Library".into(),
            path: allowed_root.to_string_lossy().to_string(),
        });
        db.save_config(&cfg).await.unwrap();

        // Seed a minimal DriveRecord for /fm/sync and /fm/compare-strm
        db.upsert_account(&GoogleAccount {
            id: "acc-fm".into(),
            name: "Test".into(),
            email: "t@example.com".into(),
            auth_type: GoogleAuthType::OAuth,
            client_id: "cid".into(),
            client_secret: "csec".into(),
            refresh_token: "rt".into(),
            sa_private_key: String::new(),
            sa_project_id: String::new(),
            sa_token_uri: String::new(),
            oauth_scopes: String::new(),
            qps_limit: None,
            enabled: true,
            read_only_lock: false,
            created_at: Utc::now(),
        })
        .await
        .unwrap();
        db.upsert_drive(&DriveRecord {
            drive_id: "drv-fm".into(),
            account_id: "acc-fm".into(),
            watch_account_id: String::new(),
            pool_id: String::new(),
            pull_concurrency_mode: "auto".into(),
            pull_concurrency: 0,
            pull_stream_cap: 0,
            pull_calibrated_at: None,
            drive_name: "Movies".into(),
            remark: String::new(),
            is_team_drive: true,
            start_page_token: String::new(),
            last_full_sync_at: None,
            last_inc_sync_at: None,
            watch_channel_id: String::new(),
            watch_resource_id: String::new(),
            watch_expiration: None,
            total_nodes: 0,
        })
        .await
        .unwrap();

        let gdrive = GoogleDriveHub::new("", 4.0).unwrap();
        let dispatcher = IntegrationDispatcher::new().unwrap();
        let coord = SyncCoordinator::new(db, gdrive, dispatcher);
        let import_root = coord
            .db
            .data_dir()
            .map(Path::to_path_buf)
            .unwrap_or_default();
        let (_shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
        let state = ApiState {
            coord,
            webhook_debouncer: Arc::new(Mutex::new(HashMap::new())),
            webhook_tasks: Arc::new(Mutex::new(tokio::task::JoinSet::new())),
            oauth_states: Arc::new(Mutex::new(HashMap::new())),
            allowed_local_roots: vec![allow_base.clone()],
            auth_sessions: Arc::new(Mutex::new(HashMap::new())),
            login_rate_limiter: Arc::new(Mutex::new(LoginRateLimiter::new())),
            login_verify_semaphore: Arc::new(tokio::sync::Semaphore::new(LOGIN_VERIFY_CONCURRENCY)),
            import_root,
            metrics_handle: crate::metrics::install_prometheus_recorder()
                .expect("install prometheus recorder"),
            metrics_overrides: crate::metrics::MetricsRuntimeOverrides::default(),
            sync_all_semaphore: Arc::new(tokio::sync::Semaphore::new(
                SYNC_ALL_INCREMENTAL_CONCURRENCY,
            )),
            workflow_webhook_semaphore: Arc::new(tokio::sync::Semaphore::new(
                WORKFLOW_WEBHOOK_ASYNC_CONCURRENCY,
            )),
            blocking_fs_semaphore: Arc::new(tokio::sync::Semaphore::new(BLOCKING_FS_CONCURRENCY)),
            shutdown_rx,
        };
        let app = build_router(state);

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        let base = format!("http://{}", addr);
        let client = reqwest::Client::new();

        let assert_rejected = |status: reqwest::StatusCode, label: &str| {
            assert!(
                status == reqwest::StatusCode::BAD_REQUEST
                    || status == reqwest::StatusCode::FORBIDDEN,
                "expected 400 or 403 for {}, got {}",
                label,
                status
            );
        };

        // 1. POST /api/fm/roots policy tests
        let r_data = client
            .post(format!("{}/api/fm/roots", base))
            .json(&json!({ "name": "Data", "path": data_dir.to_string_lossy() }))
            .send()
            .await
            .unwrap();
        assert_eq!(r_data.status(), reqwest::StatusCode::FORBIDDEN);

        #[cfg(unix)]
        {
            let r_sys = client
                .post(format!("{}/api/fm/roots", base))
                .json(&json!({ "name": "Etc", "path": "/etc" }))
                .send()
                .await
                .unwrap();
            assert_eq!(r_sys.status(), reqwest::StatusCode::FORBIDDEN);
        }

        #[cfg(windows)]
        {
            let r_sys = client
                .post(format!("{}/api/fm/roots", base))
                .json(&json!({ "name": "CDrive", "path": "C:\\" }))
                .send()
                .await
                .unwrap();
            assert_eq!(r_sys.status(), reqwest::StatusCode::FORBIDDEN);
        }

        let r_out = client
            .post(format!("{}/api/fm/roots", base))
            .json(&json!({ "name": "Outside", "path": outside_dir.to_string_lossy() }))
            .send()
            .await
            .unwrap();
        assert_eq!(r_out.status(), reqwest::StatusCode::FORBIDDEN);

        let r_ok = client
            .post(format!("{}/api/fm/roots", base))
            .json(&json!({ "name": "Extra", "path": addable_sub.to_string_lossy() }))
            .send()
            .await
            .unwrap();
        assert_eq!(r_ok.status(), reqwest::StatusCode::OK);

        // Build disallowed path variants: outside, `..` traversal, data_dir, and symlink escape
        let traversal_file = format!("{}/../../outside/secret.txt", allowed_root.display());
        let traversal_dir = format!("{}/../../outside", allowed_root.display());
        let mut bad_files = vec![
            outside_file.to_string_lossy().to_string(),
            traversal_file.clone(),
            db_path.to_string_lossy().to_string(),
        ];
        let mut bad_dirs = vec![
            outside_dir.to_string_lossy().to_string(),
            traversal_dir.clone(),
            data_dir.to_string_lossy().to_string(),
        ];
        #[cfg(unix)]
        {
            bad_files.push(symlink_escape.to_string_lossy().to_string());
            bad_dirs.push(symlink_dir_escape.to_string_lossy().to_string());
        }

        // 2. GET /api/fm/raw
        for p in &bad_files {
            let resp = client
                .get(format!("{}/api/fm/raw", base))
                .query(&[("medium", "local"), ("item_id", p.as_str())])
                .send()
                .await
                .unwrap();
            assert_rejected(resp.status(), &format!("GET /api/fm/raw {}", p));
        }
        let ok_raw = client
            .get(format!("{}/api/fm/raw", base))
            .query(&[
                ("medium", "local"),
                ("item_id", allowed_file.to_string_lossy().as_ref()),
            ])
            .send()
            .await
            .unwrap();
        assert_eq!(ok_raw.status(), reqwest::StatusCode::OK);
        assert_eq!(ok_raw.text().await.unwrap(), "hello-world");

        // 3. GET /api/fm/preview
        for p in &bad_files {
            let resp = client
                .get(format!("{}/api/fm/preview", base))
                .query(&[("medium", "local"), ("item_id", p.as_str())])
                .send()
                .await
                .unwrap();
            assert_rejected(resp.status(), &format!("GET /api/fm/preview {}", p));
        }
        let ok_prev = client
            .get(format!("{}/api/fm/preview", base))
            .query(&[
                ("medium", "local"),
                ("item_id", allowed_file.to_string_lossy().as_ref()),
            ])
            .send()
            .await
            .unwrap();
        assert_eq!(ok_prev.status(), reqwest::StatusCode::OK);

        // 4. GET /api/fm/list
        for d in &bad_dirs {
            let resp = client
                .get(format!("{}/api/fm/list", base))
                .query(&[("medium", "local"), ("path", d.as_str())])
                .send()
                .await
                .unwrap();
            assert_rejected(resp.status(), &format!("GET /api/fm/list {}", d));
        }
        let ok_list = client
            .get(format!("{}/api/fm/list", base))
            .query(&[
                ("medium", "local"),
                ("path", allowed_root.to_string_lossy().as_ref()),
            ])
            .send()
            .await
            .unwrap();
        assert_eq!(ok_list.status(), reqwest::StatusCode::OK);

        // 5. GET /api/fm/search
        for d in &bad_dirs {
            let resp = client
                .get(format!("{}/api/fm/search", base))
                .query(&[
                    ("medium", "local"),
                    ("root_path", d.as_str()),
                    ("q", "secret"),
                ])
                .send()
                .await
                .unwrap();
            assert_rejected(resp.status(), &format!("GET /api/fm/search {}", d));
        }
        let ok_search = client
            .get(format!("{}/api/fm/search", base))
            .query(&[
                ("medium", "local"),
                ("root_path", allowed_root.to_string_lossy().as_ref()),
                ("q", "hello"),
            ])
            .send()
            .await
            .unwrap();
        assert_eq!(ok_search.status(), reqwest::StatusCode::OK);

        // 6. PUT /api/fm/file-content (save_file_content)
        for p in &bad_files {
            let resp = client
                .put(format!("{}/api/fm/file-content", base))
                .json(&json!({
                    "medium": "local",
                    "item_id": p,
                    "content": "pwned"
                }))
                .send()
                .await
                .unwrap();
            assert_rejected(resp.status(), &format!("PUT /api/fm/file-content {}", p));
        }
        let new_allowed_file = allowed_root.join("created.txt");
        let ok_save = client
            .put(format!("{}/api/fm/file-content", base))
            .json(&json!({
                "medium": "local",
                "item_id": new_allowed_file.to_string_lossy(),
                "content": "saved-ok"
            }))
            .send()
            .await
            .unwrap();
        assert_eq!(ok_save.status(), reqwest::StatusCode::OK);
        assert_eq!(
            std::fs::read_to_string(&new_allowed_file).unwrap(),
            "saved-ok"
        );

        // 7. POST /api/fm/mkdir
        for d in &bad_dirs {
            let resp = client
                .post(format!("{}/api/fm/mkdir", base))
                .json(&json!({
                    "medium": "local",
                    "parent_path": d,
                    "name": "evil_sub"
                }))
                .send()
                .await
                .unwrap();
            assert_rejected(resp.status(), &format!("POST /api/fm/mkdir {}", d));
        }
        let ok_mkdir = client
            .post(format!("{}/api/fm/mkdir", base))
            .json(&json!({
                "medium": "local",
                "parent_path": allowed_root.to_string_lossy(),
                "name": "good_sub"
            }))
            .send()
            .await
            .unwrap();
        assert_eq!(ok_mkdir.status(), reqwest::StatusCode::OK);

        // 8. POST /api/fm/rename
        for p in &bad_files {
            let resp = client
                .post(format!("{}/api/fm/rename", base))
                .json(&json!({
                    "medium": "local",
                    "item_id": p,
                    "new_name": "renamed.txt"
                }))
                .send()
                .await
                .unwrap();
            assert_rejected(resp.status(), &format!("POST /api/fm/rename {}", p));
        }
        let ok_rename = client
            .post(format!("{}/api/fm/rename", base))
            .json(&json!({
                "medium": "local",
                "item_id": new_allowed_file.to_string_lossy(),
                "new_name": "created_renamed.txt"
            }))
            .send()
            .await
            .unwrap();
        assert_eq!(ok_rename.status(), reqwest::StatusCode::OK);

        // 9. POST /api/fm/batch-rename/execute
        for p in &bad_files {
            let resp = client
                .post(format!("{}/api/fm/batch-rename/execute", base))
                .json(&json!({
                    "medium": "local",
                    "items": [{
                        "id": p,
                        "old_name": "secret.txt",
                        "new_name": "hacked.txt",
                        "changed": true,
                        "conflict": null
                    }]
                }))
                .send()
                .await
                .unwrap();
            assert_rejected(
                resp.status(),
                &format!("POST /api/fm/batch-rename/execute {}", p),
            );
        }

        // 10. POST /api/fm/delete
        for p in &bad_files {
            let resp = client
                .post(format!("{}/api/fm/delete", base))
                .json(&json!({
                    "medium": "local",
                    "item_ids": [p]
                }))
                .send()
                .await
                .unwrap();
            assert_rejected(resp.status(), &format!("POST /api/fm/delete {}", p));
        }
        assert!(outside_file.exists());

        // 11. POST /api/fm/copy & POST /api/fm/move
        for p in &bad_files {
            let resp_cp = client
                .post(format!("{}/api/fm/copy", base))
                .json(&json!({
                    "src_medium": "local",
                    "dst_medium": "local",
                    "item_ids": [p],
                    "dst_path": allowed_root.join("nested").to_string_lossy()
                }))
                .send()
                .await
                .unwrap();
            assert_rejected(resp_cp.status(), &format!("POST /api/fm/copy src {}", p));

            let resp_mv = client
                .post(format!("{}/api/fm/move", base))
                .json(&json!({
                    "src_medium": "local",
                    "dst_medium": "local",
                    "item_ids": [p],
                    "dst_path": allowed_root.join("nested").to_string_lossy()
                }))
                .send()
                .await
                .unwrap();
            assert_rejected(resp_mv.status(), &format!("POST /api/fm/move src {}", p));
        }
        for d in &bad_dirs {
            let resp_cp = client
                .post(format!("{}/api/fm/copy", base))
                .json(&json!({
                    "src_medium": "local",
                    "dst_medium": "local",
                    "item_ids": [allowed_file.to_string_lossy()],
                    "dst_path": d
                }))
                .send()
                .await
                .unwrap();
            assert_rejected(resp_cp.status(), &format!("POST /api/fm/copy dst {}", d));
        }

        // 12. POST /api/fm/sync (sync_selected_from_cloud)
        for d in &bad_dirs {
            let resp = client
                .post(format!("{}/api/fm/sync", base))
                .json(&json!({
                    "drive_id": "drv-fm",
                    "item_ids": [],
                    "output_dir": d,
                    "dry_run": true
                }))
                .send()
                .await
                .unwrap();
            assert_rejected(resp.status(), &format!("POST /api/fm/sync {}", d));
        }
        let ok_sync = client
            .post(format!("{}/api/fm/sync", base))
            .json(&json!({
                "drive_id": "drv-fm",
                "item_ids": [],
                "output_dir": allowed_root.join("sync_out").to_string_lossy(),
                "dry_run": true
            }))
            .send()
            .await
            .unwrap();
        assert_eq!(ok_sync.status(), reqwest::StatusCode::OK);

        // 13. POST /api/fm/compare-strm
        for d in &bad_dirs {
            let resp = client
                .post(format!("{}/api/fm/compare-strm", base))
                .json(&json!({
                    "drive_id": "drv-fm",
                    "local_strm_dir": d
                }))
                .send()
                .await
                .unwrap();
            assert_rejected(resp.status(), &format!("POST /api/fm/compare-strm {}", d));
        }
        let ok_cmp = client
            .post(format!("{}/api/fm/compare-strm", base))
            .json(&json!({
                "drive_id": "drv-fm",
                "local_strm_dir": allowed_root.to_string_lossy()
            }))
            .send()
            .await
            .unwrap();
        assert_eq!(ok_cmp.status(), reqwest::StatusCode::OK);

        // 14. POST /api/fm/local-organize
        for d in &bad_dirs {
            let resp = client
                .post(format!("{}/api/fm/local-organize", base))
                .json(&json!({
                    "root_path": d,
                    "dry_run": true
                }))
                .send()
                .await
                .unwrap();
            assert_rejected(resp.status(), &format!("POST /api/fm/local-organize {}", d));
        }
        let ok_org = client
            .post(format!("{}/api/fm/local-organize", base))
            .json(&json!({
                "root_path": allowed_root.to_string_lossy(),
                "dry_run": true
            }))
            .send()
            .await
            .unwrap();
        assert_eq!(ok_org.status(), reqwest::StatusCode::OK);

        server.abort();
    }

    #[tokio::test]
    async fn test_api_config_tasks_allowlist_and_unset_roots_policy() {
        // Part A: Explicit STRMFLOW_ALLOWED_LOCAL_ROOTS enforces confinement on PUT /api/config & POST/PUT /api/tasks
        let tmp = tempfile::tempdir().unwrap();
        let data_dir = tmp.path().join("data");
        let allow_base = tmp.path().join("media_base");
        let outside_dir = tmp.path().join("outside");
        std::fs::create_dir_all(&data_dir).unwrap();
        std::fs::create_dir_all(&allow_base).unwrap();
        std::fs::create_dir_all(&outside_dir).unwrap();

        let db = crate::db::Database::open(&data_dir.join("strmflow.db")).unwrap();
        let mut cfg = db.load_config().unwrap();
        cfg.auth.enabled = false;
        db.save_config(&cfg).await.unwrap();

        db.upsert_account(&GoogleAccount {
            id: "acc-pol".into(),
            name: "Test".into(),
            email: "t@example.com".into(),
            auth_type: GoogleAuthType::OAuth,
            client_id: "cid".into(),
            client_secret: "csec".into(),
            refresh_token: "rt".into(),
            sa_private_key: String::new(),
            sa_project_id: String::new(),
            sa_token_uri: String::new(),
            oauth_scopes: String::new(),
            qps_limit: None,
            enabled: true,
            read_only_lock: false,
            created_at: Utc::now(),
        })
        .await
        .unwrap();
        db.upsert_drive(&DriveRecord {
            drive_id: "drv-pol".into(),
            account_id: "acc-pol".into(),
            watch_account_id: String::new(),
            pool_id: String::new(),
            pull_concurrency_mode: "auto".into(),
            pull_concurrency: 0,
            pull_stream_cap: 0,
            pull_calibrated_at: None,
            drive_name: "Movies".into(),
            remark: String::new(),
            is_team_drive: true,
            start_page_token: String::new(),
            last_full_sync_at: None,
            last_inc_sync_at: None,
            watch_channel_id: String::new(),
            watch_resource_id: String::new(),
            watch_expiration: None,
            total_nodes: 0,
        })
        .await
        .unwrap();

        let coord = SyncCoordinator::new(
            db.clone(),
            GoogleDriveHub::new("", 4.0).unwrap(),
            IntegrationDispatcher::new().unwrap(),
        )
        .with_allowed_local_roots(vec![allow_base.clone()]);
        let import_root = coord
            .db
            .data_dir()
            .map(Path::to_path_buf)
            .unwrap_or_default();
        let (_shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
        let state = ApiState {
            coord,
            webhook_debouncer: Arc::new(Mutex::new(HashMap::new())),
            webhook_tasks: Arc::new(Mutex::new(tokio::task::JoinSet::new())),
            oauth_states: Arc::new(Mutex::new(HashMap::new())),
            allowed_local_roots: vec![allow_base.clone()],
            auth_sessions: Arc::new(Mutex::new(HashMap::new())),
            login_rate_limiter: Arc::new(Mutex::new(LoginRateLimiter::new())),
            login_verify_semaphore: Arc::new(tokio::sync::Semaphore::new(LOGIN_VERIFY_CONCURRENCY)),
            import_root,
            metrics_handle: crate::metrics::install_prometheus_recorder()
                .expect("install prometheus recorder"),
            metrics_overrides: crate::metrics::MetricsRuntimeOverrides::default(),
            sync_all_semaphore: Arc::new(tokio::sync::Semaphore::new(
                SYNC_ALL_INCREMENTAL_CONCURRENCY,
            )),
            workflow_webhook_semaphore: Arc::new(tokio::sync::Semaphore::new(
                WORKFLOW_WEBHOOK_ASYNC_CONCURRENCY,
            )),
            blocking_fs_semaphore: Arc::new(tokio::sync::Semaphore::new(BLOCKING_FS_CONCURRENCY)),
            shutdown_rx,
        };
        let app = build_router(state);

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        let base = format!("http://{}", addr);
        let client = reqwest::Client::new();

        // 1. PUT /api/config rejects file_manager_roots outside allowlist
        let mut bad_cfg = db.load_config().unwrap();
        bad_cfg.file_manager_roots.push(FileManagerRoot {
            id: "r-out".into(),
            name: "Out".into(),
            path: outside_dir.to_string_lossy().to_string(),
        });
        let r_cfg_out = client
            .put(format!("{}/api/config", base))
            .json(&bad_cfg)
            .send()
            .await
            .unwrap();
        assert_eq!(r_cfg_out.status(), reqwest::StatusCode::FORBIDDEN);

        // 2. PUT /api/config rejects modified default_strm_output_root outside allowlist
        let mut bad_default_cfg = db.load_config().unwrap();
        bad_default_cfg.strm_defaults.default_strm_output_root =
            outside_dir.to_string_lossy().to_string();
        let r_def_out = client
            .put(format!("{}/api/config", base))
            .json(&bad_default_cfg)
            .send()
            .await
            .unwrap();
        assert_eq!(r_def_out.status(), reqwest::StatusCode::FORBIDDEN);

        // 3. PUT /api/config accepts valid non-existent subdir under allow_base
        let mut ok_cfg = db.load_config().unwrap();
        ok_cfg.strm_defaults.default_strm_output_root = allow_base
            .join("default_strm")
            .to_string_lossy()
            .to_string();
        let r_cfg_ok = client
            .put(format!("{}/api/config", base))
            .json(&ok_cfg)
            .send()
            .await
            .unwrap();
        assert_eq!(r_cfg_ok.status(), reqwest::StatusCode::OK);

        // 4. POST /api/tasks rejects strm_output_dir and local_mount_root outside allowlist
        let make_task = |strm_dir: String, mount_dir: String| SyncTask {
            id: "t-policy".into(),
            name: "PolicyTask".into(),
            enabled: true,
            drive_id: "drv-pol".into(),
            cloud_monitor_path: "/Movies".into(),
            cloud_monitor_folder_id: "drv-pol".into(),
            local_mount_root: mount_dir,
            strm_output_dir: strm_dir,
            folder_mappings: vec![],
            mount_check_group_id: String::new(),
            realtime_webhook_enabled: false,
            poll_interval_seconds: 0,
            full_sync_interval_hours: 0,
            num_threads: 0,
            meta_download_cap: 0,
            meta_upload_streams: 0,
            meta_upload_cap: 0,
            strm_mode: StrmMode::Cloud,
            cloud_link_type: CloudLinkType::Custom,
            cloud_base_url: "https://example.com".into(),
            cloud_url_suffix: String::new(),
            strm_strip_prefix: String::new(),
            strm_exts: ".mkv".into(),
            min_video_size_mb: 0,
            exclude_keywords: String::new(),
            skip_bdmv_fragments: true,
            force_overwrite_strm: false,
            download_missing_meta: false,
            meta_download_source: MetaDownloadSource::DriveApi,
            meta_exts: ".nfo".into(),
            conflict_policy: MetaConflictPolicy::KeepLocal,
            local_only_policy: MetaLocalOnlyPolicy::KeepLocal,
            upload_meta_whitelist: String::new(),
            enable_paired_orphan_gc: true,
            protect_subtitles_on_delete: false,
            clean_empty_folders: true,
            direct_folder_delete_fastpath: true,
            circuit_breaker_enabled: true,
            max_delete_count: 200,
            max_delete_ratio: 0.15,
            last_run_at: None,
            last_status: String::new(),
        };

        let r_task_bad_strm = client
            .post(format!("{}/api/tasks", base))
            .json(&make_task(
                outside_dir.to_string_lossy().to_string(),
                String::new(),
            ))
            .send()
            .await
            .unwrap();
        assert_eq!(r_task_bad_strm.status(), reqwest::StatusCode::FORBIDDEN);

        let r_task_bad_mnt = client
            .post(format!("{}/api/tasks", base))
            .json(&make_task(
                allow_base.join("strm_ok").to_string_lossy().to_string(),
                outside_dir.to_string_lossy().to_string(),
            ))
            .send()
            .await
            .unwrap();
        assert_eq!(r_task_bad_mnt.status(), reqwest::StatusCode::FORBIDDEN);

        // 5. POST /api/tasks accepts non-existent strm_output_dir under allow_base, and initial /fm/compare-strm succeeds
        let initial_strm_dir = allow_base.join("new_task_strm");
        let r_task_ok = client
            .post(format!("{}/api/tasks", base))
            .json(&make_task(
                initial_strm_dir.to_string_lossy().to_string(),
                String::new(),
            ))
            .send()
            .await
            .unwrap();
        assert_eq!(r_task_ok.status(), reqwest::StatusCode::OK);

        // PUT /api/tasks/:id rejects updating to outside_dir
        let r_task_put_bad = client
            .put(format!("{}/api/tasks/t-policy", base))
            .json(&make_task(
                outside_dir.to_string_lossy().to_string(),
                String::new(),
            ))
            .send()
            .await
            .unwrap();
        assert_eq!(r_task_put_bad.status(), reqwest::StatusCode::FORBIDDEN);

        // Initial compare-strm against non-existent configured task strm_output_dir succeeds (not 403)
        let r_cmp = client
            .post(format!("{}/api/fm/compare-strm", base))
            .json(&json!({
                "drive_id": "drv-pol",
                "cloud_folder_id": "drv-pol",
                "local_strm_dir": initial_strm_dir.to_string_lossy(),
                "task_id": "t-policy"
            }))
            .send()
            .await
            .unwrap();
        assert_eq!(r_cmp.status(), reqwest::StatusCode::OK);

        server.abort();

        // Part B: Unset STRMFLOW_ALLOWED_LOCAL_ROOTS allows non-system, non-data_dir roots via POST /api/fm/roots
        let tmp2 = tempfile::tempdir().unwrap();
        let data_dir2 = tmp2.path().join("data");
        let custom_mount = tmp2.path().join("custom_rclone_mount");
        std::fs::create_dir_all(&data_dir2).unwrap();
        std::fs::create_dir_all(&custom_mount).unwrap();

        let db2 = crate::db::Database::open(&data_dir2.join("strmflow.db")).unwrap();
        let mut cfg2 = db2.load_config().unwrap();
        cfg2.auth.enabled = false;
        db2.save_config(&cfg2).await.unwrap();

        let coord2 = SyncCoordinator::new(
            db2,
            GoogleDriveHub::new("", 4.0).unwrap(),
            IntegrationDispatcher::new().unwrap(),
        );
        let import_root2 = coord2
            .db
            .data_dir()
            .map(Path::to_path_buf)
            .unwrap_or_default();
        let (_shutdown_tx2, shutdown_rx2) = tokio::sync::watch::channel(false);
        let app2 = build_router(ApiState {
            coord: coord2,
            webhook_debouncer: Arc::new(Mutex::new(HashMap::new())),
            webhook_tasks: Arc::new(Mutex::new(tokio::task::JoinSet::new())),
            oauth_states: Arc::new(Mutex::new(HashMap::new())),
            allowed_local_roots: Vec::new(),
            auth_sessions: Arc::new(Mutex::new(HashMap::new())),
            login_rate_limiter: Arc::new(Mutex::new(LoginRateLimiter::new())),
            login_verify_semaphore: Arc::new(tokio::sync::Semaphore::new(LOGIN_VERIFY_CONCURRENCY)),
            import_root: import_root2,
            metrics_handle: crate::metrics::install_prometheus_recorder()
                .expect("install prometheus recorder"),
            metrics_overrides: crate::metrics::MetricsRuntimeOverrides::default(),
            sync_all_semaphore: Arc::new(tokio::sync::Semaphore::new(
                SYNC_ALL_INCREMENTAL_CONCURRENCY,
            )),
            workflow_webhook_semaphore: Arc::new(tokio::sync::Semaphore::new(
                WORKFLOW_WEBHOOK_ASYNC_CONCURRENCY,
            )),
            blocking_fs_semaphore: Arc::new(tokio::sync::Semaphore::new(BLOCKING_FS_CONCURRENCY)),
            shutdown_rx: shutdown_rx2,
        });
        let listener2 = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr2 = listener2.local_addr().unwrap();
        let server2 = tokio::spawn(async move {
            let _ = axum::serve(listener2, app2).await;
        });
        let base2 = format!("http://{}", addr2);

        // Legitimate custom mount succeeds when STRMFLOW_ALLOWED_LOCAL_ROOTS is unset
        let r_custom = client
            .post(format!("{}/api/fm/roots", base2))
            .json(&json!({ "name": "Rclone", "path": custom_mount.to_string_lossy() }))
            .send()
            .await
            .unwrap();
        assert_eq!(r_custom.status(), reqwest::StatusCode::OK);

        // Data dir and protected system roots are STILL rejected with 403
        let r_data2 = client
            .post(format!("{}/api/fm/roots", base2))
            .json(&json!({ "name": "Data", "path": data_dir2.to_string_lossy() }))
            .send()
            .await
            .unwrap();
        assert_eq!(r_data2.status(), reqwest::StatusCode::FORBIDDEN);

        #[cfg(unix)]
        {
            let r_sys2 = client
                .post(format!("{}/api/fm/roots", base2))
                .json(&json!({ "name": "Etc", "path": "/etc" }))
                .send()
                .await
                .unwrap();
            assert_eq!(r_sys2.status(), reqwest::StatusCode::FORBIDDEN);
        }
        #[cfg(windows)]
        {
            let r_sys2 = client
                .post(format!("{}/api/fm/roots", base2))
                .json(&json!({ "name": "CDrive", "path": "C:\\" }))
                .send()
                .await
                .unwrap();
            assert_eq!(r_sys2.status(), reqwest::StatusCode::FORBIDDEN);
        }

        server2.abort();
    }

    fn build_test_app() -> (tempfile::TempDir, crate::db::Database, Router) {
        let tmp = tempfile::TempDir::new().unwrap();
        let db = crate::db::Database::open(&tmp.path().join("api_test.db")).unwrap();
        let gdrive = GoogleDriveHub::new("", 4.0).unwrap();
        let dispatcher = IntegrationDispatcher::new().unwrap();
        let coord = SyncCoordinator::new(db.clone(), gdrive, dispatcher);
        let (_shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
        let state = ApiState {
            coord,
            webhook_debouncer: Arc::new(Mutex::new(HashMap::new())),
            webhook_tasks: Arc::new(Mutex::new(tokio::task::JoinSet::new())),
            oauth_states: Arc::new(Mutex::new(HashMap::new())),
            allowed_local_roots: Vec::new(),
            auth_sessions: Arc::new(Mutex::new(HashMap::new())),
            login_rate_limiter: Arc::new(Mutex::new(LoginRateLimiter::new())),
            login_verify_semaphore: Arc::new(tokio::sync::Semaphore::new(LOGIN_VERIFY_CONCURRENCY)),
            metrics_handle: crate::metrics::install_prometheus_recorder().unwrap(),
            metrics_overrides: crate::metrics::MetricsRuntimeOverrides::default(),
            import_root: std::fs::canonicalize(tmp.path())
                .unwrap_or_else(|_| tmp.path().to_path_buf()),
            sync_all_semaphore: Arc::new(tokio::sync::Semaphore::new(
                SYNC_ALL_INCREMENTAL_CONCURRENCY,
            )),
            workflow_webhook_semaphore: Arc::new(tokio::sync::Semaphore::new(
                WORKFLOW_WEBHOOK_ASYNC_CONCURRENCY,
            )),
            blocking_fs_semaphore: Arc::new(tokio::sync::Semaphore::new(BLOCKING_FS_CONCURRENCY)),
            shutdown_rx,
        };
        let app = build_router(state);
        (tmp, db, app)
    }

    async fn read_json_body(resp: Response) -> serde_json::Value {
        let bytes = axum::body::to_bytes(resp.into_body(), usize::MAX)
            .await
            .unwrap();
        serde_json::from_slice(&bytes).unwrap()
    }

    #[tokio::test]
    async fn test_fresh_install_requires_auth_and_rejects_blank_login() {
        use tower::ServiceExt;

        let (_tmp, _db, app) = build_test_app();

        let cfg_resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/api/config")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(cfg_resp.status(), StatusCode::UNAUTHORIZED);

        let blank_login_resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/auth/login")
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(r#"{"username":"","password":""}"#))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(blank_login_resp.status(), StatusCode::UNAUTHORIZED);

        let default_pwd_resp = app
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/auth/login")
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(r#"{"username":"admin","password":"admin123"}"#))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(default_pwd_resp.status(), StatusCode::UNAUTHORIZED);
    }

    #[tokio::test]
    async fn test_auth_login_never_issues_token_on_mismatch_even_when_auth_disabled() {
        use tower::ServiceExt;

        let (_tmp, db, app) = build_test_app();
        let mut cfg = db.load_config().unwrap();
        cfg.auth.enabled = false;
        cfg.auth.password = hash_password("CorrectHorseBatteryStaple!");
        db.save_config(&cfg).await.unwrap();

        let blank_resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/auth/login")
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(r#"{"username":"","password":""}"#))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(blank_resp.status(), StatusCode::UNAUTHORIZED);

        let valid_resp = app
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/auth/login")
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(
                        r#"{"username":"admin","password":"CorrectHorseBatteryStaple!"}"#,
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(valid_resp.status(), StatusCode::OK);
        let set_cookie = valid_resp
            .headers()
            .get(header::SET_COOKIE)
            .and_then(|v| v.to_str().ok())
            .expect("Set-Cookie header should be present")
            .to_string();
        assert!(set_cookie.contains("strmflow_session="));
        assert!(set_cookie.contains("HttpOnly"));
        assert!(set_cookie.contains("SameSite=Lax"));
        assert!(set_cookie.contains("Path=/"));
        let body = read_json_body(valid_resp).await;
        assert_eq!(body["ok"], true);
        assert_eq!(body["username"], "admin");
        assert!(body.get("token").is_none());
    }

    #[tokio::test]
    async fn test_auth_guard_middleware_returns_503_on_config_load_error() {
        use tower::ServiceExt;

        let (_tmp, db, app) = build_test_app();
        // Even if auth was previously disabled, corrupting config must fail closed with 503.
        let mut cfg = db.load_config().unwrap();
        cfg.auth.enabled = false;
        let token = cfg.auth.api_token.clone();
        db.save_config(&cfg).await.unwrap();

        db.corrupt_kv_for_test("config", "{corrupt-json").unwrap();

        let resp_unauth = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/api/config")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp_unauth.status(), StatusCode::SERVICE_UNAVAILABLE);

        let resp_with_token = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/api/config")
                    .header(header::AUTHORIZATION, format!("Bearer {}", token))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp_with_token.status(), StatusCode::SERVICE_UNAVAILABLE);

        let login_resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/auth/login")
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(r#"{"username":"admin","password":"any"}"#))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(login_resp.status(), StatusCode::SERVICE_UNAVAILABLE);

        let status_resp = app
            .oneshot(
                Request::builder()
                    .uri("/api/auth/status")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(status_resp.status(), StatusCode::SERVICE_UNAVAILABLE);
    }

    #[tokio::test]
    async fn test_token_rotation_on_auth_enable_password_and_username_change() {
        use tower::ServiceExt;

        let (_tmp, db, app) = build_test_app();
        let mut cfg = db.load_config().unwrap();
        cfg.auth.enabled = false;
        cfg.auth.password = hash_password("InitialSecret1!");
        let old_token = cfg.auth.api_token.clone();
        db.save_config(&cfg).await.unwrap();

        // 1. Transition auth.enabled from false -> true via PUT /api/config
        let mut enable_payload = redact_config(cfg.clone());
        enable_payload.auth.enabled = true;
        let put_enable_resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("PUT")
                    .uri("/api/config")
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(serde_json::to_string(&enable_payload).unwrap()))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(put_enable_resp.status(), StatusCode::OK);

        // Old token must immediately be rejected
        let old_tok_resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/api/config")
                    .header(header::AUTHORIZATION, format!("Bearer {}", old_token))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(old_tok_resp.status(), StatusCode::UNAUTHORIZED);

        // Re-login to verify session cookie works and api_token was rotated
        let login1 = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/auth/login")
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(
                        r#"{"username":"admin","password":"InitialSecret1!"}"#,
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(login1.status(), StatusCode::OK);
        let cookie_v1 = login1
            .headers()
            .get(header::SET_COOKIE)
            .and_then(|v| v.to_str().ok())
            .unwrap()
            .split(';')
            .next()
            .unwrap()
            .to_string();
        let body1 = read_json_body(login1).await;
        assert!(body1.get("token").is_none());
        let token_v2 = db.load_config().unwrap().auth.api_token;
        assert_ne!(token_v2, old_token);

        // 2. Change password via PUT /api/config -> must rotate token_v2 and invalidate cookie_v1
        let mut pwd_payload = redact_config(db.load_config().unwrap());
        pwd_payload.auth.password = "UpdatedSecret2!".to_string();
        let put_pwd_resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("PUT")
                    .uri("/api/config")
                    .header(header::AUTHORIZATION, format!("Bearer {}", token_v2))
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(serde_json::to_string(&pwd_payload).unwrap()))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(put_pwd_resp.status(), StatusCode::OK);

        let stale_v2_resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/api/config")
                    .header(header::AUTHORIZATION, format!("Bearer {}", token_v2))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(stale_v2_resp.status(), StatusCode::UNAUTHORIZED);

        let stale_cookie_v1 = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/api/config")
                    .header(header::COOKIE, &cookie_v1)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(stale_cookie_v1.status(), StatusCode::UNAUTHORIZED);

        let login2 = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/auth/login")
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(
                        r#"{"username":"admin","password":"UpdatedSecret2!"}"#,
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(login2.status(), StatusCode::OK);
        let cookie_v2 = login2
            .headers()
            .get(header::SET_COOKIE)
            .and_then(|v| v.to_str().ok())
            .unwrap()
            .split(';')
            .next()
            .unwrap()
            .to_string();
        let token_v3 = db.load_config().unwrap().auth.api_token;
        assert_ne!(token_v3, token_v2);

        // 3. Change username via PUT /api/config -> must rotate token_v3 and invalidate cookie_v2
        let mut user_payload = redact_config(db.load_config().unwrap());
        user_payload.auth.username = "superadmin".to_string();
        let put_user_resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("PUT")
                    .uri("/api/config")
                    .header(header::AUTHORIZATION, format!("Bearer {}", token_v3))
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(serde_json::to_string(&user_payload).unwrap()))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(put_user_resp.status(), StatusCode::OK);

        let stale_v3_resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/api/config")
                    .header(header::AUTHORIZATION, format!("Bearer {}", token_v3))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(stale_v3_resp.status(), StatusCode::UNAUTHORIZED);

        let stale_cookie_v2 = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/api/config")
                    .header(header::COOKIE, &cookie_v2)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(stale_cookie_v2.status(), StatusCode::UNAUTHORIZED);

        let login3 = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/auth/login")
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(
                        r#"{"username":"superadmin","password":"UpdatedSecret2!"}"#,
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(login3.status(), StatusCode::OK);
        let cookie_v3 = login3
            .headers()
            .get(header::SET_COOKIE)
            .and_then(|v| v.to_str().ok())
            .unwrap()
            .split(';')
            .next()
            .unwrap()
            .to_string();
        let token_v4 = db.load_config().unwrap().auth.api_token;
        assert_ne!(token_v4, token_v3);

        // 4. Unrelated config update preserves token_v4 and cookie_v3
        let mut unrelated_payload = redact_config(db.load_config().unwrap());
        unrelated_payload.google.qps_limit = 6.0;
        let put_unrelated_resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("PUT")
                    .uri("/api/config")
                    .header(header::AUTHORIZATION, format!("Bearer {}", token_v4))
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(
                        serde_json::to_string(&unrelated_payload).unwrap(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(put_unrelated_resp.status(), StatusCode::OK);

        let still_valid_resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/api/config")
                    .header(header::AUTHORIZATION, format!("Bearer {}", token_v4))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(still_valid_resp.status(), StatusCode::OK);

        let still_valid_cookie = app
            .oneshot(
                Request::builder()
                    .uri("/api/config")
                    .header(header::COOKIE, &cookie_v3)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(still_valid_cookie.status(), StatusCode::OK);
    }

    #[tokio::test]
    async fn test_session_cookie_login_logout_bearer_compat_and_query_token_rejection() {
        use tower::ServiceExt;

        let (_tmp, db, app) = build_test_app();
        let mut cfg = db.load_config().unwrap();
        cfg.auth.enabled = true;
        cfg.auth.username = "admin".to_string();
        cfg.auth.password = hash_password("TestPass-001!");
        cfg.auth.api_token = "inert-verify-token-001".to_string();
        db.save_config(&cfg).await.unwrap();

        // 1. Unauthenticated /api/overview -> 401
        let unauth = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/api/overview")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(unauth.status(), StatusCode::UNAUTHORIZED);

        // 2. Query-string ?token= must be rejected with 401 on protected routes
        for uri in [
            "/api/overview?token=inert-verify-token-001",
            "/api/config?token=inert-verify-token-001",
            "/api/events?token=inert-verify-token-001",
            "/api/fm/raw?medium=local&item_id=test&token=inert-verify-token-001",
            "/api/emby/poster/srv1/item1?token=inert-verify-token-001",
        ] {
            let resp = app
                .clone()
                .oneshot(Request::builder().uri(uri).body(Body::empty()).unwrap())
                .await
                .unwrap();
            assert_eq!(
                resp.status(),
                StatusCode::UNAUTHORIZED,
                "query token should be rejected on {}",
                uri
            );
        }

        // 3. Authorization: Bearer <api_token> continues to succeed
        let bearer_resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/api/overview")
                    .header(header::AUTHORIZATION, "Bearer inert-verify-token-001")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(bearer_resp.status(), StatusCode::OK);

        // 4. POST /api/auth/login sets HttpOnly, SameSite=Lax cookie and omits api_token
        let login_resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/auth/login")
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(
                        r#"{"username":"admin","password":"TestPass-001!"}"#,
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(login_resp.status(), StatusCode::OK);
        let set_cookie = login_resp
            .headers()
            .get(header::SET_COOKIE)
            .and_then(|v| v.to_str().ok())
            .expect("Set-Cookie header expected")
            .to_string();
        assert!(set_cookie.contains("strmflow_session="));
        assert!(set_cookie.contains("HttpOnly"));
        assert!(set_cookie.contains("SameSite=Lax"));
        assert!(set_cookie.contains("Path=/"));
        assert!(!set_cookie.contains("Secure"));
        let cookie_pair = set_cookie.split(';').next().unwrap().to_string();
        let login_body = read_json_body(login_resp).await;
        assert_eq!(login_body["ok"], true);
        assert_eq!(login_body["username"], "admin");
        assert!(login_body.get("token").is_none());

        // 5. HTTPS / X-Forwarded-Proto / outermost Forwarded hop sets Secure attribute on Set-Cookie
        let https_login_resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/auth/login")
                    .header("x-forwarded-proto", "https, http")
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(
                        r#"{"username":"admin","password":"TestPass-001!"}"#,
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(https_login_resp.status(), StatusCode::OK);
        let https_cookie = https_login_resp
            .headers()
            .get(header::SET_COOKIE)
            .and_then(|v| v.to_str().ok())
            .unwrap();
        assert!(https_cookie.contains("Secure"));

        // Outermost Forwarded hop controls Secure (inner hop proto=https must NOT set Secure)
        let forwarded_outer_https = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/auth/login")
                    .header(
                        header::FORWARDED,
                        "for=192.0.2.1;proto=https, for=10.0.0.1;proto=http",
                    )
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(
                        r#"{"username":"admin","password":"TestPass-001!"}"#,
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(forwarded_outer_https.status(), StatusCode::OK);
        assert!(forwarded_outer_https
            .headers()
            .get(header::SET_COOKIE)
            .and_then(|v| v.to_str().ok())
            .unwrap()
            .contains("Secure"));

        let forwarded_outer_http = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/auth/login")
                    .header(
                        header::FORWARDED,
                        "for=192.0.2.1;proto=http, for=10.0.0.1;proto=https",
                    )
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(
                        r#"{"username":"admin","password":"TestPass-001!"}"#,
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(forwarded_outer_http.status(), StatusCode::OK);
        assert!(!forwarded_outer_http
            .headers()
            .get(header::SET_COOKIE)
            .and_then(|v| v.to_str().ok())
            .unwrap()
            .contains("Secure"));

        // Toggling unimplemented cfg.server.ssl_enabled must NOT set Secure on plain HTTP
        let mut ssl_cfg = db.load_config().unwrap();
        ssl_cfg.server.ssl_enabled = true;
        db.save_config(&ssl_cfg).await.unwrap();
        let plain_http_with_ssl_flag = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/auth/login")
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(
                        r#"{"username":"admin","password":"TestPass-001!"}"#,
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(plain_http_with_ssl_flag.status(), StatusCode::OK);
        assert!(!plain_http_with_ssl_flag
            .headers()
            .get(header::SET_COOKIE)
            .and_then(|v| v.to_str().ok())
            .unwrap()
            .contains("Secure"));
        ssl_cfg.server.ssl_enabled = false;
        db.save_config(&ssl_cfg).await.unwrap();

        // 6. Session cookie authenticates /api/overview, /api/events, /api/fm/raw, /api/emby/poster/*
        let overview_cookie = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/api/overview")
                    .header(header::COOKIE, &cookie_pair)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(overview_cookie.status(), StatusCode::OK);

        let events_cookie = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/api/events")
                    .header(header::COOKIE, &cookie_pair)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(events_cookie.status(), StatusCode::OK);

        // /api/fm/raw and /api/emby/poster/* pass auth middleware (not 401)
        let fm_raw_cookie = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/api/fm/raw?medium=local&item_id=nonexistent")
                    .header(header::COOKIE, &cookie_pair)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_ne!(fm_raw_cookie.status(), StatusCode::UNAUTHORIZED);

        let poster_cookie = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/api/emby/poster/srv1/item1")
                    .header(header::COOKIE, &cookie_pair)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_ne!(poster_cookie.status(), StatusCode::UNAUTHORIZED);

        // 7. POST /api/auth/logout clears cookie (Max-Age=0) and invalidates session
        let logout_resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/auth/logout")
                    .header(header::HOST, "127.0.0.1:8686")
                    .header(header::ORIGIN, "http://127.0.0.1:8686")
                    .header("sec-fetch-site", "same-origin")
                    .header(header::COOKIE, &cookie_pair)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(logout_resp.status(), StatusCode::OK);
        let clear_cookie = logout_resp
            .headers()
            .get(header::SET_COOKIE)
            .and_then(|v| v.to_str().ok())
            .expect("clearing Set-Cookie header expected");
        assert!(clear_cookie.contains("strmflow_session="));
        assert!(clear_cookie.contains("Max-Age=0"));
        assert!(clear_cookie.contains("HttpOnly"));
        assert!(clear_cookie.contains("SameSite=Lax"));

        // Subsequent request with logged-out cookie must be rejected with 401
        let after_logout = app
            .oneshot(
                Request::builder()
                    .uri("/api/overview")
                    .header(header::COOKIE, &cookie_pair)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(after_logout.status(), StatusCode::UNAUTHORIZED);
    }

    #[tokio::test]
    async fn test_csrf_protection_for_cookie_authenticated_mutations() {
        use tower::ServiceExt;

        let (_tmp, db, app) = build_test_app();
        let mut cfg = db.load_config().unwrap();
        cfg.auth.enabled = true;
        cfg.auth.password = hash_password("CsrfTestPass-001!");
        cfg.auth.api_token = "csrf-bearer-token-001".to_string();
        db.save_config(&cfg).await.unwrap();

        let login_resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/auth/login")
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(
                        r#"{"username":"admin","password":"CsrfTestPass-001!"}"#,
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(login_resp.status(), StatusCode::OK);
        let cookie_pair = login_resp
            .headers()
            .get(header::SET_COOKIE)
            .and_then(|v| v.to_str().ok())
            .unwrap()
            .split(';')
            .next()
            .unwrap()
            .to_string();

        // Cross-origin POST with cookie -> 403 Forbidden
        let cross_origin_post = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/logs/clear-mem")
                    .header(header::HOST, "127.0.0.1:8686")
                    .header(header::ORIGIN, "https://evil.example")
                    .header(header::COOKIE, &cookie_pair)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(cross_origin_post.status(), StatusCode::FORBIDDEN);

        // Sec-Fetch-Site: cross-site POST with cookie -> 403 Forbidden
        let cross_site_fetch = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/logs/clear-mem")
                    .header(header::HOST, "127.0.0.1:8686")
                    .header("sec-fetch-site", "cross-site")
                    .header(header::COOKIE, &cookie_pair)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(cross_site_fetch.status(), StatusCode::FORBIDDEN);

        // Cross-origin POST /api/auth/logout with cookie -> 403 Forbidden (session stays intact)
        let cross_origin_logout = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/auth/logout")
                    .header(header::HOST, "127.0.0.1:8686")
                    .header(header::ORIGIN, "https://evil.example")
                    .header(header::COOKIE, &cookie_pair)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(cross_origin_logout.status(), StatusCode::FORBIDDEN);

        // Missing Sec-Fetch-Site, Origin, and Referer on cookie POST -> 403 Forbidden (fail-closed)
        let missing_origin_headers_post = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/logs/clear-mem")
                    .header(header::HOST, "127.0.0.1:8686")
                    .header(header::COOKIE, &cookie_pair)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(missing_origin_headers_post.status(), StatusCode::FORBIDDEN);

        // Missing origin headers on cookie POST /api/auth/logout -> 403 Forbidden
        let missing_origin_logout = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/auth/logout")
                    .header(header::HOST, "127.0.0.1:8686")
                    .header(header::COOKIE, &cookie_pair)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(missing_origin_logout.status(), StatusCode::FORBIDDEN);

        // Scheme mismatch on Origin when Sec-Fetch-Site is absent -> 403 Forbidden
        let origin_scheme_mismatch_http_to_https = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/logs/clear-mem")
                    .header(header::HOST, "app.example")
                    .header("x-forwarded-proto", "https")
                    .header(header::ORIGIN, "http://app.example")
                    .header(header::COOKIE, &cookie_pair)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(
            origin_scheme_mismatch_http_to_https.status(),
            StatusCode::FORBIDDEN
        );

        let origin_scheme_mismatch_https_to_http = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/logs/clear-mem")
                    .header(header::HOST, "127.0.0.1:8686")
                    .header(header::ORIGIN, "https://127.0.0.1:8686")
                    .header(header::COOKIE, &cookie_pair)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(
            origin_scheme_mismatch_https_to_http.status(),
            StatusCode::FORBIDDEN
        );

        // Scheme mismatch on Referer when Sec-Fetch-Site and Origin are absent -> 403 Forbidden
        let referer_scheme_mismatch = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/logs/clear-mem")
                    .header(header::HOST, "app.example")
                    .header("x-forwarded-proto", "https")
                    .header(header::REFERER, "http://app.example/settings")
                    .header(header::COOKIE, &cookie_pair)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(referer_scheme_mismatch.status(), StatusCode::FORBIDDEN);

        // Matching HTTPS scheme on Referer (without Sec-Fetch-Site/Origin) -> 200 OK
        let referer_scheme_match = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/logs/clear-mem")
                    .header(header::HOST, "app.example")
                    .header("x-forwarded-proto", "https")
                    .header(header::REFERER, "https://app.example/settings")
                    .header(header::COOKIE, &cookie_pair)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(referer_scheme_match.status(), StatusCode::OK);

        // Same-origin POST with cookie -> 200 OK
        let same_origin_post = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/logs/clear-mem")
                    .header(header::HOST, "127.0.0.1:8686")
                    .header(header::ORIGIN, "http://127.0.0.1:8686")
                    .header("sec-fetch-site", "same-origin")
                    .header(header::COOKIE, &cookie_pair)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(same_origin_post.status(), StatusCode::OK);

        // Bearer-authenticated POST is not blocked by cookie CSRF checks (even with no origin headers)
        let bearer_post = app
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/logs/clear-mem")
                    .header(header::HOST, "127.0.0.1:8686")
                    .header(header::AUTHORIZATION, "Bearer csrf-bearer-token-001")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(bearer_post.status(), StatusCode::OK);
    }

    #[tokio::test]
    async fn test_webhook_routes_remain_reachable_without_api_token() {
        use tower::ServiceExt;

        let (_tmp, db, app) = build_test_app();
        let cfg = db.load_config().unwrap();
        assert!(cfg.auth.enabled);

        // /gd-webhook uses its own X-Goog-Channel-Token secret check, not API Bearer auth.
        let resp = app
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/gd-webhook")
                    .header("X-Goog-Channel-Token", &cfg.server.gd_webhook_secret)
                    .header("X-Goog-Resource-State", "sync")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_ne!(resp.status(), StatusCode::UNAUTHORIZED);
    }

    fn build_test_api_state(temp_dir: &Path, cfg: &AppConfig) -> ApiState {
        let db = crate::db::Database::open(&temp_dir.join("test.db")).expect("open test db");
        db.blocking().save_config(cfg).expect("save test config");
        let gdrive = GoogleDriveHub::new_with_policy(
            &cfg.google.proxy_url,
            10.0,
            cfg.server.block_private_outbound,
            &cfg.server.outbound_allowlist,
        )
        .expect("init gdrive hub");
        let dispatcher = IntegrationDispatcher::new_with_policy(
            cfg.server.block_private_outbound,
            &cfg.server.outbound_allowlist,
        )
        .expect("init dispatcher");
        let coord = SyncCoordinator::new(db, gdrive, dispatcher);
        let import_root =
            std::fs::canonicalize(temp_dir).unwrap_or_else(|_| temp_dir.to_path_buf());
        let (_shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
        ApiState {
            coord,
            webhook_debouncer: Arc::new(Mutex::new(HashMap::new())),
            webhook_tasks: Arc::new(Mutex::new(tokio::task::JoinSet::new())),
            oauth_states: Arc::new(Mutex::new(HashMap::new())),
            allowed_local_roots: Vec::new(),
            auth_sessions: Arc::new(Mutex::new(HashMap::new())),
            login_rate_limiter: Arc::new(Mutex::new(LoginRateLimiter::new())),
            login_verify_semaphore: Arc::new(tokio::sync::Semaphore::new(LOGIN_VERIFY_CONCURRENCY)),
            metrics_handle: crate::metrics::install_prometheus_recorder()
                .expect("install test prometheus recorder"),
            metrics_overrides: MetricsRuntimeOverrides::default(),
            import_root,
            sync_all_semaphore: Arc::new(tokio::sync::Semaphore::new(
                SYNC_ALL_INCREMENTAL_CONCURRENCY,
            )),
            workflow_webhook_semaphore: Arc::new(tokio::sync::Semaphore::new(
                WORKFLOW_WEBHOOK_ASYNC_CONCURRENCY,
            )),
            blocking_fs_semaphore: Arc::new(tokio::sync::Semaphore::new(BLOCKING_FS_CONCURRENCY)),
            shutdown_rx,
        }
    }

    async fn send_emby_webhook_request(
        state: ApiState,
        uri: &str,
        payload: serde_json::Value,
    ) -> StatusCode {
        let mut app = build_router(state);
        let req = Request::builder()
            .method("POST")
            .uri(uri)
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(payload.to_string()))
            .expect("build webhook request");
        let resp = tower::Service::call(&mut app, req)
            .await
            .expect("webhook router call");
        resp.status()
    }

    #[test]
    fn test_constant_time_eq_and_verify_emby_webhook_secret() {
        assert!(constant_time_eq(b"secret-123", b"secret-123"));
        assert!(!constant_time_eq(b"secret-123", b"secret-124"));
        assert!(!constant_time_eq(b"secret-123", b"secret-12"));
        assert!(!constant_time_eq(b"", b"secret"));

        assert!(verify_emby_webhook_secret("my-secret", "my-secret"));
        assert!(!verify_emby_webhook_secret("my-secret", ""));
        assert!(!verify_emby_webhook_secret("my-secret", "wrong-secret"));
        assert!(!verify_emby_webhook_secret("", "my-secret"));
        assert!(!verify_emby_webhook_secret("   ", "my-secret"));
        assert!(!verify_emby_webhook_secret("", ""));
    }

    fn sample_sync_task(id: &str, strm_output_dir: &str) -> SyncTask {
        SyncTask {
            id: id.into(),
            name: format!("Task {}", id),
            enabled: true,
            drive_id: "d1".into(),
            cloud_monitor_path: "/media".into(),
            cloud_monitor_folder_id: "f1".into(),
            local_mount_root: String::new(),
            strm_output_dir: strm_output_dir.into(),
            folder_mappings: Vec::new(),
            mount_check_group_id: String::new(),
            realtime_webhook_enabled: false,
            poll_interval_seconds: 0,
            full_sync_interval_hours: 0,
            num_threads: 4,
            meta_download_cap: 0,
            meta_upload_streams: 0,
            meta_upload_cap: 0,
            strm_mode: StrmMode::Cloud,
            cloud_link_type: CloudLinkType::Alist,
            cloud_base_url: "http://127.0.0.1:5244".into(),
            cloud_url_suffix: "/d/".into(),
            strm_strip_prefix: String::new(),
            strm_exts: ".mkv;.mp4".into(),
            min_video_size_mb: 0,
            exclude_keywords: String::new(),
            skip_bdmv_fragments: true,
            force_overwrite_strm: false,
            download_missing_meta: true,
            meta_download_source: MetaDownloadSource::DriveApi,
            meta_exts: ".nfo;.jpg;.ass".into(),
            conflict_policy: MetaConflictPolicy::KeepLocal,
            local_only_policy: MetaLocalOnlyPolicy::KeepUnlessCloudDeleted,
            upload_meta_whitelist: ".nfo;.jpg;.ass".into(),
            enable_paired_orphan_gc: true,
            protect_subtitles_on_delete: false,
            clean_empty_folders: true,
            direct_folder_delete_fastpath: true,
            circuit_breaker_enabled: true,
            max_delete_count: 200,
            max_delete_ratio: 0.15,
            last_run_at: None,
            last_status: String::new(),
        }
    }

    #[test]
    fn test_collect_canonical_strm_roots_and_confinement() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let default_root = tmp.path().join("default_strm");
        let task_root = tmp.path().join("task_strm");
        let missing_root = tmp.path().join("does_not_exist");
        let outside_dir = tmp.path().join("outside");
        std::fs::create_dir_all(default_root.join("Movie")).unwrap();
        std::fs::create_dir_all(task_root.join("Anime")).unwrap();
        std::fs::create_dir_all(&outside_dir).unwrap();

        let in_default = default_root.join("Movie").join("film.strm");
        let in_task = task_root.join("Anime").join("ep1.strm");
        let non_strm = default_root.join("Movie").join("film.nfo");
        let outside_strm = outside_dir.join("secret.strm");
        std::fs::write(&in_default, "http://example.com/1").unwrap();
        std::fs::write(&in_task, "http://example.com/2").unwrap();
        std::fs::write(&non_strm, "<movie/>").unwrap();
        std::fs::write(&outside_strm, "http://example.com/outside").unwrap();

        let mut cfg = AppConfig::default();
        cfg.strm_defaults.default_strm_output_root = default_root.to_string_lossy().to_string();

        let task = sample_sync_task("t1", &task_root.to_string_lossy());
        let missing_task = sample_sync_task("t2", &missing_root.to_string_lossy());

        let roots = collect_canonical_strm_roots(&cfg, &[task, missing_task]);
        assert_eq!(roots.len(), 2);

        let (matched_default, canon_default) =
            resolve_confined_strm_path(&in_default, &roots).expect("in-default should be allowed");
        assert_eq!(
            matched_default,
            std::fs::canonicalize(&default_root).unwrap()
        );
        assert_eq!(canon_default, std::fs::canonicalize(&in_default).unwrap());

        let (matched_task, canon_task) =
            resolve_confined_strm_path(&in_task, &roots).expect("in-task should be allowed");
        assert_eq!(matched_task, std::fs::canonicalize(&task_root).unwrap());
        assert_eq!(canon_task, std::fs::canonicalize(&in_task).unwrap());

        assert!(resolve_confined_strm_path(&non_strm, &roots).is_none());
        assert!(resolve_confined_strm_path(&outside_strm, &roots).is_none());

        let traversal_path = default_root
            .join("Movie")
            .join("..")
            .join("..")
            .join("outside")
            .join("secret.strm");
        assert!(resolve_confined_strm_path(&traversal_path, &roots).is_none());

        #[cfg(unix)]
        {
            let symlink_escape = default_root.join("Movie").join("escape.strm");
            std::os::unix::fs::symlink(&outside_strm, &symlink_escape).unwrap();
            assert!(resolve_confined_strm_path(&symlink_escape, &roots).is_none());

            let symlink_inside = default_root.join("Movie").join("alias.strm");
            std::os::unix::fs::symlink(&in_default, &symlink_inside).unwrap();
            assert!(resolve_confined_strm_path(&symlink_inside, &roots).is_none());
        }
    }

    #[tokio::test]
    async fn test_emby_webhook_secret_enforcement() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let mut cfg = AppConfig::default();
        cfg.emby_webhook.callback_secret = "super-secret-token".into();
        cfg.emby_webhook.push_library_new_to_notify = false;
        let state = build_test_api_state(tmp.path(), &cfg);

        let payload = json!({
            "Event": "library.new",
            "Item": { "Name": "Test", "Path": "/Media/test.strm" }
        });

        // Missing token query param must fail closed with 403
        assert_eq!(
            send_emby_webhook_request(state.clone(), "/api/webhook/emby", payload.clone()).await,
            StatusCode::FORBIDDEN
        );

        // Empty token query param must fail closed with 403
        assert_eq!(
            send_emby_webhook_request(state.clone(), "/api/webhook/emby?token=", payload.clone())
                .await,
            StatusCode::FORBIDDEN
        );

        // Incorrect token must fail closed with 403
        assert_eq!(
            send_emby_webhook_request(
                state.clone(),
                "/api/webhook/emby?token=wrong-token",
                payload.clone()
            )
            .await,
            StatusCode::FORBIDDEN
        );

        // Valid token succeeds with 200
        assert_eq!(
            send_emby_webhook_request(
                state.clone(),
                "/api/webhook/emby?token=super-secret-token",
                payload.clone()
            )
            .await,
            StatusCode::OK
        );

        // Empty configured callback_secret must also fail closed with 403
        cfg.emby_webhook.callback_secret = "   ".into();
        state
            .coord
            .db
            .save_config(&cfg)
            .await
            .expect("save empty secret");
        assert_eq!(
            send_emby_webhook_request(state, "/api/webhook/emby?token=super-secret-token", payload)
                .await,
            StatusCode::FORBIDDEN
        );
    }

    #[tokio::test]
    async fn test_emby_webhook_delete_path_confinement() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let strm_root = tmp.path().join("strm_root");
        let show_dir = strm_root.join("ShowA");
        let outside_dir = tmp.path().join("outside");
        std::fs::create_dir_all(&show_dir).unwrap();
        std::fs::create_dir_all(&outside_dir).unwrap();

        let in_root_strm = show_dir.join("ep01.strm");
        let in_root_nfo = show_dir.join("ep01.nfo");
        let outside_strm = outside_dir.join("keep.strm");
        std::fs::write(&in_root_strm, "http://example.com/ep01").unwrap();
        std::fs::write(&in_root_nfo, "<episodedetails/>").unwrap();
        std::fs::write(&outside_strm, "http://example.com/outside").unwrap();

        let mut cfg = AppConfig::default();
        cfg.emby_webhook.callback_secret = "delete-secret".into();
        cfg.emby_webhook.sync_delete_enabled = true;
        cfg.strm_defaults.default_strm_output_root = strm_root.to_string_lossy().to_string();
        let state = build_test_api_state(tmp.path(), &cfg);

        // Out-of-root path must NOT be deleted
        let out_payload = json!({
            "Event": "library.deleted",
            "Item": { "Name": "Outside", "Path": outside_strm.to_string_lossy() }
        });
        assert_eq!(
            send_emby_webhook_request(
                state.clone(),
                "/api/webhook/emby?token=delete-secret",
                out_payload
            )
            .await,
            StatusCode::OK
        );
        assert!(
            outside_strm.exists(),
            "out-of-root .strm must not be deleted"
        );

        // Traversal path escaping root must NOT be deleted
        let traversal_str = format!(
            "{}/ShowA/../../outside/keep.strm",
            strm_root.to_string_lossy()
        );
        let traversal_payload = json!({
            "Event": "library.deleted",
            "Item": { "Name": "Traversal", "Path": traversal_str }
        });
        assert_eq!(
            send_emby_webhook_request(
                state.clone(),
                "/api/webhook/emby?token=delete-secret",
                traversal_payload
            )
            .await,
            StatusCode::OK
        );
        assert!(
            outside_strm.exists(),
            "traversal target outside root must not be deleted"
        );

        // Symlink inside root pointing outside root must NOT be deleted (neither symlink nor target)
        #[cfg(unix)]
        {
            let symlink_escape = show_dir.join("escape.strm");
            std::os::unix::fs::symlink(&outside_strm, &symlink_escape).unwrap();
            let symlink_payload = json!({
                "Event": "library.deleted",
                "Item": { "Name": "SymlinkEscape", "Path": symlink_escape.to_string_lossy() }
            });
            assert_eq!(
                send_emby_webhook_request(
                    state.clone(),
                    "/api/webhook/emby?token=delete-secret",
                    symlink_payload
                )
                .await,
                StatusCode::OK
            );
            assert!(outside_strm.exists(), "symlink target must not be deleted");
            assert!(
                std::fs::symlink_metadata(&symlink_escape).is_ok(),
                "symlink itself must not be deleted"
            );
            let _ = std::fs::remove_file(&symlink_escape);
        }

        // In-root .strm file IS deleted along with its paired metadata
        let in_root_payload = json!({
            "Event": "library.deleted",
            "Item": { "Name": "Ep01", "Path": in_root_strm.to_string_lossy() }
        });
        assert_eq!(
            send_emby_webhook_request(
                state.clone(),
                "/api/webhook/emby?token=delete-secret",
                in_root_payload
            )
            .await,
            StatusCode::OK
        );
        assert!(!in_root_strm.exists(), "in-root .strm should be deleted");
        assert!(
            !in_root_nfo.exists(),
            "paired orphan metadata inside root should be cleaned up"
        );
        assert!(strm_root.exists(), "STRM root directory must remain intact");

        // Saved SyncTask strm_output_dir is also recognized as an allowed root
        let task_strm_root = tmp.path().join("task_strm_root");
        let task_movie_dir = task_strm_root.join("MovieB");
        std::fs::create_dir_all(&task_movie_dir).unwrap();
        let task_strm = task_movie_dir.join("movie.strm");
        let task_nfo = task_movie_dir.join("movie.nfo");
        std::fs::write(&task_strm, "http://example.com/movie").unwrap();
        std::fs::write(&task_nfo, "<movie/>").unwrap();

        let saved_task = sample_sync_task("task-delete-root", &task_strm_root.to_string_lossy());
        state
            .coord
            .db
            .upsert_task(&saved_task)
            .await
            .expect("upsert sync task");

        let task_payload = json!({
            "Event": "library.deleted",
            "Item": { "Name": "MovieB", "Path": task_strm.to_string_lossy() }
        });
        assert_eq!(
            send_emby_webhook_request(state, "/api/webhook/emby?token=delete-secret", task_payload)
                .await,
            StatusCode::OK
        );
        assert!(!task_strm.exists(), "task-root .strm should be deleted");
        assert!(
            !task_nfo.exists(),
            "paired orphan metadata in task root should be cleaned up"
        );
        assert!(
            task_strm_root.exists(),
            "task STRM root directory must remain intact"
        );
    }

    async fn call_router(state: ApiState, req: Request<Body>) -> (StatusCode, HeaderMap, String) {
        let mut app = build_router(state);
        let resp = tower::Service::call(&mut app, req)
            .await
            .expect("router call");
        let status = resp.status();
        let headers = resp.headers().clone();
        let bytes = axum::body::to_bytes(resp.into_body(), 4 * 1024 * 1024)
            .await
            .expect("read response body");
        (
            status,
            headers,
            String::from_utf8_lossy(&bytes).into_owned(),
        )
    }

    fn parse_prom_metric_value(body: &str, line_prefix: &str) -> Option<f64> {
        body.lines()
            .find(|l| !l.starts_with('#') && l.starts_with(line_prefix))
            .and_then(|l| l.split_whitespace().last())
            .and_then(|v| v.parse::<f64>().ok())
    }

    #[tokio::test]
    async fn test_metrics_endpoint_auth_loopback_and_overrides() {
        let tmp = tempfile::TempDir::new().unwrap();
        let mut cfg = AppConfig::default();
        // Enable UI auth with a DIFFERENT token to verify /metrics is decoupled from auth_guard_middleware.
        cfg.auth.enabled = true;
        cfg.auth.api_token = "ui-only-token".to_string();
        cfg.server.metrics_enabled = true;
        cfg.server.metrics_token = "prom-scrape-secret".to_string();
        cfg.server.metrics_loopback_only = false;

        let state = build_test_api_state(tmp.path(), &cfg);

        // 1. Missing bearer token -> 401
        let req_no_auth = Request::builder()
            .method("GET")
            .uri("/metrics")
            .body(Body::empty())
            .unwrap();
        let (st, hdrs, _) = call_router(state.clone(), req_no_auth).await;
        assert_eq!(st, StatusCode::UNAUTHORIZED);
        assert_eq!(
            hdrs.get(header::WWW_AUTHENTICATE)
                .and_then(|v| v.to_str().ok()),
            Some("Bearer")
        );

        // 2. UI token (wrong for /metrics) -> 401
        let req_ui_tok = Request::builder()
            .method("GET")
            .uri("/metrics")
            .header(header::AUTHORIZATION, "Bearer ui-only-token")
            .body(Body::empty())
            .unwrap();
        let (st, _, _) = call_router(state.clone(), req_ui_tok).await;
        assert_eq!(st, StatusCode::UNAUTHORIZED);

        // 3. Matching metrics bearer token -> 200 with Prometheus content-type
        let req_ok = Request::builder()
            .method("GET")
            .uri("/metrics")
            .header(header::AUTHORIZATION, "Bearer prom-scrape-secret")
            .body(Body::empty())
            .unwrap();
        let (st, hdrs, body) = call_router(state.clone(), req_ok).await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(
            hdrs.get(header::CONTENT_TYPE).and_then(|v| v.to_str().ok()),
            Some("text/plain; version=0.0.4; charset=utf-8")
        );
        assert!(body.contains("strmflow_process_uptime_seconds"));

        // 4. Loopback-only restriction: non-loopback rejected with 401, loopback accepted with 200
        let mut loopback_state = state.clone();
        loopback_state.metrics_overrides.loopback_only = Some(true);

        let mut req_remote = Request::builder()
            .method("GET")
            .uri("/metrics")
            .header(header::AUTHORIZATION, "Bearer prom-scrape-secret")
            .body(Body::empty())
            .unwrap();
        req_remote
            .extensions_mut()
            .insert(ConnectInfo(SocketAddr::from(([203, 0, 113, 10], 45678))));
        let (st, _, _) = call_router(loopback_state.clone(), req_remote).await;
        assert_eq!(st, StatusCode::UNAUTHORIZED);

        let mut req_local = Request::builder()
            .method("GET")
            .uri("/metrics")
            .header(header::AUTHORIZATION, "Bearer prom-scrape-secret")
            .body(Body::empty())
            .unwrap();
        req_local
            .extensions_mut()
            .insert(ConnectInfo(SocketAddr::from(([127, 0, 0, 1], 45678))));
        let (st, _, _) = call_router(loopback_state, req_local).await;
        assert_eq!(st, StatusCode::OK);

        // 5. Disabled via CLI override -> 404
        let mut disabled_state = state.clone();
        disabled_state.metrics_overrides.enabled = Some(false);
        let req_disabled = Request::builder()
            .method("GET")
            .uri("/metrics")
            .header(header::AUTHORIZATION, "Bearer prom-scrape-secret")
            .body(Body::empty())
            .unwrap();
        let (st, _, _) = call_router(disabled_state, req_disabled).await;
        assert_eq!(st, StatusCode::NOT_FOUND);

        // 6. Secret redaction & preservation on blank update
        let redacted = redact_config(cfg.clone());
        assert!(redacted.server.metrics_token.is_empty());
        let preserved = merge_preserved_config_secrets(redacted, &cfg);
        assert_eq!(preserved.server.metrics_token, "prom-scrape-secret");
    }

    #[tokio::test]
    async fn test_metrics_endpoint_fail_closed_defaults() {
        // Legacy serialized ServerConfig without metrics_* fields must deserialize fail-closed.
        let legacy_server: ServerConfig = serde_json::from_value(json!({
            "public_url": "",
            "gd_webhook_path": "/gd-webhook",
            "gd_webhook_secret": "sec"
        }))
        .unwrap();
        assert!(legacy_server.metrics_enabled);
        assert!(legacy_server.metrics_loopback_only);
        assert!(legacy_server.metrics_token.is_empty());

        let tmp = tempfile::TempDir::new().unwrap();
        let cfg = AppConfig::default();
        assert!(cfg.auth.enabled);
        assert!(cfg.server.metrics_loopback_only);
        let state = build_test_api_state(tmp.path(), &cfg);

        // 1. Unauthenticated scrape with no ConnectInfo -> 401
        let req_no_ci = Request::builder()
            .method("GET")
            .uri("/metrics")
            .body(Body::empty())
            .unwrap();
        let (st, _, _) = call_router(state.clone(), req_no_ci).await;
        assert_eq!(st, StatusCode::UNAUTHORIZED);

        // 2. Unauthenticated scrape from remote IP -> 401
        let mut req_remote_unauth = Request::builder()
            .method("GET")
            .uri("/metrics")
            .body(Body::empty())
            .unwrap();
        req_remote_unauth
            .extensions_mut()
            .insert(ConnectInfo(SocketAddr::from(([203, 0, 113, 10], 55555))));
        let (st, _, _) = call_router(state.clone(), req_remote_unauth).await;
        assert_eq!(st, StatusCode::UNAUTHORIZED);

        // 3. Default config (metrics_loopback_only = true, metrics_token = "", auth.enabled = true):
        //    unauthenticated loopback clients (IPv4, IPv6, and IPv4-mapped IPv6) are rejected with
        //    401 + WWW-Authenticate (preventing local reverse proxy bypass), while loopback clients
        //    with Bearer auth.api_token succeed with 200.
        let v4_mapped_loopback = std::net::Ipv4Addr::LOCALHOST.to_ipv6_mapped();
        for peer in [
            SocketAddr::from(([127, 0, 0, 1], 55556)),
            SocketAddr::from(([0, 0, 0, 0, 0, 0, 0, 1], 55559)),
            SocketAddr::new(std::net::IpAddr::V6(v4_mapped_loopback), 55560),
        ] {
            let mut req_unauth = Request::builder()
                .method("GET")
                .uri("/metrics")
                .body(Body::empty())
                .unwrap();
            req_unauth.extensions_mut().insert(ConnectInfo(peer));
            let (st, hdrs, _) = call_router(state.clone(), req_unauth).await;
            assert_eq!(
                st,
                StatusCode::UNAUTHORIZED,
                "expected 401 for unauthenticated loopback peer {}",
                peer
            );
            assert_eq!(
                hdrs.get(header::WWW_AUTHENTICATE)
                    .and_then(|v| v.to_str().ok()),
                Some("Bearer")
            );

            let mut req_auth = Request::builder()
                .method("GET")
                .uri("/metrics")
                .header(
                    header::AUTHORIZATION,
                    format!("Bearer {}", cfg.auth.api_token),
                )
                .body(Body::empty())
                .unwrap();
            req_auth.extensions_mut().insert(ConnectInfo(peer));
            let (st, _, body) = call_router(state.clone(), req_auth).await;
            assert_eq!(
                st,
                StatusCode::OK,
                "expected 200 for authenticated loopback peer {}",
                peer
            );
            assert!(body.contains("strmflow_process_uptime_seconds"));
        }

        // 4. Authenticated with auth.api_token from remote IP -> still 401 due to default loopback_only
        let mut req_remote_auth = Request::builder()
            .method("GET")
            .uri("/metrics")
            .header(
                header::AUTHORIZATION,
                format!("Bearer {}", cfg.auth.api_token),
            )
            .body(Body::empty())
            .unwrap();
        req_remote_auth
            .extensions_mut()
            .insert(ConnectInfo(SocketAddr::from(([203, 0, 113, 10], 55557))));
        let (st, _, _) = call_router(state.clone(), req_remote_auth).await;
        assert_eq!(st, StatusCode::UNAUTHORIZED);

        // 5. Explicit metrics_loopback_only = false + empty metrics_token + auth.enabled = true:
        //    unauthenticated requests (remote, missing ConnectInfo, and loopback) are rejected with
        //    401 + WWW-Authenticate, while valid auth.api_token succeeds.
        let mut non_loopback_state = state.clone();
        non_loopback_state.metrics_overrides.loopback_only = Some(false);
        let mut req_remote_no_tok = Request::builder()
            .method("GET")
            .uri("/metrics")
            .body(Body::empty())
            .unwrap();
        req_remote_no_tok
            .extensions_mut()
            .insert(ConnectInfo(SocketAddr::from(([203, 0, 113, 10], 55562))));
        let (st, hdrs, _) = call_router(non_loopback_state.clone(), req_remote_no_tok).await;
        assert_eq!(st, StatusCode::UNAUTHORIZED);
        assert_eq!(
            hdrs.get(header::WWW_AUTHENTICATE)
                .and_then(|v| v.to_str().ok()),
            Some("Bearer")
        );

        let req_no_ci_unauth = Request::builder()
            .method("GET")
            .uri("/metrics")
            .body(Body::empty())
            .unwrap();
        let (st, _, _) = call_router(non_loopback_state.clone(), req_no_ci_unauth).await;
        assert_eq!(st, StatusCode::UNAUTHORIZED);

        let mut req_remote_api_tok = Request::builder()
            .method("GET")
            .uri("/metrics")
            .header(
                header::AUTHORIZATION,
                format!("Bearer {}", cfg.auth.api_token),
            )
            .body(Body::empty())
            .unwrap();
        req_remote_api_tok
            .extensions_mut()
            .insert(ConnectInfo(SocketAddr::from(([203, 0, 113, 10], 55563))));
        let (st, _, _) = call_router(non_loopback_state.clone(), req_remote_api_tok).await;
        assert_eq!(st, StatusCode::OK);

        let mut req_loopback_no_tok = Request::builder()
            .method("GET")
            .uri("/metrics")
            .body(Body::empty())
            .unwrap();
        req_loopback_no_tok
            .extensions_mut()
            .insert(ConnectInfo(SocketAddr::from(([127, 0, 0, 1], 55564))));
        let (st, hdrs, _) = call_router(non_loopback_state, req_loopback_no_tok).await;
        assert_eq!(st, StatusCode::UNAUTHORIZED);
        assert_eq!(
            hdrs.get(header::WWW_AUTHENTICATE)
                .and_then(|v| v.to_str().ok()),
            Some("Bearer")
        );

        // 6. Auth enabled with empty api_token and empty metrics_token ->
        //    fail closed (401) for both remote and loopback clients.
        let tmp_empty = tempfile::TempDir::new().unwrap();
        let mut empty_tok_cfg = AppConfig::default();
        empty_tok_cfg.auth.enabled = true;
        empty_tok_cfg.auth.api_token.clear();
        empty_tok_cfg.server.metrics_loopback_only = false;
        let empty_tok_state = build_test_api_state(tmp_empty.path(), &empty_tok_cfg);
        for peer in [
            SocketAddr::from(([203, 0, 113, 10], 55561)),
            SocketAddr::from(([127, 0, 0, 1], 55565)),
        ] {
            let mut req_empty = Request::builder()
                .method("GET")
                .uri("/metrics")
                .body(Body::empty())
                .unwrap();
            req_empty.extensions_mut().insert(ConnectInfo(peer));
            let (st, hdrs, _) = call_router(empty_tok_state.clone(), req_empty).await;
            assert_eq!(st, StatusCode::UNAUTHORIZED);
            assert_eq!(
                hdrs.get(header::WWW_AUTHENTICATE)
                    .and_then(|v| v.to_str().ok()),
                Some("Bearer")
            );
        }

        // 7. Explicit opt-out: auth disabled + loopback_only disabled + no metrics_token -> 200
        let tmp_open = tempfile::TempDir::new().unwrap();
        let mut open_cfg = AppConfig::default();
        open_cfg.auth.enabled = false;
        open_cfg.server.metrics_loopback_only = false;
        let open_state = build_test_api_state(tmp_open.path(), &open_cfg);
        let req_open = Request::builder()
            .method("GET")
            .uri("/metrics")
            .body(Body::empty())
            .unwrap();
        let (st, _, _) = call_router(open_state, req_open).await;
        assert_eq!(st, StatusCode::OK);
    }

    #[tokio::test]
    async fn test_metrics_exposition_covers_all_subsystems_and_naming() {
        let tmp = tempfile::TempDir::new().unwrap();
        let cfg = AppConfig::default();
        let state = build_test_api_state(tmp.path(), &cfg);

        // 1. Trigger HTTP middleware on both outer and nested routes
        let req_auth_status = Request::builder()
            .method("GET")
            .uri("/api/auth/status")
            .body(Body::empty())
            .unwrap();
        let (st, _, _) = call_router(state.clone(), req_auth_status).await;
        assert_eq!(st, StatusCode::OK);

        let req_sys_status = Request::builder()
            .method("GET")
            .uri("/api/system/status")
            .header(
                header::AUTHORIZATION,
                format!("Bearer {}", cfg.auth.api_token),
            )
            .body(Body::empty())
            .unwrap();
        let (st, _, _) = call_router(state.clone(), req_sys_status).await;
        assert_eq!(st, StatusCode::OK);

        // 2. Trigger Google Drive metrics (AccountCallGuard, rate slot wait, retries, pool error)
        let call_ok = state.coord.gdrive.begin_account_call("acc_metrics_1");
        call_ok.mark_success();
        let call_err = state.coord.gdrive.begin_account_call("acc_metrics_1");
        call_err.mark_error();
        state.coord.gdrive.record_pool_error(
            "acc_metrics_1",
            "drv_metrics_1",
            crate::gdrive::PoolErrorKind::RateLimited,
            10,
            "429 rateLimitExceeded",
        );
        crate::metrics::record_gdrive_rate_slot_wait(Duration::from_millis(25));
        crate::metrics::record_gdrive_retry("GET", "429");
        crate::metrics::record_gdrive_retry("POST", "403_rate_limit");
        crate::metrics::record_gdrive_retry("PATCH", "5xx");

        // 3. Trigger Sync & Workflow metrics
        crate::metrics::record_sync_run("full_tree", "success", 1.25);
        crate::metrics::record_workflow_run("success", 0.42);

        // 4. Trigger SQLite reader, writer, and pending approval batch gauge
        let _ = state.coord.db.list_drives().await.unwrap();
        let batch = PendingApprovalBatch {
            id: "batch-metrics-test".into(),
            task_id: "task-1".into(),
            task_name: "Task 1".into(),
            created_at: Utc::now(),
            reason: "test".into(),
            delete_strm_paths: vec!["/tmp/a.strm".into()],
            delete_folder_paths: vec![],
        };
        state.coord.db.save_pending_approval(&batch).await.unwrap();

        // Scrape /metrics (default config requires loopback peer + auth.api_token when metrics_token is unset)
        let mut req_metrics = Request::builder()
            .method("GET")
            .uri("/metrics")
            .header(
                header::AUTHORIZATION,
                format!("Bearer {}", cfg.auth.api_token),
            )
            .body(Body::empty())
            .unwrap();
        req_metrics
            .extensions_mut()
            .insert(ConnectInfo(SocketAddr::from(([127, 0, 0, 1], 45679))));
        let (st, _, body) = call_router(state.clone(), req_metrics).await;
        assert_eq!(st, StatusCode::OK);

        // Clean up pending approval batch
        let _ = state
            .coord
            .db
            .take_pending_approval("batch-metrics-test")
            .await;

        // Verify all expected metric families appear in Prometheus output
        for expected in [
            "strmflow_http_requests_total",
            "strmflow_http_request_duration_seconds_bucket",
            "strmflow_gdrive_api_calls_total",
            "strmflow_gdrive_api_call_duration_seconds_bucket",
            "strmflow_gdrive_rate_slot_wait_seconds_bucket",
            "strmflow_gdrive_retries_total",
            "strmflow_gdrive_pool_errors_total",
            "strmflow_sync_runs_total",
            "strmflow_sync_duration_seconds_bucket",
            "strmflow_workflow_runs_total",
            "strmflow_workflow_duration_seconds_bucket",
            "strmflow_pending_approval_batches",
            "strmflow_sqlite_reader_wait_seconds_bucket",
            "strmflow_sqlite_active_readers",
            "strmflow_sqlite_writer_wait_seconds_bucket",
            "strmflow_sqlite_wal_size_bytes",
            "strmflow_process_uptime_seconds",
        ] {
            assert!(
                body.contains(expected),
                "expected metric `{}` in /metrics output:\n{}",
                expected,
                body
            );
        }

        // Verify matched route patterns are recorded and /metrics self-scrapes are excluded
        assert!(body.contains("route=\"/api/auth/status\""));
        assert!(body.contains("route=\"/api/system/status\""));
        assert!(!body.contains("route=\"/metrics\""));

        // Verify every exported sample line uses `strmflow_` prefix and snake_case naming
        for line in body.lines() {
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let metric_name = line.split(['{', ' ']).next().unwrap_or("");
            assert!(
                metric_name.starts_with("strmflow_"),
                "metric `{}` must start with strmflow_",
                metric_name
            );
            assert!(
                metric_name
                    .chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_'),
                "metric `{}` must be snake_case",
                metric_name
            );
        }
    }

    #[test]
    fn test_all_config_secret_fields_redaction_and_roundtrip_preservation() {
        let mut cfg = AppConfig::default();
        cfg.auth.password = "INERT_AUTH_PWD".into();
        cfg.auth.api_token = "INERT_API_TOKEN".into();
        cfg.oauth_draft.client_id = "INERT_OAUTH_CID".into();
        cfg.oauth_draft.client_secret = "INERT_OAUTH_CSEC".into();
        cfg.server.gd_webhook_secret = "INERT_GD_WEBHOOK_SECRET_MARKER".into();
        cfg.google.proxy_url = "http://proxyuser:INERT_PROXY_PASS@127.0.0.1:7890".into();
        cfg.emby_webhook.callback_secret = "INERT_EMBY_CB_SECRET_MARKER".into();
        cfg.telegram.bot_token = "INERT_TG_BOT_TOKEN_MARKER".into();
        cfg.wechat.appsecret = "INERT_WECHAT_APPSECRET_MARKER".into();
        cfg.wechat.bot_webhook_key = "INERT_WECHAT_BOT_KEY_MARKER".into();
        cfg.custom_notify.url = "http://127.0.0.1:9100/notify".into();
        cfg.custom_notify.headers.insert(
            "Authorization".into(),
            "Bearer INERT_CUSTOM_AUTH_MARKER".into(),
        );
        cfg.custom_notify
            .headers
            .insert("X-Api-Key".into(), "INERT_CUSTOM_APIKEY_MARKER".into());
        cfg.custom_notify
            .headers
            .insert("Content-Type".into(), "application/json".into());
        cfg.emby_servers.push(EmbyServerConfig {
            id: "emby-1".into(),
            name: "Main Emby".into(),
            enabled: true,
            host: "http://127.0.0.1:8096".into(),
            public_host: String::new(),
            api_key: "INERT_EMBY_API_KEY_MARKER".into(),
            time_delay: 1,
            refresh_on_strm: true,
            refresh_on_metadata: true,
            refresh_on_wash: true,
            path_mappings: vec![],
        });
        cfg.rclone_targets.push(RcloneTarget {
            id: "rc-1".into(),
            name: "Rclone 1".into(),
            enabled: true,
            host: "http://127.0.0.1:5572".into(),
            endpoint: "/vfs/refresh".into(),
            username: "rcuser".into(),
            password: "INERT_RCLONE_PASS_MARKER".into(),
            clear_password: false,
            timeout_seconds: 60,
            wait_sync: true,
            mappings: vec![],
            regex_mappings: vec![],
        });
        cfg.alist_targets.push(AlistTarget {
            id: "al-1".into(),
            name: "Alist 1".into(),
            enabled: true,
            host: "http://127.0.0.1:5244".into(),
            token: "INERT_ALIST_TOKEN_MARKER".into(),
            timeout_seconds: 60,
            mappings: vec![],
            regex_mappings: vec![],
        });
        let mut wh_headers = HashMap::new();
        wh_headers.insert("X-Webhook-Token".into(), "INERT_WH_HDR_TOKEN_MARKER".into());
        wh_headers.insert("X-Source".into(), "strmflow".into());
        cfg.outbound_webhooks.push(OutboundWebhookConfig {
            id: "wh-1".into(),
            name: "Hook 1".into(),
            enabled: true,
            url: "http://127.0.0.1:9000/hook".into(),
            timeout_seconds: 60,
            secret: "INERT_WH_SECRET_MARKER".into(),
            clear_secret: false,
            format: WebhookFormat::NativeJson,
            notify_unmatched: true,
            expand_folder_delete: false,
            headers: wh_headers,
            custom_body_template: String::new(),
            path_mappings: vec![],
            regex_mappings: vec![],
        });

        // 1. Redact config must strip all secrets while keeping non-secret fields intact
        let red = redact_config(cfg.clone());
        assert!(red.auth.password.is_empty());
        assert!(red.auth.api_token.is_empty());
        assert!(red.oauth_draft.client_id.is_empty());
        assert!(red.oauth_draft.client_secret.is_empty());
        assert!(red.server.gd_webhook_secret.is_empty());
        assert_eq!(red.google.proxy_url, "http://127.0.0.1:7890");
        assert!(red.emby_webhook.callback_secret.is_empty());
        assert!(red.telegram.bot_token.is_empty());
        assert!(red.wechat.appsecret.is_empty());
        assert!(red.wechat.bot_webhook_key.is_empty());
        assert_eq!(red.custom_notify.headers.get("Authorization").unwrap(), "");
        assert_eq!(red.custom_notify.headers.get("X-Api-Key").unwrap(), "");
        assert_eq!(
            red.custom_notify.headers.get("Content-Type").unwrap(),
            "application/json"
        );
        assert!(red.emby_servers[0].api_key.is_empty());
        assert!(red.rclone_targets[0].password.is_empty());
        assert!(red.alist_targets[0].token.is_empty());
        assert!(red.outbound_webhooks[0].secret.is_empty());
        assert_eq!(
            red.outbound_webhooks[0]
                .headers
                .get("X-Webhook-Token")
                .unwrap(),
            ""
        );
        assert_eq!(
            red.outbound_webhooks[0].headers.get("X-Source").unwrap(),
            "strmflow"
        );

        let serialized = serde_json::to_string(&red).unwrap();
        for marker in [
            "INERT_AUTH_PWD",
            "INERT_API_TOKEN",
            "INERT_OAUTH_CID",
            "INERT_OAUTH_CSEC",
            "INERT_GD_WEBHOOK_SECRET_MARKER",
            "INERT_PROXY_PASS",
            "INERT_EMBY_CB_SECRET_MARKER",
            "INERT_TG_BOT_TOKEN_MARKER",
            "INERT_WECHAT_APPSECRET_MARKER",
            "INERT_WECHAT_BOT_KEY_MARKER",
            "INERT_CUSTOM_AUTH_MARKER",
            "INERT_CUSTOM_APIKEY_MARKER",
            "INERT_EMBY_API_KEY_MARKER",
            "INERT_RCLONE_PASS_MARKER",
            "INERT_ALIST_TOKEN_MARKER",
            "INERT_WH_SECRET_MARKER",
            "INERT_WH_HDR_TOKEN_MARKER",
        ] {
            assert!(
                !serialized.contains(marker),
                "redacted config must not contain {}",
                marker
            );
        }

        // 2. Round-trip saving redacted config preserves every stored secret
        let merged = merge_preserved_config_secrets(red.clone(), &cfg);
        assert_eq!(
            merged.server.gd_webhook_secret,
            "INERT_GD_WEBHOOK_SECRET_MARKER"
        );
        assert_eq!(
            merged.google.proxy_url,
            "http://proxyuser:INERT_PROXY_PASS@127.0.0.1:7890"
        );
        assert_eq!(
            merged.emby_webhook.callback_secret,
            "INERT_EMBY_CB_SECRET_MARKER"
        );
        assert_eq!(merged.telegram.bot_token, "INERT_TG_BOT_TOKEN_MARKER");
        assert_eq!(merged.wechat.appsecret, "INERT_WECHAT_APPSECRET_MARKER");
        assert_eq!(merged.wechat.bot_webhook_key, "INERT_WECHAT_BOT_KEY_MARKER");
        assert_eq!(
            merged.custom_notify.headers.get("Authorization").unwrap(),
            "Bearer INERT_CUSTOM_AUTH_MARKER"
        );
        assert_eq!(
            merged.custom_notify.headers.get("X-Api-Key").unwrap(),
            "INERT_CUSTOM_APIKEY_MARKER"
        );
        assert_eq!(merged.emby_servers[0].api_key, "INERT_EMBY_API_KEY_MARKER");
        assert_eq!(
            merged.rclone_targets[0].password,
            "INERT_RCLONE_PASS_MARKER"
        );
        assert_eq!(merged.alist_targets[0].token, "INERT_ALIST_TOKEN_MARKER");
        assert_eq!(merged.outbound_webhooks[0].secret, "INERT_WH_SECRET_MARKER");
        assert_eq!(
            merged.outbound_webhooks[0]
                .headers
                .get("X-Webhook-Token")
                .unwrap(),
            "INERT_WH_HDR_TOKEN_MARKER"
        );

        // 3. Explicit clearing of proxy_url, optional secrets, and removing a sensitive header are respected
        let mut cleared = red;
        cleared.google.proxy_url.clear();
        cleared.custom_notify.headers.remove("X-Api-Key");
        cleared.emby_servers[0].api_key = "ROTATED_EMBY_KEY".into();
        cleared.rclone_targets[0].clear_password = true;
        cleared.outbound_webhooks[0].clear_secret = true;
        let merged_cleared = merge_preserved_config_secrets(cleared, &cfg);
        assert!(merged_cleared.google.proxy_url.is_empty());
        assert!(!merged_cleared
            .custom_notify
            .headers
            .contains_key("X-Api-Key"));
        assert_eq!(merged_cleared.emby_servers[0].api_key, "ROTATED_EMBY_KEY");
        assert!(merged_cleared.rclone_targets[0].password.is_empty());
        assert!(!merged_cleared.rclone_targets[0].clear_password);
        assert!(merged_cleared.outbound_webhooks[0].secret.is_empty());
        assert!(!merged_cleared.outbound_webhooks[0].clear_secret);
        // Unrelated secrets remain preserved
        assert_eq!(
            merged_cleared.telegram.bot_token,
            "INERT_TG_BOT_TOKEN_MARKER"
        );
        assert_eq!(
            merged_cleared.outbound_webhooks[0]
                .headers
                .get("X-Webhook-Token")
                .unwrap(),
            "INERT_WH_HDR_TOKEN_MARKER"
        );

        // 4. Proxy URL without credentials remains unchanged on redact
        assert_eq!(
            redact_proxy_url("http://127.0.0.1:7890"),
            "http://127.0.0.1:7890"
        );
        assert_eq!(
            redact_proxy_url("socks5h://proxy.internal:1080"),
            "socks5h://proxy.internal:1080"
        );
    }

    #[test]
    fn test_escape_html_encodes_special_characters() {
        assert_eq!(escape_html(""), "");
        assert_eq!(escape_html("plain text 123"), "plain text 123");
        assert_eq!(escape_html("&<>\"'"), "&amp;&lt;&gt;&quot;&#x27;");
        assert_eq!(
            escape_html(r#"<b data-marker="inert">probe</b>"#),
            "&lt;b data-marker=&quot;inert&quot;&gt;probe&lt;/b&gt;"
        );
        assert_eq!(
            escape_html("<script>alert('xss' & \"1\")</script>"),
            "&lt;script&gt;alert(&#x27;xss&#x27; &amp; &quot;1&quot;)&lt;/script&gt;"
        );
    }

    #[test]
    fn test_render_oauth_success_html_escapes_fields_and_uses_meta_refresh() {
        let html = render_oauth_success_html(
            false,
            r#"Alice <img src=x onerror="alert(1)">"#,
            "alice&bob@example.com'<>",
        );
        assert!(html.contains(r#"<meta http-equiv="refresh" content="2;url=/">"#));
        assert!(!html.contains("<script"));
        assert!(html.contains("Alice &lt;img src=x onerror=&quot;alert(1)&quot;&gt;"));
        assert!(html.contains("alice&amp;bob@example.com&#x27;&lt;&gt;"));
        assert!(!html.contains(r#"<img src=x onerror="alert(1)">"#));
    }

    #[test]
    fn test_oauth_callback_html_response_preserves_status_and_security_headers() {
        let resp = oauth_callback_html_response(
            StatusCode::BAD_REQUEST,
            "<html><body>bad request</body></html>",
        );
        assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
        assert_eq!(
            resp.headers()
                .get(header::CONTENT_SECURITY_POLICY)
                .and_then(|v| v.to_str().ok()),
            Some(OAUTH_CALLBACK_CSP)
        );
        assert_eq!(
            resp.headers()
                .get(header::X_CONTENT_TYPE_OPTIONS)
                .and_then(|v| v.to_str().ok()),
            Some("nosniff")
        );
    }

    #[tokio::test]
    async fn test_http_config_and_workflow_secret_redaction_and_rotation() {
        use axum::body::to_bytes;
        use tower::ServiceExt;

        let tmp = tempfile::tempdir().expect("tempdir");
        let mut init_cfg = AppConfig::default();
        init_cfg.auth.enabled = true;
        init_cfg.auth.api_token = "test-admin-token".into();
        let state = build_test_api_state(tmp.path(), &init_cfg);
        let app = build_router(state.clone());

        // Populate all secrets via PUT /api/config
        let mut updated_cfg = redact_config(init_cfg.clone());
        updated_cfg.server.gd_webhook_secret = "INERT_GD_WEBHOOK_SECRET_MARKER".into();
        updated_cfg.emby_webhook.callback_secret = "INERT_EMBY_CB_SECRET_MARKER".into();
        updated_cfg.telegram.bot_token = "INERT_TG_BOT_TOKEN_MARKER".into();
        updated_cfg.google.proxy_url = "http://u:INERT_PROXY_SECRET@127.0.0.1:7890".into();
        updated_cfg.emby_servers.push(EmbyServerConfig {
            id: "emby-http-1".into(),
            name: "Emby HTTP".into(),
            enabled: true,
            host: "http://127.0.0.1:8096".into(),
            public_host: String::new(),
            api_key: "INERT_EMBY_API_KEY_MARKER".into(),
            time_delay: 1,
            refresh_on_strm: true,
            refresh_on_metadata: true,
            refresh_on_wash: true,
            path_mappings: vec![],
        });

        let put_req = Request::builder()
            .method("PUT")
            .uri("/api/config")
            .header("content-type", "application/json")
            .header("authorization", "Bearer test-admin-token")
            .body(Body::from(serde_json::to_vec(&updated_cfg).unwrap()))
            .unwrap();
        let put_resp = app.clone().oneshot(put_req).await.unwrap();
        assert_eq!(put_resp.status(), StatusCode::OK);
        let put_body = String::from_utf8(
            to_bytes(put_resp.into_body(), usize::MAX)
                .await
                .unwrap()
                .to_vec(),
        )
        .unwrap();

        let get_req = Request::builder()
            .method("GET")
            .uri("/api/config")
            .header("authorization", "Bearer test-admin-token")
            .body(Body::empty())
            .unwrap();
        let get_resp = app.clone().oneshot(get_req).await.unwrap();
        assert_eq!(get_resp.status(), StatusCode::OK);
        let get_body = String::from_utf8(
            to_bytes(get_resp.into_body(), usize::MAX)
                .await
                .unwrap()
                .to_vec(),
        )
        .unwrap();

        for marker in [
            "INERT_GD_WEBHOOK_SECRET_MARKER",
            "INERT_EMBY_CB_SECRET_MARKER",
            "INERT_TG_BOT_TOKEN_MARKER",
            "INERT_PROXY_SECRET",
            "INERT_EMBY_API_KEY_MARKER",
        ] {
            assert!(
                !put_body.contains(marker),
                "PUT /api/config leaked {}",
                marker
            );
            assert!(
                !get_body.contains(marker),
                "GET /api/config leaked {}",
                marker
            );
        }

        // Save unmodified GET /api/config response back to PUT /api/config
        let roundtrip_req = Request::builder()
            .method("PUT")
            .uri("/api/config")
            .header("content-type", "application/json")
            .header("authorization", "Bearer test-admin-token")
            .body(Body::from(get_body))
            .unwrap();
        let roundtrip_resp = app.clone().oneshot(roundtrip_req).await.unwrap();
        assert_eq!(roundtrip_resp.status(), StatusCode::OK);

        // Verify SQLite still holds all original secrets intact
        let persisted = state.coord.db.load_config().unwrap();
        assert_eq!(
            persisted.server.gd_webhook_secret,
            "INERT_GD_WEBHOOK_SECRET_MARKER"
        );
        assert_eq!(
            persisted.emby_webhook.callback_secret,
            "INERT_EMBY_CB_SECRET_MARKER"
        );
        assert_eq!(persisted.telegram.bot_token, "INERT_TG_BOT_TOKEN_MARKER");
        assert_eq!(
            persisted.google.proxy_url,
            "http://u:INERT_PROXY_SECRET@127.0.0.1:7890"
        );
        assert_eq!(
            persisted.emby_servers[0].api_key,
            "INERT_EMBY_API_KEY_MARKER"
        );

        // Workflow creation returns token once; list & update redact it; rotate returns a new token
        let wf_payload = json!({
            "id": "wf-sec-test",
            "name": "Secret Workflow",
            "description": "",
            "enabled": true,
            "webhook_token": "INERT_WF_TOKEN_MARKER",
            "nodes": [{
                "id": "n1",
                "kind": "trigger_webhook",
                "label": "Webhook",
                "x": 0.0,
                "y": 0.0,
                "config": {},
                "on_error": "stop"
            }],
            "edges": []
        });
        let create_wf_req = Request::builder()
            .method("POST")
            .uri("/api/workflows")
            .header("content-type", "application/json")
            .header("authorization", "Bearer test-admin-token")
            .body(Body::from(serde_json::to_vec(&wf_payload).unwrap()))
            .unwrap();
        let create_wf_resp = app.clone().oneshot(create_wf_req).await.unwrap();
        assert_eq!(create_wf_resp.status(), StatusCode::OK);
        let created_wf: WorkflowDefinition = serde_json::from_slice(
            &to_bytes(create_wf_resp.into_body(), usize::MAX)
                .await
                .unwrap(),
        )
        .unwrap();
        assert_eq!(created_wf.webhook_token, "INERT_WF_TOKEN_MARKER");

        // GET /api/workflows must redact webhook_token
        let list_wf_req = Request::builder()
            .method("GET")
            .uri("/api/workflows")
            .header("authorization", "Bearer test-admin-token")
            .body(Body::empty())
            .unwrap();
        let list_wf_resp = app.clone().oneshot(list_wf_req).await.unwrap();
        assert_eq!(list_wf_resp.status(), StatusCode::OK);
        let list_wf_body = String::from_utf8(
            to_bytes(list_wf_resp.into_body(), usize::MAX)
                .await
                .unwrap()
                .to_vec(),
        )
        .unwrap();
        assert!(!list_wf_body.contains("INERT_WF_TOKEN_MARKER"));
        let listed: Vec<WorkflowDefinition> = serde_json::from_str(&list_wf_body).unwrap();
        assert_eq!(listed.len(), 1);
        assert!(listed[0].webhook_token.is_empty());

        // PUT /api/workflows/:id with blank webhook_token preserves existing token in DB and redacts response
        let mut wf_edit = listed[0].clone();
        wf_edit.name = "Updated Workflow".into();
        let upd_wf_req = Request::builder()
            .method("PUT")
            .uri("/api/workflows/wf-sec-test")
            .header("content-type", "application/json")
            .header("authorization", "Bearer test-admin-token")
            .body(Body::from(serde_json::to_vec(&wf_edit).unwrap()))
            .unwrap();
        let upd_wf_resp = app.clone().oneshot(upd_wf_req).await.unwrap();
        assert_eq!(upd_wf_resp.status(), StatusCode::OK);
        let upd_wf: WorkflowDefinition =
            serde_json::from_slice(&to_bytes(upd_wf_resp.into_body(), usize::MAX).await.unwrap())
                .unwrap();
        assert!(upd_wf.webhook_token.is_empty());
        assert_eq!(
            state
                .coord
                .db
                .get_workflow("wf-sec-test")
                .await
                .unwrap()
                .unwrap()
                .webhook_token,
            "INERT_WF_TOKEN_MARKER"
        );

        // POST /api/workflows/:id/rotate-token returns new non-empty token and persists it
        let rot_req = Request::builder()
            .method("POST")
            .uri("/api/workflows/wf-sec-test/rotate-token")
            .header("authorization", "Bearer test-admin-token")
            .body(Body::empty())
            .unwrap();
        let rot_resp = app.clone().oneshot(rot_req).await.unwrap();
        assert_eq!(rot_resp.status(), StatusCode::OK);
        let rotated: WorkflowDefinition =
            serde_json::from_slice(&to_bytes(rot_resp.into_body(), usize::MAX).await.unwrap())
                .unwrap();
        assert!(!rotated.webhook_token.is_empty());
        assert_ne!(rotated.webhook_token, "INERT_WF_TOKEN_MARKER");
        assert_eq!(
            state
                .coord
                .db
                .get_workflow("wf-sec-test")
                .await
                .unwrap()
                .unwrap()
                .webhook_token,
            rotated.webhook_token
        );
    }

    #[test]
    fn test_redact_workflow_node_headers_and_non_object_edge_cases() {
        let now = Utc::now();
        let wf = WorkflowDefinition {
            id: "wf-unit-redact".into(),
            name: "Unit Redact".into(),
            description: String::new(),
            enabled: true,
            webhook_token: "INERT_UNIT_WEBHOOK_TOKEN".into(),
            nodes: vec![
                WorkflowNode {
                    id: "n-http".into(),
                    kind: "http_request".into(),
                    label: "HTTP".into(),
                    x: 0.0,
                    y: 0.0,
                    config: json!({
                        "url": "https://api.example.com/hook",
                        "method": "POST",
                        "headers": {
                            "Authorization": "Bearer inert-secret-marker",
                            "X-Api-Key": "inert-apikey-marker",
                            "Content-Type": "application/json",
                            "X-Custom-Token": 12345
                        }
                    }),
                    on_error: WorkflowErrorPolicy::Stop,
                },
                WorkflowNode {
                    id: "n-non-obj-headers".into(),
                    kind: "http_request".into(),
                    label: "Malformed Headers".into(),
                    x: 100.0,
                    y: 0.0,
                    config: json!({
                        "url": "https://api.example.com/other",
                        "headers": "not-an-object"
                    }),
                    on_error: WorkflowErrorPolicy::Stop,
                },
                WorkflowNode {
                    id: "n-non-obj-config".into(),
                    kind: "trigger_manual".into(),
                    label: "Manual".into(),
                    x: 200.0,
                    y: 0.0,
                    config: serde_json::Value::Null,
                    on_error: WorkflowErrorPolicy::Stop,
                },
            ],
            edges: vec![],
            created_at: now,
            updated_at: now,
            last_run_at: None,
            last_status: String::new(),
        };

        let redacted = redact_workflow(wf);
        assert!(redacted.webhook_token.is_empty());
        let hdrs = redacted.nodes[0].config["headers"].as_object().unwrap();
        assert_eq!(hdrs.get("Authorization").and_then(|v| v.as_str()), Some(""));
        assert_eq!(hdrs.get("X-Api-Key").and_then(|v| v.as_str()), Some(""));
        assert_eq!(
            hdrs.get("X-Custom-Token").and_then(|v| v.as_str()),
            Some("")
        );
        assert_eq!(
            hdrs.get("Content-Type").and_then(|v| v.as_str()),
            Some("application/json")
        );
        assert_eq!(
            redacted.nodes[1].config["headers"].as_str(),
            Some("not-an-object")
        );
        assert!(redacted.nodes[2].config.is_null());
    }

    #[test]
    fn test_merge_preserved_workflow_node_headers_origin_boundaries() {
        let now = Utc::now();
        let make_wf = |url: &str, headers: serde_json::Value| WorkflowDefinition {
            id: "wf-origin-test".into(),
            name: "Origin Test".into(),
            description: String::new(),
            enabled: true,
            webhook_token: String::new(),
            nodes: vec![WorkflowNode {
                id: "n-http".into(),
                kind: "http_request".into(),
                label: "HTTP".into(),
                x: 0.0,
                y: 0.0,
                config: json!({ "url": url, "headers": headers }),
                on_error: WorkflowErrorPolicy::Stop,
            }],
            edges: vec![],
            created_at: now,
            updated_at: now,
            last_run_at: None,
            last_status: String::new(),
        };

        let existing = make_wf(
            "https://api.example.com/v1/hook",
            json!({
                "Authorization": "Bearer inert-secret",
                "X-Api-Key": "inert-key",
                "Content-Type": "application/json"
            }),
        );

        // Scheme change (https -> http) must NOT preserve
        let mut scheme_changed = make_wf(
            "http://api.example.com/v1/hook",
            json!({ "Authorization": "", "X-Api-Key": "" }),
        );
        merge_preserved_workflow_node_headers(&mut scheme_changed, &existing);
        assert_eq!(
            scheme_changed.nodes[0].config["headers"]["Authorization"],
            ""
        );
        assert_eq!(scheme_changed.nodes[0].config["headers"]["X-Api-Key"], "");

        // Port change (:443 -> :8443) must NOT preserve
        let mut port_changed = make_wf(
            "https://api.example.com:8443/v1/hook",
            json!({ "Authorization": "", "X-Api-Key": "" }),
        );
        merge_preserved_workflow_node_headers(&mut port_changed, &existing);
        assert_eq!(port_changed.nodes[0].config["headers"]["Authorization"], "");
        assert_eq!(port_changed.nodes[0].config["headers"]["X-Api-Key"], "");

        // Same origin with explicit overwrite keeps the new value and ignores non-string values
        let mut overwritten = make_wf(
            "https://api.example.com:443/v2/hook",
            json!({
                "Authorization": "Bearer new-secret",
                "x-api-key": "",
                "X-Secret-Num": 42
            }),
        );
        merge_preserved_workflow_node_headers(&mut overwritten, &existing);
        assert_eq!(
            overwritten.nodes[0].config["headers"]["Authorization"],
            "Bearer new-secret"
        );
        assert_eq!(
            overwritten.nodes[0].config["headers"]["x-api-key"],
            "inert-key"
        );
        assert_eq!(overwritten.nodes[0].config["headers"]["X-Secret-Num"], 42);
    }

    #[tokio::test]
    async fn test_workflow_http_headers_redaction_and_same_origin_preservation() {
        use axum::body::to_bytes;
        use tower::ServiceExt;

        let tmp = tempfile::tempdir().expect("tempdir");
        let mut init_cfg = AppConfig::default();
        init_cfg.auth.enabled = true;
        init_cfg.auth.api_token = "test-admin-token".into();
        let state = build_test_api_state(tmp.path(), &init_cfg);
        let app = build_router(state.clone());

        let auth_marker = "Bearer inert-secret-marker";
        let apikey_marker = "inert-apikey-marker";
        let webhook_token_marker = "INERT_WF_HTTP_TOKEN_MARKER";

        let wf_payload = json!({
            "id": "wf-hdr-sec",
            "name": "HTTP Header Redaction Workflow",
            "description": "",
            "enabled": true,
            "webhook_token": webhook_token_marker,
            "nodes": [
                {
                    "id": "n-trigger",
                    "kind": "trigger_webhook",
                    "label": "Webhook",
                    "x": 0.0,
                    "y": 0.0,
                    "config": {},
                    "on_error": "stop"
                },
                {
                    "id": "n-http",
                    "kind": "http_request",
                    "label": "Call API",
                    "x": 200.0,
                    "y": 0.0,
                    "config": {
                        "url": "https://api.example.com/v1/notify",
                        "method": "POST",
                        "headers": {
                            "Authorization": auth_marker,
                            "X-Api-Key": apikey_marker,
                            "Content-Type": "application/json"
                        }
                    },
                    "on_error": "stop"
                }
            ],
            "edges": [{
                "id": "e1",
                "source": "n-trigger",
                "source_port": "out",
                "target": "n-http"
            }]
        });

        // 1. POST /api/workflows returns one-time webhook_token but redacts sensitive HTTP headers
        let create_req = Request::builder()
            .method("POST")
            .uri("/api/workflows")
            .header("content-type", "application/json")
            .header("authorization", "Bearer test-admin-token")
            .body(Body::from(serde_json::to_vec(&wf_payload).unwrap()))
            .unwrap();
        let create_resp = app.clone().oneshot(create_req).await.unwrap();
        assert_eq!(create_resp.status(), StatusCode::OK);
        let create_body = String::from_utf8(
            to_bytes(create_resp.into_body(), usize::MAX)
                .await
                .unwrap()
                .to_vec(),
        )
        .unwrap();
        assert!(!create_body.contains(auth_marker));
        assert!(!create_body.contains(apikey_marker));
        let created: WorkflowDefinition = serde_json::from_str(&create_body).unwrap();
        assert_eq!(created.webhook_token, webhook_token_marker);
        assert_eq!(created.nodes[1].config["headers"]["Authorization"], "");
        assert_eq!(created.nodes[1].config["headers"]["X-Api-Key"], "");
        assert_eq!(
            created.nodes[1].config["headers"]["Content-Type"],
            "application/json"
        );

        // Verify persisted workflow in DB still stores full secrets
        let stored_after_create = state
            .coord
            .db
            .get_workflow("wf-hdr-sec")
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            stored_after_create.nodes[1].config["headers"]["Authorization"],
            auth_marker
        );
        assert_eq!(
            stored_after_create.nodes[1].config["headers"]["X-Api-Key"],
            apikey_marker
        );

        // 2. GET /api/workflows redacts webhook_token and sensitive HTTP headers while keeping Content-Type
        let list_req = Request::builder()
            .method("GET")
            .uri("/api/workflows")
            .header("authorization", "Bearer test-admin-token")
            .body(Body::empty())
            .unwrap();
        let list_resp = app.clone().oneshot(list_req).await.unwrap();
        assert_eq!(list_resp.status(), StatusCode::OK);
        let list_body = String::from_utf8(
            to_bytes(list_resp.into_body(), usize::MAX)
                .await
                .unwrap()
                .to_vec(),
        )
        .unwrap();
        assert!(!list_body.contains(auth_marker));
        assert!(!list_body.contains(apikey_marker));
        assert!(!list_body.contains(webhook_token_marker));
        let listed: Vec<WorkflowDefinition> = serde_json::from_str(&list_body).unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].nodes[1].config["headers"]["Authorization"], "");
        assert_eq!(listed[0].nodes[1].config["headers"]["X-Api-Key"], "");
        assert_eq!(
            listed[0].nodes[1].config["headers"]["Content-Type"],
            "application/json"
        );

        // 3. PUT /api/workflows/:id on the SAME normalized origin (explicit :443, different path,
        //    mixed-case header keys) preserves blank sensitive headers in DB and redacts response
        let mut same_origin_edit = listed[0].clone();
        same_origin_edit.nodes[1].config = json!({
            "url": "HTTPS://API.EXAMPLE.COM:443/v2/notify?ok=1",
            "method": "POST",
            "headers": {
                "authorization": "",
                "x-api-key": "   ",
                "Content-Type": "application/json"
            }
        });
        let same_upd_req = Request::builder()
            .method("PUT")
            .uri("/api/workflows/wf-hdr-sec")
            .header("content-type", "application/json")
            .header("authorization", "Bearer test-admin-token")
            .body(Body::from(serde_json::to_vec(&same_origin_edit).unwrap()))
            .unwrap();
        let same_upd_resp = app.clone().oneshot(same_upd_req).await.unwrap();
        assert_eq!(same_upd_resp.status(), StatusCode::OK);
        let same_upd_body = String::from_utf8(
            to_bytes(same_upd_resp.into_body(), usize::MAX)
                .await
                .unwrap()
                .to_vec(),
        )
        .unwrap();
        assert!(!same_upd_body.contains(auth_marker));
        assert!(!same_upd_body.contains(apikey_marker));
        let same_upd_wf: WorkflowDefinition = serde_json::from_str(&same_upd_body).unwrap();
        assert!(same_upd_wf.webhook_token.is_empty());
        assert_eq!(same_upd_wf.nodes[1].config["headers"]["authorization"], "");
        assert_eq!(same_upd_wf.nodes[1].config["headers"]["x-api-key"], "");
        assert_eq!(
            same_upd_wf.nodes[1].config["headers"]["Content-Type"],
            "application/json"
        );

        let stored_same_origin = state
            .coord
            .db
            .get_workflow("wf-hdr-sec")
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            stored_same_origin.nodes[1].config["headers"]["authorization"],
            auth_marker
        );
        assert_eq!(
            stored_same_origin.nodes[1].config["headers"]["x-api-key"],
            apikey_marker
        );

        // 4. POST /api/workflows/:id/rotate-token returns new webhook_token while redacting sensitive headers
        let rot_req = Request::builder()
            .method("POST")
            .uri("/api/workflows/wf-hdr-sec/rotate-token")
            .header("authorization", "Bearer test-admin-token")
            .body(Body::empty())
            .unwrap();
        let rot_resp = app.clone().oneshot(rot_req).await.unwrap();
        assert_eq!(rot_resp.status(), StatusCode::OK);
        let rot_body = String::from_utf8(
            to_bytes(rot_resp.into_body(), usize::MAX)
                .await
                .unwrap()
                .to_vec(),
        )
        .unwrap();
        assert!(!rot_body.contains(auth_marker));
        assert!(!rot_body.contains(apikey_marker));
        let rotated: WorkflowDefinition = serde_json::from_str(&rot_body).unwrap();
        assert!(!rotated.webhook_token.is_empty());
        assert_ne!(rotated.webhook_token, webhook_token_marker);
        assert_eq!(rotated.nodes[1].config["headers"]["authorization"], "");
        assert_eq!(rotated.nodes[1].config["headers"]["x-api-key"], "");
        assert_eq!(
            rotated.nodes[1].config["headers"]["Content-Type"],
            "application/json"
        );

        // 5. PUT /api/workflows/:id with a CHANGED origin (different host) must NOT preserve stored secrets
        let mut cross_origin_edit = rotated.clone();
        cross_origin_edit.webhook_token.clear();
        cross_origin_edit.nodes[1].config = json!({
            "url": "https://attacker.example.net/v2/notify",
            "method": "POST",
            "headers": {
                "Authorization": "",
                "X-Api-Key": "",
                "Content-Type": "application/json"
            }
        });
        let cross_upd_req = Request::builder()
            .method("PUT")
            .uri("/api/workflows/wf-hdr-sec")
            .header("content-type", "application/json")
            .header("authorization", "Bearer test-admin-token")
            .body(Body::from(serde_json::to_vec(&cross_origin_edit).unwrap()))
            .unwrap();
        let cross_upd_resp = app.clone().oneshot(cross_upd_req).await.unwrap();
        assert_eq!(cross_upd_resp.status(), StatusCode::OK);

        let stored_cross_origin = state
            .coord
            .db
            .get_workflow("wf-hdr-sec")
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            stored_cross_origin.nodes[1].config["headers"]["Authorization"],
            ""
        );
        assert_eq!(
            stored_cross_origin.nodes[1].config["headers"]["X-Api-Key"],
            ""
        );
        assert_eq!(
            stored_cross_origin.nodes[1].config["headers"]["Content-Type"],
            "application/json"
        );
    }

    #[tokio::test]
    async fn test_oauth_callback_escapes_error_and_sets_security_headers() {
        use tower::ServiceExt;

        let tmp = tempfile::tempdir().expect("tempdir");
        let state = build_test_api_state(tmp.path(), &AppConfig::default());
        let app = build_router(state.clone());

        // 1. Reflected error query parameter must be HTML-escaped with CSP and nosniff headers
        let resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/api/oauth/callback?error=%3Cb%20data-marker%3D%22inert%22%3Eprobe%3C%2Fb%3E")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        assert_eq!(
            resp.headers()
                .get(header::CONTENT_SECURITY_POLICY)
                .and_then(|v| v.to_str().ok()),
            Some(OAUTH_CALLBACK_CSP)
        );
        assert_eq!(
            resp.headers()
                .get(header::X_CONTENT_TYPE_OPTIONS)
                .and_then(|v| v.to_str().ok()),
            Some("nosniff")
        );
        let body = String::from_utf8(
            axum::body::to_bytes(resp.into_body(), usize::MAX)
                .await
                .unwrap()
                .to_vec(),
        )
        .unwrap();
        assert!(
            body.contains("&lt;b data-marker=&quot;inert&quot;&gt;probe&lt;/b&gt;"),
            "expected escaped markup in response body, got: {}",
            body
        );
        assert!(
            !body.contains(r#"<b data-marker="inert">probe</b>"#),
            "raw HTML markup must not appear in response body"
        );

        // 2. Missing code branch must return 400 BAD_REQUEST with CSP and nosniff headers
        let missing_code_resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/api/oauth/callback")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(missing_code_resp.status(), StatusCode::BAD_REQUEST);
        assert_eq!(
            missing_code_resp
                .headers()
                .get(header::CONTENT_SECURITY_POLICY)
                .and_then(|v| v.to_str().ok()),
            Some(OAUTH_CALLBACK_CSP)
        );
        assert_eq!(
            missing_code_resp
                .headers()
                .get(header::X_CONTENT_TYPE_OPTIONS)
                .and_then(|v| v.to_str().ok()),
            Some("nosniff")
        );

        // 3. Missing state branch must return 400 BAD_REQUEST with CSP and nosniff headers
        let missing_state_resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/api/oauth/callback?code=test-code")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(missing_state_resp.status(), StatusCode::BAD_REQUEST);
        assert_eq!(
            missing_state_resp
                .headers()
                .get(header::CONTENT_SECURITY_POLICY)
                .and_then(|v| v.to_str().ok()),
            Some(OAUTH_CALLBACK_CSP)
        );
        assert_eq!(
            missing_state_resp
                .headers()
                .get(header::X_CONTENT_TYPE_OPTIONS)
                .and_then(|v| v.to_str().ok()),
            Some("nosniff")
        );

        // 4. Unknown/invalid state branch must return 400 BAD_REQUEST with CSP and nosniff headers
        let invalid_state_resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/api/oauth/callback?code=test-code&state=nonexistent-state")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(invalid_state_resp.status(), StatusCode::BAD_REQUEST);
        assert_eq!(
            invalid_state_resp
                .headers()
                .get(header::CONTENT_SECURITY_POLICY)
                .and_then(|v| v.to_str().ok()),
            Some(OAUTH_CALLBACK_CSP)
        );
        assert_eq!(
            invalid_state_resp
                .headers()
                .get(header::X_CONTENT_TYPE_OPTIONS)
                .and_then(|v| v.to_str().ok()),
            Some("nosniff")
        );

        // 5. Token exchange error branch (valid state with missing OAuth draft credentials) must carry security headers
        state.oauth_states.lock().insert(
            "valid-missing-creds-state".to_string(),
            PendingOAuthState {
                draft: OAuthAppDraft::default(),
                created_at: Utc::now(),
            },
        );
        let exchange_err_resp = app
            .oneshot(
                Request::builder()
                    .uri("/api/oauth/callback?code=test-code&state=valid-missing-creds-state")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(exchange_err_resp.status(), StatusCode::OK);
        assert_eq!(
            exchange_err_resp
                .headers()
                .get(header::CONTENT_SECURITY_POLICY)
                .and_then(|v| v.to_str().ok()),
            Some(OAUTH_CALLBACK_CSP)
        );
        assert_eq!(
            exchange_err_resp
                .headers()
                .get(header::X_CONTENT_TYPE_OPTIONS)
                .and_then(|v| v.to_str().ok()),
            Some("nosniff")
        );
    }

    #[tokio::test]
    async fn test_api_outbound_test_endpoints_block_ssrf_and_sanitize_errors() {
        use axum::body::to_bytes;
        use std::sync::atomic::{AtomicUsize, Ordering};
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let hits = Arc::new(AtomicUsize::new(0));
        let hits_clone = hits.clone();

        let server = tokio::spawn(async move {
            loop {
                if let Ok((mut sock, _)) = listener.accept().await {
                    hits_clone.fetch_add(1, Ordering::SeqCst);
                    let mut buf = [0u8; 2048];
                    let _ = sock.read(&mut buf).await;
                    let body = "API_UPSTREAM_LEAK_SECRET_5555";
                    let resp = format!(
                        "HTTP/1.1 500 Internal Server Error\r\nContent-Length: {}\r\n\r\n{}",
                        body.len(),
                        body
                    );
                    let _ = sock.write_all(resp.as_bytes()).await;
                }
            }
        });

        let tmp = tempfile::tempdir().expect("tempdir");
        let mut cfg = AppConfig::default();
        cfg.auth.enabled = true;
        let api_token = cfg.auth.api_token.clone();
        let state = build_test_api_state(tmp.path(), &cfg);

        async fn post_json(
            state: ApiState,
            token: &str,
            uri: &str,
            payload: serde_json::Value,
        ) -> (StatusCode, String) {
            let mut app = build_router(state);
            let req = Request::builder()
                .method("POST")
                .uri(uri)
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::AUTHORIZATION, format!("Bearer {}", token))
                .body(Body::from(payload.to_string()))
                .unwrap();
            let resp = tower::Service::call(&mut app, req).await.unwrap();
            let status = resp.status();
            let bytes = to_bytes(resp.into_body(), 1024 * 64).await.unwrap();
            (status, String::from_utf8_lossy(&bytes).to_string())
        }

        let loopback_url = format!("http://127.0.0.1:{}", addr.port());
        let metadata_url = "http://169.254.169.254";
        let gcp_metadata_url = "http://metadata.google.internal";

        // 1. Default self-hosted mode unconditionally rejects cloud metadata before connecting
        for host in [metadata_url, gcp_metadata_url] {
            let (st, _) = post_json(
                state.clone(),
                &api_token,
                "/api/test/rclone",
                json!({
                    "id": "rc1",
                    "name": "rc1",
                    "enabled": true,
                    "host": host,
                    "endpoint": "/vfs/refresh",
                    "username": "",
                    "password": "",
                    "timeout_seconds": 5,
                    "wait_sync": false,
                    "regex_mappings": [],
                    "mappings": []
                }),
            )
            .await;
            assert_eq!(st, StatusCode::BAD_REQUEST);
        }

        // 2. Default self-hosted mode allows loopback Rclone and sanitizes upstream 500 error body
        let (st, body) = post_json(
            state.clone(),
            &api_token,
            "/api/test/rclone",
            json!({
                "id": "rc1",
                "name": "rc1",
                "enabled": true,
                "host": loopback_url,
                "endpoint": "/vfs/refresh",
                "username": "",
                "password": "",
                "timeout_seconds": 5,
                "wait_sync": false,
                "regex_mappings": [],
                "mappings": []
            }),
        )
        .await;
        assert_eq!(st, StatusCode::BAD_REQUEST);
        assert_eq!(hits.load(Ordering::SeqCst), 1);
        assert!(body.contains("500"));
        assert!(!body.contains("API_UPSTREAM_LEAK_SECRET_5555"));

        // 3. Enabling opt-in strict mode via PUT /api/config blocks loopback with zero new hits
        let mut strict_cfg = cfg.clone();
        strict_cfg.server.block_private_outbound = true;
        let mut app = build_router(state.clone());
        let put_strict = Request::builder()
            .method("PUT")
            .uri("/api/config")
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::AUTHORIZATION, format!("Bearer {}", api_token))
            .body(Body::from(serde_json::to_string(&strict_cfg).unwrap()))
            .unwrap();
        let put_strict_resp = tower::Service::call(&mut app, put_strict).await.unwrap();
        assert_eq!(put_strict_resp.status(), StatusCode::OK);

        let (st, _) = post_json(
            state.clone(),
            &api_token,
            "/api/test/outbound-webhook",
            json!({
                "hook": {
                    "id": "h1",
                    "name": "h1",
                    "enabled": true,
                    "url": format!("{}/hook", loopback_url),
                    "format": "native_json",
                    "custom_body_template": "",
                    "secret": "",
                    "headers": {},
                    "path_mappings": [],
                    "regex_mappings": [],
                    "notify_unmatched": true,
                    "timeout_seconds": 5
                },
                "test_path": "/Movies/test.strm",
                "action": "create"
            }),
        )
        .await;
        assert_eq!(st, StatusCode::BAD_REQUEST);

        let mut notify_cfg = AppConfig::default();
        notify_cfg.custom_notify.url = format!("{}/notify", loopback_url);
        notify_cfg.custom_notify.method = "POST".into();
        let (st, _) = post_json(
            state.clone(),
            &api_token,
            "/api/test/notify",
            json!({
                "channel": "custom",
                "config": notify_cfg
            }),
        )
        .await;
        assert_eq!(st, StatusCode::BAD_REQUEST);
        assert_eq!(
            hits.load(Ordering::SeqCst),
            1,
            "local listener must receive zero new connections when strict mode blocks loopback"
        );

        // 4. Adding 127.0.0.1 to outbound_allowlist in strict mode re-enables loopback
        let mut allowed_cfg = strict_cfg;
        allowed_cfg.server.outbound_allowlist = vec!["127.0.0.1".to_string()];
        let mut app = build_router(state.clone());
        let put_req = Request::builder()
            .method("PUT")
            .uri("/api/config")
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::AUTHORIZATION, format!("Bearer {}", api_token))
            .body(Body::from(serde_json::to_string(&allowed_cfg).unwrap()))
            .unwrap();
        let put_resp = tower::Service::call(&mut app, put_req).await.unwrap();
        assert_eq!(put_resp.status(), StatusCode::OK);

        let (st, body) = post_json(
            state.clone(),
            &api_token,
            "/api/test/rclone",
            json!({
                "id": "rc1",
                "name": "rc1",
                "enabled": true,
                "host": loopback_url,
                "endpoint": "/vfs/refresh",
                "username": "",
                "password": "",
                "timeout_seconds": 5,
                "wait_sync": false,
                "regex_mappings": [],
                "mappings": []
            }),
        )
        .await;
        assert_eq!(st, StatusCode::BAD_REQUEST);
        assert!(hits.load(Ordering::SeqCst) >= 2);
        assert!(body.contains("500"));
        assert!(!body.contains("API_UPSTREAM_LEAK_SECRET_5555"));

        server.abort();
    }

    #[tokio::test]
    async fn test_proxy_emby_poster_endpoint_hardening() {
        use tower::ServiceExt;

        async fn stub_poster(AxumPath(item_id): AxumPath<String>) -> Response {
            match item_id.as_str() {
                "jpeg" => (
                    [(header::CONTENT_TYPE, "IMAGE/JPEG; charset=binary")],
                    b"fake-jpeg".to_vec(),
                )
                    .into_response(),
                "png" => {
                    ([(header::CONTENT_TYPE, "image/png")], b"fake-png".to_vec()).into_response()
                }
                "webp" => (
                    [(header::CONTENT_TYPE, "image/webp")],
                    b"fake-webp".to_vec(),
                )
                    .into_response(),
                "gif" => {
                    ([(header::CONTENT_TYPE, "image/gif")], b"fake-gif".to_vec()).into_response()
                }
                "avif" => (
                    [(header::CONTENT_TYPE, "image/avif")],
                    b"fake-avif".to_vec(),
                )
                    .into_response(),
                "canary123" => (
                    [(header::CONTENT_TYPE, "text/html; charset=utf-8")],
                    r#"<div data-marker="inert">canary</div>"#,
                )
                    .into_response(),
                "svg123" => (
                    [(header::CONTENT_TYPE, "image/svg+xml")],
                    "<svg xmlns=\"http://www.w3.org/2000/svg\"><script>alert(1)</script></svg>",
                )
                    .into_response(),
                "noct" => Response::builder()
                    .status(StatusCode::OK)
                    .body(Body::from(b"no-content-type".to_vec()))
                    .unwrap(),
                "oversized" => (
                    [(header::CONTENT_TYPE, "image/jpeg")],
                    vec![0x55u8; IntegrationDispatcher::MAX_EMBY_POSTER_BYTES + 1],
                )
                    .into_response(),
                "oversized_chunked" => {
                    let chunk_size = 64 * 1024;
                    let total_chunks =
                        (IntegrationDispatcher::MAX_EMBY_POSTER_BYTES / chunk_size) + 2;
                    let chunks = (0..total_chunks)
                        .map(move |_| Ok::<_, Infallible>(vec![0x66u8; chunk_size]));
                    Response::builder()
                        .status(StatusCode::OK)
                        .header(header::CONTENT_TYPE, "image/png")
                        .body(Body::from_stream(futures::stream::iter(chunks)))
                        .unwrap()
                }
                _ => StatusCode::NOT_FOUND.into_response(),
            }
        }

        let stub_app = Router::new().route("/emby/Items/:item_id/Images/Primary", get(stub_poster));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let _ = axum::serve(listener, stub_app).await;
        });

        let tmp = tempfile::tempdir().expect("tempdir");
        let mut cfg = AppConfig::default();
        cfg.auth.enabled = true;
        cfg.auth.api_token = "poster-test-token".into();
        cfg.emby_servers = vec![EmbyServerConfig {
            id: "emby-test".into(),
            name: "Stub Emby".into(),
            enabled: true,
            host: format!("http://{}", addr),
            public_host: String::new(),
            api_key: "stub-key".into(),
            time_delay: 1,
            refresh_on_strm: true,
            refresh_on_metadata: true,
            refresh_on_wash: true,
            path_mappings: vec![],
        }];
        let state = build_test_api_state(tmp.path(), &cfg);
        let app = build_router(state);

        // Allowed raster image types succeed with canonical Content-Type and hardening headers
        for (item_id, expected_ct, expected_body) in [
            ("jpeg", "image/jpeg", b"fake-jpeg".as_slice()),
            ("png", "image/png", b"fake-png".as_slice()),
            ("webp", "image/webp", b"fake-webp".as_slice()),
            ("gif", "image/gif", b"fake-gif".as_slice()),
            ("avif", "image/avif", b"fake-avif".as_slice()),
        ] {
            let resp = app
                .clone()
                .oneshot(
                    Request::builder()
                        .uri(format!("/api/emby/poster/emby-test/{}", item_id))
                        .header(header::AUTHORIZATION, "Bearer poster-test-token")
                        .body(Body::empty())
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(
                resp.status(),
                StatusCode::OK,
                "item {} should succeed",
                item_id
            );
            assert_eq!(
                resp.headers()
                    .get(header::CONTENT_TYPE)
                    .and_then(|v| v.to_str().ok()),
                Some(expected_ct)
            );
            assert_eq!(
                resp.headers()
                    .get(header::X_CONTENT_TYPE_OPTIONS)
                    .and_then(|v| v.to_str().ok()),
                Some("nosniff")
            );
            assert_eq!(
                resp.headers()
                    .get(header::CACHE_CONTROL)
                    .and_then(|v| v.to_str().ok()),
                Some("private, max-age=3600, stale-while-revalidate=600")
            );
            let body = axum::body::to_bytes(resp.into_body(), usize::MAX)
                .await
                .unwrap();
            assert_eq!(body.as_ref(), expected_body);
        }

        // Rejected active MIME types, missing Content-Type, and oversized bodies must not return 200
        for rejected_id in [
            "canary123",
            "svg123",
            "noct",
            "oversized",
            "oversized_chunked",
        ] {
            let resp = app
                .clone()
                .oneshot(
                    Request::builder()
                        .uri(format!("/api/emby/poster/emby-test/{}", rejected_id))
                        .header(header::AUTHORIZATION, "Bearer poster-test-token")
                        .body(Body::empty())
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_ne!(
                resp.status(),
                StatusCode::OK,
                "rejected item {} must not return 200",
                rejected_id
            );
            let ctype = resp
                .headers()
                .get(header::CONTENT_TYPE)
                .and_then(|v| v.to_str().ok())
                .unwrap_or("");
            assert!(
                !ctype.contains("text/html") && !ctype.contains("image/svg+xml"),
                "rejected item {} leaked unsafe Content-Type: {}",
                rejected_id,
                ctype
            );
            let body = axum::body::to_bytes(resp.into_body(), usize::MAX)
                .await
                .unwrap();
            let body_str = String::from_utf8_lossy(&body);
            assert!(
                !body_str.contains("canary") && !body_str.contains("<svg"),
                "rejected item {} leaked upstream payload",
                rejected_id
            );
        }
    }

    fn create_sample_bench_sqlite(
        path: &Path,
        drives: &[(&str, &str, &str)],
        nodes: &[(&str, &str, &str, &str, i64, i64)],
    ) {
        let conn = rusqlite::Connection::open(path).expect("create sample sqlite");
        conn.execute_batch(
            "PRAGMA journal_mode = DELETE;
             CREATE TABLE gd_drives (
                 drive_id TEXT PRIMARY KEY,
                 drive_name TEXT NOT NULL,
                 start_page_token TEXT NOT NULL
             );
             CREATE TABLE gd_nodes (
                 id TEXT NOT NULL,
                 drive_id TEXT NOT NULL,
                 parent_id TEXT NOT NULL,
                 name TEXT NOT NULL,
                 is_dir INTEGER NOT NULL,
                 size INTEGER NOT NULL
             );",
        )
        .expect("init sample sqlite schema");
        for (drive_id, drive_name, tok) in drives {
            conn.execute(
                "INSERT INTO gd_drives (drive_id, drive_name, start_page_token) VALUES (?1, ?2, ?3)",
                rusqlite::params![drive_id, drive_name, tok],
            )
            .expect("insert drive");
        }
        for (id, drive_id, parent_id, name, is_dir, size) in nodes {
            conn.execute(
                "INSERT INTO gd_nodes (id, drive_id, parent_id, name, is_dir, size) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                rusqlite::params![id, drive_id, parent_id, name, is_dir, size],
            )
            .expect("insert node");
        }
    }

    async fn send_import_bench_db_request(
        state: ApiState,
        api_token: &str,
        sqlite_path: &str,
        account_id: &str,
    ) -> StatusCode {
        let mut app = build_router(state);
        let payload = json!({
            "sqlite_path": sqlite_path,
            "account_id": account_id,
        });
        let req = Request::builder()
            .method("POST")
            .uri("/api/drives/import-bench-db")
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::AUTHORIZATION, format!("Bearer {}", api_token))
            .body(Body::from(payload.to_string()))
            .expect("build import request");
        let resp = tower::Service::call(&mut app, req)
            .await
            .expect("import router call");
        resp.status()
    }

    #[test]
    fn test_resolve_confined_sqlite_import_path() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let import_root = tmp.path().join("imports");
        let sub_dir = import_root.join("snapshots");
        let outside_dir = tmp.path().join("outside");
        std::fs::create_dir_all(&sub_dir).unwrap();
        std::fs::create_dir_all(&outside_dir).unwrap();

        let valid_db = sub_dir.join("snap.db");
        let valid_sqlite = import_root.join("snap.sqlite");
        let valid_sqlite3 = import_root.join("snap.SQLITE3");
        let invalid_ext = import_root.join("notes.txt");
        let no_ext = import_root.join("snapshot");
        let outside_db = outside_dir.join("external.db");

        std::fs::write(&valid_db, b"").unwrap();
        std::fs::write(&valid_sqlite, b"").unwrap();
        std::fs::write(&valid_sqlite3, b"").unwrap();
        std::fs::write(&invalid_ext, b"").unwrap();
        std::fs::write(&no_ext, b"").unwrap();
        std::fs::write(&outside_db, b"").unwrap();

        // Valid absolute and relative paths with allowed extensions
        assert_eq!(
            resolve_confined_sqlite_import_path(&valid_db.to_string_lossy(), &import_root).unwrap(),
            std::fs::canonicalize(&valid_db).unwrap()
        );
        assert_eq!(
            resolve_confined_sqlite_import_path("snapshots/snap.db", &import_root).unwrap(),
            std::fs::canonicalize(&valid_db).unwrap()
        );
        assert_eq!(
            resolve_confined_sqlite_import_path("./snapshots/snap.db", &import_root).unwrap(),
            std::fs::canonicalize(&valid_db).unwrap()
        );
        assert_eq!(
            resolve_confined_sqlite_import_path("snap.sqlite", &import_root).unwrap(),
            std::fs::canonicalize(&valid_sqlite).unwrap()
        );
        assert_eq!(
            resolve_confined_sqlite_import_path("snap.SQLITE3", &import_root).unwrap(),
            std::fs::canonicalize(&valid_sqlite3).unwrap()
        );

        // Reject empty, curdir-only, null byte, traversal, nonexistent, directory, outside, and bad extensions
        assert!(resolve_confined_sqlite_import_path("", &import_root).is_err());
        assert!(resolve_confined_sqlite_import_path("   ", &import_root).is_err());
        assert!(resolve_confined_sqlite_import_path(".", &import_root).is_err());
        assert!(resolve_confined_sqlite_import_path("snap.db\0.txt", &import_root).is_err());
        assert!(
            resolve_confined_sqlite_import_path("../outside/external.db", &import_root).is_err()
        );
        assert!(resolve_confined_sqlite_import_path(
            &format!("{}/../outside/external.db", import_root.to_string_lossy()),
            &import_root
        )
        .is_err());
        assert!(resolve_confined_sqlite_import_path(
            &outside_dir.join("missing.db").to_string_lossy(),
            &import_root
        )
        .is_err());
        assert!(
            resolve_confined_sqlite_import_path(&outside_db.to_string_lossy(), &import_root)
                .is_err()
        );
        assert!(resolve_confined_sqlite_import_path("snapshots", &import_root).is_err());
        assert!(resolve_confined_sqlite_import_path("notes.txt", &import_root).is_err());
        assert!(resolve_confined_sqlite_import_path("snapshot", &import_root).is_err());

        // Reject symlinks (both escaping root and internal symlinks, plus symlinked parent dirs)
        #[cfg(unix)]
        {
            let symlink_escape = import_root.join("escape.db");
            std::os::unix::fs::symlink(&outside_db, &symlink_escape).unwrap();
            assert!(resolve_confined_sqlite_import_path("escape.db", &import_root).is_err());

            let symlink_inside = import_root.join("alias.db");
            std::os::unix::fs::symlink(&valid_db, &symlink_inside).unwrap();
            assert!(resolve_confined_sqlite_import_path("alias.db", &import_root).is_err());

            let symlink_dir = import_root.join("linked_outside");
            std::os::unix::fs::symlink(&outside_dir, &symlink_dir).unwrap();
            assert!(resolve_confined_sqlite_import_path(
                "linked_outside/external.db",
                &import_root
            )
            .is_err());
        }
    }

    #[tokio::test]
    async fn test_active_job_guard_gauge_tracks_lifecycle_to_zero() {
        let tmp = tempfile::TempDir::new().unwrap();
        let cfg = AppConfig::default();
        let state = build_test_api_state(tmp.path(), &cfg);
        let kind = "metrics_test_job";
        let prefix = format!("strmflow_active_jobs{{kind=\"{}\"}}", kind);

        let guard = state
            .coord
            .begin_job(kind, "t1", "Target 1", "Testing", "running");
        let body_active = state.metrics_handle.render();
        assert_eq!(
            parse_prom_metric_value(&body_active, &prefix),
            Some(1.0),
            "active job gauge should be 1 while ActiveJobGuard is alive"
        );

        drop(guard);
        let body_after = state.metrics_handle.render();
        assert_eq!(
            parse_prom_metric_value(&body_after, &prefix),
            Some(0.0),
            "active job gauge should return to 0 when ActiveJobGuard is dropped"
        );
    }

    #[tokio::test]
    async fn test_incremental_overflow_counter_monotonic_beyond_500_history_cap() {
        let tmp = tempfile::TempDir::new().unwrap();
        let cfg = AppConfig::default();
        let state = build_test_api_state(tmp.path(), &cfg);

        // Fill sync_history beyond the 500-row cap
        for i in 0..505usize {
            let stats = SyncExecutionStats {
                task_id: format!("task-{}", i),
                task_name: "CapTest".into(),
                mode: "incremental".into(),
                ..Default::default()
            };
            state.coord.db.append_history(&stats).await.unwrap();
        }
        let (_, hist_total) = state.coord.db.count_completed_runs().await.unwrap();
        assert_eq!(hist_total, 500, "sync_history should remain capped at 500");

        let before = parse_prom_metric_value(
            &state.metrics_handle.render(),
            "strmflow_sync_incremental_overflow_total",
        )
        .unwrap_or(0.0);

        // Simulate INCREMENTAL_BACKLOG_OVERFLOW fallback after history cap is reached
        crate::metrics::record_sync_incremental_overflow();

        let after = parse_prom_metric_value(
            &state.metrics_handle.render(),
            "strmflow_sync_incremental_overflow_total",
        )
        .unwrap_or(0.0);
        assert_eq!(
            after,
            before + 1.0,
            "strmflow_sync_incremental_overflow_total must increment monotonically beyond 500-row history cap"
        );
    }

    #[tokio::test]
    // Intentionally holds the SQLite writer MutexGuard across `.await` to verify `/metrics` does not block on it.
    #[allow(clippy::await_holding_lock)]
    async fn test_metrics_scrape_does_not_block_on_sqlite_writer_mutex() {
        let tmp = tempfile::TempDir::new().unwrap();
        let cfg = AppConfig::default();
        let state = build_test_api_state(tmp.path(), &cfg);

        // Hold an active SQLite write transaction on Database.writer
        let writer_guard = state.coord.db.lock_writer_raw();
        writer_guard.execute_batch("BEGIN IMMEDIATE").unwrap();

        let mut req = Request::builder()
            .method("GET")
            .uri("/metrics")
            .header(
                header::AUTHORIZATION,
                format!("Bearer {}", cfg.auth.api_token),
            )
            .body(Body::empty())
            .unwrap();
        req.extensions_mut()
            .insert(ConnectInfo(SocketAddr::from(([127, 0, 0, 1], 45680))));
        let scrape_fut = call_router(state.clone(), req);
        let (st, _, body) = tokio::time::timeout(Duration::from_millis(500), scrape_fut)
            .await
            .expect("GET /metrics must not block on held SQLite writer Mutex");

        assert_eq!(st, StatusCode::OK);
        assert!(body.contains("strmflow_sqlite_wal_size_bytes"));
        assert!(body.contains("strmflow_process_uptime_seconds"));

        writer_guard.execute_batch("ROLLBACK").unwrap();
        drop(writer_guard);
    }

    #[tokio::test]
    async fn test_import_bench_db_confinement_readonly_and_name_validation() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let data_dir = tmp.path().join("data");
        let outside_dir = tmp.path().join("outside");
        std::fs::create_dir_all(&data_dir).unwrap();
        std::fs::create_dir_all(&outside_dir).unwrap();

        let cfg = AppConfig::default();
        let api_token = cfg.auth.api_token.clone();
        let state = build_test_api_state(&data_dir, &cfg);

        // 1. Nonexistent path outside import root returns 400 and MUST NOT create the file
        let canary_created = outside_dir.join("canary_created.db");
        assert_eq!(
            send_import_bench_db_request(
                state.clone(),
                &api_token,
                &canary_created.to_string_lossy(),
                "verify-acct"
            )
            .await,
            StatusCode::BAD_REQUEST
        );
        assert!(
            !canary_created.exists(),
            "nonexistent outside path must not be created"
        );

        // 2. Existing SQLite DB outside import root returns 400 and MUST NOT import rows
        let canary_external = outside_dir.join("canary_external.db");
        create_sample_bench_sqlite(
            &canary_external,
            &[("ext-drive", "ExternalDrive", "tok-ext")],
            &[("n-ext", "ext-drive", "ext-drive", "secret.mkv", 0, 1024)],
        );
        assert_eq!(
            send_import_bench_db_request(
                state.clone(),
                &api_token,
                &canary_external.to_string_lossy(),
                "verify-acct"
            )
            .await,
            StatusCode::BAD_REQUEST
        );
        assert!(
            state.coord.db.list_drives().await.unwrap().is_empty(),
            "external DB rows must not be imported"
        );

        // 3. Symlink escape inside import root returns 400 and MUST NOT import rows
        #[cfg(unix)]
        {
            let symlink_escape = data_dir.join("escape.db");
            std::os::unix::fs::symlink(&canary_external, &symlink_escape).unwrap();
            assert_eq!(
                send_import_bench_db_request(state.clone(), &api_token, "escape.db", "verify-acct")
                    .await,
                StatusCode::BAD_REQUEST
            );
            assert!(
                state.coord.db.list_drives().await.unwrap().is_empty(),
                "symlink escape must not import rows"
            );
        }

        // 4. Non-SQLite extension inside import root returns 400
        let wrong_ext = data_dir.join("not_a_db.txt");
        create_sample_bench_sqlite(
            &wrong_ext,
            &[("txt-drive", "TxtDrive", "tok-txt")],
            &[("n-txt", "txt-drive", "txt-drive", "movie.mkv", 0, 100)],
        );
        assert_eq!(
            send_import_bench_db_request(state.clone(), &api_token, "not_a_db.txt", "verify-acct")
                .await,
            StatusCode::BAD_REQUEST
        );
        assert!(state.coord.db.list_drives().await.unwrap().is_empty());

        // 5. Malformed drive_name or node name (empty, '.', '..', NUL/control chars) returns 400 and persists nothing
        let bad_drive_db = data_dir.join("bad_drive.sqlite");
        create_sample_bench_sqlite(
            &bad_drive_db,
            &[("bad-d", "..", "tok-bad")],
            &[("n1", "bad-d", "bad-d", "ok.mkv", 0, 100)],
        );
        assert_eq!(
            send_import_bench_db_request(
                state.clone(),
                &api_token,
                "bad_drive.sqlite",
                "verify-acct"
            )
            .await,
            StatusCode::BAD_REQUEST
        );
        assert!(state.coord.db.list_drives().await.unwrap().is_empty());

        let bad_node_db = data_dir.join("bad_node.sqlite3");
        create_sample_bench_sqlite(
            &bad_node_db,
            &[("good-d", "GoodDrive", "tok-good")],
            &[
                ("n1", "good-d", "good-d", "valid.mkv", 0, 100),
                ("n2", "good-d", "good-d", "bad\0node.mkv", 0, 100),
            ],
        );
        assert_eq!(
            send_import_bench_db_request(
                state.clone(),
                &api_token,
                "bad_node.sqlite3",
                "verify-acct"
            )
            .await,
            StatusCode::BAD_REQUEST
        );
        assert!(
            state.coord.db.list_drives().await.unwrap().is_empty(),
            "malformed node name must abort import without partial drive persistence"
        );

        let bad_ctrl_node_db = data_dir.join("bad_ctrl_node.sqlite3");
        create_sample_bench_sqlite(
            &bad_ctrl_node_db,
            &[("good-d2", "GoodDrive2", "tok-good2")],
            &[("n1", "good-d2", "good-d2", "line1\nline2.mkv", 0, 100)],
        );
        assert_eq!(
            send_import_bench_db_request(
                state.clone(),
                &api_token,
                "bad_ctrl_node.sqlite3",
                "verify-acct"
            )
            .await,
            StatusCode::BAD_REQUEST
        );
        assert!(state.coord.db.list_drives().await.unwrap().is_empty());

        // 6. Valid read-only import inside import root succeeds without creating WAL/SHM sidecars,
        //    preserving exact Drive names (including leading/trailing spaces and literal '/' such as Fate/Zero, AC/DC)
        let valid_db = data_dir.join("valid_snapshot.db");
        create_sample_bench_sqlite(
            &valid_db,
            &[("valid-d", "  MyMediaDrive  ", "tok-123")],
            &[
                ("f1", "valid-d", "valid-d", "Fate/Zero", 1, 0),
                ("n1", "valid-d", "f1", "AC/DC - Live.mkv", 0, 2048),
            ],
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mut perms = std::fs::metadata(&valid_db).unwrap().permissions();
            perms.set_mode(0o444);
            std::fs::set_permissions(&valid_db, perms).unwrap();
        }
        assert_eq!(
            send_import_bench_db_request(
                state.clone(),
                &api_token,
                "valid_snapshot.db",
                "verify-acct"
            )
            .await,
            StatusCode::OK
        );

        let drives = state.coord.db.list_drives().await.unwrap();
        assert_eq!(drives.len(), 1);
        assert_eq!(drives[0].drive_id, "valid-d");
        assert_eq!(drives[0].drive_name, "  MyMediaDrive  ");
        assert_eq!(drives[0].total_nodes, 2);
        assert_eq!(
            state
                .coord
                .db
                .resolve_node_path("n1")
                .await
                .unwrap()
                .as_deref(),
            Some("/  MyMediaDrive  /Fate\u{FF0F}Zero/AC\u{FF0F}DC - Live.mkv")
        );
        assert!(
            !data_dir.join("valid_snapshot.db-wal").exists(),
            "read-only import must not create WAL sidecar"
        );
        assert!(
            !data_dir.join("valid_snapshot.db-shm").exists(),
            "read-only import must not create SHM sidecar"
        );
    }

    #[tokio::test]
    async fn test_clear_file_logs_flushes_and_recreates_today_log() {
        let tmp = tempfile::tempdir().unwrap();
        let data_dir = tmp.path().join("data");
        std::fs::create_dir_all(&data_dir).unwrap();
        let log_dir = tmp.path().join("logs");
        let db = crate::db::Database::open(&data_dir.join("clear_logs.db")).unwrap();
        let mut cfg = AppConfig::default();
        cfg.logging.log_save_enabled = true;
        cfg.logging.log_dir = log_dir.to_string_lossy().to_string();
        db.save_config(&cfg).await.unwrap();

        let coord = SyncCoordinator::new(
            db,
            crate::gdrive::GoogleDriveHub::new("", 4.0).unwrap(),
            IntegrationDispatcher::new().unwrap(),
        );
        let (_shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
        let state = ApiState {
            coord: coord.clone(),
            webhook_debouncer: Arc::new(Mutex::new(HashMap::new())),
            webhook_tasks: Arc::new(Mutex::new(tokio::task::JoinSet::new())),
            oauth_states: Arc::new(Mutex::new(HashMap::new())),
            auth_sessions: Arc::new(Mutex::new(HashMap::new())),
            login_rate_limiter: Arc::new(Mutex::new(LoginRateLimiter::new())),
            login_verify_semaphore: Arc::new(tokio::sync::Semaphore::new(LOGIN_VERIFY_CONCURRENCY)),
            import_root: tmp.path().to_path_buf(),
            metrics_handle: crate::metrics::install_prometheus_recorder()
                .expect("install prometheus recorder"),
            metrics_overrides: crate::metrics::MetricsRuntimeOverrides::default(),
            allowed_local_roots: Vec::new(),
            sync_all_semaphore: Arc::new(tokio::sync::Semaphore::new(
                SYNC_ALL_INCREMENTAL_CONCURRENCY,
            )),
            workflow_webhook_semaphore: Arc::new(tokio::sync::Semaphore::new(
                WORKFLOW_WEBHOOK_ASYNC_CONCURRENCY,
            )),
            blocking_fs_semaphore: Arc::new(tokio::sync::Semaphore::new(BLOCKING_FS_CONCURRENCY)),
            shutdown_rx,
        };

        coord.emit_log("INFO", "ClearLogsTest", "before-clear-entry");
        let today_file = log_dir.join(format!(
            "strmflow-{}.log",
            chrono::Utc::now().format("%Y-%m-%d")
        ));
        let mut initial = String::new();
        for _ in 0..40 {
            if let Ok(s) = std::fs::read_to_string(&today_file) {
                if s.contains("before-clear-entry") {
                    initial = s;
                    break;
                }
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        assert!(initial.contains("before-clear-entry"));

        let Json(resp) = clear_file_logs(State(state)).await.unwrap();
        assert_eq!(resp["removed_files"].as_u64(), Some(1));

        coord.emit_log("INFO", "ClearLogsTest", "after-clear-entry");
        let mut after = String::new();
        for _ in 0..40 {
            if let Ok(s) = std::fs::read_to_string(&today_file) {
                if s.contains("after-clear-entry") {
                    after = s;
                    break;
                }
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        assert!(
            after.contains("after-clear-entry"),
            "expected recreated today log file to contain after-clear-entry, got: {}",
            after
        );
        assert!(
            !after.contains("before-clear-entry"),
            "expected old log content to be cleared, got: {}",
            after
        );

        coord.shutdown_log_writer().await;
    }

    #[tokio::test]
    async fn test_put_config_confines_log_dir_and_rejects_unallowed_paths() {
        let tmp = tempfile::tempdir().unwrap();
        let data_dir = tmp.path().join("data");
        let allow_base = tmp.path().join("allowed");
        let outside_dir = tmp.path().join("outside");
        let real_inside = allow_base.join("real_logs");
        std::fs::create_dir_all(&data_dir).unwrap();
        std::fs::create_dir_all(&allow_base).unwrap();
        std::fs::create_dir_all(&outside_dir).unwrap();
        std::fs::create_dir_all(&real_inside).unwrap();

        let canary = outside_dir.join("canary.txt");
        std::fs::write(&canary, "do-not-touch").unwrap();

        let db = crate::db::Database::open(&data_dir.join("strmflow.db")).unwrap();
        let mut cfg = db.load_config().unwrap();
        cfg.auth.enabled = false;
        cfg.logging.log_save_enabled = true;
        db.save_config(&cfg).await.unwrap();

        let coord = SyncCoordinator::new(
            db.clone(),
            crate::gdrive::GoogleDriveHub::new("", 4.0).unwrap(),
            IntegrationDispatcher::new().unwrap(),
        )
        .with_allowed_local_roots(vec![allow_base.clone()]);
        let (_shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
        let state = ApiState {
            coord: coord.clone(),
            webhook_debouncer: Arc::new(Mutex::new(HashMap::new())),
            webhook_tasks: Arc::new(Mutex::new(tokio::task::JoinSet::new())),
            oauth_states: Arc::new(Mutex::new(HashMap::new())),
            auth_sessions: Arc::new(Mutex::new(HashMap::new())),
            login_rate_limiter: Arc::new(Mutex::new(LoginRateLimiter::new())),
            login_verify_semaphore: Arc::new(tokio::sync::Semaphore::new(LOGIN_VERIFY_CONCURRENCY)),
            import_root: data_dir.clone(),
            metrics_handle: crate::metrics::install_prometheus_recorder()
                .expect("install prometheus recorder"),
            metrics_overrides: crate::metrics::MetricsRuntimeOverrides::default(),
            allowed_local_roots: vec![allow_base.clone()],
            sync_all_semaphore: Arc::new(tokio::sync::Semaphore::new(
                SYNC_ALL_INCREMENTAL_CONCURRENCY,
            )),
            workflow_webhook_semaphore: Arc::new(tokio::sync::Semaphore::new(
                WORKFLOW_WEBHOOK_ASYNC_CONCURRENCY,
            )),
            blocking_fs_semaphore: Arc::new(tokio::sync::Semaphore::new(BLOCKING_FS_CONCURRENCY)),
            shutdown_rx,
        };

        let app = build_router(state);
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        let base = format!("http://{}", addr);
        let client = reqwest::Client::new();

        // 1. Reject logging.log_dir outside --allowed-local-roots
        let mut outside_cfg = db.load_config().unwrap();
        outside_cfg.logging.log_dir = outside_dir.to_string_lossy().to_string();
        let resp = client
            .put(format!("{}/api/config", base))
            .json(&outside_cfg)
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status(), reqwest::StatusCode::FORBIDDEN);
        assert!(canary.exists());

        // 2. Reject logging.log_dir inside --data-dir
        for data_target in [data_dir.clone(), data_dir.join("logs")] {
            let mut data_cfg = db.load_config().unwrap();
            data_cfg.logging.log_dir = data_target.to_string_lossy().to_string();
            let resp = client
                .put(format!("{}/api/config", base))
                .json(&data_cfg)
                .send()
                .await
                .unwrap();
            assert_eq!(resp.status(), reqwest::StatusCode::FORBIDDEN);
        }

        // 3. Reject protected system path
        #[cfg(unix)]
        {
            let mut sys_cfg = db.load_config().unwrap();
            sys_cfg.logging.log_dir = "/etc".to_string();
            let resp = client
                .put(format!("{}/api/config", base))
                .json(&sys_cfg)
                .send()
                .await
                .unwrap();
            assert_eq!(resp.status(), reqwest::StatusCode::FORBIDDEN);
        }

        // 4. Reject symlinks (both pointing outside and pointing inside allowed root)
        #[cfg(unix)]
        {
            let link_out = allow_base.join("link_out");
            let link_in = allow_base.join("link_in");
            std::os::unix::fs::symlink(&outside_dir, &link_out).unwrap();
            std::os::unix::fs::symlink(&real_inside, &link_in).unwrap();

            for link in [&link_out, &link_in] {
                let raw = link.to_string_lossy().to_string();
                for candidate in [
                    raw.clone(),
                    format!("{}/", raw),
                    format!("{}///", raw),
                    format!("{}/.", raw),
                ] {
                    let mut sym_cfg = db.load_config().unwrap();
                    sym_cfg.logging.log_dir = candidate.clone();
                    let resp = client
                        .put(format!("{}/api/config", base))
                        .json(&sym_cfg)
                        .send()
                        .await
                        .unwrap();
                    assert_eq!(
                        resp.status(),
                        reqwest::StatusCode::FORBIDDEN,
                        "expected symlink log_dir {} to be rejected with 403",
                        candidate
                    );
                }
            }

            // Unchanged trailing-slash symlink persisted in DB must still be rejected on PUT /api/config
            let saved_before = db.load_config().unwrap();
            let mut tampered = saved_before.clone();
            tampered.logging.log_dir = format!("{}/", link_in.to_string_lossy());
            db.save_config(&tampered).await.unwrap();
            let resp = client
                .put(format!("{}/api/config", base))
                .json(&tampered)
                .send()
                .await
                .unwrap();
            assert_eq!(
                resp.status(),
                reqwest::StatusCode::FORBIDDEN,
                "expected unchanged trailing-slash symlink log_dir to be rejected with 403"
            );
            db.save_config(&saved_before).await.unwrap();
        }

        // 5. Accept valid non-existent subdir inside --allowed-local-roots
        let valid_log_dir = allow_base.join("app_logs");
        let mut ok_cfg = db.load_config().unwrap();
        ok_cfg.logging.log_dir = valid_log_dir.to_string_lossy().to_string();
        let resp = client
            .put(format!("{}/api/config", base))
            .json(&ok_cfg)
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status(), reqwest::StatusCode::OK);

        // 5b. Default `./logs` remains permitted even when --allowed-local-roots is configured
        let mut default_with_allowlist_cfg = db.load_config().unwrap();
        default_with_allowlist_cfg.logging.log_save_enabled = false;
        default_with_allowlist_cfg.logging.log_dir = "./logs".to_string();
        let resp = client
            .put(format!("{}/api/config", base))
            .json(&default_with_allowlist_cfg)
            .send()
            .await
            .unwrap();
        assert_eq!(
            resp.status(),
            reqwest::StatusCode::OK,
            "expected default ./logs to remain permitted when --allowed-local-roots is configured"
        );

        // Verify no strmflow-*.log was created in outside_dir and canary remains intact
        let outside_entries: Vec<String> = std::fs::read_dir(&outside_dir)
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().to_string())
            .collect();
        assert_eq!(outside_entries, vec!["canary.txt".to_string()]);

        // 6. Verify default relative `./logs` is accepted when --allowed-local-roots is unset
        let tmp_rel = tempfile::tempdir().unwrap();
        let rel_data_dir = tmp_rel.path().join("data");
        std::fs::create_dir_all(&rel_data_dir).unwrap();
        let db_rel = crate::db::Database::open(&rel_data_dir.join("strmflow.db")).unwrap();
        let mut rel_cfg = db_rel.load_config().unwrap();
        rel_cfg.auth.enabled = false;
        rel_cfg.logging.log_save_enabled = false;
        rel_cfg.logging.log_dir = tmp_rel.path().join("custom").to_string_lossy().to_string();
        db_rel.save_config(&rel_cfg).await.unwrap();

        let coord_rel = SyncCoordinator::new(
            db_rel.clone(),
            crate::gdrive::GoogleDriveHub::new("", 4.0).unwrap(),
            IntegrationDispatcher::new().unwrap(),
        );
        let (_rel_tx, rel_rx) = tokio::sync::watch::channel(false);
        let state_rel = ApiState {
            coord: coord_rel.clone(),
            webhook_debouncer: Arc::new(Mutex::new(HashMap::new())),
            webhook_tasks: Arc::new(Mutex::new(tokio::task::JoinSet::new())),
            oauth_states: Arc::new(Mutex::new(HashMap::new())),
            auth_sessions: Arc::new(Mutex::new(HashMap::new())),
            login_rate_limiter: Arc::new(Mutex::new(LoginRateLimiter::new())),
            login_verify_semaphore: Arc::new(tokio::sync::Semaphore::new(LOGIN_VERIFY_CONCURRENCY)),
            import_root: rel_data_dir,
            metrics_handle: crate::metrics::install_prometheus_recorder()
                .expect("install prometheus recorder"),
            metrics_overrides: crate::metrics::MetricsRuntimeOverrides::default(),
            allowed_local_roots: Vec::new(),
            sync_all_semaphore: Arc::new(tokio::sync::Semaphore::new(
                SYNC_ALL_INCREMENTAL_CONCURRENCY,
            )),
            workflow_webhook_semaphore: Arc::new(tokio::sync::Semaphore::new(
                WORKFLOW_WEBHOOK_ASYNC_CONCURRENCY,
            )),
            blocking_fs_semaphore: Arc::new(tokio::sync::Semaphore::new(BLOCKING_FS_CONCURRENCY)),
            shutdown_rx: rel_rx,
        };
        let mut back_to_default = db_rel.load_config().unwrap();
        back_to_default.logging.log_dir = "./logs".to_string();
        let res_rel = put_config(State(state_rel), Json(back_to_default)).await;
        assert!(
            res_rel.is_ok(),
            "expected default relative ./logs to be accepted when allowlist is unset: {:?}",
            res_rel.err()
        );

        server.abort();
        coord.shutdown_log_writer().await;
        coord_rel.shutdown_log_writer().await;
    }

    #[tokio::test]
    async fn test_clear_file_logs_revalidates_log_dir_and_preserves_non_logs_and_symlinks() {
        let tmp = tempfile::tempdir().unwrap();
        let data_dir = tmp.path().join("data");
        let allow_base = tmp.path().join("allowed");
        let outside_dir = tmp.path().join("outside");
        let valid_log_dir = allow_base.join("logs");
        std::fs::create_dir_all(&data_dir).unwrap();
        std::fs::create_dir_all(&allow_base).unwrap();
        std::fs::create_dir_all(&outside_dir).unwrap();
        std::fs::create_dir_all(&valid_log_dir).unwrap();

        // Populate outside_dir with canary.txt and a fake strmflow log
        let outside_canary = outside_dir.join("canary.txt");
        let outside_log = outside_dir.join("strmflow-2026-01-01.log");
        std::fs::write(&outside_canary, "outside-canary").unwrap();
        std::fs::write(&outside_log, "outside-log").unwrap();

        // Part A: Tampered/legacy DB config pointing outside --allowed-local-roots
        let db = crate::db::Database::open(&data_dir.join("strmflow.db")).unwrap();
        let mut cfg = db.load_config().unwrap();
        cfg.auth.enabled = false;
        cfg.logging.log_save_enabled = true;
        cfg.logging.log_dir = outside_dir.to_string_lossy().to_string();
        db.save_config(&cfg).await.unwrap();

        let coord = SyncCoordinator::new(
            db.clone(),
            crate::gdrive::GoogleDriveHub::new("", 4.0).unwrap(),
            IntegrationDispatcher::new().unwrap(),
        )
        .with_allowed_local_roots(vec![allow_base.clone()]);

        // emit_log must skip disk write when logging.log_dir fails confinement
        coord.emit_log("INFO", "ConfinementTest", "must-not-be-written-outside");
        coord.flush_and_close_log_writer().await;
        let outside_today = outside_dir.join(format!(
            "strmflow-{}.log",
            chrono::Utc::now().format("%Y-%m-%d")
        ));
        assert!(
            !outside_today.exists(),
            "emit_log must not create log files outside allowed roots"
        );

        let (_shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
        let state = ApiState {
            coord: coord.clone(),
            webhook_debouncer: Arc::new(Mutex::new(HashMap::new())),
            webhook_tasks: Arc::new(Mutex::new(tokio::task::JoinSet::new())),
            oauth_states: Arc::new(Mutex::new(HashMap::new())),
            auth_sessions: Arc::new(Mutex::new(HashMap::new())),
            login_rate_limiter: Arc::new(Mutex::new(LoginRateLimiter::new())),
            login_verify_semaphore: Arc::new(tokio::sync::Semaphore::new(LOGIN_VERIFY_CONCURRENCY)),
            import_root: data_dir,
            metrics_handle: crate::metrics::install_prometheus_recorder()
                .expect("install prometheus recorder"),
            metrics_overrides: crate::metrics::MetricsRuntimeOverrides::default(),
            allowed_local_roots: vec![allow_base.clone()],
            sync_all_semaphore: Arc::new(tokio::sync::Semaphore::new(
                SYNC_ALL_INCREMENTAL_CONCURRENCY,
            )),
            workflow_webhook_semaphore: Arc::new(tokio::sync::Semaphore::new(
                WORKFLOW_WEBHOOK_ASYNC_CONCURRENCY,
            )),
            blocking_fs_semaphore: Arc::new(tokio::sync::Semaphore::new(BLOCKING_FS_CONCURRENCY)),
            shutdown_rx,
        };

        let err = clear_file_logs(State(state.clone())).await.unwrap_err();
        assert_eq!(err.0, StatusCode::FORBIDDEN);
        assert!(
            outside_canary.exists(),
            "outside canary.txt must remain intact"
        );
        assert!(outside_log.exists(), "outside log must remain intact");

        // Part B: Valid log_dir inside --allowed-local-roots deletes only regular strmflow-*.log files
        let valid_daily = valid_log_dir.join("strmflow-2026-01-01.log");
        let valid_rotated = valid_log_dir.join("strmflow-2026-01-01.1.log");
        let inside_canary = valid_log_dir.join("canary.txt");
        let other_log = valid_log_dir.join("other.log");
        std::fs::write(&valid_daily, "daily").unwrap();
        std::fs::write(&valid_rotated, "rotated").unwrap();
        std::fs::write(&inside_canary, "keep-me").unwrap();
        std::fs::write(&other_log, "keep-other").unwrap();

        #[cfg(unix)]
        let symlink_log = {
            let link = valid_log_dir.join("strmflow-2026-01-02.log");
            std::os::unix::fs::symlink(&outside_canary, &link).unwrap();
            link
        };

        let mut valid_cfg = db.load_config().unwrap();
        valid_cfg.logging.log_dir = valid_log_dir.to_string_lossy().to_string();
        db.save_config(&valid_cfg).await.unwrap();
        coord.update_logging_config(valid_cfg.logging.clone());

        let Json(resp) = clear_file_logs(State(state)).await.unwrap();
        assert_eq!(resp["removed_files"].as_u64(), Some(2));
        assert!(
            !valid_daily.exists(),
            "daily strmflow log should be removed"
        );
        assert!(
            !valid_rotated.exists(),
            "rotated strmflow log should be removed"
        );
        assert!(inside_canary.exists(), "canary.txt must be preserved");
        assert!(
            other_log.exists(),
            "non-strmflow .log file must be preserved"
        );
        #[cfg(unix)]
        {
            assert!(
                std::fs::symlink_metadata(&symlink_log).is_ok(),
                "symlink matching strmflow-*.log must not be deleted"
            );
            assert!(
                outside_canary.exists(),
                "symlink target outside_canary must remain intact"
            );
        }

        coord.shutdown_log_writer().await;
    }

    #[tokio::test]
    async fn test_put_config_validates_cleanup_cron_and_reloads_log_filter() {
        let tmp = tempfile::tempdir().unwrap();
        let mut cfg = AppConfig::default();
        cfg.logging.log_save_enabled = false;
        cfg.logging.log_level = "info".to_string();
        cfg.logging.cleanup_enabled = true;
        cfg.logging.cleanup_cron = "0 3 * * *".to_string();

        let reloaded_filters: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
        let reloaded_clone = Arc::clone(&reloaded_filters);
        let reloader: crate::logging::LogFilterReloader = Arc::new(move |filter| {
            reloaded_clone.lock().push(filter.to_string());
            Ok(())
        });

        let mut state = build_test_api_state(tmp.path(), &cfg);
        state.coord = state.coord.with_log_filter_reloader(reloader);

        // Invalid cron expression must be rejected with 400 Bad Request
        let mut bad_cfg = cfg.clone();
        bad_cfg.logging.cleanup_cron = "not-a-valid-cron".to_string();
        let err = put_config(State(state.clone()), Json(bad_cfg))
            .await
            .unwrap_err();
        assert_eq!(err.0, StatusCode::BAD_REQUEST);
        assert!(reloaded_filters.lock().is_empty());

        // Valid cron + updated log_level must succeed, update cached LoggingConfig, and reload filter
        let mut good_cfg = cfg.clone();
        good_cfg.logging.log_level = "debug".to_string();
        good_cfg.logging.cleanup_cron = "15 4 * * *".to_string();
        let Json(saved) = put_config(State(state.clone()), Json(good_cfg))
            .await
            .unwrap();
        assert_eq!(saved.logging.log_level, "debug");
        assert_eq!(state.coord.logging_config().log_level, "debug");
        assert_eq!(state.coord.logging_config().cleanup_cron, "15 4 * * *");
        assert_eq!(*reloaded_filters.lock(), vec!["debug".to_string()]);

        // Switching to "quiet" reloads tracing filter to "warn"
        let mut quiet_cfg = cfg.clone();
        quiet_cfg.logging.log_level = "quiet".to_string();
        let _ = put_config(State(state.clone()), Json(quiet_cfg.clone()))
            .await
            .unwrap();
        assert_eq!(
            *reloaded_filters.lock(),
            vec!["debug".to_string(), "warn".to_string()]
        );

        // Saving config without changing log_level must not trigger a redundant reload
        let mut same_level_cfg = quiet_cfg;
        same_level_cfg.logging.retention_days = 14;
        let _ = put_config(State(state.clone()), Json(same_level_cfg))
            .await
            .unwrap();
        assert_eq!(state.coord.logging_config().retention_days, 14);
        assert_eq!(
            *reloaded_filters.lock(),
            vec!["debug".to_string(), "warn".to_string()]
        );

        state.coord.shutdown_log_writer().await;
    }

    async fn send_oauth_callback_request(state: ApiState, uri: &str) -> StatusCode {
        let mut app = build_router(state);
        let req = Request::builder()
            .method("GET")
            .uri(uri)
            .body(Body::empty())
            .expect("build oauth callback request");
        let resp = tower::Service::call(&mut app, req)
            .await
            .expect("oauth callback router call");
        resp.status()
    }

    async fn send_generate_oauth_url_request(
        state: ApiState,
        api_token: &str,
        draft: &OAuthAppDraft,
    ) -> (StatusCode, serde_json::Value) {
        let mut app = build_router(state);
        let req = Request::builder()
            .method("POST")
            .uri("/api/oauth/url")
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::AUTHORIZATION, format!("Bearer {}", api_token))
            .body(Body::from(serde_json::to_string(draft).unwrap()))
            .expect("build oauth url request");
        let resp = tower::Service::call(&mut app, req)
            .await
            .expect("oauth url router call");
        let status = resp.status();
        let bytes = axum::body::to_bytes(resp.into_body(), 1024 * 1024)
            .await
            .expect("read oauth url response body");
        let json: serde_json::Value =
            serde_json::from_slice(&bytes).expect("parse oauth url response json");
        (status, json)
    }

    fn sample_inert_oauth_draft() -> OAuthAppDraft {
        OAuthAppDraft {
            account_remark: "Inert Test Account".into(),
            client_id: "inert-client-id.apps.googleusercontent.com".into(),
            client_secret: "inert-client-secret".into(),
            redirect_uri: "http://127.0.0.1:8686/api/oauth/callback".into(),
            scope_mode: "readonly".into(),
            ..Default::default()
        }
    }

    #[test]
    fn test_pending_oauth_state_expiry_boundary() {
        let created_at = Utc::now();
        let entry = PendingOAuthState {
            draft: sample_inert_oauth_draft(),
            created_at,
        };
        assert!(!entry.is_expired(created_at));
        assert!(!entry.is_expired(created_at + chrono::Duration::seconds(OAUTH_STATE_TTL_SECS - 1)));
        assert!(entry.is_expired(created_at + chrono::Duration::seconds(OAUTH_STATE_TTL_SECS)));
        assert!(entry.is_expired(created_at + chrono::Duration::seconds(OAUTH_STATE_TTL_SECS + 1)));
    }

    #[tokio::test]
    async fn test_oauth_callback_rejects_missing_unknown_and_replayed_states_without_token_exchange(
    ) {
        use std::sync::atomic::{AtomicUsize, Ordering};

        // Spawn a local TCP listener acting as the configured HTTP proxy so we can assert
        // whether finish_oauth_exchange attempted an outbound CONNECT to oauth2.googleapis.com.
        let proxy_listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind mock proxy");
        let proxy_addr = proxy_listener.local_addr().expect("mock proxy addr");
        let proxy_hits = Arc::new(AtomicUsize::new(0));
        let proxy_hits_bg = proxy_hits.clone();
        let proxy_task = tokio::spawn(async move {
            while let Ok((stream, _)) = proxy_listener.accept().await {
                proxy_hits_bg.fetch_add(1, Ordering::SeqCst);
                drop(stream);
            }
        });

        let tmp = tempfile::tempdir().expect("tempdir");
        let mut cfg = AppConfig::default();
        cfg.auth.enabled = true;
        cfg.auth.api_token = "test-admin-token".into();
        cfg.google.proxy_url = format!("http://{}", proxy_addr);
        cfg.oauth_draft = sample_inert_oauth_draft();
        let state = build_test_api_state(tmp.path(), &cfg);

        // 1. Missing state parameter must return 400 and never call finish_oauth_exchange
        assert_eq!(
            send_oauth_callback_request(state.clone(), "/api/oauth/callback?code=inert_test_code")
                .await,
            StatusCode::BAD_REQUEST
        );
        assert_eq!(proxy_hits.load(Ordering::SeqCst), 0);

        // 2. Empty and whitespace-only state parameters must return 400 without outbound exchange
        assert_eq!(
            send_oauth_callback_request(
                state.clone(),
                "/api/oauth/callback?code=inert_test_code&state="
            )
            .await,
            StatusCode::BAD_REQUEST
        );
        assert_eq!(
            send_oauth_callback_request(
                state.clone(),
                "/api/oauth/callback?code=inert_test_code&state=%20%20"
            )
            .await,
            StatusCode::BAD_REQUEST
        );
        assert_eq!(proxy_hits.load(Ordering::SeqCst), 0);

        // 3. Unknown state parameter must return 400 and NOT fall back to persisted cfg.oauth_draft
        assert_eq!(
            send_oauth_callback_request(
                state.clone(),
                "/api/oauth/callback?code=inert_test_code&state=nonexistent_state_marker"
            )
            .await,
            StatusCode::BAD_REQUEST
        );
        assert_eq!(proxy_hits.load(Ordering::SeqCst), 0);

        // 4. Generate a legitimate state via authenticated POST /api/oauth/url
        let (gen_status, gen_body) = send_generate_oauth_url_request(
            state.clone(),
            "test-admin-token",
            &sample_inert_oauth_draft(),
        )
        .await;
        assert_eq!(gen_status, StatusCode::OK);
        let valid_state = gen_body["state"]
            .as_str()
            .expect("state token returned")
            .to_string();
        assert!(!valid_state.is_empty());

        // 5. First callback with valid state proceeds to finish_oauth_exchange (hits local proxy once)
        let valid_uri = format!(
            "/api/oauth/callback?code=inert_test_code&state={}",
            valid_state
        );
        let first_status = send_oauth_callback_request(state.clone(), &valid_uri).await;
        assert_eq!(first_status, StatusCode::OK);
        assert_eq!(
            proxy_hits.load(Ordering::SeqCst),
            1,
            "valid single-use state should proceed to token exchange"
        );

        // 6. Replaying the same state must return 400 and NOT trigger another token exchange
        assert_eq!(
            send_oauth_callback_request(state.clone(), &valid_uri).await,
            StatusCode::BAD_REQUEST
        );
        assert_eq!(
            proxy_hits.load(Ordering::SeqCst),
            1,
            "replayed state must not trigger outbound token exchange"
        );

        proxy_task.abort();
    }

    #[tokio::test]
    async fn test_oauth_callback_rejects_expired_state_and_generate_prunes_stale_entries() {
        use std::sync::atomic::{AtomicUsize, Ordering};

        let proxy_listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind mock proxy");
        let proxy_addr = proxy_listener.local_addr().expect("mock proxy addr");
        let proxy_hits = Arc::new(AtomicUsize::new(0));
        let proxy_hits_bg = proxy_hits.clone();
        let proxy_task = tokio::spawn(async move {
            while let Ok((stream, _)) = proxy_listener.accept().await {
                proxy_hits_bg.fetch_add(1, Ordering::SeqCst);
                drop(stream);
            }
        });

        let tmp = tempfile::tempdir().expect("tempdir");
        let mut cfg = AppConfig::default();
        cfg.auth.enabled = true;
        cfg.auth.api_token = "test-admin-token".into();
        cfg.google.proxy_url = format!("http://{}", proxy_addr);
        cfg.oauth_draft = sample_inert_oauth_draft();
        let state = build_test_api_state(tmp.path(), &cfg);

        // Insert an already-expired state and verify callback rejects it without hitting proxy
        let expired_state_for_callback = "expired_callback_state".to_string();
        let expired_ts = Utc::now() - chrono::Duration::seconds(OAUTH_STATE_TTL_SECS + 5);
        state.oauth_states.lock().insert(
            expired_state_for_callback.clone(),
            PendingOAuthState {
                draft: sample_inert_oauth_draft(),
                created_at: expired_ts,
            },
        );

        let expired_uri = format!(
            "/api/oauth/callback?code=inert_test_code&state={}",
            expired_state_for_callback
        );
        assert_eq!(
            send_oauth_callback_request(state.clone(), &expired_uri).await,
            StatusCode::BAD_REQUEST
        );
        assert_eq!(
            proxy_hits.load(Ordering::SeqCst),
            0,
            "expired state must not trigger outbound token exchange"
        );
        assert!(
            !state
                .oauth_states
                .lock()
                .contains_key(&expired_state_for_callback),
            "expired state should be evicted on callback"
        );

        // Insert another expired state and verify generate_oauth_url prunes it before inserting
        let expired_state_for_prune = "expired_prune_state".to_string();
        state.oauth_states.lock().insert(
            expired_state_for_prune.clone(),
            PendingOAuthState {
                draft: sample_inert_oauth_draft(),
                created_at: expired_ts,
            },
        );

        let (gen_status, gen_body) = send_generate_oauth_url_request(
            state.clone(),
            "test-admin-token",
            &sample_inert_oauth_draft(),
        )
        .await;
        assert_eq!(gen_status, StatusCode::OK);
        let fresh_state = gen_body["state"].as_str().unwrap().to_string();

        let states = state.oauth_states.lock();
        assert!(
            !states.contains_key(&expired_state_for_prune),
            "generate_oauth_url should prune expired states"
        );
        assert!(
            states.contains_key(&fresh_state),
            "generate_oauth_url should retain the newly created state"
        );
        assert_eq!(states.len(), 1);

        proxy_task.abort();
    }

    #[tokio::test]
    async fn test_debounce_worker_guard_cleans_up_on_panic_and_respects_disarm() {
        let debouncer: Arc<Mutex<HashMap<String, DriveDebounceState>>> =
            Arc::new(Mutex::new(HashMap::new()));
        let drive_id = "drive-panic-test".to_string();
        let now = Instant::now();
        debouncer.lock().insert(
            drive_id.clone(),
            DriveDebounceState {
                first_seen: now,
                last_seen: now,
                dirty: true,
                worker_active: true,
            },
        );

        let guard = DebounceWorkerGuard::new(Arc::clone(&debouncer), drive_id.clone());
        let handle = tokio::spawn(async move {
            let _guard = guard;
            panic!("simulated webhook worker panic");
        });
        let join_err = handle.await.expect_err("task should panic");
        assert!(join_err.is_panic());
        assert!(
            !debouncer.lock().contains_key(&drive_id),
            "DebounceWorkerGuard::drop must remove drive_id after worker panic"
        );

        // Verify a subsequent normal exit that disarms does not remove a newly-inserted entry
        debouncer.lock().insert(
            drive_id.clone(),
            DriveDebounceState {
                first_seen: Instant::now(),
                last_seen: Instant::now(),
                dirty: true,
                worker_active: true,
            },
        );
        {
            let mut guard = DebounceWorkerGuard::new(Arc::clone(&debouncer), drive_id.clone());
            guard.disarm();
        }
        assert!(
            debouncer.lock().contains_key(&drive_id),
            "disarmed DebounceWorkerGuard must not remove a replacement entry"
        );
    }

    #[test]
    fn test_oauth_states_ttl_and_capacity_eviction() {
        let mut states: HashMap<String, PendingOAuthState> = HashMap::new();
        let base = Utc::now();
        let draft = sample_inert_oauth_draft();

        // Insert MAX_OAUTH_STATES + 5 entries with strictly increasing timestamps
        for i in 0..(MAX_OAUTH_STATES + 5) {
            let ts = base + chrono::Duration::seconds(i as i64);
            insert_oauth_state(&mut states, format!("state-{:03}", i), draft.clone(), ts);
        }

        assert_eq!(states.len(), MAX_OAUTH_STATES);
        for i in 0..5 {
            assert!(
                !states.contains_key(&format!("state-{:03}", i)),
                "oldest entry state-{:03} should have been evicted",
                i
            );
        }
        for i in 5..(MAX_OAUTH_STATES + 5) {
            assert!(
                states.contains_key(&format!("state-{:03}", i)),
                "newer entry state-{:03} should be retained",
                i
            );
        }

        // Advance past TTL for older entries and verify prune_oauth_states evicts them
        let lookup_time = base + chrono::Duration::seconds(OAUTH_STATE_TTL_SECS + 10);
        prune_oauth_states(&mut states, lookup_time, MAX_OAUTH_STATES);
        for i in 5..=10 {
            assert!(
                !states.contains_key(&format!("state-{:03}", i)),
                "expired entry state-{:03} should be pruned",
                i
            );
        }
        assert!(states.contains_key(&format!("state-{:03}", MAX_OAUTH_STATES + 4)));
    }

    #[tokio::test]
    async fn test_exchange_oauth_code_manual_removes_state_entry_and_handles_raw_code() {
        let proxy_listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind mock proxy");
        let proxy_addr = proxy_listener.local_addr().expect("mock proxy addr");
        let proxy_task = tokio::spawn(async move {
            while let Ok((stream, _)) = proxy_listener.accept().await {
                drop(stream);
            }
        });

        let tmp = tempfile::tempdir().expect("tempdir");
        let mut cfg = AppConfig::default();
        cfg.auth.enabled = true;
        cfg.auth.api_token = "test-admin-token".into();
        cfg.google.proxy_url = format!("http://{}", proxy_addr);
        cfg.oauth_draft = sample_inert_oauth_draft();
        let state = build_test_api_state(tmp.path(), &cfg);

        // Generate a pending state via POST /api/oauth/url
        let (gen_status, gen_body) = send_generate_oauth_url_request(
            state.clone(),
            "test-admin-token",
            &sample_inert_oauth_draft(),
        )
        .await;
        assert_eq!(gen_status, StatusCode::OK);
        let state_token = gen_body["state"].as_str().unwrap().to_string();
        assert!(state.oauth_states.lock().contains_key(&state_token));

        // Call POST /api/oauth/exchange with callback URL containing code & state
        let mut app = build_router(state.clone());
        let exchange_body = json!({
            "code_or_url": format!(
                "http://127.0.0.1:8686/api/oauth/callback?code=manual_code_123&state={}",
                state_token
            )
        });
        let req = Request::builder()
            .method("POST")
            .uri("/api/oauth/exchange")
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::AUTHORIZATION, "Bearer test-admin-token")
            .body(Body::from(exchange_body.to_string()))
            .expect("build manual exchange request");
        let _resp = tower::Service::call(&mut app, req)
            .await
            .expect("manual exchange router call");

        assert!(
            !state.oauth_states.lock().contains_key(&state_token),
            "manual exchange with callback URL must remove state from oauth_states"
        );

        // Verify raw code parser returns None for state
        let (code, parsed_state) =
            parse_manual_oauth_code_and_state("4/0Araw-auth-code").expect("parse raw code");
        assert_eq!(code, "4/0Araw-auth-code");
        assert!(parsed_state.is_none());

        proxy_task.abort();
    }

    #[tokio::test]
    async fn test_workflow_webhook_async_returns_429_when_permits_exhausted() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let cfg = AppConfig::default();
        let state = build_test_api_state(tmp.path(), &cfg);

        let wf = WorkflowDefinition {
            id: "wf-rate-limit-test".into(),
            name: "Rate Limit Test".into(),
            description: String::new(),
            enabled: true,
            webhook_token: "wf-secret-token".into(),
            nodes: vec![],
            edges: vec![],
            created_at: Utc::now(),
            updated_at: Utc::now(),
            last_run_at: None,
            last_status: String::new(),
        };
        state
            .coord
            .db
            .upsert_workflow(&wf)
            .await
            .expect("insert workflow");

        // Exhaust all async workflow webhook permits
        let held_permits = state
            .workflow_webhook_semaphore
            .clone()
            .acquire_many_owned(WORKFLOW_WEBHOOK_ASYNC_CONCURRENCY as u32)
            .await
            .expect("acquire all workflow permits");

        let mut app = build_router(state.clone());
        let req = Request::builder()
            .method("POST")
            .uri("/api/workflows/wf-rate-limit-test/trigger?token=wf-secret-token&async=true")
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from("{}"))
            .expect("build workflow webhook request");
        let resp = tower::Service::call(&mut app, req)
            .await
            .expect("workflow webhook call");
        assert_eq!(
            resp.status(),
            StatusCode::TOO_MANY_REQUESTS,
            "async workflow webhook must return 429 when all permits are busy"
        );

        // Release permits and verify the next async webhook request is accepted
        drop(held_permits);
        let req2 = Request::builder()
            .method("POST")
            .uri("/api/workflows/wf-rate-limit-test/trigger?token=wf-secret-token&async=true")
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from("{}"))
            .expect("build second workflow webhook request");
        let resp2 = tower::Service::call(&mut app, req2)
            .await
            .expect("second workflow webhook call");
        assert_eq!(resp2.status(), StatusCode::OK);
        let body2 = read_json_body(resp2).await;
        assert_eq!(body2["accepted"], true);
        assert_eq!(body2["mode"], "async");
    }

    #[tokio::test]
    async fn test_workflow_webhook_token_validation() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let cfg = AppConfig::default();
        let state = build_test_api_state(tmp.path(), &cfg);

        let make_wf = |id: &str, token: &str| WorkflowDefinition {
            id: id.into(),
            name: format!("Webhook Token Test ({id})"),
            description: String::new(),
            enabled: true,
            webhook_token: token.into(),
            nodes: vec![],
            edges: vec![],
            created_at: Utc::now(),
            updated_at: Utc::now(),
            last_run_at: None,
            last_status: String::new(),
        };

        for wf in [
            make_wf("wf-tok-normal", "wf-secret-token"),
            make_wf("wf-tok-padded", "  wf-padded-secret \t "),
            make_wf("wf-tok-empty", ""),
            make_wf("wf-tok-ws", "   \t\n  "),
        ] {
            state
                .coord
                .db
                .upsert_workflow(&wf)
                .await
                .expect("insert workflow");
        }

        let mut app = build_router(state.clone());

        async fn send(app: &mut Router, uri: &str, header_tok: Option<&str>) -> StatusCode {
            let mut builder = Request::builder()
                .method("POST")
                .uri(uri)
                .header(header::CONTENT_TYPE, "application/json");
            if let Some(tok) = header_tok {
                builder = builder.header("x-workflow-token", tok);
            }
            let req = builder
                .body(Body::from("{}"))
                .expect("build workflow webhook request");
            tower::Service::call(app, req)
                .await
                .expect("workflow webhook call")
                .status()
        }

        // 1. Valid token via ?token= query parameter
        assert_eq!(
            send(
                &mut app,
                "/api/workflows/wf-tok-normal/trigger?token=wf-secret-token&async=true",
                None,
            )
            .await,
            StatusCode::OK
        );

        // 2. Valid token via x-workflow-token header
        assert_eq!(
            send(
                &mut app,
                "/api/workflows/wf-tok-normal/trigger?async=true",
                Some("wf-secret-token"),
            )
            .await,
            StatusCode::OK
        );

        // 3. Empty/whitespace ?token= falls back to x-workflow-token header
        assert_eq!(
            send(
                &mut app,
                "/api/workflows/wf-tok-normal/trigger?token=%20%20&async=true",
                Some("wf-secret-token"),
            )
            .await,
            StatusCode::OK
        );

        // 4. Non-empty wrong ?token= takes precedence over valid x-workflow-token header
        assert_eq!(
            send(
                &mut app,
                "/api/workflows/wf-tok-normal/trigger?token=wrong-token-val&async=true",
                Some("wf-secret-token"),
            )
            .await,
            StatusCode::FORBIDDEN
        );

        // 5. Wrong token (same length and different length) via query and header
        assert_eq!(
            send(
                &mut app,
                "/api/workflows/wf-tok-normal/trigger?token=wf-secret-tokeN&async=true",
                None,
            )
            .await,
            StatusCode::FORBIDDEN
        );
        assert_eq!(
            send(
                &mut app,
                "/api/workflows/wf-tok-normal/trigger?token=wf-secret&async=true",
                None,
            )
            .await,
            StatusCode::FORBIDDEN
        );
        assert_eq!(
            send(
                &mut app,
                "/api/workflows/wf-tok-normal/trigger?async=true",
                Some("wf-secret-tokeN"),
            )
            .await,
            StatusCode::FORBIDDEN
        );

        // 6. Missing / empty token
        assert_eq!(
            send(
                &mut app,
                "/api/workflows/wf-tok-normal/trigger?async=true",
                None,
            )
            .await,
            StatusCode::FORBIDDEN
        );
        assert_eq!(
            send(
                &mut app,
                "/api/workflows/wf-tok-normal/trigger?token=&async=true",
                Some(""),
            )
            .await,
            StatusCode::FORBIDDEN
        );

        // 7. Whitespace-padded provided token (query & header) and whitespace-padded stored token
        assert_eq!(
            send(
                &mut app,
                "/api/workflows/wf-tok-normal/trigger?token=%20%20wf-secret-token%20%20&async=true",
                None,
            )
            .await,
            StatusCode::OK
        );
        assert_eq!(
            send(
                &mut app,
                "/api/workflows/wf-tok-normal/trigger?async=true",
                Some("  wf-secret-token  "),
            )
            .await,
            StatusCode::OK
        );
        assert_eq!(
            send(
                &mut app,
                "/api/workflows/wf-tok-padded/trigger?token=%20wf-padded-secret%20&async=true",
                None,
            )
            .await,
            StatusCode::OK
        );
        assert_eq!(
            send(
                &mut app,
                "/api/workflows/wf-tok-padded/trigger?async=true",
                Some("  wf-padded-secret  "),
            )
            .await,
            StatusCode::OK
        );

        // 8. Empty and whitespace-only stored webhook_token must fail closed (403 Forbidden)
        for wf_id in ["wf-tok-empty", "wf-tok-ws"] {
            assert_eq!(
                send(
                    &mut app,
                    &format!("/api/workflows/{wf_id}/trigger?async=true"),
                    None,
                )
                .await,
                StatusCode::FORBIDDEN
            );
            assert_eq!(
                send(
                    &mut app,
                    &format!("/api/workflows/{wf_id}/trigger?token=&async=true"),
                    Some("   "),
                )
                .await,
                StatusCode::FORBIDDEN
            );
            assert_eq!(
                send(
                    &mut app,
                    &format!("/api/workflows/{wf_id}/trigger?token=any-token&async=true"),
                    None,
                )
                .await,
                StatusCode::FORBIDDEN
            );
        }
    }

    #[tokio::test]
    async fn test_sync_all_semaphore_bounds_concurrent_fanout() {
        use std::sync::atomic::{AtomicUsize, Ordering};

        let sem = Arc::new(tokio::sync::Semaphore::new(
            SYNC_ALL_INCREMENTAL_CONCURRENCY,
        ));
        let in_flight = Arc::new(AtomicUsize::new(0));
        let max_seen = Arc::new(AtomicUsize::new(0));

        let mut handles = Vec::new();
        for _ in 0..32 {
            let permit = Arc::clone(&sem).acquire_owned().await.unwrap();
            let in_flight = Arc::clone(&in_flight);
            let max_seen = Arc::clone(&max_seen);
            handles.push(tokio::spawn(async move {
                let _permit = permit;
                let cur = in_flight.fetch_add(1, Ordering::SeqCst) + 1;
                max_seen.fetch_max(cur, Ordering::SeqCst);
                tokio::time::sleep(Duration::from_millis(10)).await;
                in_flight.fetch_sub(1, Ordering::SeqCst);
            }));
        }
        for h in handles {
            h.await.unwrap();
        }
        assert!(
            max_seen.load(Ordering::SeqCst) <= SYNC_ALL_INCREMENTAL_CONCURRENCY,
            "concurrent fan-out must not exceed SYNC_ALL_INCREMENTAL_CONCURRENCY"
        );
        assert_eq!(in_flight.load(Ordering::SeqCst), 0);
    }

    #[tokio::test]
    async fn test_api_fm_http_security_boundaries_oneshot() {
        use axum::body::Body;
        use axum::http::Request;
        use tower::ServiceExt;

        let tmp = tempfile::tempdir().unwrap();
        let data_dir = tmp.path().join("data");
        let allowed_root = tmp.path().join("library");
        let src_dir = allowed_root.join("src");
        let dst_dir = allowed_root.join("dst");
        let outside_dir = tmp.path().join("outside");
        std::fs::create_dir_all(&data_dir).unwrap();
        std::fs::create_dir_all(&src_dir).unwrap();
        std::fs::create_dir_all(&dst_dir).unwrap();
        std::fs::create_dir_all(&outside_dir).unwrap();

        let src_file = src_dir.join("clip.mkv");
        let dst_existing = dst_dir.join("clip.mkv");
        std::fs::write(&src_file, "SRC_BYTES").unwrap();
        std::fs::write(&dst_existing, "DST_KEEP").unwrap();

        let batch_a = allowed_root.join("batch_a.txt");
        let batch_b = allowed_root.join("batch_b.txt");
        std::fs::write(&batch_a, "ALPHA").unwrap();
        std::fs::write(&batch_b, "BETA").unwrap();

        let outside_secret = outside_dir.join("secret.txt");
        std::fs::write(&outside_secret, "SECRET").unwrap();

        #[cfg(unix)]
        let escaping_link = {
            let p = allowed_root.join("escape.txt");
            std::os::unix::fs::symlink(&outside_secret, &p).unwrap();
            p
        };

        let mut cfg = AppConfig::default();
        cfg.auth.enabled = false;
        cfg.file_manager_roots.push(FileManagerRoot {
            id: "r-lib".into(),
            name: "Library".into(),
            path: allowed_root.to_string_lossy().to_string(),
        });
        let mut state = build_test_api_state(&data_dir, &cfg);
        state.allowed_local_roots = vec![allowed_root.clone()];
        let db = state.coord.db.clone();

        // Seed a read-only locked cloud account & drive, plus a writable destination drive
        db.upsert_account(&GoogleAccount {
            id: "acc-ro".into(),
            name: "Locked".into(),
            email: "locked@example.com".into(),
            auth_type: GoogleAuthType::OAuth,
            client_id: "cid".into(),
            client_secret: "csec".into(),
            refresh_token: "rt".into(),
            sa_private_key: String::new(),
            sa_project_id: String::new(),
            sa_token_uri: String::new(),
            oauth_scopes: String::new(),
            qps_limit: None,
            enabled: true,
            read_only_lock: true,
            created_at: Utc::now(),
        })
        .await
        .unwrap();
        db.upsert_account(&GoogleAccount {
            id: "acc-rw".into(),
            name: "Writable".into(),
            email: "rw@example.com".into(),
            auth_type: GoogleAuthType::OAuth,
            client_id: "cid".into(),
            client_secret: "csec".into(),
            refresh_token: "rt".into(),
            sa_private_key: String::new(),
            sa_project_id: String::new(),
            sa_token_uri: String::new(),
            oauth_scopes: String::new(),
            qps_limit: None,
            enabled: true,
            read_only_lock: false,
            created_at: Utc::now(),
        })
        .await
        .unwrap();
        let drv = DriveRecord {
            drive_id: "drv-ro".into(),
            account_id: "acc-ro".into(),
            watch_account_id: String::new(),
            pool_id: String::new(),
            pull_concurrency_mode: "auto".into(),
            pull_concurrency: 0,
            pull_stream_cap: 0,
            pull_calibrated_at: None,
            drive_name: "LockedMovies".into(),
            remark: String::new(),
            is_team_drive: true,
            start_page_token: "1".into(),
            last_full_sync_at: None,
            last_inc_sync_at: None,
            watch_channel_id: String::new(),
            watch_resource_id: String::new(),
            watch_expiration: None,
            total_nodes: 2,
        };
        db.upsert_drive(&drv).await.unwrap();
        let mut drv_rw = drv.clone();
        drv_rw.drive_id = "drv-rw".into();
        drv_rw.account_id = "acc-rw".into();
        drv_rw.drive_name = "WritableMovies".into();
        drv_rw.total_nodes = 0;
        db.upsert_drive(&drv_rw).await.unwrap();
        db.replace_drive_tree(
            &drv,
            &[
                CloudNode {
                    id: "node-ro-1".into(),
                    drive_id: "drv-ro".into(),
                    parent_id: "drv-ro".into(),
                    name: "movie.nfo".into(),
                    mime_type: "text/plain".into(),
                    is_dir: false,
                    size: 10,
                    md5_checksum: String::new(),
                    modified_time: 1000,
                    shortcut_target_id: String::new(),
                    shortcut_target_mime: String::new(),
                    trashed: false,
                },
                CloudNode {
                    id: "node-trav-dir".into(),
                    drive_id: "drv-ro".into(),
                    parent_id: "drv-ro".into(),
                    name: "..".into(),
                    mime_type: "application/vnd.google-apps.folder".into(),
                    is_dir: true,
                    size: 0,
                    md5_checksum: String::new(),
                    modified_time: 1000,
                    shortcut_target_id: String::new(),
                    shortcut_target_mime: String::new(),
                    trashed: false,
                },
            ],
        )
        .await
        .unwrap();

        let app = build_router(state);

        let post_json = |uri: &str, payload: serde_json::Value| {
            Request::builder()
                .method("POST")
                .uri(uri)
                .header("content-type", "application/json")
                .body(Body::from(payload.to_string()))
                .unwrap()
        };
        let put_json = |uri: &str, payload: serde_json::Value| {
            Request::builder()
                .method("PUT")
                .uri(uri)
                .header("content-type", "application/json")
                .body(Body::from(payload.to_string()))
                .unwrap()
        };

        // 1. Invalid names rejected (400)
        for bad_name in ["..", ".", "a/b", "a\\b", ""] {
            let r = app
                .clone()
                .oneshot(post_json(
                    "/api/fm/mkdir",
                    json!({
                        "medium": "local",
                        "parent_path": allowed_root.to_string_lossy(),
                        "name": bad_name
                    }),
                ))
                .await
                .unwrap();
            assert_eq!(
                r.status(),
                StatusCode::BAD_REQUEST,
                "mkdir bad name '{}'",
                bad_name
            );

            let r = app
                .clone()
                .oneshot(post_json(
                    "/api/fm/rename",
                    json!({
                        "medium": "local",
                        "item_id": batch_a.to_string_lossy(),
                        "new_name": bad_name
                    }),
                ))
                .await
                .unwrap();
            assert_eq!(
                r.status(),
                StatusCode::BAD_REQUEST,
                "rename bad name '{}'",
                bad_name
            );
        }

        // 2. Protected system paths rejected (403)
        #[cfg(unix)]
        for sys_path in ["/etc", "/etc/passwd", "/tmp/../etc/passwd"] {
            let r = app
                .clone()
                .oneshot(post_json(
                    "/api/fm/delete",
                    json!({ "medium": "local", "item_ids": [sys_path] }),
                ))
                .await
                .unwrap();
            assert_eq!(
                r.status(),
                StatusCode::FORBIDDEN,
                "delete protected {}",
                sys_path
            );

            let r = app
                .clone()
                .oneshot(put_json(
                    "/api/fm/file-content",
                    json!({ "medium": "local", "item_id": sys_path, "content": "x" }),
                ))
                .await
                .unwrap();
            assert_eq!(
                r.status(),
                StatusCode::FORBIDDEN,
                "save protected {}",
                sys_path
            );
        }

        // 3. Out-of-root paths & escaping symlinks rejected (403)
        let r_out = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri(format!(
                        "/api/fm/raw?medium=local&item_id={}",
                        url::form_urlencoded::byte_serialize(
                            outside_secret.to_string_lossy().as_bytes()
                        )
                        .collect::<String>()
                    ))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(r_out.status(), StatusCode::FORBIDDEN);

        #[cfg(unix)]
        {
            let r_sym = app
                .clone()
                .oneshot(post_json(
                    "/api/fm/delete",
                    json!({
                        "medium": "local",
                        "item_ids": [escaping_link.to_string_lossy()]
                    }),
                ))
                .await
                .unwrap();
            assert_eq!(r_sym.status(), StatusCode::FORBIDDEN);
            assert!(outside_secret.exists());
        }

        // 4. Local copy & move collision protection (no silent overwrite)
        for uri in ["/api/fm/copy", "/api/fm/move"] {
            let r = app
                .clone()
                .oneshot(post_json(
                    uri,
                    json!({
                        "src_medium": "local",
                        "item_ids": [src_file.to_string_lossy()],
                        "dst_medium": "local",
                        "dst_path": dst_dir.to_string_lossy()
                    }),
                ))
                .await
                .unwrap();
            assert_eq!(r.status(), StatusCode::OK);
            let bytes = axum::body::to_bytes(r.into_body(), 1024 * 64)
                .await
                .unwrap();
            let body: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
            assert_eq!(body["succeeded"], 0, "{} must not overwrite", uri);
            assert_eq!(body["failed"], 1, "{} must report collision failure", uri);
            assert_eq!(std::fs::read_to_string(&dst_existing).unwrap(), "DST_KEEP");
            assert_eq!(std::fs::read_to_string(&src_file).unwrap(), "SRC_BYTES");
        }

        // 5. Local batch-rename phase-two rollback
        let r_rb = app
            .clone()
            .oneshot(post_json(
                "/api/fm/batch-rename/execute",
                json!({
                    "medium": "local",
                    "drive_id": "",
                    "items": [{
                        "id": batch_a.to_string_lossy(),
                        "parent_id": allowed_root.to_string_lossy(),
                        "old_name": "batch_a.txt",
                        "new_name": "batch_b.txt",
                        "is_dir": false,
                        "changed": true,
                        "conflict": null
                    }]
                }),
            ))
            .await
            .unwrap();
        assert_eq!(r_rb.status(), StatusCode::OK);
        let rb_bytes = axum::body::to_bytes(r_rb.into_body(), 1024 * 64)
            .await
            .unwrap();
        let rb_body: serde_json::Value = serde_json::from_slice(&rb_bytes).unwrap();
        assert_eq!(rb_body["succeeded"], 0);
        assert_eq!(rb_body["failed"], 1);
        assert_eq!(std::fs::read_to_string(&batch_a).unwrap(), "ALPHA");
        assert_eq!(std::fs::read_to_string(&batch_b).unwrap(), "BETA");
        assert!(
            !std::fs::read_dir(&allowed_root)
                .unwrap()
                .flatten()
                .any(|e| e.file_name().to_string_lossy().starts_with(".__sf_tmp_")),
            "no .__sf_tmp_* temp files may remain"
        );

        // 6. Cloud-to-local download symlink trap rejection
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&outside_dir, dst_dir.join("\u{FF0E}\u{FF0E}")).unwrap();
            let r_dl = app
                .clone()
                .oneshot(post_json(
                    "/api/fm/copy",
                    json!({
                        "src_medium": "gdrive",
                        "src_drive_id": "drv-ro",
                        "item_ids": ["node-trav-dir"],
                        "dst_medium": "local",
                        "dst_path": dst_dir.to_string_lossy()
                    }),
                ))
                .await
                .unwrap();
            assert_eq!(r_dl.status(), StatusCode::OK);
            let dl_bytes = axum::body::to_bytes(r_dl.into_body(), 1024 * 64)
                .await
                .unwrap();
            let dl_body: serde_json::Value = serde_json::from_slice(&dl_bytes).unwrap();
            assert!(dl_body["failed"].as_u64().unwrap_or(0) >= 1);
        }

        // 7. Locked cloud writes all return 403 FORBIDDEN
        let locked_calls = vec![
            (
                "cloud mkdir",
                post_json(
                    "/api/fm/mkdir",
                    json!({
                        "medium": "gdrive",
                        "drive_id": "drv-ro",
                        "parent_id": "drv-ro",
                        "name": "LockedDir"
                    }),
                ),
            ),
            (
                "cloud rename",
                post_json(
                    "/api/fm/rename",
                    json!({
                        "medium": "gdrive",
                        "drive_id": "drv-ro",
                        "item_id": "node-ro-1",
                        "new_name": "new.nfo"
                    }),
                ),
            ),
            (
                "cloud batch-rename",
                post_json(
                    "/api/fm/batch-rename/execute",
                    json!({
                        "medium": "gdrive",
                        "drive_id": "drv-ro",
                        "items": [{
                            "id": "node-ro-1",
                            "parent_id": "drv-ro",
                            "old_name": "movie.nfo",
                            "new_name": "movie2.nfo",
                            "is_dir": false,
                            "changed": true,
                            "conflict": null
                        }]
                    }),
                ),
            ),
            (
                "cloud delete",
                post_json(
                    "/api/fm/delete",
                    json!({
                        "medium": "gdrive",
                        "drive_id": "drv-ro",
                        "item_ids": ["node-ro-1"]
                    }),
                ),
            ),
            (
                "gdrive->gdrive copy",
                post_json(
                    "/api/fm/copy",
                    json!({
                        "src_medium": "gdrive",
                        "src_drive_id": "drv-ro",
                        "item_ids": ["node-ro-1"],
                        "dst_medium": "gdrive",
                        "dst_drive_id": "drv-ro",
                        "dst_folder_id": "drv-ro"
                    }),
                ),
            ),
            (
                "gdrive->gdrive move",
                post_json(
                    "/api/fm/move",
                    json!({
                        "src_medium": "gdrive",
                        "src_drive_id": "drv-ro",
                        "item_ids": ["node-ro-1"],
                        "dst_medium": "gdrive",
                        "dst_drive_id": "drv-ro",
                        "dst_folder_id": "drv-ro"
                    }),
                ),
            ),
            (
                "cloud save-content",
                put_json(
                    "/api/fm/file-content",
                    json!({
                        "medium": "gdrive",
                        "drive_id": "drv-ro",
                        "item_id": "node-ro-1",
                        "content": "blocked"
                    }),
                ),
            ),
            (
                "local->gdrive upload",
                post_json(
                    "/api/fm/copy",
                    json!({
                        "src_medium": "local",
                        "item_ids": [src_file.to_string_lossy()],
                        "dst_medium": "gdrive",
                        "dst_drive_id": "drv-ro",
                        "dst_folder_id": "drv-ro"
                    }),
                ),
            ),
            (
                "gdrive->gdrive cross-drive move with empty src_drive_id",
                post_json(
                    "/api/fm/move",
                    json!({
                        "src_medium": "gdrive",
                        "src_drive_id": "",
                        "item_ids": ["node-ro-1"],
                        "dst_medium": "gdrive",
                        "dst_drive_id": "drv-rw",
                        "dst_folder_id": "drv-rw"
                    }),
                ),
            ),
            (
                "gdrive->gdrive cross-drive delete_source with spoofed src_drive_id",
                post_json(
                    "/api/fm/copy",
                    json!({
                        "src_medium": "gdrive",
                        "src_drive_id": "drv-rw",
                        "item_ids": ["node-ro-1"],
                        "dst_medium": "gdrive",
                        "dst_drive_id": "drv-rw",
                        "dst_folder_id": "drv-rw",
                        "delete_source": true
                    }),
                ),
            ),
        ];

        for (label, req) in locked_calls {
            let r = app.clone().oneshot(req).await.unwrap();
            assert_eq!(
                r.status(),
                StatusCode::FORBIDDEN,
                "{} must return 403 FORBIDDEN when read_only_lock=true",
                label
            );
        }
    }

    #[tokio::test]
    async fn test_healthz_and_readyz_unauthenticated_draining_and_db_failure() {
        let tmp = tempfile::TempDir::new().unwrap();
        let db_path = tmp.path().join("health_probe.db");
        let db = crate::db::Database::open(&db_path).unwrap();
        let mut cfg = db.load_config().unwrap();
        cfg.auth.enabled = true;
        cfg.auth.api_token = "super-secret-api-token".to_string();
        db.save_config(&cfg).await.unwrap();

        let coord = SyncCoordinator::new(
            db,
            GoogleDriveHub::new("", 4.0).unwrap(),
            IntegrationDispatcher::new().unwrap(),
        );
        let (shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
        let state = ApiState {
            coord,
            webhook_debouncer: Arc::new(Mutex::new(HashMap::new())),
            webhook_tasks: Arc::new(Mutex::new(tokio::task::JoinSet::new())),
            oauth_states: Arc::new(Mutex::new(HashMap::new())),
            allowed_local_roots: Vec::new(),
            auth_sessions: Arc::new(Mutex::new(HashMap::new())),
            login_rate_limiter: Arc::new(Mutex::new(LoginRateLimiter::new())),
            login_verify_semaphore: Arc::new(tokio::sync::Semaphore::new(LOGIN_VERIFY_CONCURRENCY)),
            metrics_handle: crate::metrics::install_prometheus_recorder()
                .expect("install test prometheus recorder"),
            metrics_overrides: MetricsRuntimeOverrides::default(),
            import_root: tmp.path().to_path_buf(),
            sync_all_semaphore: Arc::new(tokio::sync::Semaphore::new(
                SYNC_ALL_INCREMENTAL_CONCURRENCY,
            )),
            workflow_webhook_semaphore: Arc::new(tokio::sync::Semaphore::new(
                WORKFLOW_WEBHOOK_ASYNC_CONCURRENCY,
            )),
            blocking_fs_semaphore: Arc::new(tokio::sync::Semaphore::new(BLOCKING_FS_CONCURRENCY)),
            shutdown_rx,
        };
        let mut app = build_router(state);

        // 1. Unauthenticated /healthz and /readyz return 200 even when auth is enabled.
        let health_resp = tower::Service::call(
            &mut app,
            Request::builder()
                .method("GET")
                .uri("/healthz")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
        assert_eq!(health_resp.status(), StatusCode::OK);
        let health_body = read_json_body(health_resp).await;
        assert_eq!(health_body["status"], "ok");

        let ready_resp = tower::Service::call(
            &mut app,
            Request::builder()
                .method("GET")
                .uri("/readyz")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
        assert_eq!(ready_resp.status(), StatusCode::OK);
        let ready_body = read_json_body(ready_resp).await;
        assert_eq!(ready_body["status"], "ready");

        // Protected API must still reject unauthenticated requests.
        let status_unauth = tower::Service::call(
            &mut app,
            Request::builder()
                .method("GET")
                .uri("/api/system/status")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
        assert_eq!(status_unauth.status(), StatusCode::UNAUTHORIZED);

        // 2. Flipping shutdown immediately causes /readyz -> 503 while /healthz remains 200.
        shutdown_tx.send(true).unwrap();
        let draining_resp = tower::Service::call(
            &mut app,
            Request::builder()
                .method("GET")
                .uri("/readyz")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
        assert_eq!(draining_resp.status(), StatusCode::SERVICE_UNAVAILABLE);
        let draining_body = read_json_body(draining_resp).await;
        assert_eq!(draining_body["status"], "draining");

        let health_during_drain = tower::Service::call(
            &mut app,
            Request::builder()
                .method("GET")
                .uri("/healthz")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
        assert_eq!(health_during_drain.status(), StatusCode::OK);

        // 3. When SQLite check fails, /readyz returns 503 without leaking paths or secrets.
        shutdown_tx.send(false).unwrap();
        let raw_conn = rusqlite::Connection::open(&db_path).unwrap();
        raw_conn.execute("DROP TABLE app_kv", []).unwrap();
        drop(raw_conn);

        let unready_resp = tower::Service::call(
            &mut app,
            Request::builder()
                .method("GET")
                .uri("/readyz")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
        assert_eq!(unready_resp.status(), StatusCode::SERVICE_UNAVAILABLE);
        let unready_bytes = axum::body::to_bytes(unready_resp.into_body(), usize::MAX)
            .await
            .unwrap();
        let unready_text = String::from_utf8_lossy(&unready_bytes);
        assert!(
            !unready_text.contains("health_probe.db") && !unready_text.contains("super-secret"),
            "unready response must not leak DB paths or secrets: {}",
            unready_text
        );
        let unready_json: serde_json::Value = serde_json::from_slice(&unready_bytes).unwrap();
        assert_eq!(unready_json["status"], "unready");
    }

    #[tokio::test]
    async fn test_system_status_reports_degraded_on_db_error() {
        let tmp = tempfile::TempDir::new().unwrap();
        let db_path = tmp.path().join("status_degraded.db");
        let db = crate::db::Database::open(&db_path).unwrap();
        let mut cfg = db.load_config().unwrap();
        cfg.auth.enabled = true;
        cfg.auth.api_token = "status-test-token".to_string();
        db.save_config(&cfg).await.unwrap();

        let coord = SyncCoordinator::new(
            db,
            GoogleDriveHub::new("", 4.0).unwrap(),
            IntegrationDispatcher::new().unwrap(),
        );
        let (_shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
        let state = ApiState {
            coord,
            webhook_debouncer: Arc::new(Mutex::new(HashMap::new())),
            webhook_tasks: Arc::new(Mutex::new(tokio::task::JoinSet::new())),
            oauth_states: Arc::new(Mutex::new(HashMap::new())),
            allowed_local_roots: Vec::new(),
            auth_sessions: Arc::new(Mutex::new(HashMap::new())),
            login_rate_limiter: Arc::new(Mutex::new(LoginRateLimiter::new())),
            login_verify_semaphore: Arc::new(tokio::sync::Semaphore::new(LOGIN_VERIFY_CONCURRENCY)),
            metrics_handle: crate::metrics::install_prometheus_recorder()
                .expect("install test prometheus recorder"),
            metrics_overrides: MetricsRuntimeOverrides::default(),
            import_root: tmp.path().to_path_buf(),
            sync_all_semaphore: Arc::new(tokio::sync::Semaphore::new(
                SYNC_ALL_INCREMENTAL_CONCURRENCY,
            )),
            workflow_webhook_semaphore: Arc::new(tokio::sync::Semaphore::new(
                WORKFLOW_WEBHOOK_ASYNC_CONCURRENCY,
            )),
            blocking_fs_semaphore: Arc::new(tokio::sync::Semaphore::new(BLOCKING_FS_CONCURRENCY)),
            shutdown_rx,
        };
        let mut app = build_router(state);

        // Healthy SQLite -> 200 online.
        let ok_resp = tower::Service::call(
            &mut app,
            Request::builder()
                .method("GET")
                .uri("/api/system/status")
                .header(header::AUTHORIZATION, "Bearer status-test-token")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
        assert_eq!(ok_resp.status(), StatusCode::OK);
        let ok_body = read_json_body(ok_resp).await;
        assert_eq!(ok_body["status"], "online");
        assert_eq!(ok_body["db_ok"], true);

        // Drop sync_history so count_completed_runs() returns Err.
        let raw_conn = rusqlite::Connection::open(&db_path).unwrap();
        raw_conn.execute("DROP TABLE sync_history", []).unwrap();
        drop(raw_conn);

        let degraded_resp = tower::Service::call(
            &mut app,
            Request::builder()
                .method("GET")
                .uri("/api/system/status")
                .header(header::AUTHORIZATION, "Bearer status-test-token")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
        assert_eq!(degraded_resp.status(), StatusCode::SERVICE_UNAVAILABLE);
        let degraded_body = read_json_body(degraded_resp).await;
        assert_eq!(degraded_body["status"], "degraded");
        assert_eq!(degraded_body["db_ok"], false);
        assert!(degraded_body["error"].is_string());
    }

    #[tokio::test]
    async fn test_gd_webhook_debouncer_drains_promptly_on_shutdown() {
        let tmp = tempfile::TempDir::new().unwrap();
        let db = crate::db::Database::open(&tmp.path().join("webhook_drain.db")).unwrap();
        let mut cfg = db.load_config().unwrap();
        cfg.server.debounce_seconds = 60;
        cfg.server.gd_webhook_secret = "wh-secret".to_string();
        db.save_config(&cfg).await.unwrap();

        db.upsert_drive(&DriveRecord {
            drive_id: "drv-wh-1".to_string(),
            account_id: "acc-1".to_string(),
            watch_account_id: String::new(),
            pool_id: String::new(),
            pull_concurrency_mode: "auto".to_string(),
            pull_concurrency: 0,
            pull_stream_cap: 0,
            pull_calibrated_at: None,
            drive_name: "Webhook Drive".to_string(),
            remark: String::new(),
            is_team_drive: true,
            start_page_token: "1".to_string(),
            watch_channel_id: "chan-drain-1".to_string(),
            watch_resource_id: "res-1".to_string(),
            watch_expiration: None,
            total_nodes: 0,
            last_full_sync_at: None,
            last_inc_sync_at: None,
        })
        .await
        .unwrap();

        let coord = SyncCoordinator::new(
            db,
            GoogleDriveHub::new("", 4.0).unwrap(),
            IntegrationDispatcher::new().unwrap(),
        );
        let (shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
        let webhook_debouncer = Arc::new(Mutex::new(HashMap::new()));
        let webhook_tasks = Arc::new(Mutex::new(tokio::task::JoinSet::new()));
        let state = ApiState {
            coord,
            webhook_debouncer: Arc::clone(&webhook_debouncer),
            webhook_tasks: Arc::clone(&webhook_tasks),
            oauth_states: Arc::new(Mutex::new(HashMap::new())),
            allowed_local_roots: Vec::new(),
            auth_sessions: Arc::new(Mutex::new(HashMap::new())),
            login_rate_limiter: Arc::new(Mutex::new(LoginRateLimiter::new())),
            login_verify_semaphore: Arc::new(tokio::sync::Semaphore::new(LOGIN_VERIFY_CONCURRENCY)),
            metrics_handle: crate::metrics::install_prometheus_recorder()
                .expect("install test prometheus recorder"),
            metrics_overrides: MetricsRuntimeOverrides::default(),
            import_root: tmp.path().to_path_buf(),
            sync_all_semaphore: Arc::new(tokio::sync::Semaphore::new(
                SYNC_ALL_INCREMENTAL_CONCURRENCY,
            )),
            workflow_webhook_semaphore: Arc::new(tokio::sync::Semaphore::new(
                WORKFLOW_WEBHOOK_ASYNC_CONCURRENCY,
            )),
            blocking_fs_semaphore: Arc::new(tokio::sync::Semaphore::new(BLOCKING_FS_CONCURRENCY)),
            shutdown_rx,
        };
        let mut app = build_router(state);

        // Trigger webhook -> spawns debouncer sleeping for 60s.
        let resp = tower::Service::call(
            &mut app,
            Request::builder()
                .method("POST")
                .uri("/gd-webhook")
                .header("x-goog-resource-state", "change")
                .header("x-goog-channel-id", "chan-drain-1")
                .header("x-goog-channel-token", "wh-secret")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        assert!(webhook_debouncer.lock().contains_key("drv-wh-1"));
        assert_eq!(webhook_tasks.lock().len(), 1);

        // Trigger shutdown -> debouncer must wake and exit well before 60s, cleaning up map.
        shutdown_tx.send(true).unwrap();
        let mut tasks = std::mem::take(&mut *webhook_tasks.lock());
        tokio::time::timeout(Duration::from_secs(2), async {
            while tasks.join_next().await.is_some() {}
        })
        .await
        .expect("webhook debouncer should exit promptly on shutdown signal");
        assert!(!webhook_debouncer.lock().contains_key("drv-wh-1"));

        // Further webhooks during shutdown are rejected with 503.
        let resp_after = tower::Service::call(
            &mut app,
            Request::builder()
                .method("POST")
                .uri("/gd-webhook")
                .header("x-goog-resource-state", "change")
                .header("x-goog-channel-id", "chan-drain-1")
                .header("x-goog-channel-token", "wh-secret")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
        assert_eq!(resp_after.status(), StatusCode::SERVICE_UNAVAILABLE);
    }

    #[tokio::test]
    async fn test_pool_accounts_bounds_probe_concurrency() {
        use rsa::pkcs8::EncodePrivateKey;
        use rsa::RsaPrivateKey;
        use std::sync::atomic::{AtomicUsize, Ordering};
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let in_flight = Arc::new(AtomicUsize::new(0));
        let max_seen = Arc::new(AtomicUsize::new(0));
        let total_hits = Arc::new(AtomicUsize::new(0));

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind mock oauth token server");
        let addr = listener.local_addr().expect("mock oauth addr");

        let in_flight_srv = Arc::clone(&in_flight);
        let max_seen_srv = Arc::clone(&max_seen);
        let total_hits_srv = Arc::clone(&total_hits);
        let server_task = tokio::spawn(async move {
            loop {
                let Ok((mut stream, _)) = listener.accept().await else {
                    break;
                };
                let in_flight_c = Arc::clone(&in_flight_srv);
                let max_seen_c = Arc::clone(&max_seen_srv);
                let total_hits_c = Arc::clone(&total_hits_srv);
                tokio::spawn(async move {
                    let cur = in_flight_c.fetch_add(1, Ordering::SeqCst) + 1;
                    max_seen_c.fetch_max(cur, Ordering::SeqCst);
                    let hit = total_hits_c.fetch_add(1, Ordering::SeqCst) + 1;

                    let mut buf = [0u8; 4096];
                    let _ = tokio::time::timeout(Duration::from_millis(200), stream.read(&mut buf))
                        .await;

                    tokio::time::sleep(Duration::from_millis(60)).await;

                    let body = format!(r#"{{"access_token":"pool_tok_{}"}}"#, hit);
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        body.len(),
                        body
                    );
                    let _ = stream.write_all(resp.as_bytes()).await;
                    let _ = stream.shutdown().await;
                    in_flight_c.fetch_sub(1, Ordering::SeqCst);
                });
            }
        });

        let tmp = tempfile::tempdir().expect("tempdir");
        let mut cfg = AppConfig::default();
        cfg.auth.enabled = true;
        cfg.auth.api_token = "pool-probe-admin-token".into();
        let state = build_test_api_state(tmp.path(), &cfg);

        // Generate one RSA key and reuse it across 24 distinct Service Account records
        // (> POOL_ACCOUNT_TEST_CONCURRENCY = 16) to trigger queueing under the semaphore.
        let mut rng = rand::thread_rng();
        let pk = RsaPrivateKey::new(&mut rng, 2048).expect("generate test RSA key");
        let pem = pk
            .to_pkcs8_pem(rsa::pkcs8::LineEnding::LF)
            .expect("encode PKCS#8 PEM")
            .to_string();

        state
            .coord
            .gdrive
            .set_test_token_uri_override(format!("http://{}/token", addr));

        let account_count = POOL_ACCOUNT_TEST_CONCURRENCY + 8;
        let mut account_ids = Vec::with_capacity(account_count);
        for i in 0..account_count {
            let acc_id = format!("sa-probe-bound-{}", i);
            let acc = GoogleAccount {
                id: acc_id.clone(),
                name: format!("SA Probe {}", i),
                email: format!("sa-probe-{}@demo.iam.gserviceaccount.com", i),
                auth_type: GoogleAuthType::ServiceAccount,
                client_id: String::new(),
                client_secret: String::new(),
                refresh_token: String::new(),
                sa_private_key: pem.clone(),
                sa_project_id: "proj-test".to_string(),
                sa_token_uri: String::new(),
                qps_limit: None,
                enabled: true,
                read_only_lock: true,
                oauth_scopes: String::new(),
                created_at: Utc::now(),
            };
            state
                .coord
                .db
                .upsert_account(&acc)
                .await
                .expect("insert test SA account");
            account_ids.push(acc_id);
        }

        let pool = AccountPool {
            id: "pool-bounded-probe".to_string(),
            name: "Bounded Probe Pool".to_string(),
            description: String::new(),
            account_ids,
            strategy: PoolScheduleStrategy::LeastInflight,
            max_concurrency: 16,
            cooldown_base_secs: 30,
            created_at: Utc::now(),
        };
        state
            .coord
            .db
            .upsert_pool(&pool)
            .await
            .expect("insert test pool");

        let mut app = build_router(state.clone());
        let req = Request::builder()
            .method("POST")
            .uri("/api/pools/pool-bounded-probe/test")
            .header(header::AUTHORIZATION, "Bearer pool-probe-admin-token")
            .body(Body::empty())
            .expect("build pool test request");

        let resp = tower::Service::call(&mut app, req)
            .await
            .expect("call POST /api/pools/:id/test");
        assert_eq!(resp.status(), StatusCode::OK);

        let body = read_json_body(resp).await;
        assert_eq!(body["pool_id"], "pool-bounded-probe");
        assert_eq!(body["total"], account_count);
        assert_eq!(body["ok_count"], account_count);
        assert_eq!(total_hits.load(Ordering::SeqCst), account_count);

        let observed_max = max_seen.load(Ordering::SeqCst);
        assert!(
            observed_max <= POOL_ACCOUNT_TEST_CONCURRENCY,
            "concurrent pool probe token refreshes ({}) must not exceed POOL_ACCOUNT_TEST_CONCURRENCY ({})",
            observed_max,
            POOL_ACCOUNT_TEST_CONCURRENCY
        );
        assert!(
            observed_max >= 2,
            "pool probe should execute concurrently (observed max {})",
            observed_max
        );
        assert_eq!(in_flight.load(Ordering::SeqCst), 0);

        server_task.abort();
    }

    fn sample_valid_sync_task(strm_dir: &Path) -> SyncTask {
        SyncTask {
            id: "task-valid-1".into(),
            name: "Movies Sync".into(),
            enabled: true,
            drive_id: "drive-1".into(),
            cloud_monitor_path: "/Movies".into(),
            cloud_monitor_folder_id: "folder-1".into(),
            local_mount_root: String::new(),
            strm_output_dir: strm_dir.to_string_lossy().to_string(),
            folder_mappings: vec![TaskFolderMapping {
                cloud_path: "/Movies/4K".into(),
                cloud_folder_id: "folder-4k".into(),
                strm_sub_dir: "Movies/4K".into(),
                local_mount_path: String::new(),
            }],
            mount_check_group_id: String::new(),
            realtime_webhook_enabled: false,
            poll_interval_seconds: 300,
            full_sync_interval_hours: 24,
            num_threads: 4,
            meta_download_cap: 8,
            meta_upload_streams: 2,
            meta_upload_cap: 4,
            strm_mode: StrmMode::Cloud,
            cloud_link_type: CloudLinkType::Cd2,
            cloud_base_url: "http://127.0.0.1:19798".into(),
            cloud_url_suffix: String::new(),
            strm_strip_prefix: String::new(),
            strm_exts: "mkv;mp4".into(),
            min_video_size_mb: 10,
            exclude_keywords: "sample".into(),
            skip_bdmv_fragments: true,
            force_overwrite_strm: false,
            download_missing_meta: true,
            meta_download_source: MetaDownloadSource::DriveApi,
            meta_exts: "nfo;jpg".into(),
            conflict_policy: MetaConflictPolicy::CloudOverwrite,
            local_only_policy: MetaLocalOnlyPolicy::KeepLocal,
            upload_meta_whitelist: "nfo;srt".into(),
            enable_paired_orphan_gc: true,
            protect_subtitles_on_delete: false,
            clean_empty_folders: true,
            direct_folder_delete_fastpath: true,
            circuit_breaker_enabled: true,
            max_delete_count: 100,
            max_delete_ratio: 0.25,
            last_run_at: None,
            last_status: String::new(),
        }
    }

    #[tokio::test]
    async fn test_http_protected_vs_public_routes_and_auth_failure_modes() {
        use tower::ServiceExt;

        let (_tmp, db, app) = build_test_app();
        let cfg = db.load_config().unwrap();
        let token = cfg.auth.api_token.clone();
        assert!(cfg.auth.enabled);

        // Protected routes reject missing auth, wrong Bearer token, and non-Bearer schemes with 401
        for uri in [
            "/api/config",
            "/api/overview",
            "/api/tasks",
            "/api/drives",
            "/api/workflows",
            "/api/logs",
            "/api/system/status",
        ] {
            let unauth = app
                .clone()
                .oneshot(Request::builder().uri(uri).body(Body::empty()).unwrap())
                .await
                .unwrap();
            assert_eq!(
                unauth.status(),
                StatusCode::UNAUTHORIZED,
                "unauthenticated GET {} must return 401",
                uri
            );

            let wrong_bearer = app
                .clone()
                .oneshot(
                    Request::builder()
                        .uri(uri)
                        .header(header::AUTHORIZATION, "Bearer wrong-token")
                        .body(Body::empty())
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(
                wrong_bearer.status(),
                StatusCode::UNAUTHORIZED,
                "wrong Bearer token on GET {} must return 401",
                uri
            );

            let malformed_scheme = app
                .clone()
                .oneshot(
                    Request::builder()
                        .uri(uri)
                        .header(header::AUTHORIZATION, format!("Basic {}", token))
                        .body(Body::empty())
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(
                malformed_scheme.status(),
                StatusCode::UNAUTHORIZED,
                "non-Bearer auth scheme on GET {} must return 401",
                uri
            );

            let valid = app
                .clone()
                .oneshot(
                    Request::builder()
                        .uri(uri)
                        .header(header::AUTHORIZATION, format!("Bearer {}", token))
                        .body(Body::empty())
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(
                valid.status(),
                StatusCode::OK,
                "valid Bearer token on GET {} must return 200",
                uri
            );
        }

        // Public routes remain reachable without API Bearer auth
        let status_resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/api/auth/status")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(status_resp.status(), StatusCode::OK);

        let oauth_resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/api/oauth/callback?code=abc&state=unknown")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(oauth_resp.status(), StatusCode::BAD_REQUEST);

        let emby_resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/webhook/emby")
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from("{}"))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(emby_resp.status(), StatusCode::FORBIDDEN);

        let gd_resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/gd-webhook")
                    .header("X-Goog-Channel-Token", "wrong")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(gd_resp.status(), StatusCode::FORBIDDEN);

        // Empty configured api_token with auth enabled must fail closed with 401
        let mut empty_tok_cfg = cfg;
        empty_tok_cfg.auth.api_token.clear();
        db.save_config(&empty_tok_cfg).await.unwrap();
        let empty_tok_resp = app
            .oneshot(
                Request::builder()
                    .uri("/api/config")
                    .header(header::AUTHORIZATION, "Bearer ")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(empty_tok_resp.status(), StatusCode::UNAUTHORIZED);
    }

    #[tokio::test]
    async fn test_auth_status_omits_username_for_unauthenticated_callers() {
        use tower::ServiceExt;

        let (_tmp, db, app) = build_test_app();
        let mut cfg = db.load_config().unwrap();
        cfg.auth.enabled = true;
        cfg.auth.username = "ops-admin-canary".to_string();
        cfg.auth.password = hash_password("StatusCheckPass1!");
        db.save_config(&cfg).await.unwrap();
        let token = cfg.auth.api_token.clone();

        // 1. Unauthenticated caller receives auth_enabled: true without username
        let unauth_resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/api/auth/status")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(unauth_resp.status(), StatusCode::OK);
        let unauth_body = read_json_body(unauth_resp).await;
        assert_eq!(unauth_body["auth_enabled"], true);
        assert!(
            unauth_body.get("username").is_none(),
            "unauthenticated /api/auth/status must omit username, got: {}",
            unauth_body
        );

        // 2. Invalid Bearer token and invalid session cookie still omit username
        let bad_bearer_resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/api/auth/status")
                    .header(header::AUTHORIZATION, "Bearer wrong-token")
                    .header(header::COOKIE, "strmflow_session=invalid-session")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(bad_bearer_resp.status(), StatusCode::OK);
        let bad_bearer_body = read_json_body(bad_bearer_resp).await;
        assert_eq!(bad_bearer_body["auth_enabled"], true);
        assert!(bad_bearer_body.get("username").is_none());

        // 3. Valid Bearer token receives username
        let bearer_resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/api/auth/status")
                    .header(header::AUTHORIZATION, format!("Bearer {}", token))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(bearer_resp.status(), StatusCode::OK);
        let bearer_body = read_json_body(bearer_resp).await;
        assert_eq!(bearer_body["auth_enabled"], true);
        assert_eq!(bearer_body["username"], "ops-admin-canary");

        // 4. Valid session cookie receives username
        let login_resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/auth/login")
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(
                        r#"{"username":"ops-admin-canary","password":"StatusCheckPass1!"}"#,
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(login_resp.status(), StatusCode::OK);
        let cookie_pair = login_resp
            .headers()
            .get(header::SET_COOKIE)
            .and_then(|v| v.to_str().ok())
            .expect("Set-Cookie header expected")
            .split(';')
            .next()
            .unwrap()
            .to_string();

        let cookie_resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/api/auth/status")
                    .header(header::COOKIE, &cookie_pair)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(cookie_resp.status(), StatusCode::OK);
        let cookie_body = read_json_body(cookie_resp).await;
        assert_eq!(cookie_body["auth_enabled"], true);
        assert_eq!(cookie_body["username"], "ops-admin-canary");

        // 5. Empty configured api_token fails closed and omits username
        let mut empty_tok_cfg = cfg.clone();
        empty_tok_cfg.auth.api_token.clear();
        db.save_config(&empty_tok_cfg).await.unwrap();
        let empty_tok_resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/api/auth/status")
                    .header(header::AUTHORIZATION, "Bearer ")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(empty_tok_resp.status(), StatusCode::OK);
        let empty_tok_body = read_json_body(empty_tok_resp).await;
        assert_eq!(empty_tok_body["auth_enabled"], true);
        assert!(empty_tok_body.get("username").is_none());

        // 6. When auth.enabled is false, username is included without credentials
        let mut disabled_cfg = cfg;
        disabled_cfg.auth.enabled = false;
        db.save_config(&disabled_cfg).await.unwrap();
        let disabled_resp = app
            .oneshot(
                Request::builder()
                    .uri("/api/auth/status")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(disabled_resp.status(), StatusCode::OK);
        let disabled_body = read_json_body(disabled_resp).await;
        assert_eq!(disabled_body["auth_enabled"], false);
        assert_eq!(disabled_body["username"], "ops-admin-canary");
    }

    #[tokio::test]
    async fn test_http_query_token_rejected_and_session_cookie_for_browser_routes() {
        use tower::ServiceExt;

        let (_tmp, db, app) = build_test_app();
        let mut cfg = db.load_config().unwrap();
        cfg.auth.enabled = true;
        cfg.auth.username = "admin".to_string();
        cfg.auth.password = hash_password("QueryCookieTest1!");
        db.save_config(&cfg).await.unwrap();
        let token = cfg.auth.api_token.clone();

        // Query-string ?token=<valid> must be rejected across all protected routes and methods
        for (method, uri) in [
            ("GET", format!("/api/config?token={}", token)),
            ("GET", format!("/api/overview?token={}", token)),
            ("PUT", format!("/api/config?token={}", token)),
            ("POST", format!("/api/tasks?token={}", token)),
            ("GET", format!("/api/events?token={}", token)),
            (
                "GET",
                format!("/api/emby/poster/missing-srv/item1?token={}", token),
            ),
            ("GET", format!("/api/fm/raw?token={}", token)),
        ] {
            let resp = app
                .clone()
                .oneshot(
                    Request::builder()
                        .method(method)
                        .uri(&uri)
                        .header(header::CONTENT_TYPE, "application/json")
                        .body(Body::from("{}"))
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(
                resp.status(),
                StatusCode::UNAUTHORIZED,
                "{} {} must reject query token auth",
                method,
                uri
            );
        }

        // Log in to obtain an HttpOnly session cookie for browser routes
        let login_resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/auth/login")
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(
                        json!({ "username": "admin", "password": "QueryCookieTest1!" }).to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(login_resp.status(), StatusCode::OK);
        let session_cookie = login_resp
            .headers()
            .get(header::SET_COOKIE)
            .and_then(|v| v.to_str().ok())
            .expect("login should set HttpOnly session cookie")
            .split(';')
            .next()
            .unwrap()
            .to_string();

        // Browser GET routes authenticate via HttpOnly session cookie and reject invalid cookies
        let events_ok = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/api/events")
                    .header(header::COOKIE, &session_cookie)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(events_ok.status(), StatusCode::OK);
        let ctype = events_ok
            .headers()
            .get(header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or_default();
        assert!(
            ctype.contains("text/event-stream"),
            "SSE endpoint should return text/event-stream, got {}",
            ctype
        );

        let events_bad = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/api/events")
                    .header(header::COOKIE, "strmflow_session=invalid-session")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(events_bad.status(), StatusCode::UNAUTHORIZED);

        // Poster proxy passes auth middleware with valid session cookie (returns 404 for unknown server)
        let poster_ok = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/api/emby/poster/missing-srv/item1")
                    .header(header::COOKIE, &session_cookie)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(poster_ok.status(), StatusCode::NOT_FOUND);

        let poster_bad = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/api/emby/poster/missing-srv/item1")
                    .header(header::COOKIE, "strmflow_session=invalid-session")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(poster_bad.status(), StatusCode::UNAUTHORIZED);

        // /api/fm/raw passes auth middleware with valid session cookie (returns 400 for missing params)
        let fm_raw_ok = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/api/fm/raw")
                    .header(header::COOKIE, &session_cookie)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(fm_raw_ok.status(), StatusCode::BAD_REQUEST);

        let fm_raw_bad = app
            .oneshot(
                Request::builder()
                    .uri("/api/fm/raw")
                    .header(header::COOKIE, "strmflow_session=invalid-session")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(fm_raw_bad.status(), StatusCode::UNAUTHORIZED);
    }

    #[tokio::test]
    async fn test_http_webhooks_fail_closed_on_config_error_and_secret_mismatch() {
        use tower::ServiceExt;

        let (_tmp, db, app) = build_test_app();
        let valid_cfg = db.load_config().unwrap();

        // Corrupt config: both webhooks must fail closed with 503
        db.corrupt_kv_for_test("config", "{broken-json").unwrap();

        let emby_503 = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/webhook/emby?token=any")
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(
                        r#"{"Event":"library.deleted","Item":{"Name":"X","Path":"/tmp/a.strm"}}"#,
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(emby_503.status(), StatusCode::SERVICE_UNAVAILABLE);

        let gd_503 = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/gd-webhook")
                    .header("X-Goog-Channel-Token", "any")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(gd_503.status(), StatusCode::SERVICE_UNAVAILABLE);

        // Restore valid config: GD webhook enforces secret with 403 and returns 204 for unknown channel
        db.save_config(&valid_cfg).await.unwrap();

        let gd_403 = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/gd-webhook")
                    .header("X-Goog-Channel-Token", "wrong-secret")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(gd_403.status(), StatusCode::FORBIDDEN);

        // Missing or whitespace-only channel token must fail closed with 403
        for bad_token in [None, Some(""), Some("   ")] {
            let mut req = Request::builder()
                .method("POST")
                .uri("/gd-webhook")
                .header("X-Goog-Channel-Id", "chan-1")
                .header("X-Goog-Resource-State", "sync");
            if let Some(tok) = bad_token {
                req = req.header("X-Goog-Channel-Token", tok);
            }
            let resp = app
                .clone()
                .oneshot(req.body(Body::empty()).unwrap())
                .await
                .unwrap();
            assert_eq!(resp.status(), StatusCode::FORBIDDEN);
        }

        // Empty or whitespace-only configured gd_webhook_secret must fail closed with 403
        for empty_secret in ["", "   "] {
            let mut empty_cfg = valid_cfg.clone();
            empty_cfg.server.gd_webhook_secret = empty_secret.to_string();
            db.save_config(&empty_cfg).await.unwrap();

            for token_header in [None, Some(""), Some("   "), Some("any-token")] {
                let mut req = Request::builder()
                    .method("POST")
                    .uri("/gd-webhook")
                    .header("X-Goog-Channel-Id", "chan-1")
                    .header("X-Goog-Resource-State", "sync");
                if let Some(tok) = token_header {
                    req = req.header("X-Goog-Channel-Token", tok);
                }
                let resp = app
                    .clone()
                    .oneshot(req.body(Body::empty()).unwrap())
                    .await
                    .unwrap();
                assert_eq!(resp.status(), StatusCode::FORBIDDEN);
            }
        }

        // Restore valid config: matching secret still succeeds with 204 for unknown channel
        db.save_config(&valid_cfg).await.unwrap();

        let gd_204 = app
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/gd-webhook")
                    .header("X-Goog-Channel-Token", &valid_cfg.server.gd_webhook_secret)
                    .header("X-Goog-Channel-Id", "unknown-channel")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(gd_204.status(), StatusCode::NO_CONTENT);
    }

    #[test]
    fn test_merge_preserved_config_secrets_regenerates_empty_gd_webhook_secret() {
        let mut existing = AppConfig::default();
        existing.server.gd_webhook_secret.clear();
        let mut incoming = AppConfig::default();
        incoming.server.gd_webhook_secret.clear();

        let merged = merge_preserved_config_secrets(incoming, &existing);
        assert!(
            !merged.server.gd_webhook_secret.trim().is_empty(),
            "empty gd_webhook_secret in both incoming and existing must be regenerated"
        );
        assert_eq!(merged.server.gd_webhook_secret.len(), 32);

        // Whitespace-only secrets must also be regenerated
        let mut existing_ws = AppConfig::default();
        existing_ws.server.gd_webhook_secret = "   ".to_string();
        let mut incoming_ws = AppConfig::default();
        incoming_ws.server.gd_webhook_secret = " \t ".to_string();

        let merged_ws = merge_preserved_config_secrets(incoming_ws, &existing_ws);
        assert!(
            !merged_ws.server.gd_webhook_secret.trim().is_empty(),
            "whitespace-only gd_webhook_secret must be regenerated"
        );
        assert_eq!(merged_ws.server.gd_webhook_secret.len(), 32);
    }

    #[tokio::test]
    async fn test_http_put_config_validation_rejects_invalid_bounds_urls_and_paths() {
        use tower::ServiceExt;

        let (_tmp, db, app) = build_test_app();
        let base_cfg = db.load_config().unwrap();
        let token = base_cfg.auth.api_token.clone();

        type ConfigMutator = fn(&mut AppConfig);
        let invalid_cases: Vec<(&str, ConfigMutator)> = vec![
            ("qps_limit too low", |c| c.google.qps_limit = 0.0),
            ("qps_limit too high", |c| c.google.qps_limit = 5000.0),
            ("debounce_seconds out of bounds", |c| {
                c.server.debounce_seconds = 100_000
            }),
            ("rclone_wait_seconds out of bounds", |c| {
                c.server.rclone_wait_seconds = 10_000
            }),
            ("log_max_size_mb zero", |c| c.logging.log_max_size_mb = 0),
            ("retention_days zero", |c| c.logging.retention_days = 0),
            ("public_url invalid scheme", |c| {
                c.server.public_url = "file:///etc/passwd".into()
            }),
            ("google proxy_url invalid scheme", |c| {
                c.google.proxy_url = "ftp://proxy.local:21".into()
            }),
            ("emby host invalid scheme", |c| {
                c.emby_servers.push(EmbyServerConfig {
                    id: "e1".into(),
                    name: "BadEmby".into(),
                    enabled: true,
                    host: "javascript:alert(1)".into(),
                    public_host: String::new(),
                    api_key: "k".into(),
                    time_delay: 1,
                    refresh_on_strm: true,
                    refresh_on_metadata: true,
                    refresh_on_wash: true,
                    path_mappings: vec![],
                });
            }),
            ("rclone host invalid scheme", |c| {
                c.rclone_targets.push(RcloneTarget {
                    id: "rc1".into(),
                    name: "BadRclone".into(),
                    enabled: true,
                    host: "file:///etc/shadow".into(),
                    endpoint: "/vfs/refresh".into(),
                    username: String::new(),
                    password: String::new(),
                    clear_password: false,
                    timeout_seconds: 10,
                    wait_sync: false,
                    regex_mappings: vec![],
                    mappings: vec![],
                });
            }),
            ("alist host invalid scheme", |c| {
                c.alist_targets.push(AlistTarget {
                    id: "al1".into(),
                    name: "BadAlist".into(),
                    enabled: true,
                    host: "gopher://127.0.0.1:70".into(),
                    token: String::new(),
                    timeout_seconds: 60,
                    regex_mappings: vec![],
                    mappings: vec![],
                });
            }),
            ("outbound webhook invalid scheme", |c| {
                c.outbound_webhooks.push(OutboundWebhookConfig {
                    id: "wh1".into(),
                    name: "BadHook".into(),
                    enabled: true,
                    url: "ftp://example.com/hook".into(),
                    timeout_seconds: 60,
                    secret: String::new(),
                    clear_secret: false,
                    format: WebhookFormat::NativeJson,
                    notify_unmatched: true,
                    expand_folder_delete: false,
                    headers: HashMap::new(),
                    custom_body_template: String::new(),
                    path_mappings: vec![],
                    regex_mappings: vec![],
                });
            }),
            ("default_cloud_base_url control chars", |c| {
                c.strm_defaults.default_cloud_base_url = "smb://nas.local/media\n/etc/passwd".into()
            }),
            ("default_strm_output_root traversal", |c| {
                c.strm_defaults.default_strm_output_root = "/tmp/../etc".into()
            }),
            ("log_dir traversal", |c| {
                c.logging.log_dir = "../../etc".into()
            }),
            ("file_manager_roots traversal", |c| {
                c.file_manager_roots.push(FileManagerRoot {
                    id: "fm1".into(),
                    name: "BadRoot".into(),
                    path: "/data/../secret".into(),
                });
            }),
        ];

        for (label, mutate) in invalid_cases {
            let mut candidate = base_cfg.clone();
            mutate(&mut candidate);
            let resp = app
                .clone()
                .oneshot(
                    Request::builder()
                        .method("PUT")
                        .uri("/api/config")
                        .header(header::CONTENT_TYPE, "application/json")
                        .header(header::AUTHORIZATION, format!("Bearer {}", token))
                        .body(Body::from(serde_json::to_string(&candidate).unwrap()))
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(
                resp.status(),
                StatusCode::BAD_REQUEST,
                "PUT /api/config must reject {} with 400",
                label
            );
        }

        // Valid config update succeeds with 200 (including custom media-player scheme and zero logging bounds when disabled)
        let mut valid_update = redact_config(base_cfg.clone());
        valid_update.google.qps_limit = 8.0;
        valid_update.server.public_url = "https://strmflow.example.com".into();
        valid_update.strm_defaults.default_cloud_base_url = "smb://nas.local/media".into();
        valid_update.logging.log_save_enabled = false;
        valid_update.logging.log_max_size_mb = 0;
        valid_update.logging.cleanup_enabled = false;
        valid_update.logging.retention_days = 0;
        let ok_resp = app
            .oneshot(
                Request::builder()
                    .method("PUT")
                    .uri("/api/config")
                    .header(header::CONTENT_TYPE, "application/json")
                    .header(header::AUTHORIZATION, format!("Bearer {}", token))
                    .body(Body::from(serde_json::to_string(&valid_update).unwrap()))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(ok_resp.status(), StatusCode::OK);
        let saved = db.load_config().unwrap();
        assert_eq!(saved.google.qps_limit, 8.0);
        assert_eq!(
            saved.strm_defaults.default_cloud_base_url,
            "smb://nas.local/media"
        );
        assert_eq!(saved.auth.api_token, token);
    }

    #[tokio::test]
    async fn test_http_task_create_and_update_validation() {
        use tower::ServiceExt;

        let (_tmp, db, app) = build_test_app();
        let token = db.load_config().unwrap().auth.api_token;
        let strm_tmp = tempfile::TempDir::new().unwrap();
        let strm_dir = strm_tmp.path().join("strm_out");
        std::fs::create_dir_all(&strm_dir).unwrap();
        let base_task = sample_valid_sync_task(&strm_dir);

        type TaskMutator = fn(&mut SyncTask);
        let invalid_cases: Vec<(&str, TaskMutator)> = vec![
            ("negative max_delete_ratio", |t| t.max_delete_ratio = -0.1),
            ("max_delete_ratio > 1.0", |t| t.max_delete_ratio = 1.5),
            ("num_threads > 512", |t| t.num_threads = 513),
            ("meta_download_cap > 512", |t| t.meta_download_cap = 513),
            ("empty strm_output_dir", |t| t.strm_output_dir.clear()),
            ("traversal in strm_output_dir", |t| {
                t.strm_output_dir = "/tmp/strm/../escape".into()
            }),
            ("traversal in local_mount_root", |t| {
                t.local_mount_root = "/mnt/../escape".into()
            }),
            ("traversal in folder_mappings.strm_sub_dir", |t| {
                t.folder_mappings[0].strm_sub_dir = "../escape".into()
            }),
            ("control chars in cloud_base_url", |t| {
                t.cloud_base_url = "smb://nas.local/media\r\ninjected".into()
            }),
        ];

        for (label, mutate) in invalid_cases {
            let mut candidate = base_task.clone();
            mutate(&mut candidate);
            let body = serde_json::to_string(&candidate).unwrap();

            let create_resp = app
                .clone()
                .oneshot(
                    Request::builder()
                        .method("POST")
                        .uri("/api/tasks")
                        .header(header::CONTENT_TYPE, "application/json")
                        .header(header::AUTHORIZATION, format!("Bearer {}", token))
                        .body(Body::from(body.clone()))
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(
                create_resp.status(),
                StatusCode::BAD_REQUEST,
                "POST /api/tasks must reject {} with 400",
                label
            );

            let update_resp = app
                .clone()
                .oneshot(
                    Request::builder()
                        .method("PUT")
                        .uri("/api/tasks/task-valid-1")
                        .header(header::CONTENT_TYPE, "application/json")
                        .header(header::AUTHORIZATION, format!("Bearer {}", token))
                        .body(Body::from(body))
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(
                update_resp.status(),
                StatusCode::BAD_REQUEST,
                "PUT /api/tasks/:id must reject {} with 400",
                label
            );
        }

        // Absolute strm_sub_dir override pointing to a protected system directory is rejected by root confinement (403)
        let mut protected_override = base_task.clone();
        protected_override.folder_mappings[0].strm_sub_dir = "/etc".into();
        let protected_resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/tasks")
                    .header(header::CONTENT_TYPE, "application/json")
                    .header(header::AUTHORIZATION, format!("Bearer {}", token))
                    .body(Body::from(
                        serde_json::to_string(&protected_override).unwrap(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(protected_resp.status(), StatusCode::FORBIDDEN);

        // Valid create and update succeed with 200 (including multi-SA 320 caps, custom schemes, and absolute strm_sub_dir override)
        let create_ok = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/tasks")
                    .header(header::CONTENT_TYPE, "application/json")
                    .header(header::AUTHORIZATION, format!("Bearer {}", token))
                    .body(Body::from(serde_json::to_string(&base_task).unwrap()))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(create_ok.status(), StatusCode::OK);

        let override_dir = strm_tmp.path().join("strm_4k");
        let mut updated = base_task;
        updated.name = "Movies Sync Updated".into();
        updated.num_threads = 320;
        updated.meta_download_cap = 320;
        updated.cloud_link_type = CloudLinkType::Custom;
        updated.cloud_base_url = "smb://nas.local/media".into();
        updated.folder_mappings[0].strm_sub_dir = override_dir.to_string_lossy().to_string();
        let update_ok = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("PUT")
                    .uri("/api/tasks/task-valid-1")
                    .header(header::CONTENT_TYPE, "application/json")
                    .header(header::AUTHORIZATION, format!("Bearer {}", token))
                    .body(Body::from(serde_json::to_string(&updated).unwrap()))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(update_ok.status(), StatusCode::OK);

        let list_resp = app
            .oneshot(
                Request::builder()
                    .uri("/api/tasks")
                    .header(header::AUTHORIZATION, format!("Bearer {}", token))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(list_resp.status(), StatusCode::OK);
        let tasks = read_json_body(list_resp).await;
        assert_eq!(tasks[0]["name"], "Movies Sync Updated");
    }

    #[tokio::test]
    async fn test_http_outbound_test_endpoints_reject_invalid_schemes_and_metadata_ips() {
        use tower::ServiceExt;

        let (_tmp, db, app) = build_test_app();
        let token = db.load_config().unwrap().auth.api_token;

        let bad_urls = [
            "file:///etc/passwd",
            "ftp://127.0.0.1:21/test",
            "http://169.254.169.254/latest/meta-data/",
            "http://metadata.google.internal/computeMetadata/v1/",
        ];

        for bad_url in bad_urls {
            let cases: Vec<(&str, serde_json::Value)> = vec![
                (
                    "/api/emby/test",
                    json!({
                        "id": "e1",
                        "name": "Emby",
                        "enabled": true,
                        "host": bad_url,
                        "public_host": "",
                        "api_key": "emby-key",
                        "path_mappings": [],
                        "refresh_mode": "partial",
                        "wait_after_rclone_seconds": 1
                    }),
                ),
                (
                    "/api/test/rclone",
                    json!({
                        "id": "rc1",
                        "name": "Rclone",
                        "enabled": true,
                        "host": bad_url,
                        "endpoint": "/vfs/refresh",
                        "username": "",
                        "password": "",
                        "timeout_seconds": 5,
                        "wait_sync": false,
                        "regex_mappings": [],
                        "mappings": []
                    }),
                ),
                (
                    "/api/test/alist",
                    json!({
                        "id": "al1",
                        "name": "Alist",
                        "enabled": true,
                        "host": bad_url,
                        "token": "tok",
                        "regex_mappings": [],
                        "mappings": []
                    }),
                ),
                (
                    "/api/test/mount-check",
                    json!({
                        "id": "mc1",
                        "name": "MountCheck",
                        "enabled": true,
                        "sign_file": "",
                        "sign_file_url": bad_url
                    }),
                ),
                (
                    "/api/test/notify",
                    json!({
                        "channel": "custom",
                        "config": {
                            "custom_notify": {
                                "enabled": true,
                                "name": "Custom",
                                "method": "POST",
                                "url": bad_url,
                                "headers": {},
                                "body_template": "{}"
                            }
                        }
                    }),
                ),
                (
                    "/api/test/outbound-webhook",
                    json!({
                        "hook": {
                            "id": "wh1",
                            "name": "Hook",
                            "enabled": true,
                            "url": bad_url,
                            "timeout_seconds": 60,
                            "secret": "",
                            "format": "native_json",
                            "headers": {}
                        },
                        "test_path": "/Movies/test.strm",
                        "action": "create"
                    }),
                ),
            ];

            for (uri, payload) in cases {
                let resp = app
                    .clone()
                    .oneshot(
                        Request::builder()
                            .method("POST")
                            .uri(uri)
                            .header(header::CONTENT_TYPE, "application/json")
                            .header(header::AUTHORIZATION, format!("Bearer {}", token))
                            .body(Body::from(payload.to_string()))
                            .unwrap(),
                    )
                    .await
                    .unwrap();
                assert_eq!(
                    resp.status(),
                    StatusCode::BAD_REQUEST,
                    "POST {} must reject {} with 400",
                    uri,
                    bad_url
                );
            }
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn test_emby_delete_webhook_respects_blocking_fs_semaphore_and_confinement() {
        use tower::ServiceExt;
        let tmp = tempfile::TempDir::new().unwrap();
        let strm_root = tmp.path().join("strm_root");
        let outside_dir = tmp.path().join("outside");
        std::fs::create_dir_all(&strm_root).unwrap();
        std::fs::create_dir_all(&outside_dir).unwrap();

        let confined_strm = strm_root.join("Movie.strm");
        let outside_strm = outside_dir.join("Secret.strm");
        std::fs::write(&confined_strm, "/mnt/media/Movie.mkv").unwrap();
        std::fs::write(&outside_strm, "/mnt/media/Secret.mkv").unwrap();

        let mut cfg = AppConfig::default();
        cfg.emby_webhook.callback_secret = "sem_secret".into();
        cfg.emby_webhook.sync_delete_enabled = true;
        cfg.emby_servers.push(EmbyServerConfig {
            id: "emby1".into(),
            name: "Emby".into(),
            enabled: true,
            host: "http://127.0.0.1:8096".into(),
            public_host: String::new(),
            api_key: String::new(),
            time_delay: 1,
            refresh_on_strm: true,
            refresh_on_metadata: true,
            refresh_on_wash: true,
            path_mappings: vec![PathRule {
                from_prefix: strm_root.to_string_lossy().to_string(),
                to_prefix: "/emby_strm".into(),
            }],
        });

        let mut state = build_test_api_state(tmp.path(), &cfg);
        let task = sample_sync_task("t_emby_sem", &strm_root.to_string_lossy());
        state.coord.db.upsert_task(&task).await.unwrap();
        let bounded_sem = Arc::new(tokio::sync::Semaphore::new(1));
        state.blocking_fs_semaphore = Arc::clone(&bounded_sem);

        // Hold the sole semaphore permit so the webhook must wait before running blocking FS ops.
        let held_permit = bounded_sem.clone().acquire_owned().await.unwrap();
        let app = build_router(state);

        let confined_payload = json!({
            "Event": "library.deleted",
            "Item": {
                "Name": "Movie",
                "Path": "/emby_strm/Movie.strm"
            }
        });
        let app_req = app.clone();
        let mut handle = tokio::spawn(async move {
            app_req
                .oneshot(
                    Request::builder()
                        .method("POST")
                        .uri("/api/webhook/emby?token=sem_secret")
                        .header(header::CONTENT_TYPE, "application/json")
                        .body(Body::from(confined_payload.to_string()))
                        .unwrap(),
                )
                .await
                .unwrap()
        });

        assert!(
            tokio::time::timeout(Duration::from_millis(80), &mut handle)
                .await
                .is_err(),
            "Emby delete webhook must wait when blocking_fs_semaphore is exhausted"
        );
        assert!(confined_strm.exists());

        drop(held_permit);
        let resp = tokio::time::timeout(Duration::from_secs(2), handle)
            .await
            .expect("Emby delete webhook must complete once permit is released")
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        assert!(!confined_strm.exists());

        // Confinement check: outside STRM must remain untouched.
        let outside_payload = json!({
            "Event": "library.deleted",
            "Item": {
                "Name": "Secret",
                "Path": outside_strm.to_string_lossy().to_string()
            }
        });
        let resp2 = app
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/webhook/emby?token=sem_secret")
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(outside_payload.to_string()))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp2.status(), StatusCode::OK);
        assert!(
            outside_strm.exists(),
            "Emby delete webhook must preserve STRM root confinement"
        );
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn test_import_sqlite_tree_respects_blocking_fs_semaphore() {
        use tower::ServiceExt;
        let tmp = tempfile::TempDir::new().unwrap();
        let cfg = AppConfig::default();
        let api_token = cfg.auth.api_token.clone();
        let mut state = build_test_api_state(tmp.path(), &cfg);
        let bounded_sem = Arc::new(tokio::sync::Semaphore::new(1));
        state.blocking_fs_semaphore = Arc::clone(&bounded_sem);

        let held_permit = bounded_sem.clone().acquire_owned().await.unwrap();
        let app = build_router(state);

        let payload = json!({
            "sqlite_path": "../escape.db",
            "account_id": "acc1"
        });
        let mut handle = tokio::spawn(async move {
            app.oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/drives/import-bench-db")
                    .header(header::CONTENT_TYPE, "application/json")
                    .header(header::AUTHORIZATION, format!("Bearer {}", api_token))
                    .body(Body::from(payload.to_string()))
                    .unwrap(),
            )
            .await
            .unwrap()
        });

        assert!(
            tokio::time::timeout(Duration::from_millis(80), &mut handle)
                .await
                .is_err(),
            "import_existing_sqlite_tree must wait when blocking_fs_semaphore is exhausted"
        );

        drop(held_permit);
        let resp = tokio::time::timeout(Duration::from_secs(2), handle)
            .await
            .expect("import_existing_sqlite_tree must complete once permit is released")
            .unwrap();
        assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
    }

    #[tokio::test]
    async fn test_action_rclone_full_refresh_runs_targets_in_parallel_and_preserves_order() {
        let tmp = tempfile::TempDir::new().unwrap();
        let mut cfg = AppConfig::default();
        let mut handles = Vec::new();
        let delays_ms = [180u64, 30, 180];

        for (idx, delay) in delays_ms.iter().copied().enumerate() {
            let app = Router::new().route(
                "/vfs/refresh",
                post(move || async move {
                    tokio::time::sleep(Duration::from_millis(delay)).await;
                    StatusCode::OK
                }),
            );
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let addr = listener.local_addr().unwrap();
            handles.push(tokio::spawn(async move {
                let _ = axum::serve(listener, app).await;
            }));
            cfg.rclone_targets.push(RcloneTarget {
                id: format!("api-rc-{}", idx),
                name: format!("ApiRC-{}", idx),
                enabled: true,
                host: format!("http://{}", addr),
                endpoint: "/vfs/refresh".into(),
                username: String::new(),
                password: String::new(),
                clear_password: false,
                timeout_seconds: 15,
                wait_sync: true,
                regex_mappings: vec![],
                mappings: vec![],
            });
        }

        let state = build_test_api_state(tmp.path(), &cfg);
        let t0 = std::time::Instant::now();
        let Json(body) = action_rclone_full_refresh(State(state)).await.unwrap();
        let elapsed = t0.elapsed();

        for h in handles {
            h.abort();
        }

        assert!(
            elapsed < Duration::from_millis(320),
            "action_rclone_full_refresh must run targets concurrently (<320ms vs serial >=390ms), took {:?}",
            elapsed
        );
        let results = body["results"].as_array().unwrap();
        assert_eq!(results.len(), 3);
        for (idx, item) in results.iter().enumerate() {
            let s = item.as_str().unwrap();
            assert!(
                s.contains(&format!("Rclone [ApiRC-{}]", idx)),
                "expected ordered result at idx {}, got: {}",
                idx,
                s
            );
        }
    }

    #[tokio::test]
    async fn test_import_sa_rejects_untrusted_token_uri_and_accepts_trusted() {
        use rsa::pkcs8::EncodePrivateKey;
        use rsa::RsaPrivateKey;
        use tower::ServiceExt;

        let tmp = tempfile::tempdir().expect("tempdir");
        let mut cfg = AppConfig::default();
        cfg.auth.enabled = true;
        cfg.auth.api_token = "sa-import-admin-token".into();
        let state = build_test_api_state(tmp.path(), &cfg);
        let app = build_router(state.clone());

        let mut rng = rand::thread_rng();
        let pk = RsaPrivateKey::new(&mut rng, 2048).expect("generate RSA key");
        let pem = pk
            .to_pkcs8_pem(rsa::pkcs8::LineEnding::LF)
            .expect("encode PKCS#8 PEM")
            .to_string();

        // 1. Disallowed token_uri values (loopback, private IP, cloud metadata, non-Google) must return 400
        for bad_uri in [
            "http://127.0.0.1:8080/token",
            "https://127.0.0.1/token",
            "http://10.0.0.1/token",
            "http://192.168.1.50/token",
            "http://169.254.169.254/latest/meta-data/",
            "https://metadata.google.internal/computeMetadata/v1/",
            "https://evil.example.com/token",
        ] {
            let sa_json = json!({
                "client_email": "bad-sa@demo.iam.gserviceaccount.com",
                "private_key": pem,
                "project_id": "proj-bad",
                "token_uri": bad_uri,
            })
            .to_string();
            let payload = json!({ "sa_json_text": sa_json });
            let resp = app
                .clone()
                .oneshot(
                    Request::builder()
                        .method("POST")
                        .uri("/api/accounts/import-sa")
                        .header(header::CONTENT_TYPE, "application/json")
                        .header(header::AUTHORIZATION, "Bearer sa-import-admin-token")
                        .body(Body::from(payload.to_string()))
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(
                resp.status(),
                StatusCode::BAD_REQUEST,
                "POST /api/accounts/import-sa must reject token_uri '{}'",
                bad_uri
            );
        }
        assert!(
            state.coord.db.list_accounts().await.unwrap().is_empty(),
            "rejected SA imports must not persist any accounts"
        );

        // 2. Empty and trusted Google OAuth token_uri values must succeed
        let trusted_batch = json!([
            {
                "client_email": "sa-empty@demo.iam.gserviceaccount.com",
                "private_key": pem,
                "project_id": "proj-ok",
                "token_uri": ""
            },
            {
                "client_email": "sa-oauth2@demo.iam.gserviceaccount.com",
                "private_key": pem,
                "project_id": "proj-ok",
                "token_uri": "https://oauth2.googleapis.com/token"
            },
            {
                "client_email": "sa-legacy@demo.iam.gserviceaccount.com",
                "private_key": pem,
                "project_id": "proj-ok",
                "token_uri": "https://accounts.google.com/o/oauth2/token"
            }
        ])
        .to_string();
        let resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/accounts/import-sa")
                    .header(header::CONTENT_TYPE, "application/json")
                    .header(header::AUTHORIZATION, "Bearer sa-import-admin-token")
                    .body(Body::from(
                        json!({ "sa_json_text": trusted_batch }).to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        let body = read_json_body(resp).await;
        assert_eq!(body["created"], 3);
        assert_eq!(state.coord.db.list_accounts().await.unwrap().len(), 3);
    }

    #[tokio::test]
    async fn test_put_config_enforces_outbound_policy_on_google_proxy_url() {
        use tower::ServiceExt;

        let tmp = tempfile::tempdir().expect("tempdir");
        let mut base_cfg = AppConfig::default();
        base_cfg.auth.enabled = true;
        base_cfg.auth.api_token = "proxy-policy-admin-token".into();
        let state = build_test_api_state(tmp.path(), &base_cfg);
        let app = build_router(state.clone());

        // 1. Cloud metadata proxy URLs are rejected unconditionally even when block_private_outbound is false
        for bad_proxy in [
            "http://169.254.169.254:80",
            "socks5://169.254.169.254:1080",
            "http://[fd00:ec2::254]:80",
            "http://metadata.google.internal:80",
        ] {
            let mut cfg = base_cfg.clone();
            cfg.server.block_private_outbound = false;
            cfg.google.proxy_url = bad_proxy.to_string();
            let resp = app
                .clone()
                .oneshot(
                    Request::builder()
                        .method("PUT")
                        .uri("/api/config")
                        .header(header::CONTENT_TYPE, "application/json")
                        .header(header::AUTHORIZATION, "Bearer proxy-policy-admin-token")
                        .body(Body::from(serde_json::to_vec(&cfg).unwrap()))
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(
                resp.status(),
                StatusCode::BAD_REQUEST,
                "PUT /api/config must unconditionally reject metadata proxy '{}'",
                bad_proxy
            );
        }

        // 2. Strict mode rejects loopback and private-IP proxy URLs unless allowlisted
        for strict_bad_proxy in [
            "http://127.0.0.1:7890",
            "http://localhost:7890",
            "http://10.0.0.1:7890",
            "socks5h://192.168.1.10:1080",
        ] {
            let mut cfg = base_cfg.clone();
            cfg.server.block_private_outbound = true;
            cfg.server.outbound_allowlist.clear();
            cfg.google.proxy_url = strict_bad_proxy.to_string();
            let resp = app
                .clone()
                .oneshot(
                    Request::builder()
                        .method("PUT")
                        .uri("/api/config")
                        .header(header::CONTENT_TYPE, "application/json")
                        .header(header::AUTHORIZATION, "Bearer proxy-policy-admin-token")
                        .body(Body::from(serde_json::to_vec(&cfg).unwrap()))
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(
                resp.status(),
                StatusCode::BAD_REQUEST,
                "PUT /api/config in strict mode must reject proxy '{}'",
                strict_bad_proxy
            );
        }

        // 3. Strict mode accepts explicitly allowlisted private proxy URL
        let mut allowed_cfg = base_cfg.clone();
        allowed_cfg.server.block_private_outbound = true;
        allowed_cfg.server.outbound_allowlist = vec!["192.168.1.10".to_string()];
        allowed_cfg.google.proxy_url = "socks5h://192.168.1.10:1080".to_string();
        let resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("PUT")
                    .uri("/api/config")
                    .header(header::CONTENT_TYPE, "application/json")
                    .header(header::AUTHORIZATION, "Bearer proxy-policy-admin-token")
                    .body(Body::from(serde_json::to_vec(&allowed_cfg).unwrap()))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
    }

    #[tokio::test]
    async fn test_pool_probe_api_omits_upstream_token_error_body() {
        use axum::routing::post;
        use rsa::pkcs8::EncodePrivateKey;
        use rsa::RsaPrivateKey;
        use tower::ServiceExt;

        let mock_router = Router::new().route(
            "/token",
            post(|| async {
                (
                    StatusCode::UNAUTHORIZED,
                    r#"{"error":"invalid_grant","secret_leak":"UPSTREAM_SENSITIVE_BODY_MARKER"}"#,
                )
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind mock token server");
        let addr = listener.local_addr().expect("mock token server addr");
        let server_handle = tokio::spawn(async move {
            let _ = axum::serve(listener, mock_router).await;
        });

        let tmp = tempfile::tempdir().expect("tempdir");
        let mut cfg = AppConfig::default();
        cfg.auth.enabled = true;
        cfg.auth.api_token = "redact-probe-token".into();
        let state = build_test_api_state(tmp.path(), &cfg);
        state
            .coord
            .gdrive
            .set_test_token_uri_override(format!("http://{}/token", addr));

        let mut rng = rand::thread_rng();
        let pk = RsaPrivateKey::new(&mut rng, 2048).expect("generate RSA key");
        let pem = pk
            .to_pkcs8_pem(rsa::pkcs8::LineEnding::LF)
            .expect("encode PKCS#8 PEM")
            .to_string();

        let acc = GoogleAccount {
            id: "sa-redact-api".to_string(),
            name: "SA Redact API".to_string(),
            email: "sa-redact@demo.iam.gserviceaccount.com".to_string(),
            auth_type: GoogleAuthType::ServiceAccount,
            client_id: String::new(),
            client_secret: String::new(),
            refresh_token: String::new(),
            sa_private_key: pem,
            sa_project_id: "proj-redact".to_string(),
            sa_token_uri: String::new(),
            qps_limit: None,
            enabled: true,
            read_only_lock: true,
            oauth_scopes: String::new(),
            created_at: Utc::now(),
        };
        state.coord.db.upsert_account(&acc).await.unwrap();
        let pool = AccountPool {
            id: "pool-redact-api".to_string(),
            name: "Redact Pool".to_string(),
            description: String::new(),
            account_ids: vec![acc.id.clone()],
            strategy: PoolScheduleStrategy::LeastInflight,
            max_concurrency: 4,
            cooldown_base_secs: 30,
            created_at: Utc::now(),
        };
        state.coord.db.upsert_pool(&pool).await.unwrap();

        let app = build_router(state.clone());
        let resp = app
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/pools/pool-redact-api/test")
                    .header(header::AUTHORIZATION, "Bearer redact-probe-token")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        let body = read_json_body(resp).await;
        let body_str = body.to_string();
        assert_eq!(body["ok_count"], 0);
        assert!(
            body_str.contains("401"),
            "pool probe error should preserve HTTP 401 status: {}",
            body_str
        );
        assert!(
            !body_str.contains("UPSTREAM_SENSITIVE_BODY_MARKER"),
            "API response must not leak raw upstream token response body: {}",
            body_str
        );

        server_handle.abort();
    }

    #[test]
    fn is_safe_raster_image_content_type_rejects_svg_and_octet_stream() {
        for safe in [
            "image/jpeg",
            "image/png",
            "image/webp",
            "image/gif",
            "image/avif",
            "IMAGE/PNG; charset=binary",
        ] {
            assert!(
                is_safe_raster_image_content_type(safe),
                "{} should be treated as a safe raster image",
                safe
            );
        }
        for unsafe_ct in [
            "image/svg+xml",
            "image/svg+xml; charset=utf-8",
            "application/octet-stream",
            "text/html",
            "application/javascript",
            "",
        ] {
            assert!(
                !is_safe_raster_image_content_type(unsafe_ct),
                "{} must not be treated as a safe raster image",
                unsafe_ct
            );
        }
    }

    #[tokio::test]
    async fn fm_raw_file_sandboxes_svg_and_preserves_raster_images() {
        use tower::ServiceExt;

        let root =
            std::env::temp_dir().join(format!("strmflow-fm-raw-svg-test-{}", Uuid::new_v4()));
        let data_dir = root.join("data");
        let media_dir = root.join("media");
        std::fs::create_dir_all(&data_dir).unwrap();
        std::fs::create_dir_all(&media_dir).unwrap();

        let svg_body = r#"<svg xmlns="http://www.w3.org/2000/svg" data-test="inert-svg-marker"/>"#;
        let svg_lower = media_dir.join("poster.svg");
        let svg_upper = media_dir.join("BANNER.SVG");
        let html_file = media_dir.join("page.html");
        std::fs::write(&svg_lower, svg_body).unwrap();
        std::fs::write(&svg_upper, svg_body).unwrap();
        std::fs::write(&html_file, "<html><body>hello</body></html>").unwrap();

        let raster_cases = [
            ("thumb.jpg", "image/jpeg", b"\xff\xd8\xff\xe0".as_slice()),
            ("cover.jpeg", "image/jpeg", b"\xff\xd8\xff\xe1".as_slice()),
            ("logo.png", "image/png", b"\x89PNG\r\n\x1a\n".as_slice()),
            (
                "art.webp",
                "image/webp",
                b"RIFF\x00\x00\x00\x00WEBP".as_slice(),
            ),
            ("anim.gif", "image/gif", b"GIF89a".as_slice()),
        ];
        for (name, _, bytes) in &raster_cases {
            std::fs::write(media_dir.join(name), bytes).unwrap();
        }

        let mut cfg = AppConfig::default();
        cfg.auth.enabled = false;
        cfg.file_manager_roots.push(FileManagerRoot {
            id: "r-media".into(),
            name: "Media".into(),
            path: media_dir.to_string_lossy().to_string(),
        });
        let mut state = build_test_api_state(&data_dir, &cfg);
        state.allowed_local_roots = vec![media_dir.clone()];
        let app = build_router(state);

        let encode_item = |p: &Path| {
            url::form_urlencoded::byte_serialize(p.to_string_lossy().as_bytes()).collect::<String>()
        };

        // 1. SVG (both .svg and .SVG) and non-raster files must be sandboxed and forced to download
        for non_raster in [&svg_lower, &svg_upper, &html_file] {
            let resp = app
                .clone()
                .oneshot(
                    Request::builder()
                        .uri(format!(
                            "/api/fm/raw?medium=local&item_id={}",
                            encode_item(non_raster)
                        ))
                        .body(Body::empty())
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(
                resp.status(),
                StatusCode::OK,
                "raw fetch for {:?}",
                non_raster
            );

            let ctype = resp
                .headers()
                .get(header::CONTENT_TYPE)
                .and_then(|v| v.to_str().ok())
                .unwrap_or("");
            assert_eq!(ctype, "application/octet-stream");
            assert!(!ctype.to_ascii_lowercase().contains("image/svg+xml"));

            assert_eq!(
                resp.headers()
                    .get(header::X_CONTENT_TYPE_OPTIONS)
                    .and_then(|v| v.to_str().ok()),
                Some("nosniff")
            );
            let csp = resp
                .headers()
                .get(header::CONTENT_SECURITY_POLICY)
                .and_then(|v| v.to_str().ok())
                .unwrap_or("");
            assert_eq!(csp, "default-src 'none'; sandbox");
            assert!(csp.contains("sandbox"));
            assert_eq!(
                resp.headers()
                    .get(header::CONTENT_DISPOSITION)
                    .and_then(|v| v.to_str().ok()),
                Some("attachment")
            );
            assert_eq!(
                resp.headers()
                    .get(header::CACHE_CONTROL)
                    .and_then(|v| v.to_str().ok()),
                Some("no-store")
            );
        }

        // 2. Raster images keep expected MIME types, include nosniff + sandbox CSP, and omit attachment
        for (name, expected_ct, expected_bytes) in &raster_cases {
            let path = media_dir.join(name);
            let resp = app
                .clone()
                .oneshot(
                    Request::builder()
                        .uri(format!(
                            "/api/fm/raw?medium=local&item_id={}",
                            encode_item(&path)
                        ))
                        .body(Body::empty())
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(resp.status(), StatusCode::OK, "raw fetch for {}", name);
            assert_eq!(
                resp.headers()
                    .get(header::CONTENT_TYPE)
                    .and_then(|v| v.to_str().ok()),
                Some(*expected_ct)
            );
            assert_eq!(
                resp.headers()
                    .get(header::X_CONTENT_TYPE_OPTIONS)
                    .and_then(|v| v.to_str().ok()),
                Some("nosniff")
            );
            assert_eq!(
                resp.headers()
                    .get(header::CONTENT_SECURITY_POLICY)
                    .and_then(|v| v.to_str().ok()),
                Some("default-src 'none'; sandbox")
            );
            assert!(
                resp.headers().get(header::CONTENT_DISPOSITION).is_none(),
                "raster image {} should not force attachment disposition",
                name
            );
            let body = axum::body::to_bytes(resp.into_body(), 1024 * 64)
                .await
                .unwrap();
            assert_eq!(body.as_ref(), *expected_bytes);
        }

        // 3. Preview endpoint serves SVG safely as text and raster images as image
        let svg_preview = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri(format!(
                        "/api/fm/preview?medium=local&item_id={}",
                        encode_item(&svg_lower)
                    ))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(svg_preview.status(), StatusCode::OK);
        let svg_preview_json: serde_json::Value = serde_json::from_slice(
            &axum::body::to_bytes(svg_preview.into_body(), 1024 * 64)
                .await
                .unwrap(),
        )
        .unwrap();
        assert_eq!(svg_preview_json["preview_kind"], "text");
        assert_eq!(svg_preview_json["content"], svg_body);

        let png_preview = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri(format!(
                        "/api/fm/preview?medium=local&item_id={}",
                        encode_item(&media_dir.join("logo.png"))
                    ))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(png_preview.status(), StatusCode::OK);
        let png_preview_json: serde_json::Value = serde_json::from_slice(
            &axum::body::to_bytes(png_preview.into_body(), 1024 * 64)
                .await
                .unwrap(),
        )
        .unwrap();
        assert_eq!(png_preview_json["preview_kind"], "image");

        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn test_http_mount_check_confines_sign_file_to_allowed_roots() {
        use axum::body::Body;
        use axum::http::Request;
        use tower::ServiceExt;

        let tmp = tempfile::tempdir().unwrap();
        let data_dir = tmp.path().join("data");
        let allowed_dir = tmp.path().join("allowed");
        let rclone_dir = tmp.path().join("rclone");
        let outside_dir = tmp.path().join("outside");
        std::fs::create_dir_all(&data_dir).unwrap();
        std::fs::create_dir_all(&allowed_dir).unwrap();
        std::fs::create_dir_all(&rclone_dir).unwrap();
        std::fs::create_dir_all(&outside_dir).unwrap();

        let outside_existing = outside_dir.join("secret.txt");
        let outside_missing = outside_dir.join("does_not_exist.txt");
        let inside_existing = allowed_dir.join(".mount_ok");
        let inside_missing = allowed_dir.join(".mount_missing");
        let rclone_existing = rclone_dir.join(".mount_ok");
        let rclone_missing = rclone_dir.join(".mount_missing");
        std::fs::write(&outside_existing, b"secret").unwrap();
        std::fs::write(&inside_existing, b"ok").unwrap();
        std::fs::write(&rclone_existing, b"ok").unwrap();

        let mut cfg = AppConfig::default();
        cfg.auth.enabled = false;
        // Intentionally only configure allowed_dir in file_manager_roots, NOT rclone_dir
        cfg.file_manager_roots = vec![FileManagerRoot {
            id: "r1".into(),
            name: "Allowed".into(),
            path: allowed_dir.to_string_lossy().to_string(),
        }];

        let mut state = build_test_api_state(&data_dir, &cfg);
        state.allowed_local_roots = vec![allowed_dir.clone(), rclone_dir.clone()];
        state.coord.allowed_local_roots = vec![allowed_dir.clone(), rclone_dir.clone()];
        let app = build_router(state);

        let post_mount_check = |app: Router, sign_file: String| async move {
            let body = serde_json::to_vec(&CloudStatusRule {
                id: "m1".into(),
                name: "probe".into(),
                enabled: true,
                sign_file,
                sign_file_url: String::new(),
            })
            .unwrap();
            let resp = app
                .oneshot(
                    Request::builder()
                        .method("POST")
                        .uri("/api/test/mount-check")
                        .header("content-type", "application/json")
                        .body(Body::from(body))
                        .unwrap(),
                )
                .await
                .unwrap();
            let status = resp.status();
            let bytes = axum::body::to_bytes(resp.into_body(), 1024 * 64)
                .await
                .unwrap();
            (status, String::from_utf8_lossy(&bytes).to_string())
        };

        // 1. Existing and missing files outside allowed roots uniformly return 403
        let (st_out_exist, _) =
            post_mount_check(app.clone(), outside_existing.to_string_lossy().to_string()).await;
        assert_eq!(st_out_exist, StatusCode::FORBIDDEN);

        let (st_out_miss, _) =
            post_mount_check(app.clone(), outside_missing.to_string_lossy().to_string()).await;
        assert_eq!(st_out_miss, StatusCode::FORBIDDEN);

        // 2. Existing and missing paths inside --data-dir uniformly return 403
        let (st_data_db, _) = post_mount_check(
            app.clone(),
            data_dir.join("strmflow.db").to_string_lossy().to_string(),
        )
        .await;
        assert_eq!(st_data_db, StatusCode::FORBIDDEN);

        let (st_data_miss, _) = post_mount_check(
            app.clone(),
            data_dir.join("missing.db").to_string_lossy().to_string(),
        )
        .await;
        assert_eq!(st_data_miss, StatusCode::FORBIDDEN);

        // 3. `..` traversal returns 403
        let (st_trav, _) = post_mount_check(
            app.clone(),
            format!("{}/../outside/secret.txt", allowed_dir.to_string_lossy()),
        )
        .await;
        assert_eq!(st_trav, StatusCode::FORBIDDEN);

        // 4. Protected system path and escaping/dangling symlinks (with and without trailing `/`) return 403
        #[cfg(unix)]
        {
            let (st_sys, _) = post_mount_check(app.clone(), "/etc/passwd".to_string()).await;
            assert_eq!(st_sys, StatusCode::FORBIDDEN);

            let escape_existing = allowed_dir.join("escape_existing");
            let escape_data = allowed_dir.join("escape_data");
            let escape_missing = allowed_dir.join("escape_missing");
            std::os::unix::fs::symlink(&outside_existing, &escape_existing).unwrap();
            std::os::unix::fs::symlink(data_dir.join("strmflow.db"), &escape_data).unwrap();
            std::os::unix::fs::symlink(&outside_missing, &escape_missing).unwrap();

            for bad_link in [
                escape_existing.to_string_lossy().to_string(),
                format!("{}/", escape_existing.to_string_lossy()),
                format!("{}/", escape_data.to_string_lossy()),
                escape_missing.to_string_lossy().to_string(),
                format!("{}/", escape_missing.to_string_lossy()),
            ] {
                let (st_esc, body) = post_mount_check(app.clone(), bad_link.clone()).await;
                assert_eq!(
                    st_esc,
                    StatusCode::FORBIDDEN,
                    "expected 403 for '{}', got {} ({})",
                    bad_link,
                    st_esc,
                    body
                );
            }
        }

        // 5. Valid existing sign file inside allowed root or operator STRMFLOW_ALLOWED_LOCAL_ROOTS (even if not in file_manager_roots) returns 200
        for ok_path in [&inside_existing, &rclone_existing] {
            let (st_ok, body_ok) =
                post_mount_check(app.clone(), ok_path.to_string_lossy().to_string()).await;
            assert_eq!(st_ok, StatusCode::OK, "body: {}", body_ok);
            assert!(body_ok.contains("本地标志文件正常"));
        }

        // 6. Valid missing sign file inside allowed root / operator allowlist preserves 400 dropped-mount behavior
        for missing_path in [&inside_missing, &rclone_missing] {
            let (st_dropped, body_dropped) =
                post_mount_check(app.clone(), missing_path.to_string_lossy().to_string()).await;
            assert_eq!(
                st_dropped,
                StatusCode::BAD_REQUEST,
                "body: {}",
                body_dropped
            );
            assert!(body_dropped.contains("不存在"));
        }
    }

    #[tokio::test]
    async fn test_http_mount_check_unrestricted_self_hosted_policy() {
        use axum::body::Body;
        use axum::http::Request;
        use tower::ServiceExt;

        let tmp = tempfile::tempdir().unwrap();
        let data_dir = tmp.path().join("data");
        let rclone_dir = tmp.path().join("rclone");
        std::fs::create_dir_all(&data_dir).unwrap();
        std::fs::create_dir_all(&rclone_dir).unwrap();

        let rclone_ok = rclone_dir.join(".mount_ok");
        let rclone_missing = rclone_dir.join(".mount_missing");
        std::fs::write(&rclone_ok, b"ok").unwrap();

        let mut cfg = AppConfig::default();
        cfg.auth.enabled = false;
        // No file_manager_roots and no STRMFLOW_ALLOWED_LOCAL_ROOTS (default self-hosted Docker)
        let state = build_test_api_state(&data_dir, &cfg);
        let app = build_router(state);

        let post_mount_check = |app: Router, sign_file: String| async move {
            let body = serde_json::to_vec(&CloudStatusRule {
                id: "m1".into(),
                name: "probe".into(),
                enabled: true,
                sign_file,
                sign_file_url: String::new(),
            })
            .unwrap();
            let resp = app
                .oneshot(
                    Request::builder()
                        .method("POST")
                        .uri("/api/test/mount-check")
                        .header("content-type", "application/json")
                        .body(Body::from(body))
                        .unwrap(),
                )
                .await
                .unwrap();
            resp.status()
        };

        // Non-system, non-data-dir paths work out of the box when STRMFLOW_ALLOWED_LOCAL_ROOTS is unset
        assert_eq!(
            post_mount_check(app.clone(), rclone_ok.to_string_lossy().to_string()).await,
            StatusCode::OK
        );
        assert_eq!(
            post_mount_check(app.clone(), rclone_missing.to_string_lossy().to_string()).await,
            StatusCode::BAD_REQUEST
        );

        // --data-dir and protected system paths are still blocked with 403
        assert_eq!(
            post_mount_check(
                app.clone(),
                data_dir.join("strmflow.db").to_string_lossy().to_string()
            )
            .await,
            StatusCode::FORBIDDEN
        );
        #[cfg(unix)]
        {
            assert_eq!(
                post_mount_check(app.clone(), "/etc/passwd".to_string()).await,
                StatusCode::FORBIDDEN
            );
            let link_to_db = rclone_dir.join("db_link");
            std::os::unix::fs::symlink(data_dir.join("strmflow.db"), &link_to_db).unwrap();
            assert_eq!(
                post_mount_check(app.clone(), format!("{}/", link_to_db.to_string_lossy())).await,
                StatusCode::FORBIDDEN
            );
        }
    }

    #[tokio::test]
    async fn test_http_put_config_confines_mount_check_sign_file() {
        use axum::body::Body;
        use axum::http::Request;
        use tower::ServiceExt;

        let tmp = tempfile::tempdir().unwrap();
        let data_dir = tmp.path().join("data");
        let allowed_dir = tmp.path().join("allowed");
        let rclone_dir = tmp.path().join("rclone");
        let outside_dir = tmp.path().join("outside");
        std::fs::create_dir_all(&data_dir).unwrap();
        std::fs::create_dir_all(&allowed_dir).unwrap();
        std::fs::create_dir_all(&rclone_dir).unwrap();
        std::fs::create_dir_all(&outside_dir).unwrap();

        let outside_existing = outside_dir.join("secret.txt");
        let outside_missing = outside_dir.join("missing.txt");
        let inside_existing = allowed_dir.join(".mount_ok");
        let inside_missing = allowed_dir.join(".mount_missing");
        let rclone_existing = rclone_dir.join(".mount_ok");
        std::fs::write(&outside_existing, b"secret").unwrap();
        std::fs::write(&inside_existing, b"ok").unwrap();
        std::fs::write(&rclone_existing, b"ok").unwrap();

        let mut base_cfg = AppConfig::default();
        base_cfg.auth.enabled = false;
        base_cfg.file_manager_roots = vec![FileManagerRoot {
            id: "r1".into(),
            name: "Allowed".into(),
            path: allowed_dir.to_string_lossy().to_string(),
        }];
        // Pre-existing enabled rule saved before operator tightened STRMFLOW_ALLOWED_LOCAL_ROOTS
        base_cfg.mount_checks = vec![CloudStatusRule {
            id: "legacy".into(),
            name: "LegacyMount".into(),
            enabled: true,
            sign_file: outside_dir
                .join(".legacy_mount")
                .to_string_lossy()
                .to_string(),
            sign_file_url: String::new(),
        }];

        let mut state = build_test_api_state(&data_dir, &base_cfg);
        state.allowed_local_roots = vec![allowed_dir.clone(), rclone_dir.clone()];
        state.coord.allowed_local_roots = vec![allowed_dir.clone(), rclone_dir.clone()];
        let app = build_router(state);

        let put_cfg = |app: Router, cfg: AppConfig| async move {
            let body = serde_json::to_vec(&cfg).unwrap();
            let resp = app
                .oneshot(
                    Request::builder()
                        .method("PUT")
                        .uri("/api/config")
                        .header("content-type", "application/json")
                        .body(Body::from(body))
                        .unwrap(),
                )
                .await
                .unwrap();
            resp.status()
        };

        let make_rule = |sign_file: String| CloudStatusRule {
            id: "mc1".into(),
            name: "Mount1".into(),
            enabled: true,
            sign_file,
            sign_file_url: String::new(),
        };

        // 0. Saving unrelated config changes with unchanged legacy mount_check succeeds (no lockout)
        let mut unrelated_cfg = base_cfg.clone();
        unrelated_cfg.google.qps_limit = 5.0;
        assert_eq!(put_cfg(app.clone(), unrelated_cfg).await, StatusCode::OK);

        // 1. Disabled rule pointing outside allowlist (non-system, non-data-dir) does not block saving config
        let mut disabled_ok_cfg = base_cfg.clone();
        disabled_ok_cfg.mount_checks = vec![CloudStatusRule {
            id: "mc_dis".into(),
            name: "Disabled".into(),
            enabled: false,
            sign_file: outside_missing.to_string_lossy().to_string(),
            sign_file_url: String::new(),
        }];
        assert_eq!(put_cfg(app.clone(), disabled_ok_cfg).await, StatusCode::OK);

        // 1b. Disabled rule pointing to --data-dir or protected system path is still rejected with 403
        let mut disabled_data_cfg = base_cfg.clone();
        disabled_data_cfg.mount_checks = vec![CloudStatusRule {
            id: "mc_dis_data".into(),
            name: "DisabledData".into(),
            enabled: false,
            sign_file: data_dir.join("strmflow.db").to_string_lossy().to_string(),
            sign_file_url: String::new(),
        }];
        assert_eq!(
            put_cfg(app.clone(), disabled_data_cfg).await,
            StatusCode::FORBIDDEN
        );

        // 2. Path traversal rejected by validate_app_config with 400
        let mut traversal_cfg = base_cfg.clone();
        traversal_cfg.mount_checks = vec![make_rule(format!(
            "{}/../outside/secret.txt",
            allowed_dir.to_string_lossy()
        ))];
        assert_eq!(
            put_cfg(app.clone(), traversal_cfg).await,
            StatusCode::BAD_REQUEST
        );

        // 3. New enabled rules pointing outside allowlist or to --data-dir rejected with 403
        for bad_path in [
            outside_existing.to_string_lossy().to_string(),
            outside_missing.to_string_lossy().to_string(),
            data_dir.join("strmflow.db").to_string_lossy().to_string(),
        ] {
            let mut bad_cfg = base_cfg.clone();
            bad_cfg.mount_checks = vec![make_rule(bad_path)];
            assert_eq!(put_cfg(app.clone(), bad_cfg).await, StatusCode::FORBIDDEN);
        }

        // 4. Escaping and dangling symlinks (with and without trailing `/`) rejected with 403
        #[cfg(unix)]
        {
            let escape_link = allowed_dir.join("escape_cfg_link");
            let dangling_link = allowed_dir.join("dangling_cfg_link");
            std::os::unix::fs::symlink(&outside_existing, &escape_link).unwrap();
            std::os::unix::fs::symlink(&outside_missing, &dangling_link).unwrap();
            for bad_link in [
                escape_link.to_string_lossy().to_string(),
                format!("{}/", escape_link.to_string_lossy()),
                format!("{}/", dangling_link.to_string_lossy()),
            ] {
                let mut bad_cfg = base_cfg.clone();
                bad_cfg.mount_checks = vec![make_rule(bad_link)];
                assert_eq!(put_cfg(app.clone(), bad_cfg).await, StatusCode::FORBIDDEN);
            }
        }

        // 5. Valid existing/missing sign files inside allowed_dir OR operator rclone_dir (not in file_manager_roots) accepted with 200
        for ok_path in [
            inside_existing.to_string_lossy().to_string(),
            inside_missing.to_string_lossy().to_string(),
            rclone_existing.to_string_lossy().to_string(),
            rclone_dir.join(".ready").to_string_lossy().to_string(),
        ] {
            let mut ok_cfg = base_cfg.clone();
            ok_cfg.mount_checks = vec![make_rule(ok_path)];
            assert_eq!(put_cfg(app.clone(), ok_cfg).await, StatusCode::OK);
        }
    }

    #[test]
    fn test_login_rate_limiter_per_ip_backoff_and_reset() {
        let mut limiter = LoginRateLimiter::with_limits(
            Duration::from_secs(300),
            3,
            15,
            120,
            Duration::from_secs(60),
            50,
            30,
            16,
            Duration::from_secs(60),
        );
        let base = Instant::now();
        let ip_a = IpAddr::V4(Ipv4Addr::new(203, 0, 113, 10));
        let ip_b = IpAddr::V4(Ipv4Addr::new(203, 0, 113, 11));

        // First two failures do not trigger lockout.
        assert_eq!(limiter.check_throttled(ip_a, base), None);
        limiter.record_failure(ip_a, base);
        assert_eq!(limiter.check_throttled(ip_a, base), None);
        limiter.record_failure(ip_a, base + Duration::from_secs(1));
        assert_eq!(
            limiter.check_throttled(ip_a, base + Duration::from_secs(1)),
            None
        );

        // 3rd failure triggers 15s lockout.
        let t_lock = base + Duration::from_secs(2);
        limiter.record_failure(ip_a, t_lock);
        assert_eq!(limiter.check_throttled(ip_a, t_lock), Some(15));
        assert_eq!(
            limiter.check_throttled(ip_a, t_lock + Duration::from_millis(9_500)),
            Some(6)
        );
        // Other IP is unaffected.
        assert_eq!(limiter.check_throttled(ip_b, t_lock), None);

        // After 15s lockout expires, a 4th failure within the sliding window doubles lockout to 30s.
        let t_after_first = t_lock + Duration::from_secs(15);
        assert_eq!(limiter.check_throttled(ip_a, t_after_first), None);
        limiter.record_failure(ip_a, t_after_first);
        assert_eq!(limiter.check_throttled(ip_a, t_after_first), Some(30));

        // Recording a failure for ip_b, then success for ip_a only clears ip_a.
        limiter.record_failure(ip_b, t_after_first);
        limiter.record_success(ip_a);
        assert_eq!(limiter.check_throttled(ip_a, t_after_first), None);
        assert!(limiter.per_ip.contains_key(&ip_b));
    }

    #[test]
    fn test_login_rate_limiter_global_limit_and_memory_bounds() {
        let mut limiter = LoginRateLimiter::with_limits(
            Duration::from_secs(30),
            5,
            15,
            120,
            Duration::from_secs(60),
            4,
            25,
            3,
            Duration::from_secs(10),
        );
        let base = Instant::now();

        // Distributed failures across 6 distinct IPs must respect max_entries = 3 and trigger global lockout at 4.
        for idx in 1..=6u8 {
            let ip = IpAddr::V4(Ipv4Addr::new(198, 51, 100, idx));
            limiter.record_failure(ip, base + Duration::from_millis(u64::from(idx) * 10));
            assert!(
                limiter.per_ip.len() <= 3,
                "per_ip map exceeded max_entries cap: {}",
                limiter.per_ip.len()
            );
        }

        let unseen_ip = IpAddr::V4(Ipv4Addr::new(192, 0, 2, 99));
        let wait = limiter.check_throttled(unseen_ip, base + Duration::from_secs(1));
        assert!(
            wait.is_some_and(|secs| (24..=25).contains(&secs)),
            "expected global lockout Retry-After near 25s, got {:?}",
            wait
        );

        // Advancing past both per-IP window, global window, and prune interval clears all expired entries.
        let t_expired = base + Duration::from_secs(65);
        assert_eq!(limiter.check_throttled(unseen_ip, t_expired), None);
        assert!(limiter.per_ip.is_empty());
        assert!(limiter.global_failures.is_empty());
    }

    #[tokio::test]
    async fn test_auth_login_rate_limit_429_retry_after_and_ignores_xff() {
        use tower::ServiceExt;

        let tmp = tempfile::TempDir::new().unwrap();
        let mut cfg = AppConfig::default();
        cfg.auth.enabled = true;
        cfg.auth.username = "admin".to_string();
        cfg.auth.password = hash_password("RateLimitSecret-001!");
        cfg.auth.api_token = "rate-limit-token-001".to_string();
        let state = build_test_api_state(tmp.path(), &cfg);
        let app = build_router(state);

        let peer_a = SocketAddr::from(([203, 0, 113, 10], 40000));
        for attempt in 0..LOGIN_PER_IP_MAX_FAILURES {
            let mut req = Request::builder()
                .method("POST")
                .uri("/api/auth/login")
                .header(header::CONTENT_TYPE, "application/json")
                // Spoof a different X-Forwarded-For on every attempt; must be ignored.
                .header("x-forwarded-for", format!("10.0.0.{}", attempt + 1))
                .body(Body::from(r#"{"username":"admin","password":"wrong"}"#))
                .unwrap();
            req.extensions_mut().insert(ConnectInfo(peer_a));
            let resp = app.clone().oneshot(req).await.unwrap();
            assert_eq!(
                resp.status(),
                StatusCode::UNAUTHORIZED,
                "attempt {} should return 401 before lockout",
                attempt + 1
            );
        }

        // Next attempt from the same peer IP (even with a new X-Forwarded-For) must be rejected with 429 + Retry-After.
        let mut throttled_req = Request::builder()
            .method("POST")
            .uri("/api/auth/login")
            .header(header::CONTENT_TYPE, "application/json")
            .header("x-forwarded-for", "10.0.0.250")
            .body(Body::from(
                r#"{"username":"admin","password":"RateLimitSecret-001!"}"#,
            ))
            .unwrap();
        throttled_req.extensions_mut().insert(ConnectInfo(peer_a));
        let throttled_resp = app.clone().oneshot(throttled_req).await.unwrap();
        assert_eq!(throttled_resp.status(), StatusCode::TOO_MANY_REQUESTS);
        let retry_after: u64 = throttled_resp
            .headers()
            .get(header::RETRY_AFTER)
            .and_then(|v| v.to_str().ok())
            .and_then(|s| s.parse().ok())
            .expect("429 response must include numeric Retry-After header");
        assert!(retry_after >= 1);

        // A different peer IP is not blocked by peer_a's per-IP lockout.
        let peer_b = SocketAddr::from(([198, 51, 100, 20], 40001));
        let mut other_ip_req = Request::builder()
            .method("POST")
            .uri("/api/auth/login")
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(
                r#"{"username":"admin","password":"RateLimitSecret-001!"}"#,
            ))
            .unwrap();
        other_ip_req.extensions_mut().insert(ConnectInfo(peer_b));
        let other_resp = app.clone().oneshot(other_ip_req).await.unwrap();
        assert_eq!(other_resp.status(), StatusCode::OK);
    }

    #[tokio::test]
    async fn test_auth_login_valid_login_resets_failure_counter() {
        use tower::ServiceExt;

        let tmp = tempfile::TempDir::new().unwrap();
        let mut cfg = AppConfig::default();
        cfg.auth.enabled = true;
        cfg.auth.username = "admin".to_string();
        cfg.auth.password = hash_password("ResetCounterSecret-002!");
        cfg.auth.api_token = "reset-counter-token-002".to_string();
        let state = build_test_api_state(tmp.path(), &cfg);
        let app = build_router(state);

        let peer = SocketAddr::from(([203, 0, 113, 11], 41000));
        // Fail (max - 1) times -> still allowed to authenticate.
        for _ in 0..(LOGIN_PER_IP_MAX_FAILURES - 1) {
            let mut req = Request::builder()
                .method("POST")
                .uri("/api/auth/login")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(r#"{"username":"admin","password":"wrong"}"#))
                .unwrap();
            req.extensions_mut().insert(ConnectInfo(peer));
            let resp = app.clone().oneshot(req).await.unwrap();
            assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
        }

        // Valid login succeeds and resets the peer's failure counter.
        let mut ok_req = Request::builder()
            .method("POST")
            .uri("/api/auth/login")
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(
                r#"{"username":"admin","password":"ResetCounterSecret-002!"}"#,
            ))
            .unwrap();
        ok_req.extensions_mut().insert(ConnectInfo(peer));
        let ok_resp = app.clone().oneshot(ok_req).await.unwrap();
        assert_eq!(ok_resp.status(), StatusCode::OK);
        assert!(ok_resp.headers().contains_key(header::SET_COOKIE));

        // Peer gets a fresh window of failures before hitting 429.
        for attempt in 0..LOGIN_PER_IP_MAX_FAILURES {
            let mut req = Request::builder()
                .method("POST")
                .uri("/api/auth/login")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(r#"{"username":"admin","password":"wrong"}"#))
                .unwrap();
            req.extensions_mut().insert(ConnectInfo(peer));
            let resp = app.clone().oneshot(req).await.unwrap();
            assert_eq!(
                resp.status(),
                StatusCode::UNAUTHORIZED,
                "post-reset failure {} should return 401",
                attempt + 1
            );
        }

        let mut locked_req = Request::builder()
            .method("POST")
            .uri("/api/auth/login")
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(r#"{"username":"admin","password":"wrong"}"#))
            .unwrap();
        locked_req.extensions_mut().insert(ConnectInfo(peer));
        let locked_resp = app.clone().oneshot(locked_req).await.unwrap();
        assert_eq!(locked_resp.status(), StatusCode::TOO_MANY_REQUESTS);
        assert!(locked_resp.headers().contains_key(header::RETRY_AFTER));
    }

    #[tokio::test]
    async fn test_auth_login_saturated_concurrency_returns_429_without_blocking() {
        use tower::ServiceExt;

        let tmp = tempfile::TempDir::new().unwrap();
        let mut cfg = AppConfig::default();
        cfg.auth.enabled = true;
        cfg.auth.username = "admin".to_string();
        cfg.auth.password = hash_password("SemaphoreSecret-003!");
        cfg.auth.api_token = "semaphore-token-003".to_string();
        let state = build_test_api_state(tmp.path(), &cfg);
        let sem = Arc::clone(&state.login_verify_semaphore);
        let app = build_router(state);

        // Saturate all login verification permits.
        let held_permits = sem
            .acquire_many_owned(LOGIN_VERIFY_CONCURRENCY as u32)
            .await
            .expect("acquire all login_verify_semaphore permits");

        let peer = SocketAddr::from(([203, 0, 113, 12], 42000));
        let mut req = Request::builder()
            .method("POST")
            .uri("/api/auth/login")
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(
                r#"{"username":"admin","password":"SemaphoreSecret-003!"}"#,
            ))
            .unwrap();
        req.extensions_mut().insert(ConnectInfo(peer));

        let resp = tokio::time::timeout(Duration::from_secs(2), app.clone().oneshot(req))
            .await
            .expect("saturated login must return 429 immediately without blocking")
            .unwrap();
        assert_eq!(resp.status(), StatusCode::TOO_MANY_REQUESTS);
        assert_eq!(
            resp.headers()
                .get(header::RETRY_AFTER)
                .and_then(|v| v.to_str().ok()),
            Some("1")
        );

        // Releasing permits allows login to proceed normally.
        drop(held_permits);
        let mut retry_req = Request::builder()
            .method("POST")
            .uri("/api/auth/login")
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(
                r#"{"username":"admin","password":"SemaphoreSecret-003!"}"#,
            ))
            .unwrap();
        retry_req.extensions_mut().insert(ConnectInfo(peer));
        let retry_resp = app.oneshot(retry_req).await.unwrap();
        assert_eq!(retry_resp.status(), StatusCode::OK);
    }

    #[tokio::test]
    async fn test_import_service_accounts_atomic_rollback_and_cache_invalidation() {
        use rsa::pkcs8::EncodePrivateKey;
        use rsa::RsaPrivateKey;
        use tempfile::TempDir;
        use tower::ServiceExt;

        let tmp = TempDir::new().unwrap();
        let mut cfg = AppConfig::default();
        cfg.auth.enabled = true;
        cfg.auth.api_token = "sa-import-test-token".to_string();
        let state = build_test_api_state(tmp.path(), &cfg);

        let mut rng = rand::thread_rng();
        let pk = RsaPrivateKey::new(&mut rng, 2048).expect("generate RSA key");
        let valid_pem = pk
            .to_pkcs8_pem(rsa::pkcs8::LineEnding::LF)
            .expect("encode PKCS#8 PEM")
            .to_string();

        // Seed an existing SA and prime its in-memory gdrive token cache.
        let existing_sa = GoogleAccount {
            id: "sa-existing-1".to_string(),
            name: "Existing SA".to_string(),
            email: "existing@demo.iam.gserviceaccount.com".to_string(),
            auth_type: GoogleAuthType::ServiceAccount,
            client_id: "cid-old".to_string(),
            client_secret: String::new(),
            refresh_token: String::new(),
            sa_private_key: valid_pem.clone(),
            sa_project_id: "proj-1".to_string(),
            sa_token_uri: "https://oauth2.googleapis.com/token".to_string(),
            oauth_scopes: String::new(),
            qps_limit: None,
            enabled: true,
            read_only_lock: false,
            created_at: Utc::now(),
        };
        state.coord.db.upsert_account(&existing_sa).await.unwrap();
        state
            .coord
            .gdrive
            .seed_test_access_token(&existing_sa.id, "tok-before-import");
        assert!(state.coord.gdrive.has_cached_access_token(&existing_sa.id));

        let app = build_router(state.clone());

        // 1. Validation failure on the 2nd item must NOT persist item #1 or invalidate cache.
        let bad_batch = serde_json::json!([
            {
                "client_email": "existing@demo.iam.gserviceaccount.com",
                "private_key": valid_pem,
                "project_id": "proj-1",
                "client_id": "cid-updated",
                "token_uri": "https://oauth2.googleapis.com/token"
            },
            {
                "client_email": "broken@demo.iam.gserviceaccount.com",
                "private_key": "-----BEGIN PRIVATE KEY-----\nNOT_VALID\n-----END PRIVATE KEY-----",
                "project_id": "proj-1",
                "client_id": "cid-broken",
                "token_uri": "https://oauth2.googleapis.com/token"
            }
        ]);
        let req = Request::builder()
            .method("POST")
            .uri("/api/accounts/import-sa")
            .header(header::AUTHORIZATION, "Bearer sa-import-test-token")
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(
                serde_json::json!({
                    "sa_json_text": bad_batch.to_string(),
                    "new_pool_name": "ShouldNotExist"
                })
                .to_string(),
            ))
            .unwrap();
        let resp = app.clone().oneshot(req).await.unwrap();
        assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
        assert!(
            state.coord.gdrive.has_cached_access_token(&existing_sa.id),
            "cache must not be invalidated when validation fails"
        );
        let accts_after_val_fail = state.coord.db.list_accounts().await.unwrap();
        assert_eq!(accts_after_val_fail.len(), 1);
        assert_eq!(accts_after_val_fail[0].client_id, "cid-old");
        assert!(state.coord.db.list_pools().await.unwrap().is_empty());

        // 2. Write failure during pool creation must roll back ALL account writes atomically.
        {
            let conn = state.coord.db.lock_writer_raw();
            conn.execute_batch(
                "CREATE TRIGGER fail_pool_insert BEFORE INSERT ON gd_account_pools
                 BEGIN
                     SELECT RAISE(ABORT, 'injected_pool_insert_fail');
                 END;",
            )
            .unwrap();
        }
        let good_batch = serde_json::json!([
            {
                "client_email": "existing@demo.iam.gserviceaccount.com",
                "private_key": valid_pem,
                "project_id": "proj-1",
                "client_id": "cid-updated",
                "token_uri": "https://oauth2.googleapis.com/token"
            },
            {
                "client_email": "new-sa@demo.iam.gserviceaccount.com",
                "private_key": valid_pem,
                "project_id": "proj-1",
                "client_id": "cid-new",
                "token_uri": "https://oauth2.googleapis.com/token"
            }
        ]);
        let req = Request::builder()
            .method("POST")
            .uri("/api/accounts/import-sa")
            .header(header::AUTHORIZATION, "Bearer sa-import-test-token")
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(
                serde_json::json!({
                    "sa_json_text": good_batch.to_string(),
                    "new_pool_name": "RollbackPool"
                })
                .to_string(),
            ))
            .unwrap();
        let resp = app.clone().oneshot(req).await.unwrap();
        assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
        assert!(
            state.coord.gdrive.has_cached_access_token(&existing_sa.id),
            "cache must not be invalidated when DB transaction rolls back"
        );
        let accts_after_tx_fail = state.coord.db.list_accounts().await.unwrap();
        assert_eq!(accts_after_tx_fail.len(), 1);
        assert_eq!(accts_after_tx_fail[0].client_id, "cid-old");

        // Drop trigger and verify successful atomic commit + cache invalidation.
        {
            let conn = state.coord.db.lock_writer_raw();
            conn.execute_batch("DROP TRIGGER fail_pool_insert;")
                .unwrap();
        }
        let req = Request::builder()
            .method("POST")
            .uri("/api/accounts/import-sa")
            .header(header::AUTHORIZATION, "Bearer sa-import-test-token")
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(
                serde_json::json!({
                    "sa_json_text": good_batch.to_string(),
                    "new_pool_name": "CommittedPool"
                })
                .to_string(),
            ))
            .unwrap();
        let resp = app.oneshot(req).await.unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        let body = read_json_body(resp).await;
        assert_eq!(body["created"], 1);
        assert_eq!(body["updated"], 1);
        assert_eq!(body["account_ids"].as_array().unwrap().len(), 2);
        assert!(body["pool_id"].as_str().unwrap().starts_with("pool-"));
        assert!(
            !state.coord.gdrive.has_cached_access_token(&existing_sa.id),
            "existing SA cache must be invalidated after commit"
        );
        let accts_after_ok = state.coord.db.list_accounts().await.unwrap();
        assert_eq!(accts_after_ok.len(), 2);
        let pools_after_ok = state.coord.db.list_pools().await.unwrap();
        assert_eq!(pools_after_ok.len(), 1);
        assert_eq!(pools_after_ok[0].account_ids.len(), 2);
    }

    #[tokio::test]
    async fn test_cleanup_invalid_accounts_atomic_rollback_and_cache_invalidation() {
        use tempfile::TempDir;
        use tower::ServiceExt;

        let tmp = TempDir::new().unwrap();
        let mut cfg = AppConfig::default();
        cfg.auth.enabled = true;
        cfg.auth.api_token = "sa-cleanup-test-token".to_string();
        let state = build_test_api_state(tmp.path(), &cfg);

        let mk_sa = |id: &str, name: &str| GoogleAccount {
            id: id.to_string(),
            name: name.to_string(),
            email: format!("{}@demo.iam.gserviceaccount.com", id),
            auth_type: GoogleAuthType::ServiceAccount,
            client_id: String::new(),
            client_secret: String::new(),
            refresh_token: String::new(),
            sa_private_key: String::new(),
            sa_project_id: "proj-clean".to_string(),
            sa_token_uri: String::new(),
            oauth_scopes: String::new(),
            qps_limit: None,
            enabled: true,
            read_only_lock: false,
            created_at: Utc::now(),
        };

        for (id, name) in [
            ("sa-bound", "Bound SA"),
            ("sa-del-1", "Delete SA 1"),
            ("sa-del-2", "Delete SA 2"),
        ] {
            state
                .coord
                .db
                .upsert_account(&mk_sa(id, name))
                .await
                .unwrap();
            state
                .coord
                .gdrive
                .seed_test_access_token(id, &format!("tok-{}", id));
        }

        state
            .coord
            .db
            .upsert_drive(&DriveRecord {
                drive_id: "drv-bound-1".to_string(),
                account_id: "sa-bound".to_string(),
                drive_name: "BoundDrive".to_string(),
                is_team_drive: true,
                start_page_token: "1".to_string(),
                watch_channel_id: String::new(),
                watch_resource_id: String::new(),
                watch_expiration: None,
                total_nodes: 0,
                last_full_sync_at: None,
                last_inc_sync_at: None,
                remark: String::new(),
                pool_id: String::new(),
                pull_concurrency_mode: "manual".to_string(),
                pull_concurrency: 0,
                pull_calibrated_at: None,
                watch_account_id: "sa-del-1".to_string(),
                pull_stream_cap: 0,
            })
            .await
            .unwrap();

        state
            .coord
            .db
            .upsert_pool(&AccountPool {
                id: "pool-clean-1".to_string(),
                name: "CleanPool".to_string(),
                description: String::new(),
                account_ids: vec![
                    "sa-bound".to_string(),
                    "sa-del-1".to_string(),
                    "sa-del-2".to_string(),
                    "sa-dangling".to_string(),
                ],
                strategy: PoolScheduleStrategy::LeastInflight,
                max_concurrency: 0,
                cooldown_base_secs: 15,
                created_at: Utc::now(),
            })
            .await
            .unwrap();

        let app = build_router(state.clone());

        // 1. Inject failure on pool update -> all account deletions must roll back atomically.
        {
            let conn = state.coord.db.lock_writer_raw();
            conn.execute_batch(
                "CREATE TRIGGER fail_pool_update BEFORE UPDATE ON gd_account_pools
                 BEGIN
                     SELECT RAISE(ABORT, 'injected_pool_update_fail');
                 END;",
            )
            .unwrap();
        }
        let payload = serde_json::json!({
            "mode": "delete_accounts",
            "account_ids": ["sa-bound", "sa-del-1", "sa-del-2"],
            "prune_dangling_refs": true,
            "allow_bound_drives": false
        })
        .to_string();

        let req = Request::builder()
            .method("POST")
            .uri("/api/accounts/cleanup-invalid")
            .header(header::AUTHORIZATION, "Bearer sa-cleanup-test-token")
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(payload.clone()))
            .unwrap();
        let resp = app.clone().oneshot(req).await.unwrap();
        assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
        assert_eq!(state.coord.db.list_accounts().await.unwrap().len(), 3);
        assert!(state.coord.gdrive.has_cached_access_token("sa-del-1"));
        assert!(state.coord.gdrive.has_cached_access_token("sa-del-2"));
        assert!(state.coord.gdrive.has_cached_access_token("sa-bound"));

        // 2. Drop trigger and run cleanup -> commits atomically, preserves exact counts, invalidates deleted caches.
        {
            let conn = state.coord.db.lock_writer_raw();
            conn.execute_batch("DROP TRIGGER fail_pool_update;")
                .unwrap();
        }
        let req = Request::builder()
            .method("POST")
            .uri("/api/accounts/cleanup-invalid")
            .header(header::AUTHORIZATION, "Bearer sa-cleanup-test-token")
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(payload))
            .unwrap();
        let resp = app.oneshot(req).await.unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        let body = read_json_body(resp).await;
        assert_eq!(body["ok"], true);
        assert_eq!(body["deleted_count"], 2);
        assert_eq!(body["dangling_pruned"], 1);
        assert_eq!(body["skipped_bound"].as_array().unwrap().len(), 1);
        assert_eq!(body["skipped_bound"][0]["account_id"], "sa-bound");

        let remaining_accts = state.coord.db.list_accounts().await.unwrap();
        assert_eq!(remaining_accts.len(), 1);
        assert_eq!(remaining_accts[0].id, "sa-bound");
        let pool = state
            .coord
            .db
            .get_pool("pool-clean-1")
            .await
            .unwrap()
            .unwrap();
        assert_eq!(pool.account_ids, vec!["sa-bound".to_string()]);
        let drv = state
            .coord
            .db
            .get_drive("drv-bound-1")
            .await
            .unwrap()
            .unwrap();
        assert!(drv.watch_account_id.is_empty());

        assert!(!state.coord.gdrive.has_cached_access_token("sa-del-1"));
        assert!(!state.coord.gdrive.has_cached_access_token("sa-del-2"));
        assert!(state.coord.gdrive.has_cached_access_token("sa-bound"));
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn test_readyz_stays_responsive_during_heavy_sqlite_hot_paths() {
        use rsa::pkcs8::EncodePrivateKey;
        use rsa::RsaPrivateKey;
        use tempfile::TempDir;
        use tower::ServiceExt;

        let tmp = TempDir::new().unwrap();
        let mut cfg = AppConfig::default();
        cfg.auth.enabled = true;
        cfg.auth.api_token = "readyz-load-token".to_string();
        let state = build_test_api_state(tmp.path(), &cfg);

        // Seed two drives with 1,500 nodes each for delete_drive and list_all_drive_nodes.
        for (did, name) in [
            ("drv_heavy_del", "HeavyDel"),
            ("drv_heavy_scan", "HeavyScan"),
        ] {
            let drv = DriveRecord {
                drive_id: did.to_string(),
                account_id: "acc-1".to_string(),
                drive_name: name.to_string(),
                is_team_drive: true,
                start_page_token: "10".to_string(),
                watch_channel_id: String::new(),
                watch_resource_id: String::new(),
                watch_expiration: None,
                total_nodes: 0,
                last_full_sync_at: None,
                last_inc_sync_at: None,
                remark: String::new(),
                pool_id: String::new(),
                pull_concurrency_mode: "manual".to_string(),
                pull_concurrency: 0,
                pull_calibrated_at: None,
                watch_account_id: String::new(),
                pull_stream_cap: 0,
            };
            let mut nodes = Vec::with_capacity(1500);
            for i in 0..1500usize {
                nodes.push(CloudNode {
                    id: format!("{}_node_{}", did, i),
                    drive_id: did.to_string(),
                    parent_id: did.to_string(),
                    name: format!("movie_{:04}.mkv", i),
                    mime_type: "video/x-matroska".to_string(),
                    is_dir: false,
                    size: 1024,
                    md5_checksum: format!("md5_{}", i),
                    modified_time: 1_700_000_000,
                    shortcut_target_id: String::new(),
                    shortcut_target_mime: String::new(),
                    trashed: false,
                });
            }
            state
                .coord
                .db
                .replace_drive_tree(&drv, &nodes)
                .await
                .unwrap();
        }

        let mut rng = rand::thread_rng();
        let pk = RsaPrivateKey::new(&mut rng, 2048).expect("generate RSA key");
        let valid_pem = pk
            .to_pkcs8_pem(rsa::pkcs8::LineEnding::LF)
            .expect("encode PKCS#8 PEM")
            .to_string();
        let bulk_sas: Vec<serde_json::Value> = (0..8)
            .map(|i| {
                serde_json::json!({
                    "client_email": format!("bulk-sa-{}@demo.iam.gserviceaccount.com", i),
                    "private_key": valid_pem,
                    "project_id": "proj-load",
                    "client_id": format!("cid-{}", i),
                    "token_uri": "https://oauth2.googleapis.com/token"
                })
            })
            .collect();
        let import_body = serde_json::json!({
            "sa_json_text": serde_json::Value::Array(bulk_sas).to_string(),
            "new_pool_name": "BulkLoadPool"
        })
        .to_string();

        let app = build_router(state.clone());

        // Launch delete_drive, repeated list_all_drive_nodes, and bulk import_service_accounts concurrently.
        let app_del = app.clone();
        let del_task = tokio::spawn(async move {
            let req = Request::builder()
                .method("DELETE")
                .uri("/api/drives/drv_heavy_del")
                .header(header::AUTHORIZATION, "Bearer readyz-load-token")
                .body(Body::empty())
                .unwrap();
            let resp = app_del.oneshot(req).await.unwrap();
            assert_eq!(resp.status(), StatusCode::OK);
        });

        let db_scan = state.coord.db.clone();
        let scan_task = tokio::spawn(async move {
            for _ in 0..4 {
                let nodes = db_scan
                    .list_all_drive_nodes("drv_heavy_scan")
                    .await
                    .unwrap();
                assert_eq!(nodes.len(), 1501);
            }
        });

        let app_imp = app.clone();
        let imp_task = tokio::spawn(async move {
            let req = Request::builder()
                .method("POST")
                .uri("/api/accounts/import-sa")
                .header(header::AUTHORIZATION, "Bearer readyz-load-token")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(import_body))
                .unwrap();
            let resp = app_imp.oneshot(req).await.unwrap();
            assert_eq!(resp.status(), StatusCode::OK);
        });

        // Probe /readyz concurrently on the 2-worker Tokio runtime and verify no worker starvation.
        let mut latencies_ms = Vec::with_capacity(16);
        for _ in 0..16 {
            let t0 = std::time::Instant::now();
            let req = Request::builder()
                .method("GET")
                .uri("/readyz")
                .body(Body::empty())
                .unwrap();
            let resp = tokio::time::timeout(Duration::from_secs(3), app.clone().oneshot(req))
                .await
                .expect("/readyz must not stall during heavy SQLite hot paths")
                .unwrap();
            assert_eq!(resp.status(), StatusCode::OK);
            latencies_ms.push(t0.elapsed().as_millis());
        }

        del_task.await.unwrap();
        scan_task.await.unwrap();
        imp_task.await.unwrap();

        latencies_ms.sort_unstable();
        let p95 = latencies_ms[(latencies_ms.len() * 95 / 100).min(latencies_ms.len() - 1)];
        assert!(
            p95 < 1000,
            "/readyz P95 latency should stay responsive under heavy SQLite load (got {}ms, all={:?})",
            p95,
            latencies_ms
        );
    }

    #[test]
    fn test_target_origin_matches_and_wechat_default_origin() {
        // Default port normalization and case/path/query invariance
        assert!(target_origin_matches("http://host:80", "http://host"));
        assert!(target_origin_matches(
            "http://HOST:80/a/b?x=1",
            "http://host/c"
        ));
        assert!(target_origin_matches(
            "https://host:443/hook",
            "https://HOST"
        ));
        assert!(target_origin_matches(
            "http://127.0.0.1:8096/emby",
            "http://127.0.0.1:8096/"
        ));
        assert!(target_origin_matches(
            "http://[::1]:8096/emby",
            "http://[::1]:8096"
        ));

        // Scheme, host, and port mismatches fail closed
        assert!(!target_origin_matches("https://host", "http://host"));
        assert!(!target_origin_matches("http://host:81", "http://host"));
        assert!(!target_origin_matches("https://host:8443", "https://host"));
        assert!(!target_origin_matches("http://other.local", "http://host"));
        assert!(!target_origin_matches(
            "http://127.0.0.1:8097",
            "http://127.0.0.1:8096"
        ));

        // Empty, whitespace, invalid, control-char, or non-http(s) URLs fail closed
        assert!(!target_origin_matches("", ""));
        assert!(!target_origin_matches("   ", "http://host"));
        assert!(!target_origin_matches("http://host", ""));
        assert!(!target_origin_matches("not-a-url", "not-a-url"));
        assert!(!target_origin_matches("ftp://host:21", "ftp://host:21"));
        assert!(!target_origin_matches(
            "http://host\r\n/path",
            "http://host"
        ));

        // WeChat proxy_url treats empty consistently as https://qyapi.weixin.qq.com
        assert!(wechat_origin_matches("", ""));
        assert!(wechat_origin_matches("", "https://qyapi.weixin.qq.com"));
        assert!(wechat_origin_matches(
            "https://qyapi.weixin.qq.com:443/",
            ""
        ));
        assert!(wechat_origin_matches(
            "https://proxy.corp.local:443/prefix",
            "https://proxy.corp.local"
        ));
        assert!(!wechat_origin_matches("", "https://proxy.corp.local"));
        assert!(!wechat_origin_matches("https://proxy.corp.local", ""));
        assert!(!wechat_origin_matches(
            "http://qyapi.weixin.qq.com",
            "https://qyapi.weixin.qq.com"
        ));
        assert!(!wechat_origin_matches("invalid-url", ""));
    }

    #[test]
    fn test_merge_preserved_config_secrets_binds_secrets_to_target_origin() {
        let mut stored = AppConfig::default();
        stored.wechat.proxy_url = String::new(); // effective https://qyapi.weixin.qq.com
        stored.wechat.appsecret = "INERT_WECHAT_APPSECRET".into();
        stored.wechat.bot_webhook_key = "INERT_WECHAT_BOT_KEY".into();
        stored.custom_notify.url = "http://notify.local/v1".into();
        stored
            .custom_notify
            .headers
            .insert("Authorization".into(), "Bearer INERT_CUSTOM_TOKEN".into());
        stored
            .custom_notify
            .headers
            .insert("X-Source".into(), "strmflow".into());
        stored.emby_servers.push(EmbyServerConfig {
            id: "emby-1".into(),
            name: "Emby".into(),
            enabled: true,
            host: "http://emby.local:80".into(),
            public_host: String::new(),
            api_key: "INERT_EMBY_KEY".into(),
            time_delay: 1,
            refresh_on_strm: true,
            refresh_on_metadata: true,
            refresh_on_wash: true,
            path_mappings: vec![],
        });
        stored.rclone_targets.push(RcloneTarget {
            id: "rc-1".into(),
            name: "Rclone".into(),
            enabled: true,
            host: "https://rclone.local:443/rc".into(),
            endpoint: "/vfs/refresh".into(),
            username: "rcuser".into(),
            password: "INERT_RCLONE_PASS".into(),
            clear_password: false,
            timeout_seconds: 60,
            wait_sync: true,
            mappings: vec![],
            regex_mappings: vec![],
        });
        stored.alist_targets.push(AlistTarget {
            id: "al-1".into(),
            name: "Alist".into(),
            enabled: true,
            host: "http://alist.local:5244".into(),
            token: "INERT_ALIST_TOKEN".into(),
            timeout_seconds: 60,
            mappings: vec![],
            regex_mappings: vec![],
        });
        let mut wh_headers = HashMap::new();
        wh_headers.insert("X-Webhook-Token".into(), "INERT_WH_HDR_TOKEN".into());
        wh_headers.insert("X-Custom".into(), "plain".into());
        stored.outbound_webhooks.push(OutboundWebhookConfig {
            id: "wh-1".into(),
            name: "Hook".into(),
            enabled: true,
            url: "https://hook.local/events".into(),
            timeout_seconds: 60,
            secret: "INERT_WH_SECRET".into(),
            clear_secret: false,
            format: WebhookFormat::NativeJson,
            notify_unmatched: true,
            expand_folder_delete: false,
            headers: wh_headers,
            custom_body_template: String::new(),
            path_mappings: vec![],
            regex_mappings: vec![],
        });

        // 1. Same normalized origin (including default port normalization and path changes) preserves secrets
        let mut same_origin = redact_config(stored.clone());
        same_origin.wechat.proxy_url = "https://QYAPI.WEIXIN.QQ.COM:443/".into();
        same_origin.custom_notify.url = "http://NOTIFY.LOCAL:80/v2/send".into();
        same_origin.emby_servers[0].host = "http://emby.local/emby".into();
        same_origin.emby_servers[0].name = "Renamed Emby".into();
        same_origin.rclone_targets[0].host = "https://rclone.local".into();
        same_origin.alist_targets[0].host = "http://ALIST.LOCAL:5244/api".into();
        same_origin.outbound_webhooks[0].url = "https://hook.local:443/v2/events".into();

        let merged_same = merge_preserved_config_secrets(same_origin, &stored);
        assert_eq!(merged_same.wechat.appsecret, "INERT_WECHAT_APPSECRET");
        assert_eq!(merged_same.wechat.bot_webhook_key, "INERT_WECHAT_BOT_KEY");
        assert_eq!(
            merged_same
                .custom_notify
                .headers
                .get("Authorization")
                .unwrap(),
            "Bearer INERT_CUSTOM_TOKEN"
        );
        assert_eq!(merged_same.emby_servers[0].api_key, "INERT_EMBY_KEY");
        assert_eq!(merged_same.rclone_targets[0].password, "INERT_RCLONE_PASS");
        assert_eq!(merged_same.alist_targets[0].token, "INERT_ALIST_TOKEN");
        assert_eq!(merged_same.outbound_webhooks[0].secret, "INERT_WH_SECRET");
        assert_eq!(
            merged_same.outbound_webhooks[0]
                .headers
                .get("X-Webhook-Token")
                .unwrap(),
            "INERT_WH_HDR_TOKEN"
        );

        // 2. Changed scheme, host, or port must NOT reuse stored secrets or sensitive headers
        let mut changed_origin = redact_config(stored.clone());
        changed_origin.wechat.proxy_url = "https://attacker.example".into(); // host change
        changed_origin.custom_notify.url = "https://notify.local/v1".into(); // scheme change
        changed_origin.emby_servers[0].host = "http://emby.local:8096".into(); // port change
        changed_origin.rclone_targets[0].host = "http://rclone.local:443/rc".into(); // scheme change
        changed_origin.alist_targets[0].host = "http://attacker.example:5244".into(); // host change
        changed_origin.outbound_webhooks[0].url = "https://hook.local:8443/events".into(); // port change

        let merged_changed = merge_preserved_config_secrets(changed_origin, &stored);
        assert!(merged_changed.wechat.appsecret.is_empty());
        assert!(merged_changed.wechat.bot_webhook_key.is_empty());
        assert_eq!(
            merged_changed
                .custom_notify
                .headers
                .get("Authorization")
                .unwrap(),
            ""
        );
        assert_eq!(
            merged_changed
                .custom_notify
                .headers
                .get("X-Source")
                .unwrap(),
            "strmflow"
        );
        assert!(merged_changed.emby_servers[0].api_key.is_empty());
        assert!(merged_changed.rclone_targets[0].password.is_empty());
        assert!(merged_changed.alist_targets[0].token.is_empty());
        assert!(merged_changed.outbound_webhooks[0].secret.is_empty());
        assert_eq!(
            merged_changed.outbound_webhooks[0]
                .headers
                .get("X-Webhook-Token")
                .unwrap(),
            ""
        );
        assert_eq!(
            merged_changed.outbound_webhooks[0]
                .headers
                .get("X-Custom")
                .unwrap(),
            "plain"
        );

        // 3. Explicit new secret supplied alongside origin change is kept
        let mut rotated = redact_config(stored.clone());
        rotated.emby_servers[0].host = "http://new-emby.local:8096".into();
        rotated.emby_servers[0].api_key = "NEW_EMBY_KEY".into();
        let merged_rotated = merge_preserved_config_secrets(rotated, &stored);
        assert_eq!(merged_rotated.emby_servers[0].api_key, "NEW_EMBY_KEY");
    }

    #[tokio::test]
    async fn test_integration_test_handlers_bind_secrets_to_target_origin() {
        use axum::extract::Request as AxumRequest;
        use base64::Engine;
        use tower::ServiceExt;

        #[derive(Clone, Debug)]
        struct CapturedReq {
            uri: String,
            headers: Vec<(String, String)>,
        }

        async fn spawn_mock_target() -> (String, Arc<Mutex<Vec<CapturedReq>>>) {
            let captured: Arc<Mutex<Vec<CapturedReq>>> = Arc::new(Mutex::new(Vec::new()));
            let cap_clone = Arc::clone(&captured);
            let app = axum::Router::new().fallback(move |req: AxumRequest| {
                let cap = Arc::clone(&cap_clone);
                async move {
                    let uri = req.uri().to_string();
                    let headers: Vec<(String, String)> = req
                        .headers()
                        .iter()
                        .map(|(k, v)| {
                            (
                                k.as_str().to_ascii_lowercase(),
                                v.to_str().unwrap_or("").to_string(),
                            )
                        })
                        .collect();
                    cap.lock().push(CapturedReq {
                        uri: uri.clone(),
                        headers,
                    });
                    if uri.starts_with("/System/Info") {
                        Json(json!({ "ServerName": "MockEmby", "Version": "4.8.0" }))
                    } else if uri.starts_with("/Library/VirtualFolders") {
                        Json(json!([]))
                    } else if uri.starts_with("/cgi-bin/gettoken") {
                        Json(json!({ "errcode": 0, "access_token": "mock-at", "expires_in": 7200 }))
                    } else if uri.starts_with("/cgi-bin/message/send")
                        || uri.starts_with("/cgi-bin/webhook/send")
                    {
                        Json(json!({ "errcode": 0, "errmsg": "ok" }))
                    } else {
                        Json(json!({ "code": 200, "message": "ok", "data": { "username": "admin" } }))
                    }
                }
            });
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let addr = listener.local_addr().unwrap();
            tokio::spawn(async move {
                let _ = axum::serve(listener, app).await;
            });
            (format!("http://{}", addr), captured)
        }

        let (stored_origin, stored_reqs) = spawn_mock_target().await;
        let (other_origin, other_reqs) = spawn_mock_target().await;

        let tmp = tempfile::TempDir::new().unwrap();
        let mut cfg = AppConfig::default();
        cfg.auth.enabled = false;
        cfg.server.outbound_allowlist = vec!["127.0.0.1".to_string()];
        cfg.wechat.mode = "webhook_bot".into();
        cfg.wechat.corpid = "corp-1".into();
        cfg.wechat.agentid = "1000001".into();
        cfg.wechat.proxy_url = stored_origin.clone();
        cfg.wechat.appsecret = "INERT_WECHAT_APPSECRET_WIRE".into();
        cfg.wechat.bot_webhook_key = "INERT_WECHAT_BOT_KEY_WIRE".into();
        cfg.custom_notify.url = format!("{}/notify", stored_origin);
        cfg.custom_notify.method = "POST".into();
        cfg.custom_notify.headers.insert(
            "Authorization".into(),
            "Bearer INERT_CUSTOM_AUTH_WIRE".into(),
        );
        cfg.emby_servers.push(EmbyServerConfig {
            id: "emby-wire".into(),
            name: "Emby Wire".into(),
            enabled: true,
            host: stored_origin.clone(),
            public_host: String::new(),
            api_key: "INERT_EMBY_KEY_WIRE".into(),
            time_delay: 1,
            refresh_on_strm: true,
            refresh_on_metadata: true,
            refresh_on_wash: true,
            path_mappings: vec![],
        });
        cfg.rclone_targets.push(RcloneTarget {
            id: "rc-wire".into(),
            name: "Rclone Wire".into(),
            enabled: true,
            host: stored_origin.clone(),
            endpoint: "/vfs/refresh".into(),
            username: "rcuser".into(),
            password: "INERT_RCLONE_PASS_WIRE".into(),
            clear_password: false,
            timeout_seconds: 10,
            wait_sync: false,
            mappings: vec![],
            regex_mappings: vec![],
        });
        cfg.alist_targets.push(AlistTarget {
            id: "al-wire".into(),
            name: "Alist Wire".into(),
            enabled: true,
            host: stored_origin.clone(),
            token: "INERT_ALIST_TOKEN_WIRE".into(),
            timeout_seconds: 10,
            mappings: vec![],
            regex_mappings: vec![],
        });
        let mut wh_headers = HashMap::new();
        wh_headers.insert("X-Webhook-Token".into(), "INERT_WH_HDR_WIRE".into());
        cfg.outbound_webhooks.push(OutboundWebhookConfig {
            id: "wh-wire".into(),
            name: "Hook Wire".into(),
            enabled: true,
            url: format!("{}/hook", stored_origin),
            timeout_seconds: 10,
            secret: "INERT_WH_SECRET_WIRE".into(),
            clear_secret: false,
            format: WebhookFormat::NativeJson,
            notify_unmatched: true,
            expand_folder_delete: false,
            headers: wh_headers,
            custom_body_template: String::new(),
            path_mappings: vec![],
            regex_mappings: vec![],
        });

        let state = build_test_api_state(tmp.path(), &cfg);
        let app = build_router(state);

        let post = |uri: &str, payload: serde_json::Value| {
            let app = app.clone();
            let uri = uri.to_string();
            async move {
                let req = Request::builder()
                    .method("POST")
                    .uri(&uri)
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(serde_json::to_vec(&payload).unwrap()))
                    .unwrap();
                app.oneshot(req).await.unwrap()
            }
        };

        let red = redact_config(cfg.clone());
        let expected_rclone_basic = format!(
            "Basic {}",
            base64::engine::general_purpose::STANDARD.encode("rcuser:INERT_RCLONE_PASS_WIRE")
        );

        // --- A. Matching origin: all five handlers preserve and transmit stored secrets ---
        let r = post(
            "/api/emby/test",
            serde_json::to_value(&red.emby_servers[0]).unwrap(),
        )
        .await;
        assert_eq!(r.status(), StatusCode::OK);

        let r = post(
            "/api/test/rclone",
            serde_json::to_value(&red.rclone_targets[0]).unwrap(),
        )
        .await;
        assert_eq!(r.status(), StatusCode::OK);

        let r = post(
            "/api/test/alist",
            serde_json::to_value(&red.alist_targets[0]).unwrap(),
        )
        .await;
        assert_eq!(r.status(), StatusCode::OK);

        let r = post(
            "/api/test/notify",
            json!({ "channel": "wechat", "config": red }),
        )
        .await;
        assert_eq!(r.status(), StatusCode::OK);

        let mut red_wechat_app = red.clone();
        red_wechat_app.wechat.mode = "app".into();
        let r = post(
            "/api/test/notify",
            json!({ "channel": "wechat", "config": red_wechat_app }),
        )
        .await;
        assert_eq!(r.status(), StatusCode::OK);

        let r = post(
            "/api/test/notify",
            json!({ "channel": "custom", "config": red }),
        )
        .await;
        assert_eq!(r.status(), StatusCode::OK);

        let r = post(
            "/api/test/outbound-webhook",
            json!({
                "hook": red.outbound_webhooks[0],
                "test_path": "/Movies/a.strm",
                "action": "create"
            }),
        )
        .await;
        assert_eq!(r.status(), StatusCode::OK);

        {
            let captured = stored_reqs.lock();
            assert!(
                captured
                    .iter()
                    .any(|c| c.uri.contains("INERT_EMBY_KEY_WIRE")),
                "same-origin Emby test must include stored api_key"
            );
            assert!(
                captured.iter().any(|c| c
                    .headers
                    .iter()
                    .any(|(k, v)| k == "authorization" && v == &expected_rclone_basic)),
                "same-origin Rclone test must include stored basic_auth password"
            );
            assert!(
                captured
                    .iter()
                    .any(|c| c.uri.starts_with("/api/public/settings")),
                "same-origin Alist test must reach /api/public/settings"
            );
            assert!(
                captured
                    .iter()
                    .any(|c| c.uri.contains("INERT_WECHAT_BOT_KEY_WIRE")),
                "same-origin WeChat bot test must include stored bot_webhook_key"
            );
            assert!(
                captured
                    .iter()
                    .any(|c| c.uri.contains("INERT_WECHAT_APPSECRET_WIRE")),
                "same-origin WeChat app test must include stored appsecret"
            );
            assert!(
                captured.iter().any(|c| c
                    .headers
                    .iter()
                    .any(|(k, v)| k == "authorization" && v == "Bearer INERT_CUSTOM_AUTH_WIRE")),
                "same-origin Custom notify test must include stored Authorization header"
            );
            assert!(
                captured.iter().any(|c| c
                    .headers
                    .iter()
                    .any(|(k, v)| k == "x-webhook-token" && v == "INERT_WH_HDR_WIRE")
                    && c.headers.iter().any(|(k, _)| k == "x-strmflow-signature")),
                "same-origin Outbound webhook test must include stored header and HMAC signature"
            );
        }

        // --- B. Different origin: none of the five handlers may send stored secrets to other_origin ---
        let mut other_emby = red.emby_servers[0].clone();
        other_emby.host = other_origin.clone();
        let _ = post("/api/emby/test", serde_json::to_value(&other_emby).unwrap()).await;

        let mut other_rclone = red.rclone_targets[0].clone();
        other_rclone.host = other_origin.clone();
        let _ = post(
            "/api/test/rclone",
            serde_json::to_value(&other_rclone).unwrap(),
        )
        .await;

        let mut other_alist = red.alist_targets[0].clone();
        other_alist.host = other_origin.clone();
        let _ = post(
            "/api/test/alist",
            serde_json::to_value(&other_alist).unwrap(),
        )
        .await;

        let mut other_notify_cfg = red.clone();
        other_notify_cfg.wechat.proxy_url = other_origin.clone();
        other_notify_cfg.custom_notify.url = format!("{}/notify", other_origin);
        let _ = post(
            "/api/test/notify",
            json!({ "channel": "wechat", "config": other_notify_cfg }),
        )
        .await;

        let mut other_wechat_app = other_notify_cfg.clone();
        other_wechat_app.wechat.mode = "app".into();
        let _ = post(
            "/api/test/notify",
            json!({ "channel": "wechat", "config": other_wechat_app }),
        )
        .await;

        let _ = post(
            "/api/test/notify",
            json!({ "channel": "custom", "config": other_notify_cfg }),
        )
        .await;

        let mut other_hook = red.outbound_webhooks[0].clone();
        other_hook.url = format!("{}/hook", other_origin);
        let _ = post(
            "/api/test/outbound-webhook",
            json!({
                "hook": other_hook,
                "test_path": "/Movies/a.strm",
                "action": "create"
            }),
        )
        .await;

        let leaked = other_reqs.lock();
        for req in leaked.iter() {
            for secret in [
                "INERT_EMBY_KEY_WIRE",
                "INERT_RCLONE_PASS_WIRE",
                expected_rclone_basic.as_str(),
                "INERT_ALIST_TOKEN_WIRE",
                "INERT_WECHAT_BOT_KEY_WIRE",
                "INERT_WECHAT_APPSECRET_WIRE",
                "INERT_CUSTOM_AUTH_WIRE",
                "INERT_WH_HDR_WIRE",
                "INERT_WH_SECRET_WIRE",
            ] {
                assert!(
                    !req.uri.contains(secret),
                    "mismatched-origin request URI leaked secret {}: {:?}",
                    secret,
                    req
                );
                assert!(
                    !req.headers.iter().any(|(_, v)| v.contains(secret)),
                    "mismatched-origin request header leaked secret {}: {:?}",
                    secret,
                    req
                );
            }
            assert!(
                !req.headers.iter().any(|(k, _)| k == "x-strmflow-signature"),
                "mismatched-origin webhook must not sign with stored secret: {:?}",
                req
            );
        }
    }
}
