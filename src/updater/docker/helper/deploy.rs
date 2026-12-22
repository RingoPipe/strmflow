use super::health::wait_for_container_healthy;
use super::HelperTimings;
use crate::updater::docker::socket::docker_request;
use crate::updater::docker::{RecreateContainerPlan, SecondaryNetworkAttachment};
use anyhow::{anyhow, bail, Context, Result};
use serde_json::{json, Value};
use std::time::Duration;

async fn connect_secondary_networks(
    socket_path: &str,
    new_id: &str,
    secondary_networks: &[SecondaryNetworkAttachment],
) -> Result<()> {
    for attachment in secondary_networks {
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
    Ok(())
}

pub(super) async fn deploy_replacement_container(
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

    connect_secondary_networks(socket_path, &new_id, &plan.secondary_networks).await?;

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
