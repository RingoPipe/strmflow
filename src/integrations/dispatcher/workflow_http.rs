use anyhow::Result;
use std::time::Duration;

use super::IntegrationDispatcher;
use crate::integrations::http;

const DEFAULT_WORKFLOW_HTTP_TIMEOUT: Duration = Duration::from_secs(30);

fn redact_workflow_http_error(raw: &str, headers: &[(&str, &str)]) -> String {
    static RE_USERINFO: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    let re = RE_USERINFO.get_or_init(|| {
        regex::Regex::new(r"(?i)\b(https?|socks5h?)://[^/\s@]+@").expect("valid url userinfo regex")
    });
    let mut redacted = re.replace_all(raw, "$1://***@").into_owned();
    for &(name, val) in headers {
        let lower = name.trim().to_ascii_lowercase();
        if !(lower.contains("auth")
            || lower.contains("token")
            || lower.contains("secret")
            || lower.contains("key")
            || lower.contains("cookie")
            || lower.contains("pass"))
        {
            continue;
        }
        let secret = val.trim();
        if secret.len() >= 4 {
            redacted = redacted.replace(secret, "[REDACTED]");
        }
    }
    redacted
}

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
        let mut cancel = http::CancelSignal::from_dispatcher(self, None);
        if cancel.is_cancelled() {
            anyhow::bail!("工作流 HTTP 请求已取消");
        }
        let send_res = tokio::select! {
            biased;
            _ = cancel.cancelled() => anyhow::bail!("工作流 HTTP 请求已取消"),
            res = http::send_measured_deferred(http::IntegrationTarget::WorkflowHttp, req) => res,
        };
        let (resp, mut pending_metric) = send_res.map_err(|e| {
            let e = e.without_url();
            let sanitized = redact_workflow_http_error(&e.to_string(), headers);
            tracing::warn!(
                method = %method,
                error = %sanitized,
                "Workflow HTTP request failed"
            );
            anyhow::Error::new(e).context(sanitized)
        })?;
        let status = resp.status();
        let read_res = tokio::select! {
            biased;
            _ = cancel.cancelled() => anyhow::bail!("工作流 HTTP 请求已取消"),
            res = http::read_bounded_text(resp, http::MAX_WORKFLOW_RESPONSE_BYTES) => res,
        };
        let text = match read_res {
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
                let e = e.without_url();
                let sanitized = redact_workflow_http_error(&e.to_string(), headers);
                tracing::warn!(
                    method = %method,
                    status = status.as_u16(),
                    error = %sanitized,
                    "Workflow HTTP response body read failed"
                );
                return Err(anyhow::Error::new(e).context(sanitized));
            }
        };
        Ok((status, text))
    }
}
