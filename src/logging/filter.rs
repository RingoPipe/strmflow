use super::bridge::{is_noisy_third_party_debug_target, RealtimeTracingBridgeLayer};
use super::redact::{strip_control_chars, truncate_utf8_with_suffix};
use clap::ValueEnum;
use std::sync::Arc;
use tracing_subscriber::filter::FilterFn;
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;
use tracing_subscriber::EnvFilter;

const MAX_LOG_LEVEL_LEN: usize = 1024;
const MAX_LOG_LEVEL_DIRECTIVES: usize = 64;
const MAX_LOG_LEVEL_ERROR_PREVIEW_BYTES: usize = 128;

fn format_invalid_level_preview(raw: &str) -> String {
    let cleaned = strip_control_chars(raw);
    truncate_utf8_with_suffix(cleaned, MAX_LOG_LEVEL_ERROR_PREVIEW_BYTES, "...").into_owned()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum LogFormat {
    Text,
    Json,
}

pub type LogFilterReloader = Arc<dyn Fn(EnvFilter) -> Result<(), String> + Send + Sync>;

fn is_standard_env_filter_level(token: &str) -> bool {
    token.eq_ignore_ascii_case("trace")
        || token.eq_ignore_ascii_case("debug")
        || token.eq_ignore_ascii_case("info")
        || token.eq_ignore_ascii_case("warn")
        || token.eq_ignore_ascii_case("error")
        || token.eq_ignore_ascii_case("off")
}

fn normalize_named_log_level(token: &str) -> Option<&'static str> {
    if token.eq_ignore_ascii_case("quiet")
        || token.eq_ignore_ascii_case("warn")
        || token.eq_ignore_ascii_case("warning")
    {
        Some("warn")
    } else if token.eq_ignore_ascii_case("trace") {
        Some("trace")
    } else if token.eq_ignore_ascii_case("debug") {
        Some("debug")
    } else if token.eq_ignore_ascii_case("info") {
        Some("info")
    } else if token.eq_ignore_ascii_case("error") {
        Some("error")
    } else if token.eq_ignore_ascii_case("off") {
        Some("off")
    } else {
        None
    }
}

/// Parses a StrmFlow `LoggingConfig.log_level` (a named level such as `quiet`, `trace`,
/// `debug`, `info`, `warn`, `warning`, `error`, `off`, or valid `EnvFilter` directives with
/// `target=level` entries) into a `tracing_subscriber::EnvFilter`.
pub fn try_env_filter_from_log_level(level: &str) -> Result<EnvFilter, String> {
    let trimmed = level.trim();
    if trimmed.is_empty() {
        return Err("logging.log_level 不能为空".to_string());
    }
    if trimmed.len() > MAX_LOG_LEVEL_LEN {
        return Err(format!(
            "无效的 logging.log_level '{}'：长度超过 {} 字节上限",
            format_invalid_level_preview(trimmed),
            MAX_LOG_LEVEL_LEN
        ));
    }
    if trimmed.bytes().any(|b| b < 0x20 || b == 0x7f) {
        return Err(format!(
            "无效的 logging.log_level '{}'：包含非法控制字符",
            format_invalid_level_preview(trimmed)
        ));
    }
    if let Some(named) = normalize_named_log_level(trimmed) {
        return EnvFilter::try_new(named).map_err(|e| {
            format!(
                "无效的 logging.log_level '{}'：{}",
                format_invalid_level_preview(trimmed),
                e
            )
        });
    }

    if !trimmed.contains('=') {
        return Err(format!(
            "无效的 logging.log_level '{}'：仅支持 quiet、trace、debug、info、warn、warning、error、off，或 EnvFilter 指令（例如 strmflow=debug）",
            format_invalid_level_preview(trimmed)
        ));
    }

    let mut directive_count = 0usize;
    for directive in trimmed.split(',') {
        directive_count += 1;
        if directive_count > MAX_LOG_LEVEL_DIRECTIVES {
            return Err(format!(
                "无效的 logging.log_level '{}'：指令数量超过 {} 上限",
                format_invalid_level_preview(trimmed),
                MAX_LOG_LEVEL_DIRECTIVES
            ));
        }
        let part = directive.trim();
        if part.is_empty() {
            return Err(format!(
                "无效的 logging.log_level '{}'：存在空的指令片段",
                format_invalid_level_preview(trimmed)
            ));
        }
        if let Some((target, value)) = part.split_once('=') {
            if target.trim().is_empty() || value.trim().is_empty() {
                return Err(format!(
                    "无效的 logging.log_level '{}'：指令格式无效 '{}'",
                    format_invalid_level_preview(trimmed),
                    format_invalid_level_preview(part)
                ));
            }
        } else if !is_standard_env_filter_level(part) {
            return Err(format!(
                "无效的 logging.log_level '{}'：未知的独立级别指令 '{}'",
                format_invalid_level_preview(trimmed),
                format_invalid_level_preview(part)
            ));
        }
    }

    EnvFilter::try_new(trimmed).map_err(|e| {
        format!(
            "无效的 logging.log_level '{}'：{}",
            format_invalid_level_preview(trimmed),
            e
        )
    })
}

/// Maps a StrmFlow `LoggingConfig.log_level` (e.g. `quiet`, `info`, `debug`, or a full
/// `EnvFilter` directive) to a `tracing_subscriber::EnvFilter`, falling back to `info`
/// if a legacy database row contains an invalid value.
pub fn env_filter_from_log_level(level: &str) -> EnvFilter {
    try_env_filter_from_log_level(level).unwrap_or_else(|_| EnvFilter::new("info"))
}

/// Initializes the global `tracing` subscriber in either plain text or JSON format,
/// returning a type-erased handle that reloads the `EnvFilter` live at runtime.
pub fn init_tracing(format: LogFormat, initial_filter: EnvFilter) -> LogFilterReloader {
    let (filter_layer, reload_handle) = tracing_subscriber::reload::Layer::new(initial_filter);
    let reloader: LogFilterReloader =
        Arc::new(move |new_filter| reload_handle.reload(new_filter).map_err(|e| e.to_string()));
    let noise_guard =
        FilterFn::new(|meta| !is_noisy_third_party_debug_target(meta.target(), meta.level()));

    match format {
        LogFormat::Text => {
            tracing_subscriber::registry()
                .with(filter_layer)
                .with(noise_guard)
                .with(tracing_subscriber::fmt::layer())
                .with(RealtimeTracingBridgeLayer)
                .init();
        }
        LogFormat::Json => {
            tracing_subscriber::registry()
                .with(filter_layer)
                .with(noise_guard)
                .with(tracing_subscriber::fmt::layer().json())
                .with(RealtimeTracingBridgeLayer)
                .init();
        }
    }

    reloader
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_env_filter_multi_directive_and_nonstandard_bare_token_edges() {
        let off_trace = try_env_filter_from_log_level("off,strmflow=trace")
            .unwrap()
            .to_string();
        assert!(off_trace.contains("off"), "got {}", off_trace);
        assert!(off_trace.contains("strmflow=trace"), "got {}", off_trace);

        let multi_mod = try_env_filter_from_log_level("error,hyper=warn,strmflow::logging=debug")
            .unwrap()
            .to_string();
        assert!(multi_mod.contains("error"), "got {}", multi_mod);
        assert!(multi_mod.contains("hyper=warn"), "got {}", multi_mod);
        assert!(
            multi_mod.contains("strmflow::logging=debug"),
            "got {}",
            multi_mod
        );

        // Aliases like `quiet` and `warning` are only valid as standalone levels, not bare tokens in directive lists.
        for bad in [
            "quiet,strmflow=debug",
            "warning,strmflow=debug",
            "=",
            ",",
            "strmflow=debug,=",
        ] {
            assert!(
                try_env_filter_from_log_level(bad).is_err(),
                "expected {:?} to be rejected",
                bad
            );
            assert_eq!(env_filter_from_log_level(bad).to_string(), "info");
        }
    }

    #[test]
    fn test_env_filter_rejects_control_chars_oversized_and_excess_directives() {
        let injected = "strmflow=debug\nforged=trace";
        let err = try_env_filter_from_log_level(injected).unwrap_err();
        assert!(
            !err.contains('\n'),
            "error preview must not contain raw newlines"
        );

        let huge = format!("strmflow={}", "a".repeat(MAX_LOG_LEVEL_LEN + 64));
        let err_huge = try_env_filter_from_log_level(&huge).unwrap_err();
        assert!(err_huge.len() < 300, "error message must stay bounded");

        let too_many = (0..=MAX_LOG_LEVEL_DIRECTIVES)
            .map(|i| format!("m{i}=info"))
            .collect::<Vec<_>>()
            .join(",");
        assert!(try_env_filter_from_log_level(&too_many).is_err());
    }
}
