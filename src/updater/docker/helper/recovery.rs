use crate::updater::docker::rollback::{
    cleanup_failed_replacement, find_untracked_replacement_id, restart_stopped_container,
    rollback_old_container, RollbackTarget,
};
use crate::updater::docker::HelperOutcome;
use anyhow::{bail, Result};

pub(super) async fn recover_stopped_original_container(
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

pub(super) async fn rollback_failed_deployment(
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
