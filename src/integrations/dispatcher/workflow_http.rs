use anyhow::Result;
use std::time::Duration;

use super::IntegrationDispatcher;
use crate::integrations::http;

const DEFAULT_WORKFLOW_HTTP_TIMEOUT: Duration = Duration::from_secs(30);

impl IntegrationDispatcher {
    pub async fn send_workflow_http_request(
        &self,
        method: &str,
        url: &str,
        headers: &[(&str, &str)],
        body: Option<String>,
    ) -> Result<(reqwest::StatusCode, String)> {
        http::validate_target_url(self, http::IntegrationTarget::WorkflowHttp, url).inspect_err(
            |e| {
                tracing::warn!(
                    method = %method,
                    error = %e,
                    "Workflow HTTP request blocked by outbound policy"
                );
            },
        )?;
        #[cfg(test)]
        let req_timeout = self
            .workflow_http_timeout
            .unwrap_or(DEFAULT_WORKFLOW_HTTP_TIMEOUT);
        #[cfg(not(test))]
        let req_timeout = DEFAULT_WORKFLOW_HTTP_TIMEOUT;
        let mut req = match method {
            "GET" => self.lan_client.get(url),
            "PUT" => self.lan_client.put(url),
            "DELETE" => self.lan_client.delete(url),
            _ => self.lan_client.post(url),
        }
        .timeout(req_timeout);
        for &(k, v) in headers {
            req = req.header(k, v);
        }
        if let Some(b) = body {
            if method != "GET" && !b.trim().is_empty() {
                req = req.header("Content-Type", "application/json").body(b);
            }
        }
        let (resp, mut pending_metric) =
            http::send_measured_deferred(http::IntegrationTarget::WorkflowHttp, req)
                .await
                .map_err(|e| {
                    let sanitized = e.without_url();
                    tracing::warn!(
                        method = %method,
                        error = %sanitized,
                        "Workflow HTTP request failed"
                    );
                    sanitized
                })?;
        let status = resp.status();
        let text = match http::read_bounded_text(resp, http::MAX_WORKFLOW_RESPONSE_BYTES).await {
            Ok(text) => {
                if let Some(m) = pending_metric.take() {
                    m.record(http::IntegrationOutcome::Success);
                }
                text
            }
            Err(e) => {
                if let Some(m) = pending_metric.take() {
                    m.record(http::classify_reqwest_error(&e));
                }
                tracing::warn!(
                    method = %method,
                    status = status.as_u16(),
                    error = %e,
                    "Workflow HTTP response body read failed"
                );
                return Err(e.into());
            }
        };
        Ok((status, text))
    }
}
