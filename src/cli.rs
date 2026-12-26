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
    use clap::{builder::Resettable, error::ErrorKind, CommandFactory, FromArgMatches, Parser};
    use std::ffi::OsStr;
    use std::path::PathBuf;

    fn parse_without_env<I, T>(argv: I) -> Result<CliArgs, clap::Error>
    where
        I: IntoIterator<Item = T>,
        T: Into<std::ffi::OsString> + Clone,
    {
        let cmd = CliArgs::command().mut_args(|arg| arg.env(Resettable::Reset));
        let matches = cmd.try_get_matches_from(argv)?;
        CliArgs::from_arg_matches(&matches)
    }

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

    #[test]
    fn cli_equals_syntax_ipv6_and_empty_optional_values() {
        let args = parse_without_env([
            "strmflow",
            "--listen=[::1]:8686",
            "--data-dir=/tmp/strmflow data",
            "--log-level=",
            "--log-format=text",
            "--metrics-enabled=false",
            "--metrics-token=",
            "--metrics-loopback-only=true",
            "--allowed-local-roots=/srv/my movies,/srv/my shows",
            "--container-id=cid-42",
            "--image=ghcr.io/ringopipe/strmflow:0.3.3",
        ])
        .expect("equals-syntax flags with IPv6 and spaces should parse");

        assert_eq!(args.listen, "[::1]:8686");
        assert_eq!(args.data_dir, PathBuf::from("/tmp/strmflow data"));
        assert_eq!(args.log_level.as_deref(), Some(""));
        assert_eq!(args.log_format, LogFormat::Text);
        assert_eq!(args.metrics_enabled, Some(false));
        assert_eq!(args.metrics_token.as_deref(), Some(""));
        assert_eq!(args.metrics_loopback_only, Some(true));
        assert_eq!(
            args.allowed_local_roots,
            vec![
                PathBuf::from("/srv/my movies"),
                PathBuf::from("/srv/my shows"),
            ]
        );
        assert_eq!(args.container_id.as_deref(), Some("cid-42"));
        assert_eq!(
            args.image.as_deref(),
            Some("ghcr.io/ringopipe/strmflow:0.3.3")
        );
    }

    #[test]
    fn cli_validation_boundaries_reject_malformed_and_unexpected_inputs() {
        let invalid_cases: &[&[&str]] = &[
            // Strict enum matching for --log-format.
            &["strmflow", "--log-format", "TEXT"],
            &["strmflow", "--log-format", "JSON"],
            &["strmflow", "--log-format", ""],
            &["strmflow", "--log-format"],
            // Strict bool matching for Option<bool> flags (requires explicit true/false).
            &["strmflow", "--metrics-enabled"],
            &["strmflow", "--metrics-enabled", "1"],
            &["strmflow", "--metrics-enabled", "0"],
            &["strmflow", "--metrics-enabled", "yes"],
            &["strmflow", "--metrics-enabled", ""],
            &["strmflow", "--metrics-loopback-only"],
            &["strmflow", "--metrics-loopback-only", "no"],
            &["strmflow", "--metrics-loopback-only", ""],
            // Missing values for remaining value-taking flags.
            &["strmflow", "--metrics-token"],
            &["strmflow", "--allowed-local-roots"],
            &["strmflow", "--container-id"],
            &["strmflow", "--image"],
            // Pure boolean flags must not accept explicit values.
            &["strmflow", "--healthcheck=true"],
            &["strmflow", "--docker-self-update=true"],
            // Unexpected positional arguments must be rejected.
            &["strmflow", "serve"],
            &["strmflow", "--healthcheck", "extra"],
        ];

        for argv in invalid_cases {
            let err = parse_without_env(*argv)
                .expect_err(&format!("expected argv {:?} to fail parsing", argv));
            assert_ne!(
                err.kind(),
                ErrorKind::DisplayHelp,
                "invalid argv {:?} should not produce help",
                argv
            );
            assert_ne!(
                err.kind(),
                ErrorKind::DisplayVersion,
                "invalid argv {:?} should not produce version",
                argv
            );
        }

        // --help and --version return structured clap display error kinds.
        assert_eq!(
            parse_without_env(["strmflow", "--help"])
                .unwrap_err()
                .kind(),
            ErrorKind::DisplayHelp
        );
        assert_eq!(
            parse_without_env(["strmflow", "--version"])
                .unwrap_err()
                .kind(),
            ErrorKind::DisplayVersion
        );
    }

    #[test]
    fn cli_metadata_env_exclusion_delimiters_and_visibility_boundaries() {
        let cmd = CliArgs::command();
        assert_eq!(cmd.get_name(), "strmflow");
        assert!(cmd.get_version().is_some());

        // Flag-only and internal updater options must not bind to environment variables.
        for no_env_id in ["healthcheck", "docker_self_update", "container_id", "image"] {
            let arg = cmd
                .get_arguments()
                .find(|a| a.get_id() == no_env_id)
                .unwrap_or_else(|| panic!("missing CLI arg '{}'", no_env_id));
            assert_eq!(
                arg.get_env(),
                None,
                "CLI arg '{}' must not bind an environment variable",
                no_env_id
            );
        }

        #[cfg(debug_assertions)]
        for debug_arg_id in [
            "test_gdrive_api_base",
            "test_gdrive_oauth_base",
            "test_github_api_base",
        ] {
            let arg = cmd
                .get_arguments()
                .find(|a| a.get_id() == debug_arg_id)
                .unwrap_or_else(|| panic!("missing debug CLI arg '{}'", debug_arg_id));
            assert_eq!(arg.get_env(), None);
            assert!(arg.is_hide_set());
        }

        let allowed_roots = cmd
            .get_arguments()
            .find(|a| a.get_id() == "allowed_local_roots")
            .expect("allowed_local_roots arg must exist");
        assert_eq!(allowed_roots.get_value_delimiter(), Some(','));
        assert!(!allowed_roots.is_hide_set());

        let log_format = cmd
            .get_arguments()
            .find(|a| a.get_id() == "log_format")
            .expect("log_format arg must exist");
        let possible: Vec<String> = log_format
            .get_possible_values()
            .into_iter()
            .map(|v| v.get_name().to_string())
            .collect();
        assert_eq!(possible, vec!["text", "json"]);
        assert_eq!(log_format.get_default_values(), vec![OsStr::new("text")]);
    }
}
