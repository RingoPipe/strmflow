use crate::models::{EmbyLibraryBrief, EmbyServerConfig};
use crate::outbound::truncate_body_for_log;
use anyhow::{bail, Result};
use serde::{Deserialize, Serialize};
use std::time::Duration;

use super::super::emby_dashboard::parse_virtual_folders;
use super::super::http::{
    drain_and_discard, join_url, normalize_base_url, outcome_for_body_error, read_bounded_json,
    read_bounded_text, send_measured_deferred, validate_target_url, IntegrationOutcome,
    IntegrationTarget, PendingMeasurement, MAX_CONTROL_RESPONSE_BYTES, MAX_DRAIN_BYTES,
    MAX_JSON_RESPONSE_BYTES,
};
use super::super::IntegrationDispatcher;

pub(in crate::integrations) const MAX_CONCURRENT_EMBY_SERVERS: usize = 8;
pub(super) const EMBY_POST_TIMEOUT: Duration = Duration::from_secs(20);
pub(super) const EMBY_ITEMS_QUERY_TIMEOUT: Duration = Duration::from_secs(20);
pub(super) const EMBY_SYNC_MEDIA_INFO_TIMEOUT: Duration = Duration::from_secs(30);

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EmbyTestResult {
    pub server_name: String,
    pub version: String,
    pub operating_system: String,
    pub libraries: Vec<EmbyLibraryBrief>,
}

pub(in crate::integrations) struct EmbyClient<'a> {
    pub(super) dispatcher: &'a IntegrationDispatcher,
    pub(super) server_id: &'a str,
    pub(super) base: &'a str,
    pub(super) api_key: &'a str,
}

impl<'a> EmbyClient<'a> {
    pub(in crate::integrations) fn from_server(
        dispatcher: &'a IntegrationDispatcher,
        srv: &'a EmbyServerConfig,
    ) -> Self {
        Self {
            dispatcher,
            server_id: srv.id.trim(),
            base: normalize_base_url(&srv.host),
            api_key: srv.api_key.trim(),
        }
    }

    pub(in crate::integrations) fn base(&self) -> &'a str {
        self.base
    }

    pub(in crate::integrations) fn validated_url(&self, path: &str) -> Result<String> {
        let url = join_url(self.base, path);
        validate_target_url(self.dispatcher, IntegrationTarget::Emby, &url)?;
        Ok(url)
    }

    pub(in crate::integrations) async fn get(
        &self,
        path: &str,
        extra_query: &[(&str, &str)],
        timeout: Option<Duration>,
    ) -> Result<(reqwest::Response, Option<PendingMeasurement>)> {
        let url = self.validated_url(path)?;
        let mut req = self
            .dispatcher
            .lan_client
            .get(&url)
            .query(&[("api_key", self.api_key)]);
        if !extra_query.is_empty() {
            req = req.query(extra_query);
        }
        if let Some(t) = timeout {
            req = req.timeout(t);
        }
        Ok(send_measured_deferred(IntegrationTarget::Emby, req)
            .await
            .map_err(|e| e.without_url())?)
    }

    pub(in crate::integrations) async fn get_json_opt<T: serde::de::DeserializeOwned>(
        &self,
        path: &str,
        extra_query: &[(&str, &str)],
        timeout: Duration,
    ) -> Option<T> {
        let (resp, mut pending_metric) = self.get(path, extra_query, Some(timeout)).await.ok()?;
        if !resp.status().is_success() {
            drain_and_discard(resp, MAX_DRAIN_BYTES).await;
            return None;
        }
        match read_bounded_json(resp, MAX_JSON_RESPONSE_BYTES).await {
            Ok(val) => {
                if let Some(m) = pending_metric.take() {
                    m.record(IntegrationOutcome::Success);
                }
                Some(val)
            }
            Err(err) => {
                if let Some(m) = pending_metric.take() {
                    m.record(outcome_for_body_error(&err));
                }
                tracing::warn!(
                    server_id = %self.server_id,
                    path = %path,
                    error = %err,
                    "Emby JSON response read or parse failed"
                );
                None
            }
        }
    }

    pub(in crate::integrations) async fn post_json(
        &self,
        path: &str,
        body: &serde_json::Value,
        timeout: Duration,
    ) -> Result<(reqwest::Response, Option<PendingMeasurement>)> {
        self.post_json_with_query(path, &[], body, timeout).await
    }

    pub(in crate::integrations) async fn post_json_with_query(
        &self,
        path: &str,
        extra_query: &[(&str, &str)],
        body: &serde_json::Value,
        timeout: Duration,
    ) -> Result<(reqwest::Response, Option<PendingMeasurement>)> {
        let url = self.validated_url(path)?;
        let mut req = self
            .dispatcher
            .lan_client
            .post(&url)
            .timeout(timeout)
            .query(&[("api_key", self.api_key)]);
        if !extra_query.is_empty() {
            req = req.query(extra_query);
        }
        req = req.json(body);
        Ok(send_measured_deferred(IntegrationTarget::Emby, req)
            .await
            .map_err(|e| e.without_url())?)
    }

    pub(in crate::integrations) async fn post_empty(
        &self,
        path: &str,
        extra_query: &[(&str, &str)],
        timeout: Duration,
    ) -> Result<(reqwest::Response, Option<PendingMeasurement>)> {
        let url = self.validated_url(path)?;
        let mut req = self
            .dispatcher
            .lan_client
            .post(&url)
            .timeout(timeout)
            .query(&[("api_key", self.api_key)]);
        if !extra_query.is_empty() {
            req = req.query(extra_query);
        }
        Ok(send_measured_deferred(IntegrationTarget::Emby, req)
            .await
            .map_err(|e| e.without_url())?)
    }
}

pub(in crate::integrations) async fn test_emby_server(
    dispatcher: &IntegrationDispatcher,
    srv: &EmbyServerConfig,
) -> Result<EmbyTestResult> {
    let client = EmbyClient::from_server(dispatcher, srv);
    if client.base.is_empty() || client.api_key.is_empty() {
        bail!("请先填写 Emby 地址与 API Key");
    }
    let (info_resp, mut info_pending) = client
        .get("/emby/System/Info", &[], Some(Duration::from_secs(15)))
        .await?;
    let info_status = info_resp.status();
    if !info_status.is_success() {
        let txt = read_bounded_text(info_resp, MAX_CONTROL_RESPONSE_BYTES)
            .await
            .unwrap_or_default();
        tracing::warn!(
            server_name = %srv.name,
            status = info_status.as_u16(),
            body_snippet = %truncate_body_for_log(&txt, 256),
            "Emby System/Info test returned non-success status"
        );
        bail!("连接 Emby 失败 (HTTP {})", info_status.as_u16());
    }
    let info: serde_json::Value = match read_bounded_json(info_resp, MAX_JSON_RESPONSE_BYTES).await
    {
        Ok(val) => {
            if let Some(m) = info_pending.take() {
                m.record(IntegrationOutcome::Success);
            }
            val
        }
        Err(err) => {
            if let Some(m) = info_pending.take() {
                m.record(outcome_for_body_error(&err));
            }
            return Err(err);
        }
    };
    let server_name = info
        .get("ServerName")
        .and_then(|v| v.as_str())
        .unwrap_or("Emby")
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

    let libraries = match client
        .get(
            "/emby/Library/VirtualFolders",
            &[],
            Some(Duration::from_secs(15)),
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
    };

    Ok(EmbyTestResult {
        server_name,
        version,
        operating_system,
        libraries,
    })
}
