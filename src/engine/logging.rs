use super::SyncCoordinator;
use crate::logging::{LogFilterReloader, LogWriteEntry};
use crate::models::*;
use chrono::Utc;
use std::path::PathBuf;
use std::sync::atomic::Ordering;

#[derive(Debug, Clone)]
pub(super) struct LoggingRuntimeState {
    pub(super) config: LoggingConfig,
    pub(super) validated_log_dir: Result<PathBuf, String>,
}

impl SyncCoordinator {
    fn validate_log_dir_for_self(&self, raw_log_dir: &str) -> anyhow::Result<PathBuf> {
        let policy = crate::path_confinement::LocalConfinementPolicy::from_coordinator(self);
        let default_log_dir = crate::path_confinement::default_log_dir_canonical();
        crate::path_confinement::validate_log_dir_with_policy(
            &policy,
            raw_log_dir,
            default_log_dir.as_deref(),
        )
    }

    pub fn refresh_validated_log_dir(&self) {
        let raw_log_dir = self.logging_state.read().config.log_dir.clone();
        let validated = self
            .validate_log_dir_for_self(&raw_log_dir)
            .map_err(|e| e.to_string());
        {
            let mut guard = self.logging_state.write();
            if guard.config.log_dir == raw_log_dir {
                guard.validated_log_dir = validated;
            }
        }
        self.log_dir_warning_emitted.store(false, Ordering::Relaxed);
    }

    pub fn with_log_filter_reloader(self, reloader: LogFilterReloader) -> Self {
        *self.log_filter_reloader.lock() = Some(reloader);
        self
    }

    pub fn with_log_level_override(mut self, level: impl Into<String>) -> Self {
        let trimmed = level.into().trim().to_string();
        self.log_level_override = if trimmed.is_empty() {
            None
        } else {
            Some(trimmed)
        };
        self
    }

    pub fn logging_config(&self) -> LoggingConfig {
        self.logging_state.read().config.clone()
    }

    pub fn with_disk_logging_disabled(mut self) -> Self {
        self.block_default_log_dir = true;
        let mut logging = self.logging_config();
        logging.log_save_enabled = false;
        self.update_logging_config(logging);
        self
    }

    pub fn effective_log_level_info(&self) -> (String, String, bool) {
        let configured = self
            .logging_state
            .read()
            .config
            .log_level
            .trim()
            .to_string();
        if let Some(ref overridden) = self.log_level_override {
            (configured, overridden.clone(), true)
        } else {
            let eff = if configured.is_empty() {
                "info".to_string()
            } else {
                configured.clone()
            };
            (configured, eff, false)
        }
    }

    pub fn should_emit_log_for_level(effective_level: &str, event_level_upper: &str) -> bool {
        let lvl = effective_level.trim().to_ascii_lowercase();
        let rank_from_token = |token: &str| -> Option<u8> {
            match token.trim().to_ascii_lowercase().as_str() {
                "off" => Some(0),
                "error" => Some(1),
                "quiet" | "warn" | "warning" => Some(2),
                "info" => Some(3),
                "debug" => Some(4),
                "trace" => Some(5),
                _ => None,
            }
        };
        let threshold: u8 = if let Some(r) = rank_from_token(&lvl) {
            r
        } else if lvl.contains('=') {
            const LOG_TARGET: &str = "strmflow::engine::logging";
            let mut best_target_match: Option<(usize, u8)> = None;
            let mut bare_default: Option<u8> = None;
            for seg in lvl.split(',') {
                let s = seg.trim();
                if s.is_empty() {
                    continue;
                }
                if let Some((target_raw, val)) = s.split_once('=') {
                    let target = target_raw.trim();
                    let Some(rank) = rank_from_token(val) else {
                        continue;
                    };
                    let matches_target = LOG_TARGET == target
                        || LOG_TARGET
                            .strip_prefix(target)
                            .is_some_and(|rest| rest.starts_with("::"));
                    if matches_target
                        && best_target_match
                            .map(|(best_len, _)| target.len() >= best_len)
                            .unwrap_or(true)
                    {
                        best_target_match = Some((target.len(), rank));
                    }
                } else if let Some(rank) = rank_from_token(s) {
                    bare_default = Some(rank);
                }
            }
            best_target_match
                .map(|(_, r)| r)
                .or(bare_default)
                .unwrap_or(3)
        } else {
            3
        };
        let event_rank: u8 = match event_level_upper {
            "ERROR" => 1,
            "WARN" | "WARNING" => 2,
            "INFO" | "SUCCESS" => 3,
            "DEBUG" => 4,
            "TRACE" => 5,
            _ => 3,
        };
        threshold >= event_rank
    }

    pub fn update_logging_config(&self, logging: LoggingConfig) {
        let validated = self
            .validate_log_dir_for_self(&logging.log_dir)
            .map_err(|e| e.to_string());
        self.update_logging_config_with_validated(logging, validated);
    }

    pub fn update_log_level_only(&self, new_level: String) {
        let prev_level = {
            let mut guard = self.logging_state.write();
            let prev = guard.config.log_level.clone();
            guard.config.log_level = new_level.clone();
            prev
        };
        if self.log_level_override.is_none() && new_level != prev_level {
            self.reload_log_level(&new_level);
        }
    }

    pub fn update_logging_config_with_validated(
        &self,
        logging: LoggingConfig,
        validated_log_dir: Result<PathBuf, String>,
    ) {
        let new_level = logging.log_level.clone();
        let prev_level = {
            let mut guard = self.logging_state.write();
            let prev = guard.config.log_level.clone();
            guard.config = logging;
            guard.validated_log_dir = validated_log_dir;
            prev
        };
        self.log_dir_warning_emitted.store(false, Ordering::Relaxed);
        if self.log_level_override.is_none() && new_level != prev_level {
            self.reload_log_level(&new_level);
        }
    }

    pub fn reload_log_level(&self, level: &str) {
        if self.log_level_override.is_some() {
            return;
        }
        if let Some(reloader) = self.log_filter_reloader.lock().as_ref().cloned() {
            let filter = crate::logging::env_filter_from_log_level(level);
            if let Err(err) = reloader(filter) {
                tracing::warn!(
                    log_level = %level,
                    error = %err,
                    "Failed to reload tracing EnvFilter"
                );
            }
        }
    }

    pub fn dropped_log_events(&self) -> u64 {
        self.log_writer.dropped_count()
    }

    pub fn disk_log_write_errors(&self) -> u64 {
        self.log_writer.write_error_count()
    }

    pub fn emit_log(&self, level: &str, scope: &str, message: impl Into<String>) {
        let msg = message.into();
        let (logging_cfg, validated_log_dir) = {
            let guard = self.logging_state.read();
            (guard.config.clone(), guard.validated_log_dir.clone())
        };
        let effective_log_level = self
            .log_level_override
            .as_deref()
            .unwrap_or(logging_cfg.log_level.as_str())
            .trim();
        let level_upper = level.to_ascii_uppercase();
        let id = self.log_seq.fetch_add(1, Ordering::Relaxed);
        let allow_stream = Self::should_emit_log_for_level(effective_log_level, &level_upper);
        match level_upper.as_str() {
            "ERROR" => {
                tracing::error!(event_level = %level, scope = %scope, event_id = id, "{}", msg);
            }
            "WARN" | "WARNING" => {
                tracing::warn!(event_level = %level, scope = %scope, event_id = id, "{}", msg);
            }
            "DEBUG" => {
                tracing::debug!(event_level = %level, scope = %scope, event_id = id, "{}", msg);
            }
            "TRACE" => {
                tracing::trace!(event_level = %level, scope = %scope, event_id = id, "{}", msg);
            }
            _ => {
                tracing::info!(event_level = %level, scope = %scope, event_id = id, "{}", msg);
            }
        }
        if !allow_stream {
            return;
        }
        let ev = RealtimeLogEvent {
            id,
            timestamp: Utc::now(),
            level: level.to_string(),
            scope: scope.to_string(),
            message: msg.clone(),
        };
        {
            let mut ring = self.log_ring.lock();
            if ring.len() >= 500 {
                ring.pop_front();
            }
            ring.push_back(ev.clone());
        }
        let _ = self.log_tx.send(ev.clone());

        if logging_cfg.log_save_enabled
            && !(self.block_default_log_dir && logging_cfg.log_dir.trim() == "./logs")
        {
            match validated_log_dir {
                Ok(validated_dir) => {
                    let entry = LogWriteEntry {
                        log_dir: validated_dir,
                        date: ev.timestamp.format("%Y-%m-%d").to_string(),
                        line: format!(
                            "{} [{}][{}] {}",
                            ev.timestamp.to_rfc3339(),
                            level,
                            scope,
                            msg
                        ),
                        max_size_bytes: logging_cfg.log_max_size_mb.saturating_mul(1024 * 1024),
                    };
                    self.log_writer.try_write(entry);
                }
                Err(err) => {
                    if !self.log_dir_warning_emitted.swap(true, Ordering::Relaxed) {
                        tracing::warn!(
                            log_dir = %logging_cfg.log_dir,
                            error = %err,
                            "Skipping disk log write because logging.log_dir failed confinement validation"
                        );
                    }
                }
            }
        }
    }

    #[allow(dead_code)]
    pub async fn flush_and_close_log_writer(&self) {
        self.log_writer.flush_and_close().await;
    }

    pub async fn clear_file_logs(&self, log_dir: PathBuf) -> usize {
        let raw = log_dir.to_string_lossy().into_owned();
        let coord = self.clone();
        let raw_bg = raw.clone();
        let validated =
            match tokio::task::spawn_blocking(move || coord.validate_log_dir_for_self(&raw_bg))
                .await
            {
                Ok(res) => res,
                Err(err) => {
                    tracing::warn!(
                        log_dir = %raw,
                        error = %err,
                        "Skipping clear_file_logs because log_dir validation task failed"
                    );
                    return 0;
                }
            };
        match validated {
            Ok(validated_dir) => self.log_writer.clear_files(validated_dir).await,
            Err(err) => {
                tracing::warn!(
                    log_dir = %raw,
                    error = %err,
                    "Skipping clear_file_logs because logging.log_dir failed confinement validation"
                );
                0
            }
        }
    }

    pub async fn cleanup_expired_logs(&self, log_dir: PathBuf, retention_days: u64) -> usize {
        let raw = log_dir.to_string_lossy().into_owned();
        let coord = self.clone();
        let raw_bg = raw.clone();
        let validated =
            match tokio::task::spawn_blocking(move || coord.validate_log_dir_for_self(&raw_bg))
                .await
            {
                Ok(res) => res,
                Err(err) => {
                    tracing::warn!(
                        log_dir = %raw,
                        error = %err,
                        "Skipping cleanup_expired_logs because log_dir validation task failed"
                    );
                    return 0;
                }
            };
        match validated {
            Ok(validated_dir) => {
                self.log_writer
                    .cleanup_expired(validated_dir, retention_days)
                    .await
            }
            Err(err) => {
                tracing::warn!(
                    log_dir = %raw,
                    error = %err,
                    "Skipping cleanup_expired_logs because logging.log_dir failed confinement validation"
                );
                0
            }
        }
    }

    pub async fn shutdown_log_writer(&self) {
        self.log_writer.shutdown().await;
    }

    pub async fn shutdown_log_writer_with_timeout(&self, timeout: std::time::Duration) -> bool {
        self.log_writer.shutdown_with_timeout(timeout).await
    }

    pub fn get_buffered_logs(&self) -> Vec<RealtimeLogEvent> {
        self.log_ring.lock().iter().cloned().collect()
    }

    pub fn clear_buffered_logs(&self) {
        self.log_ring.lock().clear();
    }
}

#[cfg(test)]
mod level_filter_tests {
    use super::SyncCoordinator;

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
        let dispatcher =
            crate::integrations::IntegrationDispatcher::new().expect("init dispatcher");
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

        let coord =
            build_logging_test_coordinator(tmp.path(), &cfg).with_log_filter_reloader(reloader);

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
}
