pub mod binary;
pub mod docker;

mod apply;
mod client;
mod github;
mod manager;
mod types;
mod version;
mod watchtower;

#[cfg(test)]
mod tests;

#[cfg(test)]
use crate::models::AppConfig;
#[cfg(test)]
use crate::outbound::OutboundPolicy;
#[cfg(test)]
use apply::build_docker_socket_apply_result;
pub(crate) use client::format_request_error;
#[cfg(test)]
use client::{
    build_binary_download_client_with_policy, build_github_client, build_github_client_with_policy,
};
pub use manager::UpdateManager;
#[cfg(test)]
use serde_json::Value;
#[cfg(test)]
use std::sync::Arc;
#[cfg(test)]
use std::time::Duration;
#[cfg(all(unix, test))]
use std::time::Instant;
pub use types::{
    current_build_channel, current_build_commit, current_version, process_boot_id,
    UpdateApplyResult, UpdateCapability, UpdateCheckInfo, UpdateStatusSnapshot,
    DEFAULT_GITHUB_REPO,
};
pub use version::{
    build_target_image_for_channel, compose_drift_warning_for_channel,
    infer_channel_from_image_tag, is_newer_semver, is_pinned_version_tag, parse_semver,
    pinned_tag_warning_for_image, resolve_effective_channel, split_image_repo_and_tag,
};
#[cfg(test)]
use watchtower::trigger_watchtower_update;
