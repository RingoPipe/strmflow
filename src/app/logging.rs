use regex::Regex;
use std::sync::LazyLock;
use strmflow::logging::{LogFilterReloader, LogFormat};
use tracing_subscriber::EnvFilter;

fn sanitize_non_empty_single_line(raw: Option<&str>) -> Option<&str> {
    raw.map(str::trim)
        .filter(|v| !v.is_empty() && !v.chars().any(char::is_control))
}

pub(crate) fn resolve_startup_log_level_override(
    rust_log: Option<&str>,
    cli_log_level: Option<&str>,
) -> (Option<String>, EnvFilter) {
    if let Some(raw) = sanitize_non_empty_single_line(rust_log) {
        if let Ok(filter) = EnvFilter::try_new(raw) {
            return (Some(raw.to_string()), filter);
        }
    }
    if let Some(level) = sanitize_non_empty_single_line(cli_log_level) {
        let filter = strmflow::logging::env_filter_from_log_level(level);
        return (Some(level.to_string()), filter);
    }
    (None, EnvFilter::new("info"))
}

pub(crate) fn redact_sensitive_text(raw: &str) -> String {
    static URL_CRED_RE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)\b(https?|socks5h?|socks4a?|ftp)://[^/\s@]+@")
            .expect("valid url credential regex")
    });
    static AUTH_HEADER_RE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r"(?i)\b((?:Bearer|Basic)|(?:Authorization\s*:\s*Token))\s+[A-Za-z0-9._~+/=-]{4,}",
        )
        .expect("valid auth header regex")
    });
    static SECRET_PARAM_RE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r#"(?i)(^|[?&;,\s])(token|access_token|refresh_token|api_key|apikey|password|passwd|secret|auth|client_secret|authorization)=([^&\s;"'\)]+)"#,
        )
        .expect("valid secret param regex")
    });

    let step1 = URL_CRED_RE.replace_all(raw, "$1://***@");
    let step2 = AUTH_HEADER_RE.replace_all(&step1, "$1 [REDACTED]");
    SECRET_PARAM_RE
        .replace_all(&step2, "${1}${2}=[REDACTED]")
        .into_owned()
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
    use super::{redact_sensitive_text, resolve_startup_log_level_override};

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

        // Interior control characters are rejected to prevent log injection.
        let (override_lvl, filter) =
            resolve_startup_log_level_override(Some("info\nFAKE=debug"), Some("debug\r\nFAKE"));
        assert_eq!(override_lvl, None);
        assert_eq!(filter.to_string(), "info");
    }

    #[test]
    fn test_redact_sensitive_text_masks_credentials_tokens_and_secret_params() {
        let proxy_err = "proxy connect failed: http://alice:s3cr3t@proxy.internal:8080/path";
        let redacted_proxy = redact_sensitive_text(proxy_err);
        assert!(!redacted_proxy.contains("alice"));
        assert!(!redacted_proxy.contains("s3cr3t"));
        assert!(redacted_proxy.contains("http://***@proxy.internal:8080/path"));

        let auth_err = "upstream rejected Authorization: Bearer eyJhbGciOiJIUzI1NiJ9.payload.sig";
        let redacted_auth = redact_sensitive_text(auth_err);
        assert!(!redacted_auth.contains("eyJhbGciOiJIUzI1NiJ9"));
        assert!(redacted_auth.contains("Bearer [REDACTED]"));

        let token_header_err = "upstream rejected Authorization: Token ghp_secret1234";
        let redacted_token_header = redact_sensitive_text(token_header_err);
        assert!(!redacted_token_header.contains("ghp_secret1234"));
        assert!(redacted_token_header.contains("Authorization: Token [REDACTED]"));

        let query_err = "GET https://api.example.com/v1?access_token=tok_123&page=2&api_key=k_456";
        let redacted_query = redact_sensitive_text(query_err);
        assert!(!redacted_query.contains("tok_123"));
        assert!(!redacted_query.contains("k_456"));
        assert!(redacted_query.contains("access_token=[REDACTED]"));
        assert!(redacted_query.contains("page=2"));
        assert!(redacted_query.contains("api_key=[REDACTED]"));

        let benign = "container cid-123 restarted cleanly (HTTP 200)";
        assert_eq!(redact_sensitive_text(benign), benign);

        let benign_token_prose = "token expired while refreshing session";
        assert_eq!(
            redact_sensitive_text(benign_token_prose),
            benign_token_prose
        );
    }
}
