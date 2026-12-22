use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::sync::OnceLock;

pub const DEFAULT_GITHUB_REPO: &str = "RingoPipe/strmflow";

pub fn process_boot_id() -> &'static str {
    static BOOT_ID: OnceLock<String> = OnceLock::new();
    BOOT_ID.get_or_init(|| uuid::Uuid::new_v4().to_string())
}

pub fn current_version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

pub fn current_build_commit() -> &'static str {
    option_env!("STRMFLOW_BUILD_COMMIT").unwrap_or("unknown")
}

pub fn current_build_channel() -> &'static str {
    option_env!("STRMFLOW_BUILD_CHANNEL").unwrap_or("stable")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UpdateCapability {
    DockerSocket,
    WatchtowerApi,
    DockerManual,
    NativeBinary,
}

impl UpdateCapability {
    /// Maps this capability to its bounded Prometheus `capability` label value.
    pub const fn as_metric_label(self) -> &'static str {
        match self {
            Self::DockerSocket => "docker_socket",
            Self::WatchtowerApi => "watchtower_api",
            Self::DockerManual => "docker_manual",
            Self::NativeBinary => "native_binary",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UpdateCheckInfo {
    pub channel: String,
    pub latest_version: String,
    pub latest_commit: Option<String>,
    pub has_update: bool,
    pub published_at: Option<String>,
    pub release_url: String,
    pub release_notes: String,
    pub binary_asset_name: Option<String>,
    pub binary_asset_url: Option<String>,
    pub checksums_url: Option<String>,
    pub checked_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UpdateStatusSnapshot {
    pub boot_id: String,
    pub current_version: String,
    pub current_commit: String,
    pub current_channel: String,
    pub effective_channel: String,
    pub capability: UpdateCapability,
    pub can_self_update: bool,
    pub in_docker: bool,
    pub container_image: Option<String>,
    pub target_image: Option<String>,
    pub compose_drift_warning: Option<String>,
    pub pinned_tag_warning: Option<String>,
    pub manual_command: Option<String>,
    pub applying: bool,
    pub last_error: Option<String>,
    pub latest: Option<UpdateCheckInfo>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UpdateApplyResult {
    pub started: bool,
    pub will_restart: bool,
    pub capability: UpdateCapability,
    pub target_version: String,
    pub message: String,
}
