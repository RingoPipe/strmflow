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
    pub fn refresh_validated_log_dir(&self) {
        let raw_log_dir = self.logging_state.read().config.log_dir.clone();
        let validated =
            crate::filemanager::validate_log_dir(self, &raw_log_dir).map_err(|e| e.to_string());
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
        let validated =
            crate::filemanager::validate_log_dir(self, &logging.log_dir).map_err(|e| e.to_string());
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
        let validated = match tokio::task::spawn_blocking(move || {
            crate::filemanager::validate_log_dir(&coord, &raw_bg)
        })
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
        let validated = match tokio::task::spawn_blocking(move || {
            crate::filemanager::validate_log_dir(&coord, &raw_bg)
        })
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
}
