#[cfg(test)]
use super::super::docker;
use super::UpdateManager;
#[cfg(test)]
use std::time::Duration;

impl UpdateManager {
    #[cfg(any(test, debug_assertions))]
    pub fn with_github_api_base(mut self, base: impl Into<String>) -> Self {
        self.github_api_base = base.into();
        self
    }

    #[cfg(test)]
    pub(crate) fn with_restart_lease(mut self, lease: Duration) -> Self {
        self.restart_lease = lease;
        self
    }

    #[cfg(test)]
    pub(crate) fn with_in_docker_override(mut self, in_docker: bool) -> Self {
        self.test_in_docker = Some(in_docker);
        self
    }

    #[cfg(test)]
    pub(crate) fn with_docker_runtime_override(
        mut self,
        runtime: Option<docker::DockerRuntimeInfo>,
    ) -> Self {
        self.test_docker_runtime = Some(runtime);
        self
    }

    #[cfg(test)]
    pub(crate) fn with_native_apply_result(mut self, msg: impl Into<String>) -> Self {
        self.test_native_apply_result = Some(msg.into());
        self
    }

    #[cfg(test)]
    pub(crate) fn with_docker_socket_path(mut self, path: impl Into<String>) -> Self {
        self.docker_socket_path = path.into();
        self
    }

    #[cfg(all(unix, test))]
    pub(crate) fn with_helper_poll_interval(mut self, interval: Duration) -> Self {
        self.helper_poll_interval = interval;
        self
    }

    #[cfg(test)]
    pub(crate) fn advance_test_clock(&self, delta: Duration) {
        let mut offset = self.test_clock_offset.lock();
        *offset += delta;
    }
}
