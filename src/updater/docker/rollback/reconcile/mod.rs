mod health;
mod inspect;

pub(in crate::updater::docker) use inspect::find_untracked_replacement_id;

use self::health::is_replacement_healthy_for_reconcile;
use self::inspect::{extract_container_id, is_same_container_id};
use super::super::helper::HelperTimings;
use super::super::socket::docker_request;
use super::super::HelperOutcome;
use super::cleanup::{cleanup_failed_replacement, cleanup_old_rollback_container};
use super::restore::{restart_stopped_container, rollback_old_container};
use super::RollbackTarget;
use anyhow::{anyhow, bail, Context, Result};
use serde_json::Value;
use std::time::Duration;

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
        let found_id = extract_container_id(&orig_inspect)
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

    execute_reentry_rollback(
        socket_path,
        target,
        &encoded_orig,
        replacement_to_remove.as_deref(),
    )
    .await
}

async fn execute_reentry_rollback(
    socket_path: &str,
    target: &RollbackTarget<'_>,
    encoded_orig: &str,
    replacement_to_remove: Option<&str>,
) -> Result<HelperOutcome> {
    let mut rollback_errors = Vec::new();
    if let Some(bad_id) = replacement_to_remove {
        if let Some(cleanup_err) = cleanup_failed_replacement(socket_path, bad_id).await {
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
