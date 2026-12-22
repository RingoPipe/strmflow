#![warn(clippy::too_many_lines)]

use anyhow::Result;
use serde_json::Value;

#[cfg(any(unix, test))]
mod detect;
#[cfg(not(unix))]
mod fallback;
#[cfg(unix)]
mod helper;
#[cfg(any(unix, test))]
mod http;
mod payload;
#[cfg(unix)]
mod probe;
#[cfg(unix)]
mod rollback;
#[cfg(unix)]
mod socket;
#[cfg(unix)]
mod trigger;

pub const DEFAULT_DOCKER_SOCKET_PATH: &str = "/var/run/docker.sock";
pub const HELPER_ROLE_LABEL_KEY: &str = "io.strmflow.role";
pub const HELPER_ROLE_LABEL_VALUE: &str = "docker-self-update-helper";
pub const HELPER_TARGET_CONTAINER_LABEL_KEY: &str = "io.strmflow.target-container-id";
pub const HELPER_RESTART_MAX_RETRIES: u64 = 3;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DockerSelfUpdateOutcome {
    AlreadyCurrentImage,
    Started(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HelperOutcome {
    Completed,
    RecoveredRollback(String),
    Aborted(String),
}

impl HelperOutcome {
    pub fn process_exit_code(result: &Result<Self>) -> i32 {
        match result {
            Ok(_) => 0,
            Err(_) => 1,
        }
    }
}

#[derive(Debug, Clone)]
pub struct DockerRuntimeInfo {
    pub container_id: String,
    pub container_name: String,
    pub current_image: String,
    pub current_image_id: String,
    pub host_socket_path: String,
    pub compose_project: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SecondaryNetworkAttachment {
    pub network_name: String,
    pub endpoint_config: Value,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RecreateContainerPlan {
    pub container_name: String,
    pub create_payload: Value,
    pub secondary_networks: Vec<SecondaryNetworkAttachment>,
}

pub use payload::{
    build_helper_container_payload, build_recreate_container_payload,
    build_recreate_container_plan, resolve_host_socket_path,
};
#[cfg(test)]
pub(crate) use payload::{
    build_helper_container_payload_with_env, derive_original_name_from_rollback,
};

#[cfg(test)]
pub(crate) use detect::is_container_environment_from_signals;

#[cfg(test)]
pub(crate) use http::parse_http_response;

#[cfg(all(unix, test))]
pub(crate) use socket::MAX_PULL_ERROR_BODY_BYTES;

#[cfg(unix)]
pub use helper::run_docker_self_update_helper;
#[cfg(unix)]
pub use probe::{is_running_in_docker, probe_docker_runtime};
#[cfg(unix)]
pub use trigger::trigger_docker_socket_self_update;

#[cfg(unix)]
pub(crate) use trigger::{
    inspect_helper_container_exited, trigger_docker_socket_self_update_tracked_with_cancel,
};

#[cfg(all(unix, test))]
pub(crate) use helper::{run_docker_self_update_helper_with_timings, HelperTimings};
#[cfg(all(unix, test))]
pub(crate) use socket::{docker_request, docker_request_with_limit, pull_image};

#[cfg(not(unix))]
pub(crate) use fallback::{
    inspect_helper_container_exited, trigger_docker_socket_self_update_tracked_with_cancel,
};
#[cfg(not(unix))]
pub use fallback::{
    is_running_in_docker, probe_docker_runtime, run_docker_self_update_helper,
    trigger_docker_socket_self_update,
};
