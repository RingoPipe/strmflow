use anyhow::Result;
use clap::Parser;
use parking_lot::Mutex;
use std::collections::{HashMap, HashSet};
use std::ffi::OsString;
use std::future::Future;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use strmflow::api::{build_router, ApiState};
use strmflow::cli::CliArgs;
use strmflow::db::{Database, DEFAULT_SELF_UPLOAD_TTL_SECS};
use strmflow::engine::{
    prune_watch_renewal_throttles, renew_drive_watch_channel_scheduled, should_renew_watch_channel,
    ShutdownReason, SyncCoordinator,
};
use strmflow::gdrive::GoogleDriveHub;
use strmflow::integrations::IntegrationDispatcher;
use strmflow::metrics::MetricsRuntimeOverrides;
use strmflow::models::SyncTriggerMode;
use tokio::time::{Instant, MissedTickBehavior};
use tower_http::compression::predicate::{DefaultPredicate, Predicate};
use tower_http::compression::CompressionLayer;
use tracing_subscriber::EnvFilter;

#[derive(Clone, Default)]
struct SkipBinaryDownloadsPredicate {
    inner: DefaultPredicate,
}

impl Predicate for SkipBinaryDownloadsPredicate {
    fn should_compress<B>(&self, response: &axum::http::Response<B>) -> bool
    where
        B: axum::body::HttpBody,
    {
        if response.status() == axum::http::StatusCode::PARTIAL_CONTENT {
            return false;
        }
        let headers = response.headers();
        if headers.contains_key(axum::http::header::CONTENT_DISPOSITION)
            || headers.contains_key(axum::http::header::ACCEPT_RANGES)
            || headers.contains_key(axum::http::header::CONTENT_RANGE)
        {
            return false;
        }
        self.inner.should_compress(response)
    }
}

const SHUTDOWN_DRAIN_TIMEOUT: Duration = Duration::from_secs(25);
const SHUTDOWN_HTTP_DRAIN_CAP: Duration = Duration::from_secs(5);
const SHUTDOWN_LOG_FLUSH_TIMEOUT: Duration = Duration::from_secs(3);
const SHUTDOWN_WAL_CHECKPOINT_TIMEOUT: Duration = Duration::from_secs(3);
const SHUTDOWN_RUNTIME_TEARDOWN_BUFFER: Duration = Duration::from_secs(2);
const WAL_MAINTENANCE_THRESHOLD_BYTES: u64 = 32 * 1024 * 1024;
const WAL_MAINTENANCE_INTERVAL: Duration = Duration::from_secs(30 * 60);
const WAL_MAINTENANCE_TIMEOUT: Duration = Duration::from_secs(5);
const SELF_UPLOADS_PRUNE_INTERVAL: Duration = Duration::from_secs(6 * 3600);
const HEALTHCHECK_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, Copy)]
struct ShutdownBudgets {
    total: Duration,
    http_drain_cap: Duration,
    log_flush_timeout: Duration,
    wal_checkpoint_timeout: Duration,
}

impl Default for ShutdownBudgets {
    fn default() -> Self {
        Self {
            total: SHUTDOWN_DRAIN_TIMEOUT,
            http_drain_cap: SHUTDOWN_HTTP_DRAIN_CAP,
            log_flush_timeout: SHUTDOWN_LOG_FLUSH_TIMEOUT,
            wal_checkpoint_timeout: SHUTDOWN_WAL_CHECKPOINT_TIMEOUT,
        }
    }
}

impl ShutdownBudgets {
    fn finalization_reserve(&self) -> Duration {
        self.log_flush_timeout
            .saturating_add(self.wal_checkpoint_timeout)
            .min(self.total)
    }

    fn background_drain_budget(&self) -> Duration {
        self.total.saturating_sub(self.finalization_reserve())
    }
}

struct ShutdownTeardownContext {
    shutdown_tx: tokio::sync::watch::Sender<bool>,
    coord: SyncCoordinator,
    db: Database,
    scheduler_handle: tokio::task::JoinHandle<()>,
    webhook_tasks: Arc<Mutex<tokio::task::JoinSet<()>>>,
    shutdown_started_at: Option<Instant>,
    budgets: ShutdownBudgets,
}

#[cfg_attr(not(test), allow(dead_code))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ShutdownTeardownReport {
    scheduler_drained: bool,
    webhooks_drained: bool,
    background_tasks_drained: bool,
    coord_drained: bool,
    notify_drained: bool,
    log_writer_drained: bool,
    wal_checkpoint_ok: bool,
    wal_checkpoint: Option<(i64, i64, i64)>,
}

async fn serve_with_bounded_shutdown<F>(
    server_fut: F,
    signal_fired_rx: tokio::sync::oneshot::Receiver<()>,
    http_drain_cap: Duration,
) -> Result<bool>
where
    F: std::future::IntoFuture<Output = std::io::Result<()>>,
{
    let server_fut = server_fut.into_future();
    tokio::pin!(server_fut);
    tokio::select! {
        res = &mut server_fut => {
            res?;
            Ok(true)
        }
        _ = signal_fired_rx => {
            match tokio::time::timeout(http_drain_cap, server_fut).await {
                Ok(res) => {
                    res?;
                    Ok(true)
                }
                Err(_) => {
                    tracing::warn!(
                        "HTTP graceful drain exceeded {:?} cap; proceeding with background teardown",
                        http_drain_cap
                    );
                    Ok(false)
                }
            }
        }
    }
}

async fn checkpoint_wal_for_shutdown(
    db: &Database,
    timeout: Duration,
) -> (bool, Option<(i64, i64, i64)>) {
    let deadline = Instant::now() + timeout;
    let reader_drain_budget = timeout / 2;
    let readers_drained = db.drain_and_close_readers(reader_drain_budget).await;
    if !readers_drained {
        tracing::warn!(
            "Timed out draining active SQLite readers after {:?}; proceeding with shutdown WAL checkpoint",
            reader_drain_budget
        );
    }

    let checkpoint_budget = deadline.saturating_duration_since(Instant::now());
    match db.checkpoint_wal_with_timeout(checkpoint_budget).await {
        Ok((busy, log_frames, checkpointed_frames)) => {
            if busy != 0 {
                tracing::warn!(
                    "SQLite WAL checkpoint completed with busy={} (log_frames={}, checkpointed_frames={}); WAL may not be fully truncated",
                    busy,
                    log_frames,
                    checkpointed_frames
                );
                (false, Some((busy, log_frames, checkpointed_frames)))
            } else {
                tracing::info!(
                    "SQLite WAL checkpoint complete (busy={}, log_frames={}, checkpointed_frames={})",
                    busy,
                    log_frames,
                    checkpointed_frames
                );
                (true, Some((busy, log_frames, checkpointed_frames)))
            }
        }
        Err(err) => {
            tracing::warn!("SQLite WAL checkpoint failed during shutdown: {}", err);
            (false, None)
        }
    }
}

async fn run_shutdown_teardown(ctx: ShutdownTeardownContext) -> ShutdownTeardownReport {
    // Ensure shutdown is broadcast even if the HTTP server exited without a signal.
    let _ = ctx.shutdown_tx.send(true);
    let started_at = ctx.shutdown_started_at.unwrap_or_else(Instant::now);
    let drain_deadline = started_at + ctx.budgets.total;
    let bg_deadline = drain_deadline
        .checked_sub(ctx.budgets.finalization_reserve())
        .unwrap_or(started_at);
    let bg_budget = bg_deadline.saturating_duration_since(Instant::now());

    let mut scheduler_handle = ctx.scheduler_handle;
    let mut pending_webhook_tasks = std::mem::take(&mut *ctx.webhook_tasks.lock());

    let scheduler_fut = async {
        match tokio::time::timeout(bg_budget, &mut scheduler_handle).await {
            Ok(res) => {
                strmflow::metrics::record_join_result("scheduler", res, Some(&ctx.coord));
                true
            }
            Err(_) => {
                tracing::warn!("Timed out waiting for background scheduler task; aborting");
                scheduler_handle.abort();
                let res = scheduler_handle.await;
                strmflow::metrics::record_join_result("scheduler", res, Some(&ctx.coord));
                false
            }
        }
    };
    let webhook_fut = strmflow::metrics::drain_join_set(
        &mut pending_webhook_tasks,
        bg_budget,
        "webhook",
        Some(&ctx.coord),
    );
    let bg_tasks_fut = ctx.coord.drain_background_tasks(bg_budget);
    let coord_drain_fut = async {
        let ok = ctx.coord.shutdown_drain(bg_budget).await;
        if !ok {
            tracing::warn!(
                "Shutdown drain timeout reached while some jobs/workflows were still active"
            );
        }
        ok
    };

    // Drain scheduler, webhooks, tracked background tasks, and active jobs concurrently.
    let (scheduler_drained, webhooks_drained, background_tasks_drained, coord_drained) =
        tokio::join!(scheduler_fut, webhook_fut, bg_tasks_fut, coord_drain_fut);

    // Flush buffered Emby batches, close the notification queue, and drain queued deliveries
    // within the remaining pre-finalization budget before flushing logs and checkpointing WAL.
    let notify_budget = bg_deadline.saturating_duration_since(Instant::now());
    let notify_drained = ctx.coord.dispatcher.shutdown_drain(notify_budget).await;

    // Reserve finalization budget for buffered log writer and SQLite WAL checkpoint.
    let remaining = || drain_deadline.saturating_duration_since(Instant::now());
    let log_budget = ctx.budgets.log_flush_timeout.min(remaining());
    let log_writer_drained = ctx.coord.shutdown_log_writer_with_timeout(log_budget).await;

    let wal_budget = ctx.budgets.wal_checkpoint_timeout.min(remaining());
    let (wal_checkpoint_ok, wal_checkpoint) =
        checkpoint_wal_for_shutdown(&ctx.db, wal_budget).await;

    ShutdownTeardownReport {
        scheduler_drained,
        webhooks_drained,
        background_tasks_drained,
        coord_drained,
        notify_drained,
        log_writer_drained,
        wal_checkpoint_ok,
        wal_checkpoint,
    }
}

fn build_healthcheck_url(listen: &str) -> Result<String> {
    let addr: SocketAddr = listen.parse()?;
    let host = if addr.ip().is_unspecified() {
        if addr.is_ipv6() {
            "[::1]".to_string()
        } else {
            "127.0.0.1".to_string()
        }
    } else if addr.is_ipv6() {
        format!("[{}]", addr.ip())
    } else {
        addr.ip().to_string()
    };
    Ok(format!("http://{}:{}/readyz", host, addr.port()))
}

async fn run_healthcheck(listen: &str) -> Result<()> {
    let url = build_healthcheck_url(listen)?;
    let client = reqwest::Client::builder()
        .timeout(HEALTHCHECK_TIMEOUT)
        .no_proxy()
        .build()?;
    let resp = client.get(&url).send().await?;
    if resp.status() == reqwest::StatusCode::OK {
        Ok(())
    } else {
        anyhow::bail!("{} returned HTTP {}", url, resp.status().as_u16())
    }
}

async fn drain_join_set(
    tasks: &mut tokio::task::JoinSet<()>,
    timeout: Duration,
    pool: &'static str,
    coord: Option<&SyncCoordinator>,
) -> bool {
    strmflow::metrics::drain_join_set(
        tasks,
        timeout,
        pool,
        coord.map(|c| c as &dyn strmflow::metrics::BackgroundPanicLogSink),
    )
    .await
}

fn resolve_startup_log_level_override(
    rust_log: Option<&str>,
    cli_log_level: Option<&str>,
) -> (Option<String>, EnvFilter) {
    if let Some(raw) = rust_log.map(str::trim).filter(|v| !v.is_empty()) {
        if let Ok(filter) = EnvFilter::try_new(raw) {
            return (Some(raw.to_string()), filter);
        }
    }
    if let Some(level) = cli_log_level.map(str::trim).filter(|v| !v.is_empty()) {
        let filter = strmflow::logging::env_filter_from_log_level(level);
        return (Some(level.to_string()), filter);
    }
    (None, EnvFilter::new("info"))
}

fn compute_runtime_teardown_grace(
    shutdown_started_at: Option<std::time::Instant>,
    now: std::time::Instant,
    drain_timeout: Duration,
    buffer: Duration,
) -> Duration {
    match shutdown_started_at {
        Some(started_at) => {
            let elapsed = now.saturating_duration_since(started_at);
            drain_timeout.saturating_add(buffer).saturating_sub(elapsed)
        }
        None => buffer,
    }
}

fn shutdown_runtime_bounded(
    runtime: tokio::runtime::Runtime,
    grace: Duration,
    report: Option<ShutdownTeardownReport>,
) -> bool {
    let started = std::time::Instant::now();
    runtime.shutdown_timeout(grace);
    let elapsed = started.elapsed();
    let reached_cap = elapsed >= grace;
    if reached_cap {
        tracing::warn!(
            component = "runtime",
            grace_ms = grace.as_millis() as u64,
            elapsed_ms = elapsed.as_millis() as u64,
            scheduler_drained = report.map(|r| r.scheduler_drained),
            webhooks_drained = report.map(|r| r.webhooks_drained),
            background_tasks_drained = report.map(|r| r.background_tasks_drained),
            coord_drained = report.map(|r| r.coord_drained),
            notify_drained = report.map(|r| r.notify_drained),
            log_writer_drained = report.map(|r| r.log_writer_drained),
            wal_checkpoint_ok = report.map(|r| r.wal_checkpoint_ok),
            "Tokio runtime teardown reached grace cap with stalled blocking tasks still active; proceeding with process exit"
        );
    }
    !reached_cap
}

struct ServerExit {
    shutdown_started_at: Option<std::time::Instant>,
    report: ShutdownTeardownReport,
    reason: ShutdownReason,
}

fn main() -> Result<()> {
    let raw_args: Vec<OsString> = std::env::args_os().skip(1).collect();
    let canonical_exe = strmflow::updater::binary::resolve_canonical_current_exe();
    let args = CliArgs::parse();

    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?;

    if args.healthcheck {
        let res = runtime.block_on(run_healthcheck(&args.listen));
        let _ = shutdown_runtime_bounded(runtime, SHUTDOWN_RUNTIME_TEARDOWN_BUFFER, None);
        if let Err(err) = res {
            eprintln!("StrmFlow healthcheck failed: {}", err);
            std::process::exit(1);
        }
        return Ok(());
    }

    if args.docker_self_update {
        let rust_log_env = std::env::var(EnvFilter::DEFAULT_ENV).ok();
        let (_, initial_filter) =
            resolve_startup_log_level_override(rust_log_env.as_deref(), args.log_level.as_deref());
        let _log_filter_reloader = strmflow::logging::init_tracing(args.log_format, initial_filter);

        let cid = args
            .container_id
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .ok_or_else(|| {
                anyhow::anyhow!("--container-id is required for --docker-self-update")
            })?;
        let img = args
            .image
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .ok_or_else(|| anyhow::anyhow!("--image is required for --docker-self-update"))?;
        let sock = std::env::var("STRMFLOW_DOCKER_SOCKET")
            .ok()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| strmflow::updater::docker::DEFAULT_DOCKER_SOCKET_PATH.to_string());
        tracing::info!(
            component = "docker_updater",
            stage = "helper_start",
            container_id = %cid,
            target_image = %img,
            socket_path = %sock,
            "Starting Docker self-update helper"
        );
        let res = runtime.block_on(strmflow::updater::docker::run_docker_self_update_helper(
            &sock, cid, img,
        ));
        let _ = shutdown_runtime_bounded(runtime, SHUTDOWN_RUNTIME_TEARDOWN_BUFFER, None);
        let exit_code = strmflow::updater::docker::HelperOutcome::process_exit_code(&res);
        match res {
            Ok(strmflow::updater::docker::HelperOutcome::Completed) => {}
            Ok(strmflow::updater::docker::HelperOutcome::RecoveredRollback(reason)) => {
                tracing::error!(
                    component = "docker_updater",
                    stage = "helper_recovered_rollback",
                    container_id = %cid,
                    target_image = %img,
                    reason = %reason,
                    "StrmFlow docker self-update failed; original container recovered"
                );
                eprintln!(
                    "StrmFlow docker self-update failed (original container recovered): {}",
                    reason
                );
            }
            Ok(strmflow::updater::docker::HelperOutcome::Aborted(reason)) => {
                tracing::error!(
                    component = "docker_updater",
                    stage = "helper_aborted",
                    container_id = %cid,
                    target_image = %img,
                    reason = %reason,
                    "StrmFlow docker self-update aborted before cutover"
                );
                eprintln!("StrmFlow docker self-update aborted: {}", reason);
            }
            Err(err) => {
                tracing::error!(
                    component = "docker_updater",
                    stage = "helper_failed",
                    container_id = %cid,
                    target_image = %img,
                    error = %err,
                    "StrmFlow docker self-update helper failed"
                );
                eprintln!("StrmFlow docker self-update helper failed: {}", err);
            }
        }
        if exit_code != 0 {
            std::process::exit(exit_code);
        }
        return Ok(());
    }

    let startup_exe = canonical_exe.as_ref().ok().cloned();
    let run_result = runtime.block_on(run_server(args, startup_exe));
    match run_result {
        Ok(exit) => {
            let grace = compute_runtime_teardown_grace(
                exit.shutdown_started_at,
                std::time::Instant::now(),
                SHUTDOWN_DRAIN_TIMEOUT,
                SHUTDOWN_RUNTIME_TEARDOWN_BUFFER,
            );
            let _ = shutdown_runtime_bounded(runtime, grace, Some(exit.report));
            if exit.reason == ShutdownReason::UpdateRestart {
                match canonical_exe {
                    Ok(exe_path) => {
                        if let Err(err) =
                            strmflow::updater::binary::perform_self_restart(&exe_path, &raw_args)
                        {
                            eprintln!("StrmFlow self-restart failed: {}", err);
                            std::process::exit(1);
                        }
                    }
                    Err(err) => {
                        eprintln!(
                            "StrmFlow self-restart failed: unable to resolve executable path: {}",
                            err
                        );
                        std::process::exit(1);
                    }
                }
            }
            Ok(())
        }
        Err(err) => {
            let _ = shutdown_runtime_bounded(runtime, SHUTDOWN_RUNTIME_TEARDOWN_BUFFER, None);
            Err(err)
        }
    }
}

async fn run_server(args: CliArgs, canonical_exe: Option<PathBuf>) -> Result<ServerExit> {
    let rust_log_env = std::env::var(EnvFilter::DEFAULT_ENV).ok();
    let (startup_log_level_override, initial_filter) =
        resolve_startup_log_level_override(rust_log_env.as_deref(), args.log_level.as_deref());
    let log_filter_reloader = strmflow::logging::init_tracing(args.log_format, initial_filter);

    let metrics_handle = strmflow::metrics::install_prometheus_recorder()?;

    std::fs::create_dir_all(&args.data_dir)?;
    let import_root = strmflow::path_utils::canonicalize_clean(&args.data_dir)?;
    let db_path = args.data_dir.join("strmflow.db");
    let db = Database::open(&db_path)?;
    let cfg = db.load_config()?;

    if startup_log_level_override.is_none() {
        let _ = log_filter_reloader(strmflow::logging::env_filter_from_log_level(
            &cfg.logging.log_level,
        ));
    }

    #[cfg(debug_assertions)]
    let gdrive = GoogleDriveHub::new_with_policy_and_base_urls(
        &cfg.google.proxy_url,
        cfg.google.qps_limit,
        cfg.server.block_private_outbound,
        &cfg.server.outbound_allowlist,
        args.test_gdrive_api_base
            .as_deref()
            .unwrap_or(strmflow::gdrive::DEFAULT_API_BASE_URL),
        args.test_gdrive_oauth_base
            .as_deref()
            .unwrap_or(strmflow::gdrive::DEFAULT_OAUTH_BASE_URL),
    )?;
    #[cfg(not(debug_assertions))]
    let gdrive = GoogleDriveHub::new_with_policy(
        &cfg.google.proxy_url,
        cfg.google.qps_limit,
        cfg.server.block_private_outbound,
        &cfg.server.outbound_allowlist,
    )?;
    let (shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
    let dispatcher = IntegrationDispatcher::new_with_policy(
        cfg.server.block_private_outbound,
        &cfg.server.outbound_allowlist,
    )?
    .with_shutdown_rx(shutdown_rx.clone());
    let budgets = ShutdownBudgets::default();

    let mut coord = SyncCoordinator::new(db.clone(), gdrive, dispatcher)
        .with_allowed_local_roots(args.allowed_local_roots.clone())
        .with_internal_event_sink(strmflow::workflow_internal_event_sink())
        .with_shutdown_rx(shutdown_rx.clone())
        .with_shutdown_tx(shutdown_tx.clone());
    #[cfg(debug_assertions)]
    if let Some(ref github_api_base) = args.test_github_api_base {
        let trimmed = github_api_base.trim();
        if !trimmed.is_empty() {
            coord = coord.with_updater(
                strmflow::updater::UpdateManager::new().with_github_api_base(trimmed),
            );
        }
    }
    if let Some(level_override) = startup_log_level_override {
        coord = coord.with_log_level_override(level_override);
    } else {
        coord = coord.with_log_filter_reloader(log_filter_reloader);
    }

    let startup_data_dir = args.data_dir.clone();
    if let Err(err) = tokio::task::spawn_blocking(move || {
        let updater_report = strmflow::updater::binary::cleanup_stale_update_artifacts();
        let rename_report =
            strmflow::filemanager::recover_local_batch_rename_journals(&startup_data_dir);
        if updater_report.removed_files > 0
            || updater_report.removed_dirs > 0
            || rename_report.rolled_back > 0
            || rename_report.collisions > 0
            || rename_report.errors > 0
        {
            tracing::info!(
                updater_files = updater_report.removed_files,
                updater_dirs = updater_report.removed_dirs,
                rename_rolled_back = rename_report.rolled_back,
                rename_collisions = rename_report.collisions,
                rename_errors = rename_report.errors,
                "Completed startup updater cleanup and batch-rename recovery"
            );
        }
    })
    .await
    {
        tracing::warn!(error = %err, "Startup recovery task failed");
    }

    match db.recover_interrupted_workflow_runs().await {
        Ok(report) if report.interrupted_runs > 0 => {
            tracing::info!(
                interrupted_runs = report.interrupted_runs,
                updated_workflows = report.updated_workflows,
                "Recovered interrupted workflow runs from previous shutdown"
            );
        }
        Ok(_) => {}
        Err(err) => {
            tracing::warn!(
                error = %err,
                "Failed to recover interrupted workflow runs during startup"
            );
        }
    }

    let startup_tasks = db.list_tasks().await.unwrap_or_else(|err| {
        tracing::warn!(
            error = %err,
            "Failed to list sync tasks for background STRM artifact cleanup"
        );
        Vec::new()
    });
    coord.spawn_startup_strm_artifact_cleanup(startup_tasks);

    // Spawn Background Scheduler (Interval Incremental Polling, Full Sync Schedule & 6-Day Watch Channel Auto-Renewal)
    let scheduler_handle = spawn_background_schedulers(
        coord.clone(),
        shutdown_rx.clone(),
        budgets.background_drain_budget(),
    );

    let webhook_tasks = Arc::new(Mutex::new(tokio::task::JoinSet::new()));
    let api_state = ApiState {
        coord: coord.clone(),
        webhook_debouncer: Arc::new(Mutex::new(HashMap::new())),
        webhook_tasks: Arc::clone(&webhook_tasks),
        webhook_grace: Arc::new(Mutex::new(strmflow::api::WebhookGraceState::default())),
        oauth_states: Arc::new(Mutex::new(HashMap::new())),
        allowed_local_roots: args.allowed_local_roots,
        auth_sessions: Arc::new(Mutex::new(HashMap::new())),
        login_rate_limiter: Arc::new(Mutex::new(strmflow::api::LoginRateLimiter::new())),
        login_verify_semaphore: Arc::new(tokio::sync::Semaphore::new(
            strmflow::api::LOGIN_VERIFY_CONCURRENCY,
        )),
        metrics_handle,
        metrics_overrides: MetricsRuntimeOverrides {
            enabled: args.metrics_enabled,
            token: args.metrics_token,
            loopback_only: args.metrics_loopback_only,
        },
        import_root,
        sync_all_semaphore: Arc::new(tokio::sync::Semaphore::new(
            strmflow::api::SYNC_ALL_INCREMENTAL_CONCURRENCY,
        )),
        workflow_webhook_semaphore: coord.workflow_semaphore(),
        blocking_fs_semaphore: coord.blocking_fs_semaphore(),
        archive_download_semaphore: Arc::new(tokio::sync::Semaphore::new(
            strmflow::api::ARCHIVE_DOWNLOAD_CONCURRENCY,
        )),
        shutdown_rx: shutdown_rx.clone(),
    };

    let app = build_router(api_state)
        .layer(CompressionLayer::new().compress_when(SkipBinaryDownloadsPredicate::default()))
        .layer(strmflow::logging::build_http_trace_layer());

    let addr: SocketAddr = args.listen.parse()?;
    tracing::info!(
        "StrmFlow v{} listening on http://{} (SQLite DB: {})",
        env!("CARGO_PKG_VERSION"),
        addr,
        db_path.display()
    );

    let shutdown_started_at = Arc::new(Mutex::new(None::<Instant>));
    let shutdown_started_at_sig = Arc::clone(&shutdown_started_at);
    let coord_sig = coord.clone();
    let shutdown_tx_sig = shutdown_tx.clone();
    let mut shutdown_rx_http = shutdown_rx.clone();
    let (signal_fired_tx, signal_fired_rx) = tokio::sync::oneshot::channel::<()>();

    let listener = tokio::net::TcpListener::bind(addr).await?;
    if let Some(exe_path) = canonical_exe.or_else(|| std::env::current_exe().ok()) {
        strmflow::updater::binary::spawn_stale_backup_cleanup(exe_path);
    }
    let server_fut = axum::serve(
        listener,
        app.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .with_graceful_shutdown(async move {
        tokio::select! {
            _ = shutdown_signal() => {}
            _ = strmflow::engine::wait_for_shutdown(&mut shutdown_rx_http) => {}
        }
        *shutdown_started_at_sig.lock() = Some(Instant::now());
        let _ = shutdown_tx_sig.send(true);
        let cancelled = coord_sig.cancel_all_active_jobs();
        if cancelled > 0 {
            tracing::info!(
                "Signalled cooperative cancellation for {} active job(s)",
                cancelled
            );
        }
        let _ = signal_fired_tx.send(());
    });

    // Bound HTTP graceful drain so stalled clients cannot starve background teardown.
    serve_with_bounded_shutdown(server_fut, signal_fired_rx, budgets.http_drain_cap).await?;

    let started_at = *shutdown_started_at.lock();
    let reason = coord.shutdown_reason();
    let report = run_shutdown_teardown(ShutdownTeardownContext {
        shutdown_tx,
        coord,
        db,
        scheduler_handle,
        webhook_tasks,
        shutdown_started_at: started_at,
        budgets,
    })
    .await;

    Ok(ServerExit {
        shutdown_started_at: started_at.map(Instant::into_std),
        report,
        reason,
    })
}

#[derive(Clone, Default)]
struct InFlightJobTracker {
    active: Arc<Mutex<HashSet<String>>>,
}

struct InFlightJobGuard {
    active: Arc<Mutex<HashSet<String>>>,
    key: String,
}

impl Drop for InFlightJobGuard {
    fn drop(&mut self) {
        self.active.lock().remove(&self.key);
    }
}

impl InFlightJobTracker {
    fn try_acquire(&self, key: impl Into<String>) -> Option<InFlightJobGuard> {
        let key = key.into();
        let mut active = self.active.lock();
        if active.insert(key.clone()) {
            Some(InFlightJobGuard {
                active: Arc::clone(&self.active),
                key,
            })
        } else {
            None
        }
    }

    #[cfg(test)]
    fn spawn_if_idle<F>(&self, key: impl Into<String>, fut: F) -> bool
    where
        F: Future<Output = ()> + Send + 'static,
    {
        let Some(guard) = self.try_acquire(key) else {
            return false;
        };
        tokio::spawn(async move {
            let _guard = guard;
            fut.await;
        });
        true
    }

    fn spawn_if_idle_on<F>(
        &self,
        key: impl Into<String>,
        tasks: &mut tokio::task::JoinSet<()>,
        fut: F,
    ) -> bool
    where
        F: Future<Output = ()> + Send + 'static,
    {
        let Some(guard) = self.try_acquire(key) else {
            return false;
        };
        tasks.spawn(async move {
            let _guard = guard;
            fut.await;
        });
        true
    }
}

fn should_run_wal_maintenance(
    wal_bytes: u64,
    last_run: Option<Instant>,
    now: Instant,
    threshold_bytes: u64,
    interval: Duration,
) -> bool {
    if wal_bytes >= threshold_bytes {
        return true;
    }
    last_run
        .map(|ts| now.saturating_duration_since(ts) >= interval)
        .unwrap_or(false)
}

fn should_run_self_uploads_prune(
    last_run: Option<Instant>,
    now: Instant,
    interval: Duration,
) -> bool {
    last_run
        .map(|ts| now.saturating_duration_since(ts) >= interval)
        .unwrap_or(true)
}

#[derive(Clone, Copy)]
struct SqliteMaintenanceConfig {
    wal_threshold_bytes: u64,
    wal_interval: Duration,
    wal_timeout: Duration,
    self_uploads_prune_interval: Duration,
    self_uploads_ttl_secs: i64,
}

struct SqliteMaintenanceState {
    last_wal_checkpoint: Option<Instant>,
    last_self_uploads_prune: Option<Instant>,
}

fn schedule_sqlite_maintenance(
    db: &Database,
    in_flight: &InFlightJobTracker,
    scheduled_tasks: &mut tokio::task::JoinSet<()>,
    now: Instant,
    state: &mut SqliteMaintenanceState,
    cfg: &SqliteMaintenanceConfig,
) {
    let wal_bytes = db.wal_size_bytes();
    if should_run_wal_maintenance(
        wal_bytes,
        state.last_wal_checkpoint,
        now,
        cfg.wal_threshold_bytes,
        cfg.wal_interval,
    ) {
        let db_bg = db.clone();
        let wal_timeout = cfg.wal_timeout;
        if in_flight.spawn_if_idle_on("sqlite_wal_checkpoint", scheduled_tasks, async move {
            let _ = db_bg
                .checkpoint_wal_best_effort("scheduled_maintenance", wal_timeout)
                .await;
        }) {
            state.last_wal_checkpoint = Some(now);
        }
    }

    if should_run_self_uploads_prune(
        state.last_self_uploads_prune,
        now,
        cfg.self_uploads_prune_interval,
    ) {
        let db_bg = db.clone();
        let self_uploads_ttl_secs = cfg.self_uploads_ttl_secs;
        if in_flight.spawn_if_idle_on("sqlite_self_uploads_prune", scheduled_tasks, async move {
            match db_bg
                .prune_expired_self_uploads(self_uploads_ttl_secs)
                .await
            {
                Ok(pruned) if pruned > 0 => {
                    tracing::debug!(
                        "Pruned {} expired self_uploads row(s) older than {}s",
                        pruned,
                        self_uploads_ttl_secs
                    );
                }
                Ok(_) => {}
                Err(err) => {
                    tracing::warn!("Failed to prune expired self_uploads rows: {}", err);
                }
            }
        }) {
            state.last_self_uploads_prune = Some(now);
        }
    }
}

fn spawn_background_schedulers(
    coord: SyncCoordinator,
    mut shutdown_rx: tokio::sync::watch::Receiver<bool>,
    drain_budget: Duration,
) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        let mut last_task_poll: HashMap<String, Instant> = HashMap::new();
        let mut last_task_full: HashMap<String, Instant> = HashMap::new();
        let mut last_drive_fallback: HashMap<String, Instant> = HashMap::new();
        let mut fired_cron_minutes: HashMap<String, String> = HashMap::new();
        let mut last_log_cleanup_minute: Option<String> = None;
        let mut sqlite_maintenance = SqliteMaintenanceState {
            last_wal_checkpoint: Some(Instant::now()),
            last_self_uploads_prune: None,
        };
        let sqlite_maintenance_cfg = SqliteMaintenanceConfig {
            wal_threshold_bytes: WAL_MAINTENANCE_THRESHOLD_BYTES,
            wal_interval: WAL_MAINTENANCE_INTERVAL,
            wal_timeout: WAL_MAINTENANCE_TIMEOUT,
            self_uploads_prune_interval: SELF_UPLOADS_PRUNE_INTERVAL,
            self_uploads_ttl_secs: DEFAULT_SELF_UPLOAD_TTL_SECS,
        };
        let mut last_update_check: Option<Instant> = None;
        let in_flight = InFlightJobTracker::default();
        let mut scheduled_tasks: tokio::task::JoinSet<()> = tokio::task::JoinSet::new();

        let mut ticker = tokio::time::interval(Duration::from_secs(15));
        ticker.set_missed_tick_behavior(MissedTickBehavior::Skip);
        // Consume the immediate initial tick so startup preserves the 15s delay before the first run.
        ticker.tick().await;

        loop {
            if *shutdown_rx.borrow() {
                break;
            }
            tokio::select! {
                _ = ticker.tick() => {}
                _ = shutdown_rx.wait_for(|&shutting_down| shutting_down) => {
                    break;
                }
            }
            if *shutdown_rx.borrow() {
                break;
            }
            strmflow::metrics::reap_join_set_finished(
                &mut scheduled_tasks,
                "scheduled",
                Some(&coord),
            );

            // Scheduled log retention cleanup based on LoggingConfig.cleanup_cron
            let logging_cfg = coord.logging_config();
            let now_local = chrono::Local::now();
            if strmflow::logging::should_run_log_retention_cleanup(
                &logging_cfg,
                &now_local,
                &mut last_log_cleanup_minute,
            ) {
                let coord_bg = coord.clone();
                let log_dir = PathBuf::from(logging_cfg.log_dir);
                let retention_days = logging_cfg.retention_days;
                in_flight.spawn_if_idle_on(
                    "log_retention_cleanup",
                    &mut scheduled_tasks,
                    async move {
                        let removed = coord_bg.cleanup_expired_logs(log_dir, retention_days).await;
                        if removed > 0 {
                            coord_bg.emit_log(
                                "INFO",
                                "LogCleanup",
                                format!(
                                    "定时日志清理完成：已删除 {} 个超过 {} 天的历史日志文件",
                                    removed, retention_days
                                ),
                            );
                        }
                    },
                );
            }

            let cfg = match coord.db.load_config() {
                Ok(cfg) => cfg,
                Err(err) => {
                    tracing::error!(
                        component = "scheduler",
                        kind = "load_config",
                        error = %err,
                        "Background scheduler failed to load config"
                    );
                    strmflow::metrics::record_background_error("scheduler", "load_config");
                    coord.emit_log(
                        "ERROR",
                        "Scheduler",
                        format!("定时调度器加载配置失败: {}", err),
                    );
                    continue;
                }
            };
            let (workflows, tasks, drives) = match coord
                .db
                .run_blocking(|db| {
                    let workflows = db.list_workflows()?;
                    let tasks = db.list_tasks()?;
                    let drives = db.list_drives()?;
                    Ok((workflows, tasks, drives))
                })
                .await
            {
                Ok(data) => data,
                Err(err) => {
                    tracing::error!(
                        component = "scheduler",
                        kind = "load_state",
                        error = %err,
                        "Background scheduler failed to load workflows/tasks/drives"
                    );
                    strmflow::metrics::record_background_error("scheduler", "load_state");
                    coord.emit_log(
                        "ERROR",
                        "Scheduler",
                        format!("定时调度器读取任务/网盘状态失败: {}", err),
                    );
                    continue;
                }
            };
            strmflow::workflow::tick_cron_workflows_with_loaded(
                &coord,
                workflows,
                &mut fired_cron_minutes,
                &shutdown_rx,
                &mut scheduled_tasks,
            );

            let now = Instant::now();

            schedule_sqlite_maintenance(
                &coord.db,
                &in_flight,
                &mut scheduled_tasks,
                now,
                &mut sqlite_maintenance,
                &sqlite_maintenance_cfg,
            );

            // Periodic update check and idle-window auto-update (strictly same-channel).
            if cfg.update.auto_check_enabled && !coord.updater.is_applying() {
                let interval_secs = cfg.update.check_interval_hours.clamp(1, 168) * 3600;
                let check_due = last_update_check
                    .map(|ts| ts.elapsed() >= Duration::from_secs(interval_secs))
                    .unwrap_or_else(|| coord.started_at.elapsed() >= Duration::from_secs(60));
                if check_due {
                    let coord_bg = coord.clone();
                    let cfg_bg = cfg.clone();
                    if in_flight.spawn_if_idle_on("system_update_check", &mut scheduled_tasks, async move {
                        match coord_bg.updater.check_for_updates(&cfg_bg, None).await {
                            Ok(snap) => {
                                if let Some(ref latest) = snap.latest {
                                    if latest.has_update {
                                        let notify_key = format!("{}:{}", snap.effective_channel, latest.latest_version);
                                        if cfg_bg.update.notify_on_new_version
                                            && coord_bg.updater.should_notify_for(&notify_key)
                                        {
                                            let title = format!("StrmFlow 发现新版本 {}", latest.latest_version);
                                            let content = format!(
                                                "当前版本：v{}（通道：{}）\n最新版本：{}\n发布页：{}",
                                                snap.current_version,
                                                snap.effective_channel,
                                                latest.latest_version,
                                                latest.release_url
                                            );
                                            let proxy_client = coord_bg.gdrive.get_client();
                                            let _ = coord_bg
                                                .dispatcher
                                                .broadcast_notification(
                                                    &cfg_bg,
                                                    &proxy_client,
                                                    "system_update",
                                                    &title,
                                                    &content,
                                                )
                                                .await;
                                        }
                                        if cfg_bg.update.auto_update_enabled
                                            && snap.can_self_update
                                            && snap.compose_drift_warning.is_none()
                                            && !coord_bg.has_active_work()
                                        {
                                            let coord_sd = coord_bg.clone();
                                            match coord_bg
                                                .updater
                                                .apply_update(
                                                    &cfg_bg,
                                                    None,
                                                    false,
                                                    false,
                                                    coord_bg.has_active_work(),
                                                    move || coord_sd.request_update_restart(),
                                                )
                                                .await
                                            {
                                                Ok(res) => {
                                                    coord_bg.emit_log(
                                                        "SUCCESS",
                                                        "AutoUpdate",
                                                        format!("空闲自动更新已启动 ({}): {}", res.target_version, res.message),
                                                    );
                                                }
                                                Err(err) => {
                                                    coord_bg.emit_log(
                                                        "WARN",
                                                        "AutoUpdate",
                                                        format!("空闲自动更新未执行: {}", err),
                                                    );
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                            Err(err) => {
                                tracing::warn!(
                                    component = "updater",
                                    kind = "scheduled_check",
                                    error = %err,
                                    "Scheduled update check failed"
                                );
                                strmflow::metrics::record_background_error(
                                    "updater",
                                    "scheduled_check",
                                );
                            }
                        }
                    }) {
                        last_update_check = Some(now);
                    }
                }
            }

            // Per-task interval incremental polling and periodic full tree sync
            let mut drives_to_poll_now = Vec::new();
            for t in tasks.iter().filter(|t| t.enabled) {
                if t.poll_interval_seconds >= 30 && !t.drive_id.is_empty() {
                    let due = last_task_poll
                        .get(&t.id)
                        .map(|ts| ts.elapsed() >= Duration::from_secs(t.poll_interval_seconds))
                        .unwrap_or(true);
                    if due {
                        last_task_poll.insert(t.id.clone(), now);
                        if !drives_to_poll_now.contains(&t.drive_id) {
                            drives_to_poll_now.push(t.drive_id.clone());
                        }
                    }
                }
                if t.full_sync_interval_hours > 0 {
                    let due = last_task_full
                        .get(&t.id)
                        .map(|ts| {
                            ts.elapsed() >= Duration::from_secs(t.full_sync_interval_hours * 3600)
                        })
                        .unwrap_or(false); // Don't auto-fire full sync immediately on boot
                    last_task_full.entry(t.id.clone()).or_insert(now);
                    if due {
                        let mode = if !t.drive_id.is_empty() {
                            SyncTriggerMode::FullTree
                        } else {
                            SyncTriggerMode::FullLocal
                        };
                        let coord_bg = coord.clone();
                        let task_id = t.id.clone();
                        let key = format!("full_sync:{}", task_id);
                        if in_flight.spawn_if_idle_on(key, &mut scheduled_tasks, async move {
                            if let Err(err) = coord_bg
                                .run_task_full_sync(&task_id, mode, false, false)
                                .await
                            {
                                tracing::error!(
                                    component = "scheduler",
                                    kind = "full_sync",
                                    task_id = %task_id,
                                    error = %err,
                                    "Scheduled full sync failed"
                                );
                                strmflow::metrics::record_background_error(
                                    "scheduler",
                                    "full_sync",
                                );
                                coord_bg.emit_log(
                                    "ERROR",
                                    "ScheduledFullSync",
                                    format!("定时全量同步异常 ({}): {}", task_id, err),
                                );
                            }
                        }) {
                            last_task_full.insert(t.id.clone(), now);
                        }
                    }
                }
            }

            for did in drives_to_poll_now {
                let coord_bg = coord.clone();
                let key = format!("inc_poll:{}", did);
                in_flight.spawn_if_idle_on(key, &mut scheduled_tasks, async move {
                    let shutdown_ctrl = coord_bg.shutdown_linked_control();
                    if let Err(err) = coord_bg
                        .run_drive_incremental_sync_with_control(
                            &did,
                            "ScheduledIncremental",
                            false,
                            Some(shutdown_ctrl.control()),
                        )
                        .await
                    {
                        if !shutdown_ctrl.control().is_cancelled() {
                            tracing::error!(
                                component = "scheduler",
                                kind = "incremental_poll",
                                drive_id = %did,
                                error = %err,
                                "Scheduled incremental sync failed"
                            );
                            strmflow::metrics::record_background_error(
                                "scheduler",
                                "incremental_poll",
                            );
                            coord_bg.emit_log(
                                "ERROR",
                                "ScheduledIncremental",
                                format!("定时增量同步异常 ({}): {}", did, err),
                            );
                        }
                    }
                });
            }

            // Fallback poll for webhook-watched drives and 6-day channel renewal
            let fallback_secs = cfg.server.fallback_poll_minutes.saturating_mul(60);
            let now_epoch_ms = chrono::Utc::now().timestamp() * 1000;
            prune_watch_renewal_throttles(
                &coord,
                drives
                    .iter()
                    .filter(|d| !d.watch_channel_id.is_empty())
                    .map(|d| d.drive_id.as_str()),
            );

            for d in drives {
                if !d.watch_channel_id.is_empty() {
                    // Fallback poll every N minutes even with an active webhook to catch missed events.
                    if fallback_secs >= 60 {
                        let due = last_drive_fallback
                            .get(&d.drive_id)
                            .map(|ts| ts.elapsed() >= Duration::from_secs(fallback_secs))
                            .unwrap_or(false);
                        last_drive_fallback.entry(d.drive_id.clone()).or_insert(now);
                        if due {
                            let coord_bg = coord.clone();
                            let drive_id = d.drive_id.clone();
                            let key = format!("fallback_poll:{}", drive_id);
                            if in_flight.spawn_if_idle_on(key, &mut scheduled_tasks, async move {
                                let shutdown_ctrl = coord_bg.shutdown_linked_control();
                                if let Err(err) = coord_bg
                                    .run_drive_incremental_sync_with_control(
                                        &drive_id,
                                        "WebhookFallbackPoll",
                                        false,
                                        Some(shutdown_ctrl.control()),
                                    )
                                    .await
                                {
                                    if !shutdown_ctrl.control().is_cancelled() {
                                        tracing::error!(
                                            component = "scheduler",
                                            kind = "fallback_poll",
                                            drive_id = %drive_id,
                                            error = %err,
                                            "Webhook fallback incremental sync failed"
                                        );
                                        strmflow::metrics::record_background_error(
                                            "scheduler",
                                            "fallback_poll",
                                        );
                                        coord_bg.emit_log(
                                            "ERROR",
                                            "WebhookFallbackPoll",
                                            format!(
                                                "Webhook 兜底增量同步异常 ({}): {}",
                                                drive_id, err
                                            ),
                                        );
                                    }
                                }
                            }) {
                                last_drive_fallback.insert(d.drive_id.clone(), now);
                            }
                        }
                    }

                    // Auto-renew Google Watch channel 24h before expiration
                    if should_renew_watch_channel(&d, now_epoch_ms)
                        && cfg.server.public_url.starts_with("https://")
                    {
                        let coord_bg = coord.clone();
                        let drive_id = d.drive_id.clone();
                        let public_url = cfg.server.public_url.clone();
                        let gd_webhook_path = cfg.server.gd_webhook_path.clone();
                        let gd_webhook_secret = cfg.server.gd_webhook_secret.clone();
                        let key = format!("watch_renew:{}", drive_id);
                        in_flight.spawn_if_idle_on(key, &mut scheduled_tasks, async move {
                            let _ = renew_drive_watch_channel_scheduled(
                                &coord_bg,
                                &drive_id,
                                &public_url,
                                &gd_webhook_path,
                                &gd_webhook_secret,
                            )
                            .await;
                        });
                    }
                }
            }
        }

        let _ = drain_join_set(
            &mut scheduled_tasks,
            drain_budget,
            "scheduled",
            Some(&coord),
        )
        .await;
    })
}

async fn shutdown_signal() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };

    #[cfg(unix)]
    let terminate = async {
        if let Ok(mut sig) =
            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        {
            sig.recv().await;
        } else {
            std::future::pending::<()>().await;
        }
    };

    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    tokio::select! {
        _ = ctrl_c => {
            tracing::info!("Received Ctrl+C (SIGINT), shutting down StrmFlow gracefully...");
        }
        _ = terminate => {
            tracing::info!("Received SIGTERM, shutting down StrmFlow gracefully...");
        }
    }
}

#[cfg(test)]
#[path = "unit_tests/main.rs"]
mod tests;

#[cfg(test)]
mod startup_log_level_tests {
    use super::resolve_startup_log_level_override;

    #[test]
    fn test_resolve_startup_log_level_override_precedence_and_trimming() {
        // RUST_LOG takes precedence over STRMFLOW_LOG_LEVEL=quiet
        let (override_lvl, filter) =
            resolve_startup_log_level_override(Some(" info "), Some("quiet"));
        assert_eq!(override_lvl.as_deref(), Some("info"));
        assert_eq!(filter.to_string(), "info");

        // STRMFLOW_LOG_LEVEL / --log-level applies when RUST_LOG is unset or blank
        let (override_lvl, filter) =
            resolve_startup_log_level_override(Some("   "), Some(" quiet "));
        assert_eq!(override_lvl.as_deref(), Some("quiet"));
        assert_eq!(filter.to_string(), "warn");

        // Blank --log-level is treated as unset so SQLite config takes effect
        let (override_lvl, filter) = resolve_startup_log_level_override(None, Some("  \t "));
        assert_eq!(override_lvl, None);
        assert_eq!(filter.to_string(), "info");

        // Unset env and CLI yields no override
        let (override_lvl, filter) = resolve_startup_log_level_override(None, None);
        assert_eq!(override_lvl, None);
        assert_eq!(filter.to_string(), "info");
    }
}

#[cfg(test)]
mod compression_predicate_tests {
    use super::SkipBinaryDownloadsPredicate;
    use axum::body::Body;
    use axum::http::{header, Response, StatusCode};
    use tower_http::compression::predicate::Predicate;

    #[test]
    fn skips_downloads_and_range_responses_but_compresses_json() {
        let pred = SkipBinaryDownloadsPredicate::default();
        let payload = "x".repeat(128);

        let attachment = Response::builder()
            .status(StatusCode::OK)
            .header(header::CONTENT_TYPE, "application/zip")
            .header(
                header::CONTENT_DISPOSITION,
                "attachment; filename=\"demo.zip\"",
            )
            .body(Body::from(payload.clone()))
            .unwrap();
        assert!(!pred.should_compress(&attachment));

        let partial = Response::builder()
            .status(StatusCode::PARTIAL_CONTENT)
            .header(header::CONTENT_TYPE, "video/x-matroska")
            .header(header::CONTENT_RANGE, "bytes 0-63/1024")
            .body(Body::from(payload.clone()))
            .unwrap();
        assert!(!pred.should_compress(&partial));

        let rangeable = Response::builder()
            .status(StatusCode::OK)
            .header(header::ACCEPT_RANGES, "bytes")
            .body(Body::from(payload.clone()))
            .unwrap();
        assert!(!pred.should_compress(&rangeable));

        let json_api = Response::builder()
            .status(StatusCode::OK)
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(payload))
            .unwrap();
        assert!(pred.should_compress(&json_api));
    }
}
