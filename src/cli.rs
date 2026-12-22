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

#[cfg(all(test, debug_assertions))]
mod tests {
    use super::CliArgs;
    use clap::{CommandFactory, Parser};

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
