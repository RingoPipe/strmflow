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

    #[test]
    fn test_resolve_startup_log_level_override_invalid_rust_log_falls_back() {
        // Malformed RUST_LOG directive falls back to CLI --log-level when present.
        let (override_lvl, filter) =
            resolve_startup_log_level_override(Some("strmflow=[invalid"), Some("debug"));
        assert_eq!(override_lvl.as_deref(), Some("debug"));
        assert_eq!(filter.to_string(), "debug");

        // Malformed RUST_LOG directive with no CLI level falls back to default info without override.
        let (override_lvl, filter) =
            resolve_startup_log_level_override(Some("strmflow=[invalid"), None);
        assert_eq!(override_lvl, None);
        assert_eq!(filter.to_string(), "info");

        // Malformed RUST_LOG directive with blank CLI level also falls back to default info.
        let (override_lvl, filter) =
            resolve_startup_log_level_override(Some("strmflow=[invalid"), Some("   "));
        assert_eq!(override_lvl, None);
        assert_eq!(filter.to_string(), "info");
    }

    #[test]
    fn test_resolve_startup_log_level_override_complex_directives_and_cli_levels() {
        let (override_lvl, filter) = resolve_startup_log_level_override(
            Some("  strmflow=debug,tower_http=warn  "),
            Some("error"),
        );
        assert_eq!(
            override_lvl.as_deref(),
            Some("strmflow=debug,tower_http=warn")
        );
        let mut directives: Vec<String> = filter
            .to_string()
            .split(',')
            .map(ToString::to_string)
            .collect();
        directives.sort();
        assert_eq!(directives, vec!["strmflow=debug", "tower_http=warn"]);

        for (cli_level, expected_filter) in [
            ("trace", "trace"),
            ("debug", "debug"),
            ("info", "info"),
            ("warn", "warn"),
            ("error", "error"),
            ("quiet", "warn"),
            ("  DEBUG ", "debug"),
            ("unknown_level", "info"),
        ] {
            let (override_lvl, filter) = resolve_startup_log_level_override(None, Some(cli_level));
            assert_eq!(override_lvl.as_deref(), Some(cli_level.trim()));
            assert_eq!(
                filter.to_string(),
                expected_filter,
                "unexpected filter for cli_level {cli_level:?}"
            );
        }
    }

    #[test]
    fn test_resolve_startup_log_level_override_edge_cases() {
        // Tabs and newlines around RUST_LOG and CLI log levels are trimmed cleanly.
        let (override_lvl, filter) =
            resolve_startup_log_level_override(Some("\t\nWARN\r\n"), Some("error"));
        assert_eq!(override_lvl.as_deref(), Some("WARN"));
        assert_eq!(filter.to_string(), "warn");

        // Explicit "off" directive is accepted and preserved as an override.
        let (override_lvl, filter) = resolve_startup_log_level_override(Some("off"), Some("debug"));
        assert_eq!(override_lvl.as_deref(), Some("off"));
        assert_eq!(filter.to_string(), "off");

        // Empty string in both env and CLI yields no override and default info filter.
        let (override_lvl, filter) = resolve_startup_log_level_override(Some(""), Some(""));
        assert_eq!(override_lvl, None);
        assert_eq!(filter.to_string(), "info");

        // Partially invalid RUST_LOG fails parsing as a whole and falls back to CLI level.
        let (override_lvl, filter) =
            resolve_startup_log_level_override(Some("info,strmflow=[bad"), Some("\tquiet\n"));
        assert_eq!(override_lvl.as_deref(), Some("quiet"));
        assert_eq!(filter.to_string(), "warn");
    }
}
