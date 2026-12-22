use crate::engine::SyncCoordinator;
use crate::logging::LogWriteEntry;
use crate::models::RealtimeLogEvent;
use chrono::Utc;
use std::sync::atomic::Ordering;

impl SyncCoordinator {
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
                tracing::error!(
                    target: "strmflow::engine::logging",
                    event_level = %level,
                    scope = %scope,
                    event_id = id,
                    "{}",
                    msg
                );
            }
            "WARN" | "WARNING" => {
                tracing::warn!(
                    target: "strmflow::engine::logging",
                    event_level = %level,
                    scope = %scope,
                    event_id = id,
                    "{}",
                    msg
                );
            }
            "DEBUG" => {
                tracing::debug!(
                    target: "strmflow::engine::logging",
                    event_level = %level,
                    scope = %scope,
                    event_id = id,
                    "{}",
                    msg
                );
            }
            "TRACE" => {
                tracing::trace!(
                    target: "strmflow::engine::logging",
                    event_level = %level,
                    scope = %scope,
                    event_id = id,
                    "{}",
                    msg
                );
            }
            _ => {
                tracing::info!(
                    target: "strmflow::engine::logging",
                    event_level = %level,
                    scope = %scope,
                    event_id = id,
                    "{}",
                    msg
                );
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
                            target: "strmflow::engine::logging",
                            log_dir = %logging_cfg.log_dir,
                            error = %err,
                            "Skipping disk log write because logging.log_dir failed confinement validation"
                        );
                    }
                }
            }
        }
    }

    pub fn get_buffered_logs(&self) -> Vec<RealtimeLogEvent> {
        self.log_ring.lock().iter().cloned().collect()
    }

    pub fn clear_buffered_logs(&self) {
        self.log_ring.lock().clear();
    }
}
