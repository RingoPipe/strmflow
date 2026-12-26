use super::deploy::deploy_replacement_container;
use super::lifecycle::{
    rename_old_container_for_rollback, stop_and_verify_container, StopVerifyError,
};
use super::recovery::{recover_stopped_original_container, rollback_failed_deployment};
use super::HelperTimings;
use crate::updater::docker::payload::{
    build_recreate_container_plan, derive_original_name_from_rollback,
};
use crate::updater::docker::rollback::{
    cleanup_old_rollback_container, reconcile_rollback_container, RollbackTarget,
};
use crate::updater::docker::socket::docker_request;
use crate::updater::docker::HelperOutcome;
use anyhow::{bail, Result};
use serde_json::Value;
use std::time::Duration;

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
    // Serialize helper tests so sibling NoSubscriber tests cannot lazily register
    // rollback/recovery callsites with Interest::never() mid-test.
    #[cfg(test)]
    let _helper_test_guard = {
        static HELPER_TEST_LOCK: std::sync::LazyLock<tokio::sync::Mutex<()>> =
            std::sync::LazyLock::new(|| tokio::sync::Mutex::new(()));
        let guard = HELPER_TEST_LOCK.lock().await;
        tracing::callsite::rebuild_interest_cache();
        guard
    };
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
