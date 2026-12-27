use parking_lot::RwLock;
use std::cell::Cell;
use std::fmt::Write as _;
use std::sync::{Arc, LazyLock};
use tracing::field::{Field, Visit};
use tracing::{Event, Level, Subscriber};
use tracing_subscriber::layer::Context;
use tracing_subscriber::registry::LookupSpan;
use tracing_subscriber::Layer;

pub type RealtimeBridgeSink = Arc<dyn Fn(&str, &str, String) + Send + Sync>;

static REALTIME_BRIDGE_SINK: LazyLock<RwLock<Option<RealtimeBridgeSink>>> =
    LazyLock::new(|| RwLock::new(None));

thread_local! {
    static IN_REALTIME_BRIDGE: Cell<bool> = const { Cell::new(false) };
}

pub fn register_realtime_log_bridge(sink: RealtimeBridgeSink) {
    *REALTIME_BRIDGE_SINK.write() = Some(sink);
}

pub fn clear_realtime_log_bridge() {
    *REALTIME_BRIDGE_SINK.write() = None;
}

/// Returns true for noisy third-party networking/runtime crates whose DEBUG/TRACE logs
/// would otherwise flood container stdout when runtime Debug mode is toggled on.
pub fn is_noisy_third_party_debug_target(target: &str, level: &Level) -> bool {
    if *level < Level::DEBUG {
        return false;
    }
    if target == "strmflow" || target.starts_with("strmflow::") {
        return false;
    }
    const NOISY_PREFIXES: &[&str] = &[
        "hyper",
        "hyper_util",
        "h2",
        "rustls",
        "tokio_rustls",
        "mio",
        "want",
        "tower_http",
        "reqwest",
        "tokio_util",
        "tungstenite",
    ];
    NOISY_PREFIXES.iter().any(|prefix| {
        target == *prefix
            || target
                .strip_prefix(prefix)
                .is_some_and(|rest| rest.starts_with("::"))
    })
}

pub fn map_target_to_scope(target: &str) -> &'static str {
    if target.starts_with("strmflow::integrations::media_meta::bangumi") {
        "Bangumi"
    } else if target.starts_with("strmflow::integrations::media_meta::tmdb") {
        "TMDB"
    } else if target.starts_with("strmflow::integrations::emby") {
        "Emby"
    } else if target.starts_with("strmflow::integrations::telegram") {
        "Telegram"
    } else if target.starts_with("strmflow::integrations::wechat") {
        "WeChat"
    } else if target.starts_with("strmflow::integrations::rclone") {
        "Rclone"
    } else if target.starts_with("strmflow::integrations::alist") {
        "Alist"
    } else if target.starts_with("strmflow::integrations::moviepilot") {
        "MoviePilot"
    } else if target.starts_with("strmflow::integrations::webhook") {
        "Webhook"
    } else if target.starts_with("strmflow::integrations") {
        "Integrations"
    } else if target.starts_with("strmflow::media_catalog::migrate") {
        "MediaMigrate"
    } else if target.starts_with("strmflow::media_catalog::rules") {
        "MediaRules"
    } else if target.starts_with("strmflow::media_catalog") {
        "MediaCatalog"
    } else if target.starts_with("strmflow::filemanager") {
        "FileManager"
    } else if target.starts_with("strmflow::gdrive") {
        "GDrive"
    } else if target.starts_with("strmflow::cloud_source") {
        "CloudSource"
    } else if target.starts_with("strmflow::engine::health_monitor") {
        "HealthMonitor"
    } else if target.starts_with("strmflow::engine") {
        "Sync"
    } else if target.starts_with("strmflow::workflow") {
        "Workflow"
    } else if target.starts_with("strmflow::sa_provision") {
        "AutoSA"
    } else if target.starts_with("strmflow::updater") {
        "Updater"
    } else if target.starts_with("strmflow::db") {
        "Database"
    } else if target.starts_with("strmflow::metadata_transfer") {
        "MetaTransfer"
    } else if target.starts_with("strmflow::logging::http_trace") {
        "HTTP"
    } else if target.starts_with("strmflow::logging") {
        "Logging"
    } else if target.starts_with("strmflow::api::auth") {
        "Auth"
    } else if target.starts_with("strmflow::api") {
        "API"
    } else if target.starts_with("strmflow::metrics") {
        "Metrics"
    } else {
        "System"
    }
}

#[derive(Default)]
struct BridgeFieldVisitor {
    message: String,
    fields: Vec<(String, String)>,
}

impl BridgeFieldVisitor {
    fn push_field(&mut self, name: &str, value: String) {
        if name == "message" {
            self.message = value;
        } else {
            self.fields.push((name.to_string(), value));
        }
    }

    fn field_value(&self, name: &str) -> Option<&str> {
        self.fields
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.as_str())
    }

    fn into_formatted_line(self, target: &str) -> String {
        if target == "strmflow::logging::http_trace::span" {
            if let (Some(method), Some(path), Some(status), Some(latency_ms)) = (
                self.field_value("method"),
                self.field_value("path"),
                self.field_value("status"),
                self.field_value("latency_ms"),
            ) {
                return format!("{} {} -> {} ({}ms)", method, path, status, latency_ms);
            }
        }
        if self.fields.is_empty() {
            return self.message;
        }
        let mut out = String::with_capacity(self.message.len() + self.fields.len() * 20);
        if !self.message.is_empty() {
            out.push_str(&self.message);
            out.push_str(" (");
        }
        for (idx, (k, v)) in self.fields.iter().enumerate() {
            if idx > 0 {
                out.push_str(", ");
            }
            let _ = write!(out, "{}={}", k, v);
        }
        if !self.message.is_empty() {
            out.push(')');
        }
        out
    }
}

impl Visit for BridgeFieldVisitor {
    fn record_str(&mut self, field: &Field, value: &str) {
        self.push_field(field.name(), value.to_string());
    }

    fn record_i64(&mut self, field: &Field, value: i64) {
        self.push_field(field.name(), value.to_string());
    }

    fn record_u64(&mut self, field: &Field, value: u64) {
        self.push_field(field.name(), value.to_string());
    }

    fn record_bool(&mut self, field: &Field, value: bool) {
        self.push_field(field.name(), value.to_string());
    }

    fn record_f64(&mut self, field: &Field, value: f64) {
        self.push_field(field.name(), format!("{:.2}", value));
    }

    fn record_error(&mut self, field: &Field, value: &(dyn std::error::Error + 'static)) {
        self.push_field(field.name(), value.to_string());
    }

    fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
        let rendered = format!("{:?}", value);
        let unquoted = rendered
            .strip_prefix('"')
            .and_then(|s| s.strip_suffix('"'))
            .unwrap_or(&rendered);
        self.push_field(field.name(), unquoted.to_string());
    }
}

fn level_to_str(level: &Level) -> &'static str {
    match *level {
        Level::ERROR => "ERROR",
        Level::WARN => "WARN",
        Level::INFO => "INFO",
        Level::DEBUG => "DEBUG",
        Level::TRACE => "TRACE",
    }
}

/// Bridges `tracing` events emitted by `strmflow::*` modules into the Web UI real-time
/// log buffer, SSE stream, and daily disk log files while excluding `emit_log` echoes
/// and third-party crate chatter.
#[derive(Clone, Default)]
pub struct RealtimeTracingBridgeLayer;

impl<S> Layer<S> for RealtimeTracingBridgeLayer
where
    S: Subscriber + for<'lookup> LookupSpan<'lookup>,
{
    fn on_event(&self, event: &Event<'_>, _ctx: Context<'_, S>) {
        let meta = event.metadata();
        let target = meta.target();
        if target == "strmflow::engine::logging" {
            return;
        }
        if target != "strmflow" && !target.starts_with("strmflow::") {
            return;
        }
        if *meta.level() == Level::TRACE {
            return;
        }

        let sink = { REALTIME_BRIDGE_SINK.read().clone() };
        let Some(sink) = sink else {
            return;
        };

        IN_REALTIME_BRIDGE.with(|flag| {
            if flag.replace(true) {
                return;
            }
            struct Guard<'a>(&'a Cell<bool>);
            impl Drop for Guard<'_> {
                fn drop(&mut self) {
                    self.0.set(false);
                }
            }
            let _guard = Guard(flag);

            let mut visitor = BridgeFieldVisitor::default();
            event.record(&mut visitor);
            let formatted = visitor.into_formatted_line(target);
            if formatted.trim().is_empty() {
                return;
            }
            let scope = map_target_to_scope(target);
            let level = level_to_str(meta.level());
            sink(level, scope, formatted);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use parking_lot::Mutex;
    use tracing_subscriber::layer::SubscriberExt;

    #[test]
    fn test_map_target_to_scope_and_third_party_noise_filter() {
        assert_eq!(
            map_target_to_scope("strmflow::integrations::media_meta::bangumi::subject"),
            "Bangumi"
        );
        assert_eq!(
            map_target_to_scope("strmflow::integrations::media_meta::tmdb::tv"),
            "TMDB"
        );
        assert_eq!(
            map_target_to_scope("strmflow::media_catalog::migrate::transfer"),
            "MediaMigrate"
        );
        assert_eq!(
            map_target_to_scope("strmflow::media_catalog::grouping::enrich"),
            "MediaCatalog"
        );
        assert_eq!(
            map_target_to_scope("strmflow::filemanager::transfer::cloud"),
            "FileManager"
        );
        assert_eq!(
            map_target_to_scope("strmflow::logging::http_trace::span"),
            "HTTP"
        );
        assert_eq!(map_target_to_scope("strmflow::updater::binary"), "Updater");
        assert_eq!(map_target_to_scope("strmflow::gdrive::transport"), "GDrive");

        assert!(is_noisy_third_party_debug_target(
            "hyper::proto::h1",
            &Level::DEBUG
        ));
        assert!(is_noisy_third_party_debug_target(
            "rustls::client",
            &Level::TRACE
        ));
        assert!(!is_noisy_third_party_debug_target(
            "hyper::proto::h1",
            &Level::WARN
        ));
        assert!(!is_noisy_third_party_debug_target(
            "strmflow::media_catalog",
            &Level::DEBUG
        ));
    }

    #[test]
    fn test_bridge_layer_forwards_strmflow_events_and_skips_emit_log_echoes() {
        let captured = Arc::new(Mutex::new(Vec::<(String, String, String)>::new()));
        let cap_clone = Arc::clone(&captured);
        register_realtime_log_bridge(Arc::new(move |lvl, scope, msg| {
            cap_clone
                .lock()
                .push((lvl.to_string(), scope.to_string(), msg));
        }));

        let sub = tracing_subscriber::registry()
            .with(tracing_subscriber::EnvFilter::new("debug"))
            .with(RealtimeTracingBridgeLayer);
        let _guard = tracing::subscriber::set_default(sub);

        tracing::info!(
            target: "strmflow::integrations::media_meta::bangumi",
            subject_id = 420628,
            "fetched Bangumi subject"
        );
        tracing::debug!(
            target: "strmflow::logging::http_trace::span",
            method = "POST",
            path = "/api/media-catalog/migrate",
            status = 200u16,
            latency_ms = 85u64,
            "http request completed"
        );
        // Must be skipped to avoid double emission with emit_log.
        tracing::info!(
            target: "strmflow::engine::logging",
            scope = "Sync",
            "already emitted directly"
        );
        // Must be skipped because it is a third-party crate target.
        tracing::debug!(target: "hyper::proto::h2", "frame debug noise");

        clear_realtime_log_bridge();

        let items = captured.lock().clone();
        assert_eq!(items.len(), 2, "captured: {:?}", items);
        assert_eq!(items[0].0, "INFO");
        assert_eq!(items[0].1, "Bangumi");
        assert!(items[0].2.contains("fetched Bangumi subject"));
        assert!(items[0].2.contains("subject_id=420628"));
        assert_eq!(items[1].0, "DEBUG");
        assert_eq!(items[1].1, "HTTP");
        assert_eq!(items[1].2, "POST /api/media-catalog/migrate -> 200 (85ms)");
    }
}
