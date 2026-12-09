mod api;
mod db;
mod engine;
mod filemanager;
mod gdrive;
mod integrations;
mod logging;
mod metadata;
mod metrics;
mod models;
mod outbound;
mod sa_provision;
mod strm;
mod workflow;

use crate::api::{build_router, ApiState};
use crate::db::Database;
use crate::engine::SyncCoordinator;
use crate::gdrive::GoogleDriveHub;
use crate::integrations::IntegrationDispatcher;
use crate::logging::LogFormat;
use crate::metrics::MetricsRuntimeOverrides;
use crate::models::{DriveRecord, SyncTriggerMode};
use anyhow::Result;
use clap::Parser;
use parking_lot::Mutex;
use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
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
const HEALTHCHECK_TIMEOUT: Duration = Duration::from_secs(5);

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

async fn drain_join_set(tasks: &mut tokio::task::JoinSet<()>, timeout: Duration, label: &str) {
    if tasks.is_empty() {
        return;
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

    let rust_log_env = EnvFilter::try_from_default_env().ok();
    let has_explicit_log_level = rust_log_env.is_some() || args.log_level.is_some();
    let initial_filter = rust_log_env.unwrap_or_else(|| {
        args.log_level
            .as_deref()
            .map(crate::logging::env_filter_from_log_level)
            .unwrap_or_else(|| EnvFilter::new("info"))
    });
    let log_filter_reloader = crate::logging::init_tracing(args.log_format, initial_filter);

    let metrics_handle = crate::metrics::install_prometheus_recorder()?;

    std::fs::create_dir_all(&args.data_dir)?;
    let import_root = std::fs::canonicalize(&args.data_dir)?;
    let db_path = args.data_dir.join("strmflow.db");
    let db = Database::open(&db_path)?;
    let cfg = db.load_config()?;

    if !has_explicit_log_level {
        let _ = log_filter_reloader(crate::logging::env_filter_from_log_level(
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
    let coord = SyncCoordinator::new(db.clone(), gdrive, dispatcher)
        .with_allowed_local_roots(args.allowed_local_roots.clone())
        .with_log_filter_reloader(log_filter_reloader);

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
        metrics_handle,
        metrics_overrides: MetricsRuntimeOverrides {
            enabled: args.metrics_enabled,
            token: args.metrics_token,
            loopback_only: args.metrics_loopback_only,
        },
        import_root,
        sync_all_semaphore: Arc::new(tokio::sync::Semaphore::new(
            crate::api::SYNC_ALL_INCREMENTAL_CONCURRENCY,
        )),
        workflow_webhook_semaphore: coord.workflow_semaphore(),
        shutdown_rx: shutdown_rx.clone(),
    };

    let app = build_router(api_state)
        .layer(CompressionLayer::new())
        .layer(crate::logging::build_http_trace_layer());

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

    // Ensure shutdown is broadcast even if the HTTP server exited without a signal.
    let _ = shutdown_tx.send(true);
    let drain_deadline = shutdown_started_at
        .lock()
        .unwrap_or_else(Instant::now)
        + SHUTDOWN_DRAIN_TIMEOUT;

    let remaining = || drain_deadline.saturating_duration_since(Instant::now());

    // 1. Await background scheduler loop and its spawned jobs/cron workflows.
    let mut scheduler_handle = scheduler_handle;
    if tokio::time::timeout(remaining(), &mut scheduler_handle)
        .await
        .is_err()
    {
        tracing::warn!("Timed out waiting for background scheduler task; aborting");
        scheduler_handle.abort();
    }

    // 2. Drain any active Google Drive webhook debouncer tasks.
    let mut pending_webhook_tasks = std::mem::take(&mut *webhook_tasks.lock());
    drain_join_set(&mut pending_webhook_tasks, remaining(), "webhook debouncer").await;

    // 3. Cancel any jobs started during HTTP drain and wait for active jobs/workflows to clear.
    if !coord.shutdown_drain(remaining()).await {
        tracing::warn!("Shutdown drain timeout reached while some jobs/workflows were still active");
    }

    // 4. Flush and close buffered log writer before checkpointing SQLite.
    coord.shutdown_log_writer().await;

    // 5. Checkpoint SQLite WAL so restarted containers see a clean, truncated WAL.
    match db.checkpoint_wal().await {
        Ok((busy, log_frames, checkpointed_frames)) => {
            tracing::info!(
                "SQLite WAL checkpoint complete (busy={}, log_frames={}, checkpointed_frames={})",
                busy,
                log_frames,
                checkpointed_frames
            );
        }
        Err(err) => {
            tracing::warn!("SQLite WAL checkpoint failed during shutdown: {}", err);
        }
    }

    Ok(())
}

const WATCH_RENEW_WINDOW_MS: i64 = 24 * 3600 * 1000;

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

fn should_renew_watch_channel(drive: &DriveRecord, now_epoch_ms: i64) -> bool {
    !drive.watch_channel_id.is_empty()
        && drive
            .watch_expiration
            .is_some_and(|exp_ms| exp_ms.saturating_sub(now_epoch_ms) < WATCH_RENEW_WINDOW_MS)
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
            if crate::logging::should_run_log_retention_cleanup(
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
                        let removed = coord_bg
                            .cleanup_expired_logs(log_dir, retention_days)
                            .await;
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
            crate::workflow::tick_cron_workflows_with_loaded(
                &coord,
                workflows,
                &mut fired_cron_minutes,
                &shutdown_rx,
                &mut scheduled_tasks,
            );

            let now = Instant::now();

            // 1. Per-Task Interval Incremental Polling & Periodic Full Tree Sync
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

            // 2. Safety Fallback Poll for Webhook-watched drives + 6-Day Auto Channel Renewal
            let fallback_secs = cfg.server.fallback_poll_minutes.saturating_mul(60);
            let now_epoch_ms = chrono::Utc::now().timestamp() * 1000;

            for d in drives {
                if !d.watch_channel_id.is_empty() {
                    // Fallback poll every N minutes even with active webhook (100% zero missed events!)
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
                            // Reload fresh drive state right before renewing so we use the latest
                            // start_page_token and abort if the watch channel was stopped or
                            // already renewed by an API call.
                            let drive_id_for_read = drive_id.clone();
                            let Ok(Some((fresh_drive, acc))) = coord_bg
                                .db
                                .run_blocking(move |db| {
                                    let Some(fresh_drive) = db.get_drive(&drive_id_for_read)?
                                    else {
                                        return Ok(None);
                                    };
                                    let watch_acc_id =
                                        fresh_drive.effective_watch_account_id().to_string();
                                    let Some(acc) = db.get_account(&watch_acc_id)? else {
                                        return Ok(None);
                                    };
                                    Ok(Some((fresh_drive, acc)))
                                })
                                .await
                            else {
                                return;
                            };
                            let fresh_now_ms = chrono::Utc::now().timestamp() * 1000;
                            if !should_renew_watch_channel(&fresh_drive, fresh_now_ms) {
                                return;
                            }
                            let old_channel_id = fresh_drive.watch_channel_id.clone();
                            let old_resource_id = fresh_drive.watch_resource_id.clone();
                            let cb = format!(
                                "{}/{}",
                                public_url.trim_end_matches('/'),
                                gd_webhook_path.trim_start_matches('/')
                            );
                            // Register and persist the replacement channel BEFORE stopping the old one
                            // so transient network/API errors never leave the drive without an active Push channel.
                            if let Ok(reg) = coord_bg
                                .gdrive
                                .register_watch_channel(
                                    &acc,
                                    &fresh_drive.drive_id,
                                    fresh_drive.is_team_drive,
                                    &fresh_drive.start_page_token,
                                    &cb,
                                    &gd_webhook_secret,
                                )
                                .await
                            {
                                if let Err(e) = coord_bg
                                    .db
                                    .update_drive_watch_channel(
                                        &fresh_drive.drive_id,
                                        &reg.channel_id,
                                        &reg.resource_id,
                                        Some(reg.expiration_ms),
                                    )
                                    .await
                                {
                                    tracing::warn!(
                                        "Failed to persist renewed watch channel for drive {}: {}",
                                        fresh_drive.drive_id,
                                        e
                                    );
                                    return;
                                }
                                if !old_channel_id.is_empty()
                                    && !old_resource_id.is_empty()
                                    && old_channel_id != reg.channel_id
                                {
                                    let _ = coord_bg
                                        .gdrive
                                        .stop_watch_channel(
                                            &acc,
                                            &old_channel_id,
                                            &old_resource_id,
                                        )
                                        .await;
                                }
                                coord_bg.emit_log(
                                    "SUCCESS",
                                    "WatchRenew",
                                    format!(
                                        "网盘 '{}' Webhook 通道已自动续期",
                                        fresh_drive.drive_name
                                    ),
                                );
                            }
                        });
                    }
                }
            }
        }

        drain_join_set(&mut scheduled_tasks, SHUTDOWN_DRAIN_TIMEOUT, "scheduled").await;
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
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use tokio::sync::Notify;

    fn sample_drive(watch_channel_id: &str, watch_expiration: Option<i64>) -> DriveRecord {
        DriveRecord {
            drive_id: "drv1".to_string(),
            account_id: "acc1".to_string(),
            watch_account_id: String::new(),
            pool_id: String::new(),
            pull_concurrency_mode: "auto".to_string(),
            pull_concurrency: 0,
            pull_stream_cap: 0,
            pull_calibrated_at: None,
            drive_name: "Drive 1".to_string(),
            remark: String::new(),
            is_team_drive: true,
            start_page_token: "tok1".to_string(),
            watch_channel_id: watch_channel_id.to_string(),
            watch_resource_id: if watch_channel_id.is_empty() {
                String::new()
            } else {
                "res1".to_string()
            },
            watch_expiration,
            total_nodes: 100,
            last_full_sync_at: None,
            last_inc_sync_at: None,
        }
    }

    #[tokio::test]
    async fn test_in_flight_tracker_deduplicates_and_releases_on_completion_and_panic() {
        let tracker = InFlightJobTracker::default();
        let started = Arc::new(Notify::new());
        let release = Arc::new(Notify::new());
        let runs = Arc::new(AtomicUsize::new(0));

        // 1. Spawn a job and verify duplicate dispatches are skipped while it is running.
        let started_c = Arc::clone(&started);
        let release_c = Arc::clone(&release);
        let runs_c = Arc::clone(&runs);
        assert!(tracker.spawn_if_idle("full_sync:task1", async move {
            runs_c.fetch_add(1, Ordering::SeqCst);
            started_c.notify_one();
            release_c.notified().await;
        }));
        started.notified().await;

        assert!(!tracker.spawn_if_idle("full_sync:task1", async {}));
        assert_eq!(runs.load(Ordering::SeqCst), 1);

        // Release the running job and wait for the drop guard to free the key.
        release.notify_one();
        tokio::time::timeout(Duration::from_secs(2), async {
            loop {
                if !tracker.active.lock().contains("full_sync:task1") {
                    break;
                }
                tokio::task::yield_now().await;
            }
        })
        .await
        .expect("in-flight key should be released after completion");

        // 2. Verify a panicking task still releases its key via the drop guard.
        assert!(tracker.spawn_if_idle("full_sync:task1", async {
            panic!("simulated task panic");
        }));

        tokio::time::timeout(Duration::from_secs(2), async {
            loop {
                if !tracker.active.lock().contains("full_sync:task1") {
                    break;
                }
                tokio::task::yield_now().await;
            }
        })
        .await
        .expect("in-flight key should be released after task panic");

        // 3. Subsequent retry must succeed once the panic guard cleaned up.
        let retry_done = Arc::new(Notify::new());
        let retry_done_c = Arc::clone(&retry_done);
        assert!(tracker.spawn_if_idle("full_sync:task1", async move {
            retry_done_c.notify_one();
        }));
        tokio::time::timeout(Duration::from_secs(2), retry_done.notified())
            .await
            .expect("retry after panic should execute");
    }

    #[tokio::test]
    async fn test_scheduler_ticks_remain_non_blocking_with_slow_jobs() {
        let tracker = InFlightJobTracker::default();
        let slow_release = Arc::new(Notify::new());
        let slow_starts = Arc::new(AtomicUsize::new(0));
        let fast_ticks = Arc::new(AtomicUsize::new(0));

        let mut ticker = tokio::time::interval(Duration::from_millis(20));
        ticker.set_missed_tick_behavior(MissedTickBehavior::Skip);

        let started_at = Instant::now();
        for _ in 0..5 {
            ticker.tick().await;
            fast_ticks.fetch_add(1, Ordering::SeqCst);

            let slow_release_c = Arc::clone(&slow_release);
            let slow_starts_c = Arc::clone(&slow_starts);
            tracker.spawn_if_idle("inc_poll:drv1", async move {
                slow_starts_c.fetch_add(1, Ordering::SeqCst);
                slow_release_c.notified().await;
            });
        }
        let elapsed = started_at.elapsed();

        // All 5 ticks must complete promptly without waiting on the blocked job,
        // and the slow job must only have been started once across all 5 ticks.
        assert_eq!(fast_ticks.load(Ordering::SeqCst), 5);
        assert_eq!(slow_starts.load(Ordering::SeqCst), 1);
        assert!(
            elapsed < Duration::from_millis(500),
            "scheduler ticks blocked for {:?}",
            elapsed
        );

        // Once the slow job finishes, the key is released and can be dispatched again.
        slow_release.notify_one();
        tokio::time::timeout(Duration::from_secs(2), async {
            loop {
                if !tracker.active.lock().contains("inc_poll:drv1") {
                    break;
                }
                tokio::task::yield_now().await;
            }
        })
        .await
        .expect("slow job key should be released");

        let next_done = Arc::new(Notify::new());
        let next_done_c = Arc::clone(&next_done);
        assert!(tracker.spawn_if_idle("inc_poll:drv1", async move {
            next_done_c.notify_one();
        }));
        tokio::time::timeout(Duration::from_secs(2), next_done.notified())
            .await
            .expect("job should be re-dispatchable after completion");
    }

    #[test]
    fn test_should_renew_watch_channel_aborts_when_stopped_or_already_renewed() {
        let now_ms = 1_700_000_000_000;

        // Expiring in 2 hours -> should renew.
        let expiring_soon = sample_drive("ch1", Some(now_ms + 2 * 3600 * 1000));
        assert!(should_renew_watch_channel(&expiring_soon, now_ms));

        // Stopped by API call before renewal task ran -> must abort.
        let stopped = sample_drive("", Some(now_ms + 2 * 3600 * 1000));
        assert!(!should_renew_watch_channel(&stopped, now_ms));

        // Expiration cleared -> must abort.
        let no_exp = sample_drive("ch1", None);
        assert!(!should_renew_watch_channel(&no_exp, now_ms));

        // Already renewed by API call (expires in 5 days) -> must abort.
        let already_renewed = sample_drive("ch2", Some(now_ms + 5 * 24 * 3600 * 1000));
        assert!(!should_renew_watch_channel(&already_renewed, now_ms));
    }

    #[test]
    fn test_build_healthcheck_url_maps_unspecified_addresses() {
        assert_eq!(
            build_healthcheck_url("0.0.0.0:8686").unwrap(),
            "http://127.0.0.1:8686/readyz"
        );
        assert_eq!(
            build_healthcheck_url("[::]:8686").unwrap(),
            "http://[::1]:8686/readyz"
        );
        assert_eq!(
            build_healthcheck_url("127.0.0.1:9090").unwrap(),
            "http://127.0.0.1:9090/readyz"
        );
        assert!(build_healthcheck_url("not-a-socket-addr").is_err());
    }

    #[tokio::test]
    async fn test_run_healthcheck_against_live_server_and_shutdown() {
        let tmp = tempfile::TempDir::new().unwrap();
        let db = Database::open(&tmp.path().join("hc_live.db")).unwrap();
        let mut cfg = db.load_config().unwrap();
        cfg.auth.enabled = true;
        db.save_config(&cfg).await.unwrap();

        let coord = SyncCoordinator::new(
            db,
            GoogleDriveHub::new("", 4.0).unwrap(),
            IntegrationDispatcher::new().unwrap(),
        );
        let (shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
        let api_state = ApiState {
            coord,
            webhook_debouncer: Arc::new(Mutex::new(HashMap::new())),
            webhook_tasks: Arc::new(Mutex::new(tokio::task::JoinSet::new())),
            oauth_states: Arc::new(Mutex::new(HashMap::new())),
            allowed_local_roots: Vec::new(),
            auth_sessions: Arc::new(Mutex::new(HashMap::new())),
            metrics_handle: crate::metrics::install_prometheus_recorder()
                .expect("install test prometheus recorder"),
            metrics_overrides: MetricsRuntimeOverrides::default(),
            import_root: tmp.path().to_path_buf(),
            sync_all_semaphore: Arc::new(tokio::sync::Semaphore::new(
                crate::api::SYNC_ALL_INCREMENTAL_CONCURRENCY,
            )),
            workflow_webhook_semaphore: Arc::new(tokio::sync::Semaphore::new(
                crate::api::WORKFLOW_WEBHOOK_ASYNC_CONCURRENCY,
            )),
            shutdown_rx: shutdown_rx.clone(),
        };
        let app = build_router(api_state);

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let (server_stop_tx, server_stop_rx) = tokio::sync::oneshot::channel::<()>();
        let server_handle = tokio::spawn(async move {
            let _ = axum::serve(listener, app)
                .with_graceful_shutdown(async move {
                    let _ = server_stop_rx.await;
                })
                .await;
        });

        // 1. Healthy server -> run_healthcheck returns Ok(()).
        run_healthcheck(&addr.to_string())
            .await
            .expect("healthcheck should succeed against healthy server");

        // 2. Draining server (/readyz returns 503) -> run_healthcheck returns Err.
        shutdown_tx.send(true).unwrap();
        let err = run_healthcheck(&addr.to_string())
            .await
            .expect_err("healthcheck should fail with 503 during shutdown drain");
        assert!(err.to_string().contains("503"));

        // 3. Stopped server -> run_healthcheck returns Err.
        let _ = server_stop_tx.send(());
        server_handle.await.unwrap();
        assert!(
            run_healthcheck(&addr.to_string()).await.is_err(),
            "healthcheck should fail when server is unreachable"
        );
    }

    #[tokio::test]
    async fn test_spawn_background_schedulers_exits_on_shutdown_signal() {
        let tmp = tempfile::TempDir::new().unwrap();
        let db = Database::open(&tmp.path().join("sched_shutdown.db")).unwrap();
        let coord = SyncCoordinator::new(
            db,
            GoogleDriveHub::new("", 4.0).unwrap(),
            IntegrationDispatcher::new().unwrap(),
        );
        let (shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);

        let handle = spawn_background_schedulers(coord, shutdown_rx);
        tokio::task::yield_now().await;
        shutdown_tx.send(true).unwrap();

        tokio::time::timeout(Duration::from_secs(2), handle)
            .await
            .expect("background scheduler should exit promptly after shutdown signal")
            .expect("background scheduler task should not panic");
    }
}
