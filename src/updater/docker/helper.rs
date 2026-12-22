use super::payload::{build_recreate_container_plan, derive_original_name_from_rollback};
use super::rollback::{
    cleanup_failed_replacement, cleanup_old_rollback_container, find_untracked_replacement_id,
    reconcile_rollback_container, restart_stopped_container, rollback_old_container,
    RollbackTarget,
};
use super::socket::docker_request;
use super::{HelperOutcome, RecreateContainerPlan};
use anyhow::{anyhow, bail, Context, Result};
use serde_json::{json, Value};
use std::time::Duration;

const MAX_HEALTH_POLL_BUDGET: Duration = Duration::from_secs(180);
const DEFAULT_HEALTH_POLL_INTERVAL: Duration = Duration::from_millis(1500);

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

pub async fn run_docker_self_update_helper(
    socket_path: &str,
    container_id: &str,
    new_image: &str,
) -> Result<HelperOutcome> {
    run_docker_self_update_helper_with_timings(
        socket_path,
        container_id,
        new_image,
        HelperTimings::default(),
    )
    .await
}

enum StopVerifyError {
    PreStopOrStillRunning(anyhow::Error),
    PostStopInspectFailed(anyhow::Error),
}

async fn recover_stopped_original_container(
    socket_path: &str,
    container_id: &str,
    encoded_id: &str,
    stage: &'static str,
    cause: &str,
) -> Result<HelperOutcome> {
    match restart_stopped_container(socket_path, container_id, encoded_id).await {
        Ok(()) => {
            tracing::warn!(
                component = "docker_updater",
                stage = stage,
                container_id = %container_id,
                recovery_state = "old_container_restarted",
                "Original container restarted after failure"
            );
            Ok(HelperOutcome::RecoveredRollback(format!(
                "{}，已恢复原容器运行",
                cause
            )))
        }
        Err(start_err) => {
            tracing::error!(
                component = "docker_updater",
                stage = stage,
                container_id = %container_id,
                recovery_state = "old_container_stopped",
                error = %start_err,
                "Failed to restart original container after failure; container remains stopped"
            );
            bail!("{}，且恢复原容器运行失败: {}", cause, start_err);
        }
    }
}

async fn rename_old_container_for_rollback(
    socket_path: &str,
    container_id: &str,
    encoded_id: &str,
    rollback_name: &str,
) -> std::result::Result<(), String> {
    let encoded_rb =
        percent_encoding::utf8_percent_encode(rollback_name, percent_encoding::NON_ALPHANUMERIC);
    tracing::info!(
        component = "docker_updater",
        stage = "rename_old_container",
        container_id = %container_id,
        rollback_name = %rollback_name,
        "Renaming stopped container to rollback name"
    );
    match docker_request(
        socket_path,
        "POST",
        &format!("/containers/{}/rename?name={}", encoded_id, encoded_rb),
        None,
        Duration::from_secs(15),
    )
    .await
    {
        Ok((ren_st, ren_body)) if !(200..300).contains(&ren_st) => Err(format!(
            "重命名旧容器失败 (HTTP {}): {}",
            ren_st,
            String::from_utf8_lossy(&ren_body).trim()
        )),
        Err(err) => Err(format!("重命名旧容器请求失败: {}", err)),
        Ok(_) => Ok(()),
    }
}

async fn rollback_failed_deployment(
    socket_path: &str,
    target: &RollbackTarget<'_>,
    encoded_orig: &str,
    created_new_id: Option<&str>,
    deploy_err: anyhow::Error,
) -> Result<HelperOutcome> {
    tracing::error!(
        component = "docker_updater",
        stage = "deploy_replacement",
        container_id = %target.container_id,
        new_container_id = ?created_new_id,
        error = %deploy_err,
        "Replacement container deployment failed; starting rollback"
    );
    let mut rollback_errors = Vec::new();
    let replacement_to_cleanup = match created_new_id {
        Some(new_id) => Some(new_id.to_string()),
        None => {
            find_untracked_replacement_id(
                socket_path,
                target.old_full_id,
                target.orig_name,
                encoded_orig,
            )
            .await
        }
    };
    if let Some(new_id) = replacement_to_cleanup.as_deref() {
        if let Some(cleanup_err) = cleanup_failed_replacement(socket_path, new_id).await {
            rollback_errors.push(cleanup_err);
        }
    }
    let outcome = rollback_old_container(
        socket_path,
        target.container_id,
        target.encoded_id,
        encoded_orig,
    )
    .await;
    outcome.push_errors_into(&mut rollback_errors);
    if rollback_errors.is_empty() && outcome.is_ok() {
        tracing::warn!(
            component = "docker_updater",
            stage = "rollback_old_container",
            container_id = %target.container_id,
            recovery_state = "rolled_back",
            "Rollback verified: original container renamed and restarted"
        );
        return Ok(HelperOutcome::RecoveredRollback(format!(
            "{}，已自动回滚原容器",
            deploy_err
        )));
    }
    tracing::error!(
        component = "docker_updater",
        stage = "rollback_old_container",
        container_id = %target.container_id,
        rename_ok = outcome.rename_error.is_none(),
        start_ok = outcome.start_error.is_none(),
        recovery_state = "rollback_failed",
        errors = %rollback_errors.join("; "),
        "Rollback failed; manual intervention may be required"
    );
    bail!(
        "{}，且自动回滚原容器失败 (old_id={}): {}",
        deploy_err,
        target.container_id,
        rollback_errors.join("; ")
    );
}

async fn inspect_target_container(
    socket_path: &str,
    container_id: &str,
    encoded_id: &str,
    new_image: &str,
) -> Result<Value> {
    tracing::info!(
        component = "docker_updater",
        stage = "inspect_target",
        container_id = %container_id,
        target_image = %new_image,
        "Inspecting target container before self-update"
    );
    let (st, body) = docker_request(
        socket_path,
        "GET",
        &format!("/containers/{}/json", encoded_id),
        None,
        Duration::from_secs(15),
    )
    .await?;
    if st != 200 {
        bail!("辅助容器读取目标容器配置失败 (HTTP {})", st);
    }
    Ok(serde_json::from_slice(&body)?)
}

pub(crate) async fn run_docker_self_update_helper_with_timings(
    socket_path: &str,
    container_id: &str,
    new_image: &str,
    timings: HelperTimings,
) -> Result<HelperOutcome> {
    let encoded_id =
        percent_encoding::utf8_percent_encode(container_id, percent_encoding::NON_ALPHANUMERIC)
            .to_string();
    let inspect =
        inspect_target_container(socket_path, container_id, &encoded_id, new_image).await?;
    let old_full_id = inspect
        .get("Id")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(container_id);
    let current_name = inspect
        .get("Name")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .trim_start_matches('/');
    if let Some(orig_name) = derive_original_name_from_rollback(current_name) {
        let target = RollbackTarget {
            container_id,
            old_full_id,
            encoded_id: &encoded_id,
            rollback_name: current_name,
            orig_name,
        };
        return reconcile_rollback_container(socket_path, &target, new_image, timings).await;
    }

    let plan = build_recreate_container_plan(&inspect, new_image)?;
    tracing::info!(
        component = "docker_updater",
        stage = "inspect_target",
        container_id = %container_id,
        container_name = %plan.container_name,
        secondary_networks = plan.secondary_networks.len(),
        "Built replacement container plan"
    );

    // Wait briefly so the HTTP response to the Web UI flushes before stopping the old container.
    if !timings.pre_stop_delay.is_zero() {
        tokio::time::sleep(timings.pre_stop_delay).await;
    }

    if let Err(stop_err) = stop_and_verify_container(
        socket_path,
        container_id,
        &encoded_id,
        timings.stop_inspect_timeout,
    )
    .await
    {
        return match stop_err {
            StopVerifyError::PreStopOrStillRunning(err) => {
                Ok(HelperOutcome::Aborted(err.to_string()))
            }
            StopVerifyError::PostStopInspectFailed(inspect_err) => {
                tracing::error!(
                    component = "docker_updater",
                    stage = "stop_old_container",
                    container_id = %container_id,
                    error = %inspect_err,
                    "Post-stop inspection failed; attempting to restart original container"
                );
                recover_stopped_original_container(
                    socket_path,
                    container_id,
                    &encoded_id,
                    "stop_inspect_failure_recovery",
                    &inspect_err.to_string(),
                )
                .await
            }
        };
    }

    let rollback_name = format!(
        "{}-rollback-{}",
        plan.container_name,
        uuid::Uuid::new_v4().simple()
    );
    if let Err(ren_err) =
        rename_old_container_for_rollback(socket_path, container_id, &encoded_id, &rollback_name)
            .await
    {
        tracing::error!(
            component = "docker_updater",
            stage = "rename_old_container",
            container_id = %container_id,
            rollback_name = %rollback_name,
            error = %ren_err,
            "Failed to rename old container; attempting to restart original container"
        );
        return recover_stopped_original_container(
            socket_path,
            container_id,
            &encoded_id,
            "rename_failure_recovery",
            &ren_err,
        )
        .await;
    }

    let encoded_orig = percent_encoding::utf8_percent_encode(
        &plan.container_name,
        percent_encoding::NON_ALPHANUMERIC,
    )
    .to_string();
    let mut created_new_id: Option<String> = None;
    let deploy_res = deploy_replacement_container(
        socket_path,
        &encoded_orig,
        &plan,
        timings,
        &mut created_new_id,
    )
    .await;

    if let Err(err) = deploy_res {
        let target = RollbackTarget {
            container_id,
            old_full_id,
            encoded_id: &encoded_id,
            rollback_name: &rollback_name,
            orig_name: &plan.container_name,
        };
        return rollback_failed_deployment(
            socket_path,
            &target,
            &encoded_orig,
            created_new_id.as_deref(),
            err,
        )
        .await;
    }

    cleanup_old_rollback_container(socket_path, container_id, &encoded_id, &rollback_name).await;
    tracing::info!(
        component = "docker_updater",
        stage = "complete",
        container_id = %container_id,
        new_container_id = ?created_new_id,
        target_image = %new_image,
        "Docker self-update cutover completed"
    );
    Ok(HelperOutcome::Completed)
}

async fn stop_and_verify_container(
    socket_path: &str,
    container_id: &str,
    encoded_id: &str,
    inspect_timeout: Duration,
) -> std::result::Result<(), StopVerifyError> {
    tracing::info!(
        component = "docker_updater",
        stage = "stop_old_container",
        container_id = %container_id,
        "Stopping old container"
    );
    let (stop_st, stop_body) = docker_request(
        socket_path,
        "POST",
        &format!("/containers/{}/stop?t=25", encoded_id),
        None,
        Duration::from_secs(40),
    )
    .await
    .context("停止旧容器请求失败")
    .map_err(StopVerifyError::PreStopOrStillRunning)?;
    if !(200..300).contains(&stop_st) && stop_st != 304 {
        return Err(StopVerifyError::PreStopOrStillRunning(anyhow!(
            "停止旧容器失败 (HTTP {}): {}",
            stop_st,
            String::from_utf8_lossy(&stop_body).trim()
        )));
    }

    let (inspect_st, inspect_body) = docker_request(
        socket_path,
        "GET",
        &format!("/containers/{}/json", encoded_id),
        None,
        inspect_timeout,
    )
    .await
    .context("停止后检查旧容器状态失败")
    .map_err(StopVerifyError::PostStopInspectFailed)?;
    if inspect_st != 200 {
        return Err(StopVerifyError::PostStopInspectFailed(anyhow!(
            "停止后检查旧容器状态返回异常 (HTTP {}): {}",
            inspect_st,
            String::from_utf8_lossy(&inspect_body).trim()
        )));
    }
    let state_json: Value = serde_json::from_slice(&inspect_body)
        .context("解析停止后旧容器状态 JSON 失败")
        .map_err(StopVerifyError::PostStopInspectFailed)?;
    let running = state_json
        .pointer("/State/Running")
        .and_then(Value::as_bool);
    match running {
        Some(false) => {}
        Some(true) => {
            return Err(StopVerifyError::PreStopOrStillRunning(anyhow!(
                "停止旧容器后 State.Running 仍为 Some(true)，已中止更新以避免容器重复运行"
            )));
        }
        None => {
            return Err(StopVerifyError::PostStopInspectFailed(anyhow!(
                "停止旧容器后 State.Running 仍为 None，无法确认旧容器状态"
            )));
        }
    }
    tracing::info!(
        component = "docker_updater",
        stage = "stop_old_container",
        container_id = %container_id,
        stop_status = stop_st,
        "Verified old container is stopped"
    );
    Ok(())
}

async fn deploy_replacement_container(
    socket_path: &str,
    encoded_orig: &str,
    plan: &RecreateContainerPlan,
    timings: HelperTimings,
    created_new_id: &mut Option<String>,
) -> Result<()> {
    let (c_st, c_body) = docker_request(
        socket_path,
        "POST",
        &format!("/containers/create?name={}", encoded_orig),
        Some(&plan.create_payload),
        timings.create_timeout,
    )
    .await
    .context("创建新容器请求失败")?;
    if !(200..300).contains(&c_st) {
        bail!(
            "创建新容器失败 (HTTP {}): {}",
            c_st,
            String::from_utf8_lossy(&c_body).trim()
        );
    }

    let created: Value = serde_json::from_slice(&c_body).context("解析新容器创建响应 JSON 失败")?;
    let new_id = created
        .get("Id")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| anyhow!("创建新容器未返回 Id"))?
        .to_string();
    *created_new_id = Some(new_id.clone());
    tracing::info!(
        component = "docker_updater",
        stage = "create_new_container",
        container_name = %plan.container_name,
        new_container_id = %new_id,
        "Created replacement container"
    );

    for attachment in &plan.secondary_networks {
        let encoded_net = percent_encoding::utf8_percent_encode(
            &attachment.network_name,
            percent_encoding::NON_ALPHANUMERIC,
        )
        .to_string();
        let connect_payload = json!({
            "Container": new_id,
            "EndpointConfig": attachment.endpoint_config,
        });
        let (conn_st, conn_body) = docker_request(
            socket_path,
            "POST",
            &format!("/networks/{}/connect", encoded_net),
            Some(&connect_payload),
            Duration::from_secs(15),
        )
        .await
        .with_context(|| format!("挂载附加网络 {} 请求失败", attachment.network_name))?;
        if !(200..300).contains(&conn_st) {
            bail!(
                "挂载附加网络 {} 失败 (HTTP {}): {}",
                attachment.network_name,
                conn_st,
                String::from_utf8_lossy(&conn_body).trim()
            );
        }
        tracing::info!(
            component = "docker_updater",
            stage = "connect_secondary_networks",
            new_container_id = %new_id,
            network = %attachment.network_name,
            "Connected replacement container to secondary network"
        );
    }

    let encoded_new_id =
        percent_encoding::utf8_percent_encode(&new_id, percent_encoding::NON_ALPHANUMERIC)
            .to_string();
    let (s_st, s_body) = docker_request(
        socket_path,
        "POST",
        &format!("/containers/{}/start", encoded_new_id),
        None,
        Duration::from_secs(30),
    )
    .await
    .context("启动新容器请求失败")?;
    if !(200..300).contains(&s_st) {
        bail!(
            "启动新容器失败 (HTTP {}): {}",
            s_st,
            String::from_utf8_lossy(&s_body).trim()
        );
    }
    tracing::info!(
        component = "docker_updater",
        stage = "start_new_container",
        new_container_id = %new_id,
        status = s_st,
        "Started replacement container; polling health status"
    );

    let start_period_ns = plan
        .create_payload
        .pointer("/Healthcheck/StartPeriod")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    wait_for_container_healthy(
        socket_path,
        &new_id,
        &encoded_new_id,
        start_period_ns,
        timings,
    )
    .await
}

pub(super) async fn wait_for_container_healthy(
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
