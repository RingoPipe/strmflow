use super::EmbyClient;
use crate::integrations::http::{
    drain_and_discard, outcome_for_body_error, read_bounded_json, send_measured_deferred,
    IntegrationOutcome, IntegrationTarget, PendingMeasurement, MAX_DRAIN_BYTES,
    MAX_JSON_RESPONSE_BYTES,
};
use anyhow::Result;
use std::time::Duration;

impl<'a> EmbyClient<'a> {
    pub(in crate::integrations) async fn get(
        &self,
        path: &str,
        extra_query: &[(&str, &str)],
        timeout: Option<Duration>,
    ) -> Result<(reqwest::Response, Option<PendingMeasurement>)> {
        let req = self.build_request(reqwest::Method::GET, path, extra_query, timeout)?;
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
        let req = self
            .build_request(reqwest::Method::POST, path, extra_query, Some(timeout))?
            .json(body);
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
        let req = self.build_request(reqwest::Method::POST, path, extra_query, Some(timeout))?;
        Ok(send_measured_deferred(IntegrationTarget::Emby, req)
            .await
            .map_err(|e| e.without_url())?)
    }
}
