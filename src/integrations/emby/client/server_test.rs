use super::EmbyClient;
use crate::integrations::emby_dashboard::parse_virtual_folders;
use crate::integrations::http::{
    drain_and_discard, outcome_for_body_error, read_bounded_json, read_bounded_text,
    IntegrationOutcome, MAX_CONTROL_RESPONSE_BYTES, MAX_DRAIN_BYTES, MAX_JSON_RESPONSE_BYTES,
};
use crate::integrations::IntegrationDispatcher;
use crate::models::{EmbyLibraryBrief, EmbyServerConfig};
use crate::outbound::truncate_body_for_log;
use anyhow::{bail, Result};
use serde::{Deserialize, Serialize};
use std::time::Duration;

const EMBY_TEST_REQUEST_TIMEOUT: Duration = Duration::from_secs(15);

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EmbyTestResult {
    pub server_name: String,
    pub version: String,
    pub operating_system: String,
    pub libraries: Vec<EmbyLibraryBrief>,
}

async fn fetch_system_info(
    client: &EmbyClient<'_>,
    server_name_for_log: &str,
) -> Result<serde_json::Value> {
    let (info_resp, mut info_pending) = client
        .get("/emby/System/Info", &[], Some(EMBY_TEST_REQUEST_TIMEOUT))
        .await?;
    let info_status = info_resp.status();
    if !info_status.is_success() {
        let txt = read_bounded_text(info_resp, MAX_CONTROL_RESPONSE_BYTES)
            .await
            .unwrap_or_default();
        tracing::warn!(
            server_name = %server_name_for_log,
            status = info_status.as_u16(),
            body_snippet = %truncate_body_for_log(&txt, 256),
            "Emby System/Info test returned non-success status"
        );
        bail!("连接 Emby 失败 (HTTP {})", info_status.as_u16());
    }
    match read_bounded_json(info_resp, MAX_JSON_RESPONSE_BYTES).await {
        Ok(val) => {
            if let Some(m) = info_pending.take() {
                m.record(IntegrationOutcome::Success);
            }
            Ok(val)
        }
        Err(err) => {
            if let Some(m) = info_pending.take() {
                m.record(outcome_for_body_error(&err));
            }
            Err(err)
        }
    }
}

async fn fetch_virtual_folders(client: &EmbyClient<'_>) -> Vec<EmbyLibraryBrief> {
    match client
        .get(
            "/emby/Library/VirtualFolders",
            &[],
            Some(EMBY_TEST_REQUEST_TIMEOUT),
        )
        .await
    {
        Ok((vf_resp, mut vf_pending)) if vf_resp.status().is_success() => {
            match read_bounded_json::<Vec<serde_json::Value>>(vf_resp, MAX_JSON_RESPONSE_BYTES)
                .await
            {
                Ok(arr) => {
                    if let Some(m) = vf_pending.take() {
                        m.record(IntegrationOutcome::Success);
                    }
                    parse_virtual_folders(arr).0
                }
                Err(err) => {
                    if let Some(m) = vf_pending.take() {
                        m.record(outcome_for_body_error(&err));
                    }
                    Vec::new()
                }
            }
        }
        Ok((vf_resp, _)) => {
            drain_and_discard(vf_resp, MAX_DRAIN_BYTES).await;
            Vec::new()
        }
        Err(_) => Vec::new(),
    }
}

pub(in crate::integrations) async fn test_emby_server(
    dispatcher: &IntegrationDispatcher,
    srv: &EmbyServerConfig,
) -> Result<EmbyTestResult> {
    let client = EmbyClient::from_server(dispatcher, srv);
    if client.base.is_empty() || client.api_key.is_empty() {
        bail!("请先填写 {} 地址与 API Key", srv.server_type.display_name());
    }
    let info = fetch_system_info(&client, &srv.name).await?;
    let server_name = info
        .get("ServerName")
        .and_then(|v| v.as_str())
        .unwrap_or(srv.server_type.display_name())
        .to_string();
    let version = info
        .get("Version")
        .and_then(|v| v.as_str())
        .unwrap_or_default()
        .to_string();
    let operating_system = info
        .get("OperatingSystemDisplayName")
        .or_else(|| info.get("OperatingSystem"))
        .and_then(|v| v.as_str())
        .unwrap_or_default()
        .to_string();
    let libraries = fetch_virtual_folders(&client).await;

    Ok(EmbyTestResult {
        server_name,
        version,
        operating_system,
        libraries,
    })
}
