use super::super::helper::{wait_for_container_healthy, HelperTimings};
use super::super::socket::docker_request;
use super::super::HelperOutcome;
use super::cleanup::{cleanup_failed_replacement, cleanup_old_rollback_container};
use super::restore::{restart_stopped_container, rollback_old_container};
use super::RollbackTarget;
use anyhow::{anyhow, bail, Context, Result};
use serde_json::Value;
use std::time::Duration;

fn is_same_container_id(a: &str, b: &str) -> bool {
    let a = a.trim();
    let b = b.trim();
    if a.is_empty() || b.is_empty() {
        return false;
    }
    a == b || (a.len() >= 12 && b.starts_with(a)) || (b.len() >= 12 && a.starts_with(b))
}

pub(in crate::updater::docker) async fn find_untracked_replacement_id(
    socket_path: &str,
    old_container_id: &str,
    orig_name: &str,
    encoded_orig: &str,
) -> Option<String> {
    let resp = match docker_request(
        socket_path,
        "GET",
        &format!("/containers/{}/json", encoded_orig),
        None,
        Duration::from_secs(10),
    )
    .await
    {
        Ok(resp) => resp,
        Err(err) => {
            tracing::warn!(
                component = "docker_updater",
                stage = "reconcile_untracked_replacement",
                container_id = %old_container_id,
                container_name = %orig_name,
                error = %err,
                "Failed to inspect original container name for untracked replacement"
            );
            return None;
        }
    };
    let (st, body) = resp;
    if st == 404 {
        return None;
    }
    if st != 200 {
        tracing::warn!(
            component = "docker_updater",
            stage = "reconcile_untracked_replacement",
            container_id = %old_container_id,
            container_name = %orig_name,
            status = st,
            body = %String::from_utf8_lossy(&body).trim(),
            "Unexpected status inspecting original container name for untracked replacement"
        );
        return None;
    }
    let Ok(inspect) = serde_json::from_slice::<Value>(&body) else {
        tracing::warn!(
            component = "docker_updater",
            stage = "reconcile_untracked_replacement",
            container_id = %old_container_id,
            container_name = %orig_name,
            "Failed to parse inspect JSON while checking for untracked replacement"
        );
        return None;
    };
    let found_id = inspect
        .get("Id")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())?;
    if is_same_container_id(found_id, old_container_id) {
        return None;
    }
    tracing::warn!(
        component = "docker_updater",
        stage = "reconcile_untracked_replacement",
        container_id = %old_container_id,
        container_name = %orig_name,
        untracked_container_id = %found_id,
        "Found untracked replacement container holding original name; scheduling cleanup"
    );
    Some(found_id.to_string())
}

async fn is_replacement_healthy_for_reconcile(
    socket_path: &str,
    replacement_id: &str,
    orig_inspect: &Value,
    new_image: &str,
    timings: HelperTimings,
) -> bool {
    let target_image = new_image.trim();
    let config_image = orig_inspect
        .pointer("/Config/Image")
        .and_then(Value::as_str)
        .map(str::trim);
    let image_id = orig_inspect
        .get("Image")
        .and_then(Value::as_str)
        .map(str::trim);
    if config_image != Some(target_image) && image_id != Some(target_image) {
        return false;
    }

    let running = orig_inspect
        .pointer("/State/Running")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    if !running {
        return false;
    }

    let health_status = orig_inspect
        .pointer("/State/Health/Status")
        .and_then(Value::as_str)
        .unwrap_or("none");
    if health_status == "healthy" {
        return true;
    }
    if health_status == "unhealthy" {
        return false;
    }

    let encoded_replacement_id =
        percent_encoding::utf8_percent_encode(replacement_id, percent_encoding::NON_ALPHANUMERIC)
            .to_string();
    let start_period_ns = orig_inspect
        .pointer("/Config/Healthcheck/StartPeriod")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    wait_for_container_healthy(
        socket_path,
        replacement_id,
        &encoded_replacement_id,
        start_period_ns,
        timings,
    )
    .await
    .is_ok()
}

pub(in crate::updater::docker) async fn reconcile_rollback_container(
    socket_path: &str,
    target: &RollbackTarget<'_>,
    new_image: &str,
    timings: HelperTimings,
) -> Result<HelperOutcome> {
    let encoded_orig =
        percent_encoding::utf8_percent_encode(target.orig_name, percent_encoding::NON_ALPHANUMERIC)
            .to_string();
    tracing::info!(
        component = "docker_updater",
        stage = "reconcile_rollback",
        container_id = %target.container_id,
        rollback_name = %target.rollback_name,
        container_name = %target.orig_name,
        target_image = %new_image,
        "Detected existing rollback container on re-entry; reconciling state"
    );

    let (orig_st, orig_body) = docker_request(
        socket_path,
        "GET",
        &format!("/containers/{}/json", encoded_orig),
        None,
        Duration::from_secs(15),
    )
    .await
    .context("重入恢复时检查原容器名称状态失败")?;

    let mut replacement_to_remove: Option<String> = None;
    if orig_st == 200 {
        let orig_inspect: Value = serde_json::from_slice(&orig_body)
            .context("重入恢复时解析原容器名称 inspect JSON 失败")?;
        let found_id = orig_inspect
            .get("Id")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| anyhow!("重入恢复时原容器名称 inspect 缺少 Id"))?;

        if is_same_container_id(found_id, target.old_full_id)
            || is_same_container_id(found_id, target.container_id)
        {
            restart_stopped_container(socket_path, target.container_id, target.encoded_id).await?;
            tracing::info!(
                component = "docker_updater",
                stage = "reconcile_rollback",
                container_id = %target.container_id,
                recovery_state = "rolled_back",
                "Original container already holds original name and is running"
            );
            return Ok(HelperOutcome::RecoveredRollback(
                "重入恢复确认原容器已恢复运行".to_string(),
            ));
        }

        if is_replacement_healthy_for_reconcile(
            socket_path,
            found_id,
            &orig_inspect,
            new_image,
            timings,
        )
        .await
        {
            cleanup_old_rollback_container(
                socket_path,
                target.container_id,
                target.encoded_id,
                target.rollback_name,
            )
            .await;
            tracing::info!(
                component = "docker_updater",
                stage = "reconcile_rollback",
                container_id = %target.container_id,
                new_container_id = %found_id,
                target_image = %new_image,
                recovery_state = "cutover_completed",
                "Healthy replacement already running on re-entry; cleaned up rollback container"
            );
            return Ok(HelperOutcome::Completed);
        }
        replacement_to_remove = Some(found_id.to_string());
    } else if orig_st != 404 {
        bail!(
            "重入恢复时检查原容器名称 {} 返回异常 (HTTP {}): {}",
            target.orig_name,
            orig_st,
            String::from_utf8_lossy(&orig_body).trim()
        );
    }

    let mut rollback_errors = Vec::new();
    if let Some(bad_id) = replacement_to_remove.as_deref() {
        if let Some(cleanup_err) = cleanup_failed_replacement(socket_path, bad_id).await {
            rollback_errors.push(cleanup_err);
        }
    }
    let outcome = rollback_old_container(
        socket_path,
        target.container_id,
        target.encoded_id,
        &encoded_orig,
    )
    .await;
    outcome.push_errors_into(&mut rollback_errors);
    if rollback_errors.is_empty() && outcome.is_ok() {
        tracing::warn!(
            component = "docker_updater",
            stage = "reconcile_rollback",
            container_id = %target.container_id,
            recovery_state = "rolled_back",
            "Re-entry rollback verified: original container renamed and restarted"
        );
        return Ok(HelperOutcome::RecoveredRollback(
            "重入恢复已自动回滚原容器".to_string(),
        ));
    }

    tracing::error!(
        component = "docker_updater",
        stage = "reconcile_rollback",
        container_id = %target.container_id,
        rename_ok = outcome.rename_error.is_none(),
        start_ok = outcome.start_error.is_none(),
        recovery_state = "rollback_failed",
        errors = %rollback_errors.join("; "),
        "Re-entry rollback failed; retrying if attempts remain"
    );
    bail!(
        "重入回滚原容器失败 (old_id={}): {}",
        target.container_id,
        rollback_errors.join("; ")
    );
}
