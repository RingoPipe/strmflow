mod cutover;
mod deploy;
mod health;
mod lifecycle;
mod recovery;

use std::time::Duration;

#[derive(Debug, Clone, Copy)]
pub(crate) struct HelperTimings {
    pub pre_stop_delay: Duration,
    pub health_poll_interval: Duration,
    pub health_max_attempts: usize,
    pub no_healthcheck_consecutive_checks: usize,
    pub stop_inspect_timeout: Duration,
    pub create_timeout: Duration,
}

impl Default for HelperTimings {
    fn default() -> Self {
        Self {
            pre_stop_delay: Duration::from_millis(1200),
            health_poll_interval: Duration::from_millis(1500),
            health_max_attempts: 40,
            no_healthcheck_consecutive_checks: 3,
            stop_inspect_timeout: Duration::from_secs(15),
            create_timeout: Duration::from_secs(30),
        }
    }
}

pub use cutover::run_docker_self_update_helper;
#[cfg(test)]
pub(crate) use cutover::run_docker_self_update_helper_with_timings;
pub(super) use health::wait_for_container_healthy;
