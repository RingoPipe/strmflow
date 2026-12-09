mod api;
mod db;
mod engine;
mod filemanager;
mod gdrive;
mod integrations;
mod metadata;
mod metrics;
mod models;
mod strm;
mod workflow;

use crate::api::{build_router, ApiState};
use crate::db::Database;
use crate::engine::SyncCoordinator;
use crate::gdrive::GoogleDriveHub;
use crate::integrations::IntegrationDispatcher;
use crate::metrics::MetricsRuntimeOverrides;
use crate::models::SyncTriggerMode;
use anyhow::Result;
use clap::Parser;
use parking_lot::Mutex;
use std::collections::HashMap;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use tokio::time::Instant;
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
    #[arg(long, env = "STRMFLOW_LISTEN", default_value = "0.0.0.0:8686")]
    listen: String,

    /// Data directory storing SQLite database (`strmflow.db`)
    #[arg(long, env = "STRMFLOW_DATA_DIR", default_value = "./data")]
    data_dir: PathBuf,

    /// Log level (`debug`, `info`, `warn`, `error`)
    #[arg(long, env = "STRMFLOW_LOG_LEVEL", default_value = "info")]
    log_level: String,

    /// Enable or disable the Prometheus `/metrics` endpoint (overrides ServerConfig)
    #[arg(long, env = "STRMFLOW_METRICS_ENABLED")]
    metrics_enabled: Option<bool>,

    /// Dedicated bearer token required to scrape `/metrics` (overrides ServerConfig)
    #[arg(long, env = "STRMFLOW_METRICS_TOKEN")]
    metrics_token: Option<String>,

    /// Restrict `/metrics` scrapes to loopback peer addresses only (overrides ServerConfig)
    #[arg(long, env = "STRMFLOW_METRICS_LOOPBACK_ONLY")]
    metrics_loopback_only: Option<bool>,
}

#[tokio::main]
async fn main() -> Result<()> {
    let args = CliArgs::parse();

    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new(&args.log_level)),
        )
        .init();

    let metrics_handle = crate::metrics::install_prometheus_recorder()?;

    std::fs::create_dir_all(&args.data_dir)?;
    let db_path = args.data_dir.join("strmflow.db");
    let db = Database::open(&db_path)?;
    let cfg = db.load_config()?;

    let gdrive = GoogleDriveHub::new(&cfg.google.proxy_url, cfg.google.qps_limit)?;
    let dispatcher = IntegrationDispatcher::new()?;
    let coord = SyncCoordinator::new(db.clone(), gdrive, dispatcher);

    // Spawn Background Scheduler (Interval Incremental Polling, Full Sync Schedule & 6-Day Watch Channel Auto-Renewal)
    spawn_background_schedulers(coord.clone());

    let api_state = ApiState {
        coord,
        webhook_debouncer: Arc::new(Mutex::new(HashMap::new())),
        oauth_states: Arc::new(Mutex::new(HashMap::new())),
        metrics_handle,
        metrics_overrides: MetricsRuntimeOverrides {
            enabled: args.metrics_enabled,
            token: args.metrics_token,
            loopback_only: args.metrics_loopback_only,
        },
    };

    let app = build_router(api_state).layer(CompressionLayer::new());

    let addr: SocketAddr = args.listen.parse()?;
    tracing::info!(
        "StrmFlow v{} listening on http://{} (SQLite DB: {})",
        env!("CARGO_PKG_VERSION"),
        addr,
        db_path.display()
    );

    let listener = tokio::net::TcpListener::bind(addr).await?;
    axum::serve(
        listener,
        app.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .with_graceful_shutdown(shutdown_signal())
    .await?;
    Ok(())
}

fn spawn_background_schedulers(coord: SyncCoordinator) {
    tokio::spawn(async move {
        let mut last_task_poll: HashMap<String, Instant> = HashMap::new();
        let mut last_task_full: HashMap<String, Instant> = HashMap::new();
        let mut last_drive_fallback: HashMap<String, Instant> = HashMap::new();
        let mut fired_cron_minutes: HashMap<String, String> = HashMap::new();

        loop {
            tokio::time::sleep(Duration::from_secs(15)).await;
            crate::workflow::tick_cron_workflows(&coord, &mut fired_cron_minutes);
            let Ok(cfg) = coord.db.load_config() else {
                continue;
            };
            let Ok(tasks) = coord.db.list_tasks() else {
                continue;
            };
            let Ok(drives) = coord.db.list_drives() else {
                continue;
            };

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
                        last_task_full.insert(t.id.clone(), now);
                        let mode = if !t.drive_id.is_empty() {
                            SyncTriggerMode::FullTree
                        } else {
                            SyncTriggerMode::FullLocal
                        };
                        let _ = coord.run_task_full_sync(&t.id, mode, false, false).await;
                    }
                }
            }

            for did in drives_to_poll_now {
                let _ = coord
                    .run_drive_incremental_sync(&did, "ScheduledIncremental", false)
                    .await;
            }

            // 2. Safety Fallback Poll for Webhook-watched drives + 6-Day Auto Channel Renewal
            let fallback_secs = cfg.server.fallback_poll_minutes.saturating_mul(60);
            let now_epoch_ms = chrono::Utc::now().timestamp() * 1000;

            for mut d in drives {
                if !d.watch_channel_id.is_empty() {
                    // Fallback poll every N minutes even with active webhook (100% zero missed events!)
                    if fallback_secs >= 60 {
                        let due = last_drive_fallback
                            .get(&d.drive_id)
                            .map(|ts| ts.elapsed() >= Duration::from_secs(fallback_secs))
                            .unwrap_or(false);
                        last_drive_fallback.entry(d.drive_id.clone()).or_insert(now);
                        if due {
                            last_drive_fallback.insert(d.drive_id.clone(), now);
                            let _ = coord
                                .run_drive_incremental_sync(
                                    &d.drive_id,
                                    "WebhookFallbackPoll",
                                    false,
                                )
                                .await;
                        }
                    }

                    // Auto-renew Google Watch channel 24h before expiration
                    if let Some(exp_ms) = d.watch_expiration {
                        if exp_ms - now_epoch_ms < 24 * 3600 * 1000
                            && cfg.server.public_url.starts_with("https://")
                        {
                            let watch_acc_id = d.effective_watch_account_id().to_string();
                            if let Ok(Some(acc)) = coord.db.get_account(&watch_acc_id) {
                                let old_channel_id = d.watch_channel_id.clone();
                                let old_resource_id = d.watch_resource_id.clone();
                                let cb = format!(
                                    "{}/{}",
                                    cfg.server.public_url.trim_end_matches('/'),
                                    cfg.server.gd_webhook_path.trim_start_matches('/')
                                );
                                // Register and persist the replacement channel BEFORE stopping the old one
                                // so transient network/API errors never leave the drive without an active Push channel.
                                if let Ok(reg) = coord
                                    .gdrive
                                    .register_watch_channel(
                                        &acc,
                                        &d.drive_id,
                                        d.is_team_drive,
                                        &d.start_page_token,
                                        &cb,
                                        &cfg.server.gd_webhook_secret,
                                    )
                                    .await
                                {
                                    d.watch_channel_id = reg.channel_id;
                                    d.watch_resource_id = reg.resource_id;
                                    d.watch_expiration = Some(reg.expiration_ms);
                                    let _ = coord.db.upsert_drive(&d);
                                    if !old_channel_id.is_empty()
                                        && !old_resource_id.is_empty()
                                        && old_channel_id != d.watch_channel_id
                                    {
                                        let _ = coord
                                            .gdrive
                                            .stop_watch_channel(
                                                &acc,
                                                &old_channel_id,
                                                &old_resource_id,
                                            )
                                            .await;
                                    }
                                    coord.emit_log(
                                        "SUCCESS",
                                        "WatchRenew",
                                        format!("网盘 '{}' Webhook 通道已自动续期", d.drive_name),
                                    );
                                }
                            }
                        }
                    }
                }
            }
        }
    });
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
