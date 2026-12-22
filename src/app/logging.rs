use strmflow::logging::{LogFilterReloader, LogFormat};
use tracing_subscriber::EnvFilter;

pub(crate) fn resolve_startup_log_level_override(
    rust_log: Option<&str>,
    cli_log_level: Option<&str>,
) -> (Option<String>, EnvFilter) {
    if let Some(raw) = rust_log.map(str::trim).filter(|v| !v.is_empty()) {
        if let Ok(filter) = EnvFilter::try_new(raw) {
            return (Some(raw.to_string()), filter);
        }
    }
    if let Some(level) = cli_log_level.map(str::trim).filter(|v| !v.is_empty()) {
        let filter = strmflow::logging::env_filter_from_log_level(level);
        return (Some(level.to_string()), filter);
    }
    (None, EnvFilter::new("info"))
}

pub(crate) fn init_startup_logging(
    log_format: LogFormat,
    cli_log_level: Option<&str>,
) -> (Option<String>, LogFilterReloader) {
    let rust_log_env = std::env::var(EnvFilter::DEFAULT_ENV).ok();
    let (startup_log_level_override, initial_filter) =
        resolve_startup_log_level_override(rust_log_env.as_deref(), cli_log_level);
    let reloader = strmflow::logging::init_tracing(log_format, initial_filter);
    (startup_log_level_override, reloader)
}

#[cfg(test)]
mod tests {
    use super::resolve_startup_log_level_override;

    #[test]
    fn test_resolve_startup_log_level_override_precedence_and_trimming() {
        // RUST_LOG takes precedence over STRMFLOW_LOG_LEVEL=quiet
        let (override_lvl, filter) =
            resolve_startup_log_level_override(Some(" info "), Some("quiet"));
        assert_eq!(override_lvl.as_deref(), Some("info"));
        assert_eq!(filter.to_string(), "info");

        // STRMFLOW_LOG_LEVEL / --log-level applies when RUST_LOG is unset or blank
        let (override_lvl, filter) =
            resolve_startup_log_level_override(Some("   "), Some(" quiet "));
        assert_eq!(override_lvl.as_deref(), Some("quiet"));
        assert_eq!(filter.to_string(), "warn");

        // Blank --log-level is treated as unset so SQLite config takes effect
        let (override_lvl, filter) = resolve_startup_log_level_override(None, Some("  \t "));
        assert_eq!(override_lvl, None);
        assert_eq!(filter.to_string(), "info");

        // Unset env and CLI yields no override
        let (override_lvl, filter) = resolve_startup_log_level_override(None, None);
        assert_eq!(override_lvl, None);
        assert_eq!(filter.to_string(), "info");
    }
}
