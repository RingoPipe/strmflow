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
    let bridge_coord = coord.clone();
    strmflow::logging::register_realtime_log_bridge(Arc::new(move |level, scope, message| {
        bridge_coord.emit_bridged_tracing_log(level, scope, message);
    }));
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

#[cfg(test)]
mod tests {
    use super::{build_api_state, build_gdrive_hub, build_sync_coordinator, run_startup_recovery};
    use chrono::Utc;
    use clap::{builder::Resettable, CommandFactory, FromArgMatches};
    use parking_lot::Mutex;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;
    use strmflow::cli::CliArgs;
    use strmflow::db::Database;
    use strmflow::gdrive::GoogleDriveHub;
    use strmflow::integrations::IntegrationDispatcher;
    use strmflow::logging::LogFilterReloader;
    use strmflow::models::{AppConfig, WorkflowRunRecord};

    fn parse_cli_args(argv: &[&str]) -> CliArgs {
        let cmd = CliArgs::command().mut_args(|arg| arg.env(Resettable::Reset));
        let matches = cmd.try_get_matches_from(argv).expect("parse cli args");
        CliArgs::from_arg_matches(&matches).expect("convert cli args")
    }

    #[test]
    fn build_gdrive_hub_accepts_defaults_and_debug_overrides_and_rejects_bad_proxy() {
        let args = parse_cli_args(&["strmflow"]);
        let cfg = AppConfig::default();
        assert!(build_gdrive_hub(&cfg, &args).is_ok());

        #[cfg(debug_assertions)]
        {
            let override_args = parse_cli_args(&[
                "strmflow",
                "--test-gdrive-api-base",
                "http://127.0.0.1:18080",
                "--test-gdrive-oauth-base",
                "http://127.0.0.1:18081",
            ]);
            assert!(build_gdrive_hub(&cfg, &override_args).is_ok());
        }

        let mut bad_cfg = AppConfig::default();
        bad_cfg.google.proxy_url = "://invalid-proxy-url".to_string();
        assert!(build_gdrive_hub(&bad_cfg, &args).is_err());
    }

    #[test]
    fn build_sync_coordinator_wires_logging_override_vs_reloader_and_roots() {
        let tmp = tempfile::TempDir::new().unwrap();
        let db = Database::open(&tmp.path().join("bootstrap_coord.db")).unwrap();
        let (shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);

        let args = parse_cli_args(&[
            "strmflow",
            "--allowed-local-roots",
            "/srv/media,/mnt/archive",
        ]);
        let reload_calls = Arc::new(AtomicUsize::new(0));
        let reload_calls_c = Arc::clone(&reload_calls);
        let reloader: LogFilterReloader = Arc::new(move |_| {
            reload_calls_c.fetch_add(1, Ordering::SeqCst);
            Ok(())
        });

        // With startup override, effective log level reports override=true and reloader is not used.
        let coord_with_override = build_sync_coordinator(
            db.clone(),
            GoogleDriveHub::new("", 4.0).unwrap(),
            IntegrationDispatcher::new().unwrap(),
            &args,
            &shutdown_tx,
            &shutdown_rx,
            (Some("debug".to_string()), Arc::clone(&reloader)),
        )
        .with_disk_logging_disabled();
        let (_, eff, overridden) = coord_with_override.effective_log_level_info();
        assert_eq!(eff, "debug");
        assert!(overridden);
        assert_eq!(
            coord_with_override.allowed_local_roots,
            vec![PathBuf::from("/srv/media"), PathBuf::from("/mnt/archive")]
        );

        // Without startup override, reloader is wired and invoked when logging config updates.
        let coord_with_reloader = build_sync_coordinator(
            db,
            GoogleDriveHub::new("", 4.0).unwrap(),
            IntegrationDispatcher::new().unwrap(),
            &args,
            &shutdown_tx,
            &shutdown_rx,
            (None, reloader),
        )
        .with_disk_logging_disabled();
        let (_, _, overridden_no) = coord_with_reloader.effective_log_level_info();
        assert!(!overridden_no);
        let mut log_cfg = coord_with_reloader.logging_config();
        log_cfg.log_level = "warn".to_string();
        coord_with_reloader.update_logging_config(log_cfg);
        assert!(reload_calls.load(Ordering::SeqCst) >= 1);
    }

    #[tokio::test]
    async fn run_startup_recovery_marks_interrupted_workflow_runs_and_cleans_up() {
        let tmp = tempfile::TempDir::new().unwrap();
        let db = Database::open(&tmp.path().join("bootstrap_recovery.db")).unwrap();
        let (shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
        let args = parse_cli_args(&["strmflow"]);
        let reloader: LogFilterReloader = Arc::new(|_| Ok(()));
        let coord = build_sync_coordinator(
            db.clone(),
            GoogleDriveHub::new("", 4.0).unwrap(),
            IntegrationDispatcher::new().unwrap(),
            &args,
            &shutdown_tx,
            &shutdown_rx,
            (None, reloader),
        )
        .with_disk_logging_disabled();

        // Clean recovery with no interrupted runs succeeds.
        run_startup_recovery(&db, &coord, tmp.path().to_path_buf()).await;

        // Seed an interrupted "running" workflow run and verify recovery transitions it.
        let run = WorkflowRunRecord {
            id: "run-interrupted-1".to_string(),
            workflow_id: "wf-recovery-1".to_string(),
            workflow_name: "Recovery Test".to_string(),
            trigger_source: "manual".to_string(),
            status: "running".to_string(),
            started_at: Utc::now(),
            duration_ms: 0,
            node_runs: Vec::new(),
            summary: String::new(),
        };
        db.append_workflow_run(&run).await.unwrap();

        run_startup_recovery(&db, &coord, tmp.path().to_path_buf()).await;

        let runs = db.list_workflow_runs("wf-recovery-1", 10).await.unwrap();
        assert_eq!(runs.len(), 1);
        assert_eq!(runs[0].status, "interrupted");
    }

    #[test]
    fn build_api_state_propagates_cli_overrides_and_shared_handles() {
        let tmp = tempfile::TempDir::new().unwrap();
        let db = Database::open(&tmp.path().join("bootstrap_api_state.db")).unwrap();
        let (shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
        let args = parse_cli_args(&[
            "strmflow",
            "--allowed-local-roots",
            "/data/a,/data/b",
            "--metrics-enabled",
            "true",
            "--metrics-token",
            "secret-tok",
            "--metrics-loopback-only",
            "false",
        ]);
        let reloader: LogFilterReloader = Arc::new(|_| Ok(()));
        let coord = build_sync_coordinator(
            db,
            GoogleDriveHub::new("", 4.0).unwrap(),
            IntegrationDispatcher::new().unwrap(),
            &args,
            &shutdown_tx,
            &shutdown_rx,
            (None, reloader),
        )
        .with_disk_logging_disabled();

        let webhook_tasks = Arc::new(Mutex::new(tokio::task::JoinSet::new()));
        let metrics_handle =
            strmflow::metrics::install_prometheus_recorder().expect("install prometheus recorder");
        let import_root = tmp.path().to_path_buf();

        let state = build_api_state(
            &coord,
            Arc::clone(&webhook_tasks),
            metrics_handle,
            import_root.clone(),
            args,
            shutdown_rx,
        );

        assert_eq!(
            state.allowed_local_roots,
            vec![PathBuf::from("/data/a"), PathBuf::from("/data/b")]
        );
        assert_eq!(state.import_root, import_root);
        assert_eq!(state.metrics_overrides.enabled, Some(true));
        assert_eq!(state.metrics_overrides.token.as_deref(), Some("secret-tok"));
        assert_eq!(state.metrics_overrides.loopback_only, Some(false));
        assert!(Arc::ptr_eq(&state.webhook_tasks, &webhook_tasks));
        assert!(Arc::ptr_eq(
            &state.workflow_webhook_semaphore,
            &coord.workflow_semaphore()
        ));
        assert!(Arc::ptr_eq(
            &state.blocking_fs_semaphore,
            &coord.blocking_fs_semaphore()
        ));
    }
}
