use anyhow::Result;
use clap::Parser;
use parking_lot::Mutex;
use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use strmflow::api::{build_router, ApiState};
use strmflow::db::Database;
use strmflow::engine::{renew_drive_watch_channel, should_renew_watch_channel, SyncCoordinator};
use strmflow::gdrive::GoogleDriveHub;
use strmflow::integrations::IntegrationDispatcher;
use strmflow::logging::LogFormat;
use strmflow::metrics::MetricsRuntimeOverrides;
use strmflow::models::SyncTriggerMode;
use tokio::time::{Instant, MissedTickBehavior};
use tower_http::compression::CompressionLayer;
use tracing_subscriber::EnvFilter;

#[derive(Parser, Debug)]
#[command(
    name = "strmflow",
    version,
    about = "Cloud Drive Tree Monitor & STRM Sync Engine"
)]
struct CliArgs {
    /// HTTP listen address (Web UI + REST API + GD Webhook)
    #[arg(long, env = "STRMFLOW_LISTEN", default_value = "127.0.0.1:8686")]
    listen: String,

    /// Data directory storing SQLite database (`strmflow.db`)
    #[arg(long, env = "STRMFLOW_DATA_DIR", default_value = "./data")]
    data_dir: PathBuf,

    /// Log level (`quiet`, `debug`, `info`, `warn`, `error`); overrides SQLite `LoggingConfig.log_level` when set
    #[arg(long, env = "STRMFLOW_LOG_LEVEL")]
    log_level: Option<String>,

    /// Log output format (`text` or `json`)
    #[arg(long, env = "STRMFLOW_LOG_FORMAT", value_enum, default_value_t = LogFormat::Text)]
    log_format: LogFormat,

    /// Probe the local /readyz endpoint and exit 0 if healthy or 1 otherwise
    #[arg(long, default_value_t = false)]
    healthcheck: bool,

    /// Enable or disable the Prometheus `/metrics` endpoint (overrides ServerConfig)
    #[arg(long, env = "STRMFLOW_METRICS_ENABLED")]
    metrics_enabled: Option<bool>,

    /// Dedicated bearer token required to scrape `/metrics` (overrides ServerConfig; falls back to auth.api_token when auth is enabled)
    #[arg(long, env = "STRMFLOW_METRICS_TOKEN")]
    metrics_token: Option<String>,

    /// Restrict `/metrics` scrapes to loopback peer addresses only (defaults to true in ServerConfig)
    #[arg(long, env = "STRMFLOW_METRICS_LOOPBACK_ONLY")]
    metrics_loopback_only: Option<bool>,

    /// Comma-separated base directories allowed to be added as local file manager roots
    #[arg(long, env = "STRMFLOW_ALLOWED_LOCAL_ROOTS", value_delimiter = ',')]
    allowed_local_roots: Vec<PathBuf>,
}

const SHUTDOWN_DRAIN_TIMEOUT: Duration = Duration::from_secs(25);
const SCHEDULER_DRAIN_TIMEOUT: Duration = Duration::from_secs(8);
const WEBHOOK_DRAIN_TIMEOUT: Duration = Duration::from_secs(5);
const HEALTHCHECK_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Clone, Copy, Debug)]
struct ShutdownBudgets {
    total: Duration,
    scheduler_max: Duration,
    webhook_max: Duration,
}

impl Default for ShutdownBudgets {
    fn default() -> Self {
        Self {
            total: SHUTDOWN_DRAIN_TIMEOUT,
            scheduler_max: SCHEDULER_DRAIN_TIMEOUT,
            webhook_max: WEBHOOK_DRAIN_TIMEOUT,
        }
    }
}

#[cfg_attr(not(test), allow(dead_code))]
#[derive(Debug, Default)]
struct ShutdownReport {
    scheduler_timed_out: bool,
    webhook_timed_out: bool,
    coord_drained: bool,
    wal_checkpoint: Option<(i64, i64, i64)>,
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
    label: &str,
) -> bool {
    if tasks.is_empty() {
        return true;
    }
    let drained = tokio::time::timeout(timeout, async {
        while tasks.join_next().await.is_some() {}
    })
    .await
    .is_ok();
    if !drained {
        let remaining = tasks.len();
        tracing::warn!(
            "Timed out waiting for {} {} task(s) to exit; aborting remaining tasks",
            remaining,
            label
        );
        tasks.abort_all();
        while tasks.join_next().await.is_some() {}
    }
    drained
}

async fn run_shutdown_sequence(
    shutdown_tx: &tokio::sync::watch::Sender<bool>,
    shutdown_started_at: Option<Instant>,
    mut scheduler_handle: tokio::task::JoinHandle<()>,
    webhook_tasks: &Arc<Mutex<tokio::task::JoinSet<()>>>,
    coord: &SyncCoordinator,
    db: &Database,
    budgets: ShutdownBudgets,
) -> ShutdownReport {
    // Ensure shutdown is broadcast even if the HTTP server exited without a signal.
    let _ = shutdown_tx.send(true);
    let drain_deadline = shutdown_started_at.unwrap_or_else(Instant::now) + budgets.total;

    let remaining = || drain_deadline.saturating_duration_since(Instant::now());

    // Bound scheduler drain so a stalled scheduler task cannot starve webhook or coordinator drains.
    let scheduler_budget = remaining().min(budgets.scheduler_max);
    let scheduler_timed_out = tokio::time::timeout(scheduler_budget, &mut scheduler_handle)
        .await
        .is_err();
    if scheduler_timed_out {
        tracing::warn!("Timed out waiting for background scheduler task; aborting");
        scheduler_handle.abort();
        let _ = scheduler_handle.await;
    }

    // Drain active Google Drive webhook debouncer tasks within their own bounded budget.
    let mut pending_webhook_tasks = std::mem::take(&mut *webhook_tasks.lock());
    let webhook_budget = remaining().min(budgets.webhook_max);
    let webhook_timed_out = !drain_join_set(
        &mut pending_webhook_tasks,
        webhook_budget,
        "webhook debouncer",
    )
    .await;

    // Cancel any jobs started during HTTP drain and wait for active jobs/workflows to clear.
    let coord_drained = coord.shutdown_drain(remaining()).await;
    if !coord_drained {
        tracing::warn!(
            "Shutdown drain timeout reached while some jobs/workflows were still active"
        );
    }

    // Flush and close buffered log writer before checkpointing SQLite.
    coord.shutdown_log_writer().await;

    // Checkpoint SQLite WAL so restarted containers see a clean, truncated WAL.
    let wal_checkpoint = match db.checkpoint_wal().await {
        Ok((busy, log_frames, checkpointed_frames)) => {
            tracing::info!(
                "SQLite WAL checkpoint complete (busy={}, log_frames={}, checkpointed_frames={})",
                busy,
                log_frames,
                checkpointed_frames
            );
            Some((busy, log_frames, checkpointed_frames))
        }
        Err(err) => {
            tracing::warn!("SQLite WAL checkpoint failed during shutdown: {}", err);
            None
        }
    };

    ShutdownReport {
        scheduler_timed_out,
        webhook_timed_out,
        coord_drained,
        wal_checkpoint,
    }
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

#[tokio::main]
async fn main() -> Result<()> {
    let args = CliArgs::parse();

    if args.healthcheck {
        if let Err(err) = run_healthcheck(&args.listen).await {
            eprintln!("StrmFlow healthcheck failed: {}", err);
            std::process::exit(1);
        }
        return Ok(());
    }

    let rust_log_env = std::env::var(EnvFilter::DEFAULT_ENV).ok();
    let (startup_log_level_override, initial_filter) =
        resolve_startup_log_level_override(rust_log_env.as_deref(), args.log_level.as_deref());
    let log_filter_reloader = strmflow::logging::init_tracing(args.log_format, initial_filter);

    let metrics_handle = strmflow::metrics::install_prometheus_recorder()?;

    std::fs::create_dir_all(&args.data_dir)?;
    let import_root = std::fs::canonicalize(&args.data_dir)?;
    let db_path = args.data_dir.join("strmflow.db");
    let db = Database::open(&db_path)?;
    let cfg = db.load_config()?;

    if startup_log_level_override.is_none() {
        let _ = log_filter_reloader(strmflow::logging::env_filter_from_log_level(
            &cfg.logging.log_level,
        ));
    }

    let gdrive = GoogleDriveHub::new_with_policy(
        &cfg.google.proxy_url,
        cfg.google.qps_limit,
        cfg.server.block_private_outbound,
        &cfg.server.outbound_allowlist,
    )?;
    let dispatcher = IntegrationDispatcher::new_with_policy(
        cfg.server.block_private_outbound,
        &cfg.server.outbound_allowlist,
    )?;
    let mut coord = SyncCoordinator::new(db.clone(), gdrive, dispatcher)
        .with_allowed_local_roots(args.allowed_local_roots.clone())
        .with_internal_event_sink(strmflow::workflow_internal_event_sink());
    if let Some(level_override) = startup_log_level_override {
        coord = coord.with_log_level_override(level_override);
    } else {
        coord = coord.with_log_filter_reloader(log_filter_reloader);
    }

    let (shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);

    // Spawn Background Scheduler (Interval Incremental Polling, Full Sync Schedule & 6-Day Watch Channel Auto-Renewal)
    let scheduler_handle = spawn_background_schedulers(coord.clone(), shutdown_rx.clone());

    let webhook_tasks = Arc::new(Mutex::new(tokio::task::JoinSet::new()));
    let api_state = ApiState {
        coord: coord.clone(),
        webhook_debouncer: Arc::new(Mutex::new(HashMap::new())),
        webhook_tasks: Arc::clone(&webhook_tasks),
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
        blocking_fs_semaphore: Arc::new(tokio::sync::Semaphore::new(
            strmflow::api::BLOCKING_FS_CONCURRENCY,
        )),
        shutdown_rx: shutdown_rx.clone(),
    };

    let app = build_router(api_state)
        .layer(CompressionLayer::new())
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

    let listener = tokio::net::TcpListener::bind(addr).await?;
    axum::serve(
        listener,
        app.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .with_graceful_shutdown(async move {
        shutdown_signal().await;
        *shutdown_started_at_sig.lock() = Some(Instant::now());
        let _ = shutdown_tx_sig.send(true);
        let cancelled = coord_sig.cancel_all_active_jobs();
        if cancelled > 0 {
            tracing::info!(
                "Signalled cooperative cancellation for {} active job(s)",
                cancelled
            );
        }
    })
    .await?;

    let started_at = *shutdown_started_at.lock();
    let _ = run_shutdown_sequence(
        &shutdown_tx,
        started_at,
        scheduler_handle,
        &webhook_tasks,
        &coord,
        &db,
        ShutdownBudgets::default(),
    )
    .await;

    Ok(())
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

fn spawn_background_schedulers(
    coord: SyncCoordinator,
    mut shutdown_rx: tokio::sync::watch::Receiver<bool>,
) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        let mut last_task_poll: HashMap<String, Instant> = HashMap::new();
        let mut last_task_full: HashMap<String, Instant> = HashMap::new();
        let mut last_drive_fallback: HashMap<String, Instant> = HashMap::new();
        let mut fired_cron_minutes: HashMap<String, String> = HashMap::new();
        let mut last_log_cleanup_minute: Option<String> = None;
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
            while scheduled_tasks.try_join_next().is_some() {}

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

            let Ok(cfg) = coord.db.load_config() else {
                continue;
            };
            let Ok((workflows, tasks, drives)) = coord
                .db
                .run_blocking(|db| {
                    let workflows = db.list_workflows()?;
                    let tasks = db.list_tasks()?;
                    let drives = db.list_drives()?;
                    Ok((workflows, tasks, drives))
                })
                .await
            else {
                continue;
            };
            strmflow::workflow::tick_cron_workflows_with_loaded(
                &coord,
                workflows,
                &mut fired_cron_minutes,
                &shutdown_rx,
                &mut scheduled_tasks,
            );

            let now = Instant::now();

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
                            let _ = coord_bg
                                .run_task_full_sync(&task_id, mode, false, false)
                                .await;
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
                    let _ = coord_bg
                        .run_drive_incremental_sync(&did, "ScheduledIncremental", false)
                        .await;
                });
            }

            // Fallback poll for webhook-watched drives and 6-day channel renewal
            let fallback_secs = cfg.server.fallback_poll_minutes.saturating_mul(60);
            let now_epoch_ms = chrono::Utc::now().timestamp() * 1000;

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
                                let _ = coord_bg
                                    .run_drive_incremental_sync(
                                        &drive_id,
                                        "WebhookFallbackPoll",
                                        false,
                                    )
                                    .await;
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
                            let _ = renew_drive_watch_channel(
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

        let _ = drain_join_set(&mut scheduled_tasks, SCHEDULER_DRAIN_TIMEOUT, "scheduled").await;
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
