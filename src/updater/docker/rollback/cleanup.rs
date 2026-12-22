use super::super::socket::docker_request;
use std::time::Duration;

pub(in crate::updater::docker) async fn cleanup_failed_replacement(
    socket_path: &str,
    new_id: &str,
) -> Option<String> {
    let encoded_new_id =
        percent_encoding::utf8_percent_encode(new_id, percent_encoding::NON_ALPHANUMERIC)
            .to_string();
    match docker_request(
        socket_path,
        "DELETE",
        &format!("/containers/{}?force=true", encoded_new_id),
        None,
        Duration::from_secs(15),
    )
    .await
    {
        Ok((del_st, _)) if (200..300).contains(&del_st) || del_st == 404 => {
            tracing::info!(
                component = "docker_updater",
                stage = "cleanup_failed_replacement",
                new_container_id = %new_id,
                status = del_st,
                "Removed failed replacement container before rollback"
            );
            None
        }
        Ok((del_st, del_body)) => {
            let body_text = String::from_utf8_lossy(&del_body).trim().to_string();
            tracing::error!(
                component = "docker_updater",
                stage = "cleanup_failed_replacement",
                new_container_id = %new_id,
                status = del_st,
                body = %body_text,
                "Failed to delete failed replacement container before rollback"
            );
            Some(format!(
                "删除失败的新容器 {} 失败 (HTTP {}): {}",
                new_id, del_st, body_text
            ))
        }
        Err(del_err) => {
            tracing::error!(
                component = "docker_updater",
                stage = "cleanup_failed_replacement",
                new_container_id = %new_id,
                error = %del_err,
                "Failed to request deletion of failed replacement container before rollback"
            );
            Some(format!("删除失败的新容器 {} 请求失败: {}", new_id, del_err))
        }
    }
}

pub(in crate::updater::docker) async fn cleanup_old_rollback_container(
    socket_path: &str,
    container_id: &str,
    encoded_id: &str,
    rollback_name: &str,
) {
    match docker_request(
        socket_path,
        "DELETE",
        &format!("/containers/{}?force=true", encoded_id),
        None,
        Duration::from_secs(15),
    )
    .await
    {
        Ok((del_st, _)) if (200..300).contains(&del_st) || del_st == 404 => {
            tracing::info!(
                component = "docker_updater",
                stage = "cleanup_old_container",
                container_id = %container_id,
                rollback_name = %rollback_name,
                status = del_st,
                "Removed old rollback container after cutover"
            );
        }
        Ok((del_st, del_body)) => {
            tracing::warn!(
                component = "docker_updater",
                stage = "cleanup_old_container",
                container_id = %container_id,
                rollback_name = %rollback_name,
                status = del_st,
                body = %String::from_utf8_lossy(&del_body).trim(),
                "Failed to remove old rollback container after cutover; manual cleanup may be required"
            );
        }
        Err(del_err) => {
            tracing::warn!(
                component = "docker_updater",
                stage = "cleanup_old_container",
                container_id = %container_id,
                rollback_name = %rollback_name,
                error = %del_err,
                "Failed to request removal of old rollback container after cutover; manual cleanup may be required"
            );
        }
    }
}
