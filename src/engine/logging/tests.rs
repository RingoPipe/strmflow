use crate::engine::SyncCoordinator;

#[test]
fn test_should_emit_log_for_level_named_and_target_env_filter() {
    assert!(!SyncCoordinator::should_emit_log_for_level("off", "ERROR"));
    assert!(SyncCoordinator::should_emit_log_for_level("error", "ERROR"));
    assert!(!SyncCoordinator::should_emit_log_for_level("error", "WARN"));
    assert!(SyncCoordinator::should_emit_log_for_level("quiet", "WARN"));
    assert!(!SyncCoordinator::should_emit_log_for_level("quiet", "INFO"));
    assert!(SyncCoordinator::should_emit_log_for_level("info", "INFO"));
    assert!(!SyncCoordinator::should_emit_log_for_level("info", "DEBUG"));
    assert!(SyncCoordinator::should_emit_log_for_level("debug", "DEBUG"));
    assert!(!SyncCoordinator::should_emit_log_for_level(
        "debug", "TRACE"
    ));
    assert!(SyncCoordinator::should_emit_log_for_level("trace", "TRACE"));

    assert!(!SyncCoordinator::should_emit_log_for_level(
        "warn,hyper=debug",
        "DEBUG"
    ));
    assert!(SyncCoordinator::should_emit_log_for_level(
        "warn,strmflow=debug",
        "DEBUG"
    ));
    assert!(!SyncCoordinator::should_emit_log_for_level(
        "debug,strmflow=warn",
        "INFO"
    ));
    assert!(SyncCoordinator::should_emit_log_for_level(
        "debug,strmflow=warn",
        "WARN"
    ));
}

fn build_logging_test_coordinator(
    temp_dir: &std::path::Path,
    cfg: &crate::models::AppConfig,
) -> SyncCoordinator {
    let db = crate::db::Database::open_with_config(&temp_dir.join("logging_test.db"), cfg)
        .expect("open test db");
    let gdrive = crate::gdrive::GoogleDriveHub::new("", 4.0).expect("init gdrive hub");
    let dispatcher = crate::integrations::IntegrationDispatcher::new().expect("init dispatcher");
    SyncCoordinator::new(db, gdrive, dispatcher)
}

#[tokio::test]
async fn test_effective_log_level_info_defaults_configured_and_override() {
    let tmp = tempfile::TempDir::new().expect("tempdir");
    let mut cfg = crate::models::AppConfig::default();
    cfg.logging.log_level = "   ".to_string();

    let coord = build_logging_test_coordinator(tmp.path(), &cfg).with_disk_logging_disabled();
    assert_eq!(
        coord.effective_log_level_info(),
        (String::new(), "info".to_string(), false)
    );

    coord.update_log_level_only("  debug  ".to_string());
    assert_eq!(
        coord.effective_log_level_info(),
        ("debug".to_string(), "debug".to_string(), false)
    );

    let overridden = coord.clone().with_log_level_override("  trace  ");
    assert_eq!(
        overridden.effective_log_level_info(),
        ("debug".to_string(), "trace".to_string(), true)
    );

    // Whitespace-only override clears the override and falls back to configured level.
    let cleared = overridden.with_log_level_override("   ");
    assert_eq!(
        cleared.effective_log_level_info(),
        ("debug".to_string(), "debug".to_string(), false)
    );

    coord.shutdown_log_writer().await;
}

#[tokio::test]
async fn test_update_log_level_only_reloads_skips_and_preserves_log_dir_state() {
    use crate::logging::LogFilterReloader;
    use parking_lot::Mutex;
    use std::sync::atomic::Ordering;
    use std::sync::Arc;

    let tmp = tempfile::TempDir::new().expect("tempdir");
    let mut cfg = crate::models::AppConfig::default();
    cfg.logging.log_level = "info".to_string();
    cfg.logging.log_save_enabled = false;
    cfg.logging.log_dir = tmp.path().join("custom_logs").to_string_lossy().to_string();

    let reloaded_filters: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let spy_sink = Arc::clone(&reloaded_filters);
    let reloader: LogFilterReloader = Arc::new(move |filter| {
        spy_sink.lock().push(filter.to_string());
        Ok(())
    });

    let coord = build_logging_test_coordinator(tmp.path(), &cfg).with_log_filter_reloader(reloader);

    // Seed sentinel validated_log_dir and log_dir_warning_emitted before calling update_log_level_only.
    let sentinel_err = Err("sentinel-confinement-error".to_string());
    coord.update_logging_config_with_validated(cfg.logging.clone(), sentinel_err.clone());
    coord.log_dir_warning_emitted.store(true, Ordering::Relaxed);
    reloaded_filters.lock().clear();

    // Changing level triggers the reloader and preserves validated_log_dir and warning state.
    coord.update_log_level_only("debug".to_string());
    assert_eq!(reloaded_filters.lock().as_slice(), &["debug".to_string()]);
    assert_eq!(coord.logging_state.read().validated_log_dir, sentinel_err);
    assert!(coord.log_dir_warning_emitted.load(Ordering::Relaxed));

    // Unchanged level is a no-op for the reloader.
    coord.update_log_level_only("debug".to_string());
    assert_eq!(reloaded_filters.lock().len(), 1);

    // Target-scoped EnvFilter directive triggers reloader with the parsed directive.
    coord.update_log_level_only("warn,strmflow=trace".to_string());
    assert_eq!(reloaded_filters.lock().len(), 2);
    assert!(reloaded_filters.lock()[1].contains("strmflow=trace"));
    assert_eq!(coord.logging_state.read().validated_log_dir, sentinel_err);
    assert!(coord.log_dir_warning_emitted.load(Ordering::Relaxed));

    // Active override updates configured level without invoking the reloader.
    let overridden = coord.clone().with_log_level_override("error");
    overridden.update_log_level_only("info".to_string());
    assert_eq!(reloaded_filters.lock().len(), 2);
    assert_eq!(
        overridden.effective_log_level_info(),
        ("info".to_string(), "error".to_string(), true)
    );
    assert_eq!(
        overridden.logging_state.read().validated_log_dir,
        sentinel_err
    );
    assert!(overridden.log_dir_warning_emitted.load(Ordering::Relaxed));

    // Reloader failure is logged without panicking.
    let failing_reloader: LogFilterReloader =
        Arc::new(|_| Err("simulated reload failure".to_string()));
    let failing_coord = coord.clone().with_log_filter_reloader(failing_reloader);
    failing_coord.update_log_level_only("warn".to_string());
    assert_eq!(
        failing_coord.effective_log_level_info(),
        ("warn".to_string(), "warn".to_string(), false)
    );

    coord.shutdown_log_writer().await;
}

#[test]
fn test_should_emit_log_for_level_specificity_boundaries_and_fallbacks() {
    // Most specific matching target wins regardless of order in directive list.
    assert!(SyncCoordinator::should_emit_log_for_level(
        "warn,strmflow=info,strmflow::engine::logging=trace",
        "TRACE"
    ));
    assert!(!SyncCoordinator::should_emit_log_for_level(
        "trace,strmflow::engine::logging=error,strmflow=debug",
        "WARN"
    ));
    assert!(SyncCoordinator::should_emit_log_for_level(
        "trace,strmflow::engine::logging=error,strmflow=debug",
        "ERROR"
    ));

    // Partial segment prefix without `::` boundary must NOT match.
    assert!(!SyncCoordinator::should_emit_log_for_level(
        "warn,strmflow::engine::log=trace",
        "DEBUG"
    ));

    // Invalid target rank is ignored and falls back to bare default; empty segments are skipped.
    assert!(SyncCoordinator::should_emit_log_for_level(
        " , warn , strmflow=not_a_level , ",
        "WARNING"
    ));
    assert!(!SyncCoordinator::should_emit_log_for_level(
        " , warn , strmflow=not_a_level , ",
        "INFO"
    ));

    // Unknown bare level defaults to INFO (rank 3); SUCCESS and unknown event levels map to rank 3.
    assert!(SyncCoordinator::should_emit_log_for_level(
        "bogus_level",
        "SUCCESS"
    ));
    assert!(SyncCoordinator::should_emit_log_for_level(
        "bogus_level",
        "CUSTOM"
    ));
    assert!(!SyncCoordinator::should_emit_log_for_level(
        "bogus_level",
        "DEBUG"
    ));
}

#[tokio::test]
async fn test_emit_log_ring_cap_level_filtering_and_dir_warning_reset() {
    use std::sync::atomic::Ordering;

    let tmp = tempfile::TempDir::new().expect("tempdir");
    let mut cfg = crate::models::AppConfig::default();
    cfg.logging.log_level = "warn".to_string();
    cfg.logging.log_save_enabled = true;
    cfg.logging.log_dir = tmp.path().join("blocked").to_string_lossy().to_string();

    let coord = build_logging_test_coordinator(tmp.path(), &cfg);
    coord.update_logging_config_with_validated(
        cfg.logging.clone(),
        Err("simulated confinement rejection".to_string()),
    );
    let mut rx = coord.log_tx.subscribe();

    // Filtered-out INFO log must not enter log_ring, broadcast, or set dir warning.
    coord.emit_log("info", "TestScope", "filtered-out");
    assert!(coord.get_buffered_logs().is_empty());
    assert!(rx.try_recv().is_err());
    assert!(!coord.log_dir_warning_emitted.load(Ordering::Relaxed));

    // Emitting > MAX_LOG_RING_CAPACITY allowed logs caps ring buffer (FIFO eviction) and sets warning flag.
    let total = super::emit::MAX_LOG_RING_CAPACITY + 5;
    for i in 0..total {
        coord.emit_log("WARN", "TestScope", format!("msg-{}", i));
    }
    let buffered = coord.get_buffered_logs();
    assert_eq!(buffered.len(), super::emit::MAX_LOG_RING_CAPACITY);
    assert_eq!(buffered.first().unwrap().message, "msg-5");
    assert_eq!(
        buffered.last().unwrap().message,
        format!("msg-{}", total - 1)
    );
    assert!(coord.log_dir_warning_emitted.load(Ordering::Relaxed));

    coord.clear_buffered_logs();
    assert!(coord.get_buffered_logs().is_empty());

    // refresh_validated_log_dir clears log_dir_warning_emitted.
    coord.refresh_validated_log_dir();
    assert!(!coord.log_dir_warning_emitted.load(Ordering::Relaxed));

    coord.shutdown_log_writer().await;
}

#[tokio::test]
async fn test_clear_and_cleanup_file_logs_reject_unconfined_dir() {
    let tmp = tempfile::TempDir::new().expect("tempdir");
    let allowed = tmp.path().join("allowed");
    let outside = tmp.path().join("outside");
    std::fs::create_dir_all(&allowed).unwrap();
    std::fs::create_dir_all(&outside).unwrap();
    let outside_log = outside.join("strmflow-2020-01-01.log");
    std::fs::write(&outside_log, "do not delete").unwrap();

    let mut cfg = crate::models::AppConfig::default();
    cfg.logging.log_save_enabled = false;
    let coord =
        build_logging_test_coordinator(tmp.path(), &cfg).with_allowed_local_roots(vec![allowed]);

    assert_eq!(coord.clear_file_logs(outside.clone()).await, 0);
    assert_eq!(coord.cleanup_expired_logs(outside, 1).await, 0);
    assert!(
        outside_log.exists(),
        "unconfined log directory must not have files deleted"
    );

    coord.shutdown_log_writer().await;
}

#[tokio::test]
async fn test_emit_log_buffers_without_broadcast_subscribers() {
    let tmp = tempfile::TempDir::new().expect("tempdir");
    let mut cfg = crate::models::AppConfig::default();
    cfg.logging.log_save_enabled = false;
    cfg.logging.log_level = "info".to_string();
    let coord = build_logging_test_coordinator(tmp.path(), &cfg);

    assert_eq!(coord.log_tx.receiver_count(), 0);
    coord.emit_log("INFO", "ZeroSub", "buffered-without-sub");
    coord.emit_log("DEBUG", "ZeroSub", "filtered-debug");

    let buffered = coord.get_buffered_logs();
    assert_eq!(buffered.len(), 1);
    assert_eq!(buffered[0].scope, "ZeroSub");
    assert_eq!(buffered[0].message, "buffered-without-sub");

    coord.shutdown_log_writer().await;
}

#[tokio::test]
async fn test_emit_log_redacts_secrets_bounds_length_and_sanitizes_disk_newlines() {
    let tmp = tempfile::TempDir::new().expect("tempdir");
    let log_dir = tmp.path().join("safe_logs");
    std::fs::create_dir_all(&log_dir).unwrap();

    let mut cfg = crate::models::AppConfig::default();
    cfg.logging.log_save_enabled = true;
    cfg.logging.log_level = "info".to_string();
    cfg.logging.log_dir = log_dir.to_string_lossy().to_string();

    let coord = build_logging_test_coordinator(tmp.path(), &cfg);
    coord.update_logging_config_with_validated(cfg.logging.clone(), Ok(log_dir.clone()));

    coord.emit_log(
        "ERROR",
        "AuthScope",
        "proxy https://alice:s3cr3t@proxy.local:8080 failed Authorization: Bearer eyJsecretToken12345&access_token=tok_abc&refresh_token=ref_xyz\nFORGED LINE",
    );

    let oversized = format!("prefix-{}", "中".repeat(4000));
    coord.emit_log("WARN", "BoundScope", oversized);

    let buffered = coord.get_buffered_logs();
    assert_eq!(buffered.len(), 2);

    let first = &buffered[0].message;
    assert!(!first.contains("alice"));
    assert!(!first.contains("s3cr3t"));
    assert!(!first.contains("eyJsecretToken12345"));
    assert!(!first.contains("tok_abc"));
    assert!(!first.contains("ref_xyz"));
    assert!(first.contains("https://***@proxy.local:8080"));
    assert!(first.contains("Bearer [REDACTED]"));
    assert!(first.contains("access_token=[REDACTED]"));
    assert!(first.contains("refresh_token=[REDACTED]"));

    let second = &buffered[1].message;
    assert!(second.len() <= super::redact::MAX_LOG_MESSAGE_BYTES);
    assert!(second.ends_with("... [truncated]"));

    coord.shutdown_log_writer().await;

    let mut disk_lines = Vec::new();
    for entry in std::fs::read_dir(&log_dir).unwrap().flatten() {
        if entry.path().extension().and_then(|e| e.to_str()) == Some("log") {
            let content = std::fs::read_to_string(entry.path()).unwrap();
            disk_lines.extend(content.lines().map(String::from));
        }
    }
    assert_eq!(
        disk_lines.len(),
        2,
        "newline in log message must not inject an extra disk log line"
    );
    assert!(!disk_lines[0].contains("s3cr3t"));
    assert!(!disk_lines[0].contains("eyJsecretToken12345"));
    assert!(disk_lines[0].contains("FORGED LINE"));
}

#[tokio::test]
async fn test_emit_bridged_tracing_log_respects_level_and_redacts() {
    let tmp = tempfile::TempDir::new().expect("tempdir");
    let mut cfg = crate::models::AppConfig::default();
    cfg.logging.log_save_enabled = false;
    cfg.logging.log_level = "info".to_string();
    let coord = build_logging_test_coordinator(tmp.path(), &cfg);

    coord.emit_bridged_tracing_log("DEBUG", "TMDB", "filtered debug payload");
    assert!(coord.get_buffered_logs().is_empty());

    coord.emit_bridged_tracing_log(
        "INFO",
        "MediaCatalog",
        "migrate ok Authorization: Bearer secretTok999",
    );
    let buffered = coord.get_buffered_logs();
    assert_eq!(buffered.len(), 1);
    assert_eq!(buffered[0].level, "INFO");
    assert_eq!(buffered[0].scope, "MediaCatalog");
    assert!(!buffered[0].message.contains("secretTok999"));
    assert!(buffered[0].message.contains("Bearer [REDACTED]"));

    coord.update_log_level_only("debug".to_string());
    coord.emit_bridged_tracing_log("DEBUG", "TMDB", "tmdb season detail fetched");
    let buffered = coord.get_buffered_logs();
    assert_eq!(buffered.len(), 2);
    assert_eq!(buffered[1].level, "DEBUG");
    assert_eq!(buffered[1].scope, "TMDB");

    coord.shutdown_log_writer().await;
}
