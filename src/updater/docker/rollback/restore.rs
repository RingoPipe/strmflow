use super::super::socket::docker_request;
use super::RollbackOutcome;
use anyhow::{bail, Context, Result};
use std::time::Duration;

pub(in crate::updater::docker) async fn restart_stopped_container(
    socket_path: &str,
    container_id: &str,
    encoded_id: &str,
) -> Result<()> {
    let (st, body) = docker_request(
        socket_path,
        "POST",
        &format!("/containers/{}/start", encoded_id),
        None,
        Duration::from_secs(20),
    )
    .await
    .context("启动原容器请求失败")?;
    if !(200..300).contains(&st) && st != 304 {
        let body_text = String::from_utf8_lossy(&body).trim().to_string();
        tracing::error!(
            component = "docker_updater",
            stage = "rollback_start",
            container_id = %container_id,
            status = st,
            body = %body_text,
            "Failed to restart original container"
        );
        bail!("启动原容器失败 (HTTP {}): {}", st, body_text);
    }
    tracing::info!(
        component = "docker_updater",
        stage = "rollback_start",
        container_id = %container_id,
        status = st,
        "Restarted original container"
    );
    Ok(())
}

pub(in crate::updater::docker) async fn rollback_old_container(
    socket_path: &str,
    container_id: &str,
    encoded_old_id: &str,
    encoded_orig: &str,
) -> RollbackOutcome {
    let mut outcome = RollbackOutcome::default();
    match docker_request(
        socket_path,
        "POST",
        &format!(
            "/containers/{}/rename?name={}",
            encoded_old_id, encoded_orig
        ),
        None,
        Duration::from_secs(15),
    )
    .await
    {
        Ok((st, body)) if !(200..300).contains(&st) => {
            let body_text = String::from_utf8_lossy(&body).trim().to_string();
            tracing::error!(
                component = "docker_updater",
                stage = "rollback_rename",
                container_id = %container_id,
                status = st,
                body = %body_text,
                "Failed to restore original container name during rollback"
            );
            outcome.rename_error = Some(format!("恢复原容器名称失败 (HTTP {}): {}", st, body_text));
        }
        Err(err) => {
            tracing::error!(
                component = "docker_updater",
                stage = "rollback_rename",
                container_id = %container_id,
                error = %err,
                "Failed to request container rename during rollback"
            );
            outcome.rename_error = Some(format!("恢复原容器名称请求失败: {}", err));
        }
        Ok((st, _)) => {
            tracing::info!(
                component = "docker_updater",
                stage = "rollback_rename",
                container_id = %container_id,
                status = st,
                "Restored original container name during rollback"
            );
        }
    }

    if let Err(err) = restart_stopped_container(socket_path, container_id, encoded_old_id).await {
        outcome.start_error = Some(err.to_string());
    }

    outcome
}
