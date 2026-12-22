use crate::engine::SyncCoordinator;
use crate::logging::LogFilterReloader;
use crate::models::LoggingConfig;
use std::path::PathBuf;
use std::sync::atomic::Ordering;

#[derive(Debug, Clone)]
pub(in crate::engine) struct LoggingRuntimeState {
    pub(in crate::engine) config: LoggingConfig,
    pub(in crate::engine) validated_log_dir: Result<PathBuf, String>,
}

impl SyncCoordinator {
    pub(super) fn validate_log_dir_for_self(&self, raw_log_dir: &str) -> anyhow::Result<PathBuf> {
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
}
