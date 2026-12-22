use anyhow::Result;
use parking_lot::Mutex;
use std::collections::HashMap;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use strmflow::api::{build_router, ApiState};
use strmflow::cli::CliArgs;
use strmflow::db::Database;
use strmflow::engine::{ShutdownReason, SyncCoordinator};
use strmflow::gdrive::GoogleDriveHub;
use strmflow::integrations::IntegrationDispatcher;
use strmflow::logging::LogFilterReloader;
use strmflow::metrics::MetricsRuntimeOverrides;
use strmflow::models::AppConfig;
use tokio::time::Instant;
use tower_http::compression::predicate::{DefaultPredicate, Predicate};
use tower_http::compression::CompressionLayer;

use super::logging::init_startup_logging;
use super::scheduler::spawn_background_schedulers;
use super::shutdown::{
    run_shutdown_teardown, serve_with_bounded_shutdown, shutdown_signal, ShutdownBudgets,
    ShutdownTeardownContext, ShutdownTeardownReport,
};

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

pub(crate) struct ServerExit {
    pub(crate) shutdown_started_at: Option<std::time::Instant>,
    pub(crate) report: ShutdownTeardownReport,
    pub(crate) reason: ShutdownReason,
}

fn build_gdrive_hub(
    cfg: &AppConfig,
    #[cfg_attr(not(debug_assertions), allow(unused_variables))] args: &CliArgs,
) -> Result<GoogleDriveHub> {
    #[cfg(debug_assertions)]
    {
        GoogleDriveHub::new_with_policy_and_base_urls(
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
        )
    }
    #[cfg(not(debug_assertions))]
    {
        GoogleDriveHub::new_with_policy(
            &cfg.google.proxy_url,
            cfg.google.qps_limit,
            cfg.server.block_private_outbound,
            &cfg.server.outbound_allowlist,
        )
    }
}

fn build_sync_coordinator(
    db: Database,
    gdrive: GoogleDriveHub,
    dispatcher: IntegrationDispatcher,
    args: &CliArgs,
    shutdown_tx: &tokio::sync::watch::Sender<bool>,
    shutdown_rx: &tokio::sync::watch::Receiver<bool>,
    logging_state: (Option<String>, LogFilterReloader),
) -> SyncCoordinator {
    let (startup_log_level_override, log_filter_reloader) = logging_state;
    let mut coord = SyncCoordinator::new(db, gdrive, dispatcher)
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
    coord
}

async fn run_startup_recovery(db: &Database, coord: &SyncCoordinator, data_dir: PathBuf) {
    if let Err(err) = tokio::task::spawn_blocking(move || {
        let updater_report = strmflow::updater::binary::cleanup_stale_update_artifacts();
        let rename_report = strmflow::filemanager::recover_local_batch_rename_journals(&data_dir);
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
}

fn build_api_state(
    coord: &SyncCoordinator,
    webhook_tasks: Arc<Mutex<tokio::task::JoinSet<()>>>,
    metrics_handle: metrics_exporter_prometheus::PrometheusHandle,
    import_root: PathBuf,
    args: CliArgs,
    shutdown_rx: tokio::sync::watch::Receiver<bool>,
) -> ApiState {
    ApiState {
        coord: coord.clone(),
        webhook_debouncer: Arc::new(Mutex::new(HashMap::new())),
        webhook_tasks,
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
        shutdown_rx,
    }
}

pub(crate) async fn run_server(
    args: CliArgs,
    canonical_exe: Option<PathBuf>,
) -> Result<ServerExit> {
    let (startup_log_level_override, log_filter_reloader) =
        init_startup_logging(args.log_format, args.log_level.as_deref());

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

    let gdrive = build_gdrive_hub(&cfg, &args)?;
    let (shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
    let dispatcher = IntegrationDispatcher::new_with_policy(
        cfg.server.block_private_outbound,
        &cfg.server.outbound_allowlist,
    )?
    .with_shutdown_rx(shutdown_rx.clone());
    let budgets = ShutdownBudgets::default();

    let coord = build_sync_coordinator(
        db.clone(),
        gdrive,
        dispatcher,
        &args,
        &shutdown_tx,
        &shutdown_rx,
        (startup_log_level_override, log_filter_reloader),
    );

    run_startup_recovery(&db, &coord, args.data_dir.clone()).await;

    // Spawn Background Scheduler (Interval Incremental Polling, Full Sync Schedule & 6-Day Watch Channel Auto-Renewal)
    let scheduler_handle = spawn_background_schedulers(
        coord.clone(),
        shutdown_rx.clone(),
        budgets.background_drain_budget(),
    );

    let listen_addr: SocketAddr = args.listen.parse()?;
    let webhook_tasks = Arc::new(Mutex::new(tokio::task::JoinSet::new()));
    let api_state = build_api_state(
        &coord,
        Arc::clone(&webhook_tasks),
        metrics_handle,
        import_root,
        args,
        shutdown_rx.clone(),
    );

    let app = build_router(api_state)
        .layer(CompressionLayer::new().compress_when(SkipBinaryDownloadsPredicate::default()))
        .layer(strmflow::logging::build_http_trace_layer());

    tracing::info!(
        "StrmFlow v{} listening on http://{} (SQLite DB: {})",
        env!("CARGO_PKG_VERSION"),
        listen_addr,
        db_path.display()
    );

    let shutdown_started_at = Arc::new(Mutex::new(None::<Instant>));
    let shutdown_started_at_sig = Arc::clone(&shutdown_started_at);
    let coord_sig = coord.clone();
    let shutdown_tx_sig = shutdown_tx.clone();
    let mut shutdown_rx_http = shutdown_rx.clone();
    let (signal_fired_tx, signal_fired_rx) = tokio::sync::oneshot::channel::<()>();

    let listener = tokio::net::TcpListener::bind(listen_addr).await?;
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
