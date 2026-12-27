use super::redact::{bound_log_message, redact_sensitive_text, sanitize_disk_log_fragment};
use crate::engine::SyncCoordinator;
use crate::logging::LogWriteEntry;
use crate::models::RealtimeLogEvent;
use chrono::Utc;
use std::borrow::Cow;
use std::sync::atomic::Ordering;

pub const MAX_LOG_RING_CAPACITY: usize = 2_000;

impl SyncCoordinator {
    pub fn dropped_log_events(&self) -> u64 {
        self.log_writer.dropped_count()
    }

    pub fn disk_log_write_errors(&self) -> u64 {
        self.log_writer.write_error_count()
    }

    fn emit_log_internal(
        &self,
        level: &str,
        scope: &str,
        message: impl Into<String>,
        forward_to_tracing: bool,
    ) {
        let raw_msg = message.into();
        let msg = bound_log_message(redact_sensitive_text(&raw_msg));
        let level_upper: Cow<'_, str> = match level {
            "ERROR" | "WARN" | "WARNING" | "INFO" | "SUCCESS" | "DEBUG" | "TRACE" => {
                Cow::Borrowed(level)
            }
            _ => Cow::Owned(level.to_ascii_uppercase()),
        };
        let (allow_stream, disk_log_plan) = {
            let guard = self.logging_state.read();
            let effective_log_level = self
                .log_level_override
                .as_deref()
                .unwrap_or(guard.config.log_level.as_str())
                .trim();
            let allow = Self::should_emit_log_for_level(effective_log_level, &level_upper);
            let plan = if allow
                && guard.config.log_save_enabled
                && !(self.block_default_log_dir && guard.config.log_dir.trim() == "./logs")
            {
                Some((
                    guard.validated_log_dir.clone(),
                    guard.config.log_dir.clone(),
                    guard.config.log_max_size_mb,
                ))
            } else {
                None
            };
            (allow, plan)
        };
        let id = self.log_seq.fetch_add(1, Ordering::Relaxed);
        if forward_to_tracing {
            match level_upper.as_ref() {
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
        }
        if !allow_stream {
            return;
        }
        let timestamp = Utc::now();
        let disk_entry = match disk_log_plan {
            Some((Ok(validated_dir), _log_dir, max_size_mb)) => {
                let safe_level = sanitize_disk_log_fragment(level);
                let safe_scope = sanitize_disk_log_fragment(scope);
                let safe_msg = sanitize_disk_log_fragment(&msg);
                Some(LogWriteEntry {
                    log_dir: validated_dir,
                    date: timestamp.format("%Y-%m-%d").to_string(),
                    line: format!(
                        "{} [{}][{}] {}",
                        timestamp.to_rfc3339(),
                        safe_level,
                        safe_scope,
                        safe_msg
                    ),
                    max_size_bytes: max_size_mb.saturating_mul(1024 * 1024),
                })
            }
            Some((Err(err), log_dir, _max_size_mb)) => {
                if !self.log_dir_warning_emitted.swap(true, Ordering::Relaxed) {
                    tracing::warn!(
                        target: "strmflow::engine::logging",
                        log_dir = %log_dir,
                        error = %err,
                        "Skipping disk log write because logging.log_dir failed confinement validation"
                    );
                }
                None
            }
            None => None,
        };
        let ev = RealtimeLogEvent {
            id,
            timestamp,
            level: level.to_string(),
            scope: scope.to_string(),
            message: msg,
        };
        let send_ev = (self.log_tx.receiver_count() > 0).then(|| ev.clone());
        {
            let mut ring = self.log_ring.lock();
            if ring.len() >= MAX_LOG_RING_CAPACITY {
                ring.pop_front();
            }
            ring.push_back(ev);
        }
        if let Some(ev) = send_ev {
            let _ = self.log_tx.send(ev);
        }

        if let Some(entry) = disk_entry {
            self.log_writer.try_write(entry);
        }
    }

    pub fn emit_log(&self, level: &str, scope: &str, message: impl Into<String>) {
        self.emit_log_internal(level, scope, message, true);
    }

    /// Receives bridged `tracing` events from `RealtimeTracingBridgeLayer` and pushes them
    /// into the in-memory ring, SSE stream, and disk log without echoing back to `tracing`.
    pub fn emit_bridged_tracing_log(&self, level: &str, scope: &str, message: impl Into<String>) {
        self.emit_log_internal(level, scope, message, false);
    }

    pub fn get_buffered_logs(&self) -> Vec<RealtimeLogEvent> {
        self.log_ring.lock().iter().cloned().collect()
    }

    pub fn clear_buffered_logs(&self) {
        self.log_ring.lock().clear();
    }
}
