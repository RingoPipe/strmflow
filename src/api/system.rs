use super::{bad_request_err, err_resp, fm_err, internal_err, ApiResult, ApiState};
use crate::filemanager;
use crate::integrations::IntegrationDispatcher;
use crate::models::*;
use axum::{
    body::Body,
    extract::{ConnectInfo, MatchedPath, Path as AxumPath, Query, State},
    http::{header, HeaderMap, Request, StatusCode},
    middleware::Next,
    response::{
        sse::{Event, KeepAlive, Sse},
        IntoResponse, Response,
    },
    routing::{get, post},
    Json, Router,
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::convert::Infallible;
use std::net::SocketAddr;
use std::time::Duration;
use tokio_stream::wrappers::errors::BroadcastStreamRecvError;
use tokio_stream::wrappers::BroadcastStream;
use tokio_stream::StreamExt;

pub(super) fn public_router() -> Router<ApiState> {
    Router::new()
        .route("/healthz", get(healthz))
        .route("/readyz", get(readyz))
        .route("/metrics", get(get_metrics))
}

pub(super) fn router() -> Router<ApiState> {
    Router::new()
        .route("/overview", get(get_overview))
        .route("/jobs/active", get(list_active_jobs))
        .route("/jobs/:id/pause", post(pause_active_job))
        .route("/jobs/:id/resume", post(resume_active_job))
        .route("/jobs/:id/cancel", post(cancel_active_job))
        .route("/system/status", get(get_system_status))
        .route("/system/update/status", get(get_system_update_status))
        .route("/system/update/check", post(check_system_update))
        .route("/system/update/apply", post(apply_system_update))
        .route("/dashboard/media", get(get_dashboard_media))
        .route("/emby/poster/:server_id/:item_id", get(proxy_emby_poster))
        .route("/logs", get(get_logs))
        .route("/logs/level", get(get_log_level).put(set_log_level))
        .route("/logs/clear-mem", post(clear_mem_logs))
        .route("/logs/clear-files", post(clear_file_logs))
        .route("/history", get(list_history))
        .route("/events", get(sse_events))
}

async fn healthz() -> impl IntoResponse {
    (
        StatusCode::OK,
        Json(json!({
            "status": "ok",
            "boot_id": crate::updater::process_boot_id(),
            "version": crate::updater::current_version(),
        })),
    )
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

pub(super) async fn record_http_metrics_for_future<Fut, Res>(
    method: &axum::http::Method,
    route: impl Into<String>,
    fut: Fut,
) -> Response
where
    Fut: std::future::Future<Output = Res>,
    Res: IntoResponse,
{
    let method = crate::metrics::normalize_http_method(method.as_str());
    let started = std::time::Instant::now();
    let resp = fut.await.into_response();
    let status_class = crate::metrics::http_status_class(resp.status().as_u16());
    crate::metrics::record_http_request(method, route.into(), status_class, started.elapsed());
    resp
}

pub(super) async fn http_metrics_middleware(req: Request<Body>, next: Next) -> Response {
    let route = req
        .extensions()
        .get::<MatchedPath>()
        .map(|m| m.as_str().to_string())
        .unwrap_or_else(|| "unmatched".to_string());

    // Exclude Prometheus self-scrapes from HTTP request metrics to avoid feedback loops.
    if route == "/metrics" {
        return next.run(req).await;
    }

    let method = req.method().clone();
    let mut resp = record_http_metrics_for_future(&method, route, next.run(req)).await;
    let build_id = current_server_build_header();
    resp.headers_mut().insert(
        axum::http::header::HeaderName::from_static("x-strmflow-build"),
        build_id,
    );
    resp
}

fn current_server_build_header() -> axum::http::HeaderValue {
    static BUILD_HEADER: std::sync::OnceLock<axum::http::HeaderValue> = std::sync::OnceLock::new();
    BUILD_HEADER
        .get_or_init(|| {
            let ver = env!("CARGO_PKG_VERSION");
            let commit = crate::updater::current_build_commit();
            let raw = if commit.is_empty() || commit == "unknown" {
                ver.to_string()
            } else {
                format!("{}-{}", ver, commit)
            };
            axum::http::HeaderValue::from_str(&raw)
                .unwrap_or_else(|_| axum::http::HeaderValue::from_static(ver))
        })
        .clone()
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

    let wal_size = st.coord.db.wal_size_bytes_async().await;
    crate::metrics::refresh_scrape_gauges(st.coord.started_at, wal_size);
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
    st.coord.pause_job(&id).map_err(bad_request_err)?;
    Ok(Json(json!({ "ok": true, "state": "paused" })))
}

async fn resume_active_job(
    State(st): State<ApiState>,
    AxumPath(id): AxumPath<String>,
) -> ApiResult<serde_json::Value> {
    st.coord.resume_job(&id).map_err(bad_request_err)?;
    Ok(Json(json!({ "ok": true, "state": "running" })))
}

async fn cancel_active_job(
    State(st): State<ApiState>,
    AxumPath(id): AxumPath<String>,
) -> ApiResult<serde_json::Value> {
    st.coord.cancel_job(&id).map_err(bad_request_err)?;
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

#[derive(Deserialize)]
struct OverviewQuery {
    #[serde(default)]
    summary: bool,
}

async fn get_overview(
    State(st): State<ApiState>,
    Query(q): Query<OverviewQuery>,
) -> ApiResult<OverviewResp> {
    let summary = q.summary;
    let (counts, history) = st
        .coord
        .db
        .run_blocking(move |db| {
            let counts = db.get_overview_counts()?;
            let history = if summary {
                Vec::new()
            } else {
                db.list_history(15)?
            };
            Ok((counts, history))
        })
        .await
        .map_err(internal_err)?;
    let up_secs = st.coord.started_at.elapsed().as_secs();
    let active_jobs = if summary {
        Vec::new()
    } else {
        st.coord.list_active_jobs()
    };

    Ok(Json(OverviewResp {
        total_accounts: counts.total_accounts,
        total_drives: counts.total_drives,
        total_indexed_nodes: counts.total_indexed_nodes,
        total_tasks: counts.total_tasks,
        enabled_tasks: counts.enabled_tasks,
        active_watches: counts.active_watches,
        pending_approvals: counts.pending_approvals,
        today_completed_tasks: counts.today_completed_tasks,
        history_completed_tasks: counts.history_completed_tasks,
        uptime_seconds: up_secs,
        uptime_display: format_uptime(up_secs),
        recent_history: history,
        active_jobs,
    }))
}

fn default_true() -> bool {
    true
}

#[derive(Deserialize)]
struct DashboardMediaQuery {
    #[serde(default = "default_true")]
    include_emby: bool,
    #[serde(default)]
    force: bool,
    #[serde(default)]
    limit: Option<usize>,
}

async fn get_dashboard_media(
    State(st): State<ApiState>,
    Query(query): Query<DashboardMediaQuery>,
) -> ApiResult<DashboardMediaResp> {
    let activity_limit = query.limit.unwrap_or(20).clamp(1, 200);
    if !query.include_emby {
        let (mut recent_added, mut recent_deleted) = st
            .coord
            .db
            .run_blocking(move |db| {
                let recent_added =
                    db.list_media_activities(&["added", "updated"], activity_limit)?;
                let recent_deleted = db.list_media_activities(
                    &["deleted", "folder_deleted", "spared"],
                    activity_limit,
                )?;
                Ok((recent_added, recent_deleted))
            })
            .await
            .map_err(internal_err)?;

        let mut emby_cache_hit = false;
        if let Ok(cfg) = st.coord.db.load_config() {
            for rec in recent_added.iter_mut().chain(recent_deleted.iter_mut()) {
                rec.release_summary = crate::models::build_activity_release_summary(
                    rec,
                    &cfg.moviepilot.movie_rename_format,
                    &cfg.moviepilot.tv_rename_format,
                );
            }
            if let Some(title_poster_map) = st
                .coord
                .dispatcher
                .peek_cached_emby_title_posters(&cfg.emby_servers, 16)
            {
                emby_cache_hit = cfg.emby_servers.iter().any(|s| s.enabled);
                for rec in recent_added.iter_mut().chain(recent_deleted.iter_mut()) {
                    let key = IntegrationDispatcher::normalize_media_title_key(&rec.media_title);
                    if let Some((poster, web_url)) = title_poster_map.get(&key) {
                        rec.poster_url = Some(poster.clone());
                        rec.emby_web_url = web_url.clone();
                    }
                }
            }
        }

        return Ok(Json(DashboardMediaResp {
            emby_connected: emby_cache_hit,
            emby_summaries: Vec::new(),
            latest_items: Vec::new(),
            recent_added,
            recent_deleted,
            today_added_count: 0,
            today_deleted_count: 0,
        }));
    }

    let cfg = st.coord.db.load_config().map_err(internal_err)?;
    let (emby_summaries, latest_items, title_poster_map) = st
        .coord
        .dispatcher
        .fetch_emby_dashboard_snapshot_cached(&cfg.emby_servers, 16, query.force)
        .await;

    let (mut recent_added, mut recent_deleted, (today_added_count, today_deleted_count)) = st
        .coord
        .db
        .run_blocking(move |db| {
            let recent_added = db.list_media_activities(&["added", "updated"], activity_limit)?;
            let recent_deleted =
                db.list_media_activities(&["deleted", "folder_deleted", "spared"], activity_limit)?;
            let counts = db.count_today_media_activities()?;
            Ok((recent_added, recent_deleted, counts))
        })
        .await
        .map_err(internal_err)?;

    for rec in recent_added.iter_mut().chain(recent_deleted.iter_mut()) {
        rec.release_summary = crate::models::build_activity_release_summary(
            rec,
            &cfg.moviepilot.movie_rename_format,
            &cfg.moviepilot.tv_rename_format,
        );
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

#[derive(Deserialize)]
struct EmbyPosterQuery {
    #[serde(default)]
    tag: Option<String>,
}

async fn proxy_emby_poster(
    State(st): State<ApiState>,
    AxumPath((server_id, item_id)): AxumPath<(String, String)>,
    Query(query): Query<EmbyPosterQuery>,
) -> Response {
    let cfg = match st.coord.db.load_config() {
        Ok(c) => c,
        Err(err) => {
            tracing::error!(
                server_id = %server_id,
                item_id = %item_id,
                error = %err,
                "proxy_emby_poster failed to load configuration"
            );
            return StatusCode::INTERNAL_SERVER_ERROR.into_response();
        }
    };
    let Some(srv) = cfg.emby_servers.iter().find(|s| s.id == server_id) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let valid_tag = query
        .tag
        .as_deref()
        .map(str::trim)
        .filter(|t| crate::integrations::IntegrationDispatcher::is_valid_poster_tag(t));
    let cache_control = if valid_tag.is_some() {
        "private, max-age=604800, immutable"
    } else {
        "private, max-age=3600, stale-while-revalidate=600"
    };
    match st
        .coord
        .dispatcher
        .proxy_emby_poster_cached(srv, &item_id, valid_tag, true)
        .await
    {
        Ok((bytes, ctype)) => (
            [
                (header::CONTENT_TYPE, ctype),
                (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
                (header::CACHE_CONTROL, cache_control),
            ],
            bytes,
        )
            .into_response(),
        Err(err) => {
            tracing::warn!(
                server_id = %server_id,
                item_id = %item_id,
                error = %err,
                "proxy_emby_poster failed to fetch poster from Emby"
            );
            StatusCode::NOT_FOUND.into_response()
        }
    }
}

async fn get_system_status(State(st): State<ApiState>) -> ApiResult<serde_json::Value> {
    let up_secs = st.coord.started_at.elapsed().as_secs();
    let buffered_logs = st.coord.get_buffered_logs().len();
    let dropped_log_events = st.coord.dropped_log_events();
    let disk_log_write_errors = st.coord.disk_log_write_errors();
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
            "dropped_log_events": dropped_log_events,
            "disk_log_write_errors": disk_log_write_errors,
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
                    "dropped_log_events": dropped_log_events,
                    "disk_log_write_errors": disk_log_write_errors,
                })),
            ))
        }
    }
}

async fn get_logs(State(st): State<ApiState>) -> ApiResult<Vec<RealtimeLogEvent>> {
    Ok(Json(st.coord.get_buffered_logs()))
}

#[derive(Serialize)]
struct LogLevelResp {
    configured_level: String,
    effective_level: String,
    overridden: bool,
}

#[derive(Deserialize)]
struct SetLogLevelReq {
    level: String,
}

async fn get_log_level(State(st): State<ApiState>) -> ApiResult<LogLevelResp> {
    let (configured_level, effective_level, overridden) = st.coord.effective_log_level_info();
    Ok(Json(LogLevelResp {
        configured_level,
        effective_level,
        overridden,
    }))
}

async fn set_log_level(
    State(st): State<ApiState>,
    Json(req): Json<SetLogLevelReq>,
) -> ApiResult<LogLevelResp> {
    let trimmed = req.level.trim().to_string();
    crate::logging::try_env_filter_from_log_level(&trimmed).map_err(bad_request_err)?;

    let level_to_save = trimmed.clone();
    let coord_for_db = st.coord.clone();
    let (_, commit_seq) = st
        .coord
        .db
        .update_config(move |cfg| {
            cfg.logging.log_level = level_to_save;
            Ok(coord_for_db.next_config_commit_seq())
        })
        .await
        .map_err(internal_err)?;
    st.coord.apply_committed_log_level(commit_seq, trimmed);

    let (configured_level, effective_level, overridden) = st.coord.effective_log_level_info();
    if !overridden {
        let eff_lower = effective_level.to_ascii_lowercase();
        if eff_lower == "debug" || eff_lower == "trace" {
            st.coord.emit_log(
                "DEBUG",
                "Logging",
                format!(
                    "已切换至 {} 调试日志模式，后续将输出同步、封面、通知与下载的详细追踪日志",
                    effective_level
                ),
            );
        } else {
            st.coord.emit_log(
                "INFO",
                "Logging",
                format!("运行日志级别已切换为 {}", effective_level),
            );
        }
    }
    Ok(Json(LogLevelResp {
        configured_level,
        effective_level,
        overridden,
    }))
}

async fn clear_mem_logs(State(st): State<ApiState>) -> ApiResult<serde_json::Value> {
    st.coord.clear_buffered_logs();
    Ok(Json(json!({ "ok": true })))
}

async fn clear_file_logs(State(st): State<ApiState>) -> ApiResult<serde_json::Value> {
    let raw_log_dir = st.coord.logging_config().log_dir;
    let sem = std::sync::Arc::clone(&st.blocking_fs_semaphore);
    let coord_bg = st.coord.clone();
    let validated_dir = match tokio::time::timeout(Duration::from_secs(12), async move {
        let fs_permit = sem.acquire_owned().await.map_err(|_| {
            err_resp(
                StatusCode::SERVICE_UNAVAILABLE,
                "blocking fs semaphore closed",
            )
        })?;
        match tokio::task::spawn_blocking(move || {
            let _permit = fs_permit;
            filemanager::validate_log_dir(&coord_bg, &raw_log_dir)
        })
        .await
        {
            Ok(Ok(dir)) => Ok(dir),
            Ok(Err(e)) => Err(fm_err(e)),
            Err(join_err) => Err(internal_err(anyhow::anyhow!(
                "日志目录校验任务异常: {}",
                join_err
            ))),
        }
    })
    .await
    {
        Ok(Ok(dir)) => dir,
        Ok(Err(err)) => return Err(err),
        Err(_) => {
            return Err(err_resp(
                StatusCode::BAD_REQUEST,
                "日志目录校验超时（12s，疑似挂载卡死）",
            ));
        }
    };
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

struct SseClientGuard;

impl SseClientGuard {
    fn new() -> Self {
        crate::metrics::inc_sse_active_clients();
        Self
    }
}

impl Drop for SseClientGuard {
    fn drop(&mut self) {
        crate::metrics::dec_sse_active_clients();
    }
}

async fn sse_events(
    State(st): State<ApiState>,
) -> Sse<impl tokio_stream::Stream<Item = Result<Event, Infallible>>> {
    let rx = st.coord.log_tx.subscribe();
    let mut shutdown_rx = st.shutdown_rx.clone();
    let client_guard = SseClientGuard::new();
    let stream = BroadcastStream::new(rx).filter_map(move |res| {
        let _guard = &client_guard;
        match res {
            Ok(ev) => {
                let data = serde_json::to_string(&ev).unwrap_or_default();
                Some(Ok(Event::default().data(data)))
            }
            Err(BroadcastStreamRecvError::Lagged(skipped)) => {
                crate::metrics::record_sse_dropped_events(skipped);
                None
            }
        }
    });
    let stream = futures::StreamExt::take_until(stream, async move {
        let _ = shutdown_rx.wait_for(|&shutting_down| shutting_down).await;
    });
    Sse::new(stream).keep_alive(KeepAlive::new().interval(Duration::from_secs(15)))
}

#[derive(Deserialize, Default)]
struct UpdateStatusQuery {
    #[serde(default)]
    channel: Option<String>,
}

async fn get_system_update_status(
    State(st): State<ApiState>,
    Query(q): Query<UpdateStatusQuery>,
) -> ApiResult<crate::updater::UpdateStatusSnapshot> {
    let cfg = st.coord.db.load_config().map_err(internal_err)?;
    let channel = q
        .channel
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let snap = st.coord.updater.status_snapshot(&cfg, channel).await;
    Ok(Json(snap))
}

#[derive(Deserialize, Default)]
struct UpdateCheckReq {
    #[serde(default)]
    channel: Option<String>,
}

async fn check_system_update(
    State(st): State<ApiState>,
    body: Option<Json<UpdateCheckReq>>,
) -> ApiResult<crate::updater::UpdateStatusSnapshot> {
    let cfg = st.coord.db.load_config().map_err(internal_err)?;
    let channel = body
        .as_ref()
        .and_then(|b| b.channel.as_deref())
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let snap = st
        .coord
        .updater
        .check_for_updates(&cfg, channel)
        .await
        .map_err(internal_err)?;
    if let Some(ref latest) = snap.latest {
        st.coord.emit_log(
            "INFO",
            "SystemUpdate",
            format!(
                "更新检测完成（通道 {}）：当前 v{}，远端 {}（{}）",
                snap.effective_channel,
                snap.current_version,
                latest.latest_version,
                if latest.has_update {
                    "有新版本"
                } else {
                    "已是最新"
                }
            ),
        );
    }
    Ok(Json(snap))
}

#[derive(Deserialize, Default)]
struct UpdateApplyReq {
    #[serde(default)]
    channel: Option<String>,
    #[serde(default)]
    allow_channel_switch: bool,
    #[serde(default)]
    force_while_busy: bool,
}

async fn apply_system_update(
    State(st): State<ApiState>,
    body: Option<Json<UpdateApplyReq>>,
) -> ApiResult<crate::updater::UpdateApplyResult> {
    let req = body.map(|Json(b)| b).unwrap_or_default();
    let cfg = st.coord.db.load_config().map_err(internal_err)?;
    let channel = req
        .channel
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let has_active_jobs = st.coord.has_active_work();
    let coord_shutdown = st.coord.clone();
    let res = st
        .coord
        .updater
        .apply_update(
            &cfg,
            channel,
            req.allow_channel_switch,
            req.force_while_busy,
            has_active_jobs,
            move || coord_shutdown.request_update_restart(),
        )
        .await
        .map_err(bad_request_err)?;
    st.coord.emit_log(
        "SUCCESS",
        "SystemUpdate",
        format!("触发系统更新 ({})：{}", res.target_version, res.message),
    );
    Ok(Json(res))
}

#[cfg(test)]
#[path = "tests/system.rs"]
mod tests;
