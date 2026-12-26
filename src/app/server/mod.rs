mod bootstrap;
mod compression;

use anyhow::Result;
use parking_lot::Mutex;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use strmflow::api::build_router;
use strmflow::cli::CliArgs;
use strmflow::db::Database;
use strmflow::engine::ShutdownReason;
use strmflow::integrations::IntegrationDispatcher;
use tokio::time::Instant;
use tower_http::compression::CompressionLayer;

use self::bootstrap::{
    build_api_state, build_gdrive_hub, build_sync_coordinator, run_startup_recovery,
};
use self::compression::SkipBinaryDownloadsPredicate;
use super::logging::init_startup_logging;
use super::scheduler::spawn_background_schedulers;
use super::shutdown::{
    run_shutdown_teardown, serve_with_bounded_shutdown, shutdown_signal, ShutdownBudgets,
    ShutdownTeardownContext, ShutdownTeardownReport,
};

pub(crate) struct ServerExit {
    pub(crate) shutdown_started_at: Option<std::time::Instant>,
    pub(crate) report: ShutdownTeardownReport,
    pub(crate) reason: ShutdownReason,
}

fn parse_listen_addr(listen: &str) -> Result<SocketAddr> {
    Ok(listen.parse()?)
}

pub(crate) async fn run_server(
    args: CliArgs,
    canonical_exe: Option<PathBuf>,
) -> Result<ServerExit> {
    let (startup_log_level_override, log_filter_reloader) =
        init_startup_logging(args.log_format, args.log_level.as_deref());

    let listen_addr = parse_listen_addr(&args.listen)?;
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

    let listener = match tokio::net::TcpListener::bind(listen_addr).await {
        Ok(listener) => listener,
        Err(err) => {
            let _ = run_shutdown_teardown(ShutdownTeardownContext {
                shutdown_tx,
                coord,
                db,
                scheduler_handle,
                webhook_tasks,
                shutdown_started_at: Some(Instant::now()),
                budgets,
            })
            .await;
            return Err(err.into());
        }
    };
    if let Some(exe_path) = canonical_exe.or_else(|| std::env::current_exe().ok()) {
        strmflow::updater::binary::spawn_stale_backup_cleanup(exe_path);
    }
    let server_fut = axum::serve(
        listener,
        app.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .with_graceful_shutdown(async move {
        tokio::select! {
            () = shutdown_signal() => {}
            () = strmflow::engine::wait_for_shutdown(&mut shutdown_rx_http) => {}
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
    let serve_result =
        serve_with_bounded_shutdown(server_fut, signal_fired_rx, budgets.http_drain_cap).await;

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

    serve_result?;

    Ok(ServerExit {
        shutdown_started_at: started_at.map(Instant::into_std),
        report,
        reason,
    })
}

#[cfg(test)]
mod tests {
    use super::parse_listen_addr;
    use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};

    #[test]
    fn parse_listen_addr_accepts_ipv4_ipv6_and_ephemeral_ports() {
        assert_eq!(
            parse_listen_addr("0.0.0.0:8686").unwrap(),
            SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), 8686)
        );
        assert_eq!(
            parse_listen_addr("127.0.0.1:0").unwrap(),
            SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0)
        );
        assert_eq!(
            parse_listen_addr("[::]:8686").unwrap(),
            SocketAddr::new(IpAddr::V6(Ipv6Addr::UNSPECIFIED), 8686)
        );
        assert_eq!(
            parse_listen_addr("[::1]:9090").unwrap(),
            SocketAddr::new(IpAddr::V6(Ipv6Addr::LOCALHOST), 9090)
        );
    }

    #[test]
    fn parse_listen_addr_rejects_malformed_addresses() {
        for bad in [
            "",
            "localhost:8686",
            "0.0.0.0",
            "127.0.0.1:99999",
            "::1:8686",
            " 127.0.0.1:8686 ",
        ] {
            assert!(
                parse_listen_addr(bad).is_err(),
                "expected invalid listen address {bad:?} to fail"
            );
        }
    }
}
