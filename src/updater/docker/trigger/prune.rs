use crate::updater::docker::socket::docker_request;
use anyhow::{bail, Result};
use serde_json::Value;
use std::time::Duration;

const MAX_RETAINED_EXITED_HELPERS: usize = 3;

const STALE_CREATED_HELPER_GRACE_SECS: i64 = 30;

pub(super) async fn guard_and_prune_helper_containers(socket_path: &str) -> Result<()> {
    let (list_st, list_body) = match docker_request(
        socket_path,
        "GET",
        "/containers/json?all=1",
        None,
        Duration::from_secs(10),
    )
    .await
    {
        Ok(resp) => resp,
        Err(err) => {
            tracing::warn!(
                component = "docker_updater",
                stage = "list_helpers",
                error = %err,
                "Failed to list existing updater helper containers; continuing self-update"
            );
            return Ok(());
        }
    };
    if list_st != 200 {
        tracing::warn!(
            component = "docker_updater",
            stage = "list_helpers",
            status = list_st,
            body = %String::from_utf8_lossy(&list_body).trim(),
            "Docker returned non-200 while listing updater helper containers; continuing self-update"
        );
        return Ok(());
    }
    let Ok(Value::Array(items)) = serde_json::from_slice::<Value>(&list_body) else {
        tracing::warn!(
            component = "docker_updater",
            stage = "list_helpers",
            "Failed to parse updater helper container list JSON; continuing self-update"
        );
        return Ok(());
    };

    let now_secs = chrono::Utc::now().timestamp();
    let mut exited_helpers: Vec<(i64, String)> = Vec::new();
    let mut stale_created_helpers: Vec<String> = Vec::new();
    for item in &items {
        let is_helper = item
            .get("Names")
            .and_then(Value::as_array)
            .is_some_and(|names| {
                names.iter().any(|n| {
                    n.as_str()
                        .is_some_and(|s| s.trim_start_matches('/').starts_with("strmflow-updater-"))
                })
            });
        if !is_helper {
            continue;
        }
        let state = item
            .get("State")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_ascii_lowercase();
        let helper_id = item
            .get("Id")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let created = item.get("Created").and_then(Value::as_i64).unwrap_or(0);
        if matches!(state.as_str(), "exited" | "dead") {
            if let Some(stale_id) = helper_id {
                exited_helpers.push((created, stale_id.to_string()));
            }
        } else if state == "created" {
            let is_fresh =
                created > 0 && now_secs.saturating_sub(created) < STALE_CREATED_HELPER_GRACE_SECS;
            if is_fresh {
                bail!("上一次自更新助手仍在收尾健康检查，请等待约 15-30 秒后再触发");
            }
            if let Some(stale_id) = helper_id {
                stale_created_helpers.push(stale_id.to_string());
            }
        } else if state != "removing" {
            bail!("上一次自更新助手仍在收尾健康检查，请等待约 15-30 秒后再触发");
        }
    }

    // Retain the newest exited helper containers for post-mortem `docker logs` inspection.
    exited_helpers.sort_by_key(|a| std::cmp::Reverse(a.0));
    let to_prune = stale_created_helpers.into_iter().chain(
        exited_helpers
            .into_iter()
            .skip(MAX_RETAINED_EXITED_HELPERS)
            .map(|(_, stale_id)| stale_id),
    );
    for stale_id in to_prune {
        let encoded_stale_id =
            percent_encoding::utf8_percent_encode(&stale_id, percent_encoding::NON_ALPHANUMERIC);
        match docker_request(
            socket_path,
            "DELETE",
            &format!("/containers/{}?force=true", encoded_stale_id),
            None,
            Duration::from_secs(10),
        )
        .await
        {
            Ok((del_st, _)) if (200..300).contains(&del_st) || del_st == 404 => {
                tracing::info!(
                    component = "docker_updater",
                    stage = "prune_exited_helpers",
                    helper_id = %stale_id,
                    status = del_st,
                    "Pruned stale updater helper container"
                );
            }
            Ok((del_st, del_body)) => {
                tracing::warn!(
                    component = "docker_updater",
                    stage = "prune_exited_helpers",
                    helper_id = %stale_id,
                    status = del_st,
                    body = %String::from_utf8_lossy(&del_body).trim(),
                    "Failed to prune stale updater helper container; continuing self-update"
                );
            }
            Err(err) => {
                tracing::warn!(
                    component = "docker_updater",
                    stage = "prune_exited_helpers",
                    helper_id = %stale_id,
                    error = %err,
                    "Failed to request pruning of stale updater helper container; continuing self-update"
                );
            }
        }
    }
    Ok(())
}
