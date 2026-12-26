use super::HelperTimings;
use crate::updater::docker::socket::docker_request;
use anyhow::{bail, Result};
use serde_json::Value;
use std::time::Duration;

const MAX_HEALTH_POLL_BUDGET: Duration = Duration::from_secs(180);
const DEFAULT_HEALTH_POLL_INTERVAL: Duration = Duration::from_millis(1500);

pub(in crate::updater::docker) async fn wait_for_container_healthy(
    socket_path: &str,
    new_id: &str,
    encoded_new_id: &str,
    initial_start_period_ns: u64,
    timings: HelperTimings,
) -> Result<()> {
    // Verify the replacement container stays running and passes healthcheck when configured.
    // Extend polling up to MAX_HEALTH_POLL_BUDGET when Config.Healthcheck.StartPeriod is set
    // and the container remains running in the "starting" state.
    let required_running_checks = timings.no_healthcheck_consecutive_checks.max(1);
    let base_attempts = timings.health_max_attempts;
    let mut start_period_ns = initial_start_period_ns;
    let mut max_attempts = base_attempts;
    let mut consecutive_running = 0usize;
    let mut healthy = false;
    let mut attempt = 0usize;
    while attempt < max_attempts {
        attempt += 1;
        if !timings.health_poll_interval.is_zero() {
            tokio::time::sleep(timings.health_poll_interval).await;
        }
        let Ok((i_st, i_body)) = docker_request(
            socket_path,
            "GET",
            &format!("/containers/{}/json", encoded_new_id),
            None,
            Duration::from_secs(10),
        )
        .await
        else {
            consecutive_running = 0;
            if attempt >= base_attempts {
                break;
            }
            continue;
        };
        if i_st != 200 {
            consecutive_running = 0;
            if attempt >= base_attempts {
                break;
            }
            continue;
        }
        let Ok(v) = serde_json::from_slice::<Value>(&i_body) else {
            consecutive_running = 0;
            if attempt >= base_attempts {
                break;
            }
            continue;
        };
        if let Some(sp) = v
            .pointer("/Config/Healthcheck/StartPeriod")
            .and_then(Value::as_u64)
            .filter(|&ns| ns > 0)
        {
            start_period_ns = sp;
        }
        let running = v
            .pointer("/State/Running")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        if !running {
            break;
        }
        let health_status = v
            .pointer("/State/Health/Status")
            .and_then(Value::as_str)
            .unwrap_or("none");
        if health_status == "healthy" {
            healthy = true;
            break;
        }
        if health_status == "none" {
            consecutive_running += 1;
            if consecutive_running >= required_running_checks {
                healthy = true;
                break;
            }
            if attempt >= base_attempts {
                break;
            }
            continue;
        }
        if health_status == "unhealthy" {
            break;
        }
        if health_status == "starting" && start_period_ns > 0 {
            max_attempts = compute_start_period_attempts(timings, start_period_ns);
        } else if attempt >= base_attempts {
            break;
        }
    }

    if !healthy {
        tracing::error!(
            component = "docker_updater",
            stage = "health_check",
            new_container_id = %new_id,
            attempts = attempt,
            "Replacement container failed startup health verification"
        );
        bail!("新容器未通过启动健康检查");
    }
    tracing::info!(
        component = "docker_updater",
        stage = "health_check",
        new_container_id = %new_id,
        attempts = attempt,
        "Replacement container passed startup health verification"
    );
    Ok(())
}

fn compute_start_period_attempts(timings: HelperTimings, start_period_ns: u64) -> usize {
    if start_period_ns == 0 {
        return timings.health_max_attempts;
    }
    let step = if timings.health_poll_interval.is_zero() {
        DEFAULT_HEALTH_POLL_INTERVAL
    } else {
        timings.health_poll_interval
    };
    let base_budget =
        step.saturating_mul(timings.health_max_attempts.min(u32::MAX as usize) as u32);
    let extended_budget = base_budget
        .saturating_add(Duration::from_nanos(start_period_ns))
        .min(MAX_HEALTH_POLL_BUDGET);
    let step_nanos = step.as_nanos().max(1);
    let extended_attempts = extended_budget.as_nanos().div_ceil(step_nanos) as usize;
    extended_attempts.max(timings.health_max_attempts)
}

#[cfg(test)]
mod tests {
    use super::{compute_start_period_attempts, HelperTimings, MAX_HEALTH_POLL_BUDGET};
    use std::time::Duration;

    #[test]
    fn compute_start_period_attempts_handles_zero_and_caps_budget() {
        let timings = HelperTimings {
            pre_stop_delay: Duration::ZERO,
            health_poll_interval: Duration::from_secs(2),
            health_max_attempts: 5,
            no_healthcheck_consecutive_checks: 1,
            create_timeout: Duration::from_secs(5),
            stop_inspect_timeout: Duration::from_secs(5),
        };
        assert_eq!(compute_start_period_attempts(timings, 0), 5);
        assert_eq!(
            compute_start_period_attempts(timings, Duration::from_secs(10).as_nanos() as u64),
            10
        );
        // Huge start period must cap total poll budget at MAX_HEALTH_POLL_BUDGET (180s / 2s = 90).
        assert_eq!(
            compute_start_period_attempts(timings, Duration::from_secs(600).as_nanos() as u64),
            (MAX_HEALTH_POLL_BUDGET.as_secs() / 2) as usize
        );

        let zero_interval = HelperTimings {
            health_poll_interval: Duration::ZERO,
            health_max_attempts: 3,
            ..timings
        };
        assert!(
            compute_start_period_attempts(zero_interval, Duration::from_secs(6).as_nanos() as u64)
                >= 3
        );
    }
}
