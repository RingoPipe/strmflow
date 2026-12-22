mod check;
mod lock;
mod monitor;
mod status;
#[cfg(any(test, debug_assertions))]
mod test_support;

use super::docker;
use super::github::DEFAULT_GITHUB_API_BASE;
use super::types::{UpdateCheckInfo, DEFAULT_GITHUB_REPO};
use lock::{ApplyLockState, DEFAULT_RESTART_LEASE};
use monitor::DEFAULT_HELPER_POLL_INTERVAL;
use parking_lot::{Mutex, RwLock};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

pub(super) use lock::ApplyFailure;

pub struct UpdateManager {
    github_api_base: String,
    github_repo: String,
    pub(super) docker_socket_path: String,
    cached_checks: RwLock<HashMap<String, UpdateCheckInfo>>,
    pub(super) last_error: Arc<RwLock<Option<String>>>,
    last_notified_key: RwLock<Option<String>>,
    apply_state: Arc<Mutex<ApplyLockState>>,
    restart_lease: Duration,
    helper_poll_interval: Duration,
    shutdown_rx: RwLock<Option<tokio::sync::watch::Receiver<bool>>>,
    #[cfg(test)]
    test_in_docker: Option<bool>,
    #[cfg(test)]
    test_docker_runtime: Option<Option<docker::DockerRuntimeInfo>>,
    #[cfg(test)]
    pub(super) test_native_apply_result: Option<String>,
    #[cfg(test)]
    test_clock_offset: Arc<Mutex<Duration>>,
}

impl Default for UpdateManager {
    fn default() -> Self {
        Self::new()
    }
}

impl UpdateManager {
    pub fn new() -> Self {
        let github_repo = std::env::var("STRMFLOW_UPDATE_REPO")
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| DEFAULT_GITHUB_REPO.to_string());
        let docker_socket_path = std::env::var("STRMFLOW_DOCKER_SOCKET")
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| docker::DEFAULT_DOCKER_SOCKET_PATH.to_string());
        Self {
            github_api_base: DEFAULT_GITHUB_API_BASE.to_string(),
            github_repo,
            docker_socket_path,
            cached_checks: RwLock::new(HashMap::new()),
            last_error: Arc::new(RwLock::new(None)),
            last_notified_key: RwLock::new(None),
            apply_state: Arc::new(Mutex::new(ApplyLockState::Idle)),
            restart_lease: DEFAULT_RESTART_LEASE,
            helper_poll_interval: DEFAULT_HELPER_POLL_INTERVAL,
            shutdown_rx: RwLock::new(None),
            #[cfg(test)]
            test_in_docker: None,
            #[cfg(test)]
            test_docker_runtime: None,
            #[cfg(test)]
            test_native_apply_result: None,
            #[cfg(test)]
            test_clock_offset: Arc::new(Mutex::new(Duration::ZERO)),
        }
    }

    pub fn with_shutdown_rx(self, shutdown_rx: tokio::sync::watch::Receiver<bool>) -> Self {
        *self.shutdown_rx.write() = Some(shutdown_rx);
        self
    }

    pub fn set_shutdown_rx(&self, shutdown_rx: tokio::sync::watch::Receiver<bool>) {
        *self.shutdown_rx.write() = Some(shutdown_rx);
    }

    pub(super) fn current_shutdown_rx(&self) -> Option<tokio::sync::watch::Receiver<bool>> {
        self.shutdown_rx.read().clone()
    }
}
