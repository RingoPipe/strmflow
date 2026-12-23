use anyhow::Result;
use parking_lot::Mutex;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use strmflow::api::ApiState;
use strmflow::cli::CliArgs;
use strmflow::db::Database;
use strmflow::engine::SyncCoordinator;
use strmflow::gdrive::GoogleDriveHub;
use strmflow::integrations::IntegrationDispatcher;
use strmflow::logging::LogFilterReloader;
use strmflow::metrics::MetricsRuntimeOverrides;
use strmflow::models::AppConfig;

pub(super) fn build_gdrive_hub(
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

pub(super) fn build_sync_coordinator(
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

pub(super) async fn run_startup_recovery(
    db: &Database,
    coord: &SyncCoordinator,
    data_dir: PathBuf,
) {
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

pub(super) fn build_api_state(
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
