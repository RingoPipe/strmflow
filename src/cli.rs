use crate::logging::LogFormat;
use clap::Parser;
use std::path::PathBuf;

#[derive(Parser, Debug)]
#[command(
    name = "strmflow",
    version,
    about = "Cloud Drive Tree Monitor & STRM Sync Engine"
)]
pub struct CliArgs {
    /// HTTP listen address (Web UI + REST API + GD Webhook)
    #[arg(long, env = "STRMFLOW_LISTEN", default_value = "127.0.0.1:8686")]
    pub listen: String,

    /// Data directory storing SQLite database (`strmflow.db`)
    #[arg(long, env = "STRMFLOW_DATA_DIR", default_value = "./data")]
    pub data_dir: PathBuf,

    /// Log level (`quiet`, `debug`, `info`, `warn`, `error`); overrides SQLite `LoggingConfig.log_level` when set
    #[arg(long, env = "STRMFLOW_LOG_LEVEL")]
    pub log_level: Option<String>,

    /// Log output format (`text` or `json`)
    #[arg(long, env = "STRMFLOW_LOG_FORMAT", value_enum, default_value_t = LogFormat::Text)]
    pub log_format: LogFormat,

    /// Probe the local /readyz endpoint and exit 0 if healthy or 1 otherwise
    #[arg(long, default_value_t = false)]
    pub healthcheck: bool,

    /// Enable or disable the Prometheus `/metrics` endpoint (overrides ServerConfig)
    #[arg(long, env = "STRMFLOW_METRICS_ENABLED")]
    pub metrics_enabled: Option<bool>,

    /// Dedicated bearer token required to scrape `/metrics` (overrides ServerConfig; falls back to auth.api_token when auth is enabled)
    #[arg(long, env = "STRMFLOW_METRICS_TOKEN")]
    pub metrics_token: Option<String>,

    /// Restrict `/metrics` scrapes to loopback peer addresses only (defaults to true in ServerConfig)
    #[arg(long, env = "STRMFLOW_METRICS_LOOPBACK_ONLY")]
    pub metrics_loopback_only: Option<bool>,

    /// Comma-separated base directories allowed to be added as local file manager roots
    #[arg(long, env = "STRMFLOW_ALLOWED_LOCAL_ROOTS", value_delimiter = ',')]
    pub allowed_local_roots: Vec<PathBuf>,

    /// Internal mode used by the ephemeral updater helper container to replace the running container
    #[arg(long, hide = true, default_value_t = false)]
    pub docker_self_update: bool,

    /// Target container ID for `--docker-self-update`
    #[arg(long, hide = true)]
    pub container_id: Option<String>,

    /// Target image reference for `--docker-self-update`
    #[arg(long, hide = true)]
    pub image: Option<String>,

    /// Override Google Drive API base URL (debug builds only, for full-stack E2E testing)
    #[cfg(debug_assertions)]
    #[arg(long, hide = true)]
    pub test_gdrive_api_base: Option<String>,

    /// Override Google OAuth base URL (debug builds only, for full-stack E2E testing)
    #[cfg(debug_assertions)]
    #[arg(long, hide = true)]
    pub test_gdrive_oauth_base: Option<String>,

    /// Override GitHub API base URL (debug builds only, for full-stack E2E testing)
    #[cfg(debug_assertions)]
    #[arg(long, hide = true)]
    pub test_github_api_base: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::CliArgs;
    use crate::logging::LogFormat;
    use clap::{CommandFactory, Parser};
    use std::path::PathBuf;

    #[test]
    fn cli_command_invariants_pass_debug_assert() {
        CliArgs::command().debug_assert();
    }

    #[test]
    fn cli_defaults_match_expected_values() {
        let args = CliArgs::try_parse_from(["strmflow"]).expect("empty args should use defaults");

        assert_eq!(args.listen, "127.0.0.1:8686");
        assert_eq!(args.data_dir, PathBuf::from("./data"));
        assert_eq!(args.log_level, None);
        assert_eq!(args.log_format, LogFormat::Text);
        assert!(!args.healthcheck);
        assert_eq!(args.metrics_enabled, None);
        assert_eq!(args.metrics_token, None);
        assert_eq!(args.metrics_loopback_only, None);
        assert!(args.allowed_local_roots.is_empty());
        assert!(!args.docker_self_update);
        assert_eq!(args.container_id, None);
        assert_eq!(args.image, None);
    }

    #[test]
    fn cli_parses_all_public_and_internal_flags() {
        let args = CliArgs::try_parse_from([
            "strmflow",
            "--listen",
            "0.0.0.0:9090",
            "--data-dir",
            "/var/lib/strmflow",
            "--log-level",
            "strmflow=debug,tower_http=warn",
            "--log-format",
            "json",
            "--healthcheck",
            "--metrics-enabled",
            "true",
            "--metrics-token",
            "scrape-secret-token",
            "--metrics-loopback-only",
            "false",
            "--allowed-local-roots",
            "/media/movies,/media/tv",
            "--docker-self-update",
            "--container-id",
            "abc123def456",
            "--image",
            "ghcr.io/ringopipe/strmflow:dev",
        ])
        .expect("all valid flags should parse");

        assert_eq!(args.listen, "0.0.0.0:9090");
        assert_eq!(args.data_dir, PathBuf::from("/var/lib/strmflow"));
        assert_eq!(
            args.log_level.as_deref(),
            Some("strmflow=debug,tower_http=warn")
        );
        assert_eq!(args.log_format, LogFormat::Json);
        assert!(args.healthcheck);
        assert_eq!(args.metrics_enabled, Some(true));
        assert_eq!(args.metrics_token.as_deref(), Some("scrape-secret-token"));
        assert_eq!(args.metrics_loopback_only, Some(false));
        assert_eq!(
            args.allowed_local_roots,
            vec![PathBuf::from("/media/movies"), PathBuf::from("/media/tv")]
        );
        assert!(args.docker_self_update);
        assert_eq!(args.container_id.as_deref(), Some("abc123def456"));
        assert_eq!(
            args.image.as_deref(),
            Some("ghcr.io/ringopipe/strmflow:dev")
        );
    }

    #[test]
    fn cli_allowed_local_roots_supports_repeated_and_comma_delimited_flags() {
        let args = CliArgs::try_parse_from([
            "strmflow",
            "--allowed-local-roots",
            "/mnt/a,/mnt/b",
            "--allowed-local-roots",
            "/mnt/c",
        ])
        .expect("repeated allowed-local-roots flags should parse");

        assert_eq!(
            args.allowed_local_roots,
            vec![
                PathBuf::from("/mnt/a"),
                PathBuf::from("/mnt/b"),
                PathBuf::from("/mnt/c"),
            ]
        );
    }

    #[test]
    fn cli_rejects_invalid_enum_bool_missing_value_and_unknown_flags() {
        for invalid_argv in [
            vec!["strmflow", "--log-format", "yaml"],
            vec!["strmflow", "--metrics-enabled", "maybe"],
            vec!["strmflow", "--metrics-loopback-only", "2"],
            vec!["strmflow", "--listen"],
            vec!["strmflow", "--data-dir"],
            vec!["strmflow", "--log-level"],
            vec!["strmflow", "--unknown-option"],
        ] {
            assert!(
                CliArgs::try_parse_from(&invalid_argv).is_err(),
                "expected argv {:?} to fail parsing",
                invalid_argv
            );
        }
    }

    #[test]
    fn cli_help_exposes_public_flags_and_hides_internal_updater_flags() {
        let help = CliArgs::command().render_help().to_string();

        for public_flag in [
            "--listen",
            "--data-dir",
            "--log-level",
            "--log-format",
            "--healthcheck",
            "--metrics-enabled",
            "--metrics-token",
            "--metrics-loopback-only",
            "--allowed-local-roots",
        ] {
            assert!(
                help.contains(public_flag),
                "expected help to contain public flag {}",
                public_flag
            );
        }

        for hidden_flag in ["--docker-self-update", "--container-id", "--image"] {
            assert!(
                !help.contains(hidden_flag),
                "expected internal flag {} to stay hidden from help",
                hidden_flag
            );
        }
    }

    #[test]
    fn cli_env_bindings_match_expected_strmflow_variables() {
        let cmd = CliArgs::command();
        let expected_envs = [
            ("listen", "STRMFLOW_LISTEN"),
            ("data_dir", "STRMFLOW_DATA_DIR"),
            ("log_level", "STRMFLOW_LOG_LEVEL"),
            ("log_format", "STRMFLOW_LOG_FORMAT"),
            ("metrics_enabled", "STRMFLOW_METRICS_ENABLED"),
            ("metrics_token", "STRMFLOW_METRICS_TOKEN"),
            ("metrics_loopback_only", "STRMFLOW_METRICS_LOOPBACK_ONLY"),
            ("allowed_local_roots", "STRMFLOW_ALLOWED_LOCAL_ROOTS"),
        ];

        for (arg_id, env_name) in expected_envs {
            let arg = cmd
                .get_arguments()
                .find(|a| a.get_id() == arg_id)
                .unwrap_or_else(|| panic!("missing CLI arg '{}'", arg_id));
            assert_eq!(
                arg.get_env().and_then(|v| v.to_str()),
                Some(env_name),
                "unexpected env binding for CLI arg '{}'",
                arg_id
            );
        }
    }

    #[cfg(debug_assertions)]
    #[test]
    fn debug_test_base_url_flags_parse_and_remain_hidden() {
        let args = CliArgs::try_parse_from([
            "strmflow",
            "--test-gdrive-api-base",
            "http://127.0.0.1:4100",
            "--test-gdrive-oauth-base",
            "http://127.0.0.1:4100",
            "--test-github-api-base",
            "http://127.0.0.1:4100",
        ])
        .expect("debug test base URL flags should parse");

        assert_eq!(
            args.test_gdrive_api_base.as_deref(),
            Some("http://127.0.0.1:4100")
        );
        assert_eq!(
            args.test_gdrive_oauth_base.as_deref(),
            Some("http://127.0.0.1:4100")
        );
        assert_eq!(
            args.test_github_api_base.as_deref(),
            Some("http://127.0.0.1:4100")
        );

        let help = CliArgs::command().render_help().to_string();
        assert!(!help.contains("test-gdrive-api-base"));
        assert!(!help.contains("test-gdrive-oauth-base"));
        assert!(!help.contains("test-github-api-base"));
    }
}
