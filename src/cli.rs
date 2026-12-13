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
}
