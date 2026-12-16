use super::IntegrationDispatcher;
use crate::metrics::record_integration_request;
use anyhow::Result;
use reqwest::{RequestBuilder, Response, StatusCode};
use std::collections::HashMap;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum IntegrationTarget {
    Emby,
    Rclone,
    Alist,
    Webhook,
    Telegram,
    Wechat,
    CustomNotify,
    Tmdb,
    MoviePilot,
    WorkflowHttp,
    MountProbe,
}

impl IntegrationTarget {
    pub(super) const fn as_str(self) -> &'static str {
        match self {
            Self::Emby => "emby",
            Self::Rclone => "rclone",
            Self::Alist => "alist",
            Self::Webhook => "webhook",
            Self::Telegram => "telegram",
            Self::Wechat => "wechat",
            Self::CustomNotify => "custom_notify",
            Self::Tmdb => "tmdb",
            Self::MoviePilot => "moviepilot",
            Self::WorkflowHttp => "workflow_http",
            Self::MountProbe => "mount_probe",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum IntegrationOutcome {
    Success,
    Http4xx,
    Http5xx,
    Timeout,
    Network,
    AppError,
    PolicyBlocked,
}

impl IntegrationOutcome {
    pub(super) const fn as_str(self) -> &'static str {
        match self {
            Self::Success => "success",
            Self::Http4xx => "http_4xx",
            Self::Http5xx => "http_5xx",
            Self::Timeout => "timeout",
            Self::Network => "network",
            Self::AppError => "app_error",
            Self::PolicyBlocked => "policy_blocked",
        }
    }
}

#[derive(Debug)]
pub(super) struct PendingMeasurement {
    target: IntegrationTarget,
    started: Instant,
    recorded: bool,
}

impl PendingMeasurement {
    pub(super) fn record(mut self, outcome: IntegrationOutcome) {
        if !self.recorded {
            self.recorded = true;
            record_integration_request(
                self.target.as_str(),
                outcome.as_str(),
                self.started.elapsed(),
            );
        }
    }
}

fn classify_http_status(status: StatusCode) -> IntegrationOutcome {
    if status.is_success() {
        IntegrationOutcome::Success
    } else if status.is_client_error() {
        IntegrationOutcome::Http4xx
    } else if status.is_server_error() {
        IntegrationOutcome::Http5xx
    } else {
        IntegrationOutcome::AppError
    }
}

fn classify_reqwest_error(err: &reqwest::Error) -> IntegrationOutcome {
    if err.is_timeout() {
        IntegrationOutcome::Timeout
    } else {
        IntegrationOutcome::Network
    }
}

pub(super) fn validate_target_url(
    dispatcher: &IntegrationDispatcher,
    target: IntegrationTarget,
    raw_url: &str,
) -> Result<url::Url> {
    dispatcher.validate_outbound_url(raw_url).inspect_err(|_| {
        record_integration_request(
            target.as_str(),
            IntegrationOutcome::PolicyBlocked.as_str(),
            Duration::ZERO,
        );
    })
}

pub(super) async fn send_measured_deferred(
    target: IntegrationTarget,
    req: RequestBuilder,
) -> std::result::Result<(Response, Option<PendingMeasurement>), reqwest::Error> {
    let started = Instant::now();
    match req.send().await {
        Ok(resp) => {
            let defer_status = resp.status().is_success()
                || (target == IntegrationTarget::MountProbe && resp.status().is_redirection());
            if defer_status {
                Ok((
                    resp,
                    Some(PendingMeasurement {
                        target,
                        started,
                        recorded: false,
                    }),
                ))
            } else {
                let outcome = classify_http_status(resp.status());
                record_integration_request(target.as_str(), outcome.as_str(), started.elapsed());
                Ok((resp, None))
            }
        }
        Err(err) => {
            let outcome = classify_reqwest_error(&err);
            record_integration_request(target.as_str(), outcome.as_str(), started.elapsed());
            Err(err)
        }
    }
}

pub(super) async fn send_measured(
    target: IntegrationTarget,
    req: RequestBuilder,
) -> std::result::Result<Response, reqwest::Error> {
    let (resp, pending) = send_measured_deferred(target, req).await?;
    if let Some(p) = pending {
        p.record(IntegrationOutcome::Success);
    }
    Ok(resp)
}

pub(super) fn normalize_base_url(raw: &str) -> &str {
    raw.trim().trim_end_matches('/')
}

pub(super) fn join_url(base: &str, path: &str) -> String {
    format!(
        "{}/{}",
        normalize_base_url(base),
        path.trim().trim_start_matches('/')
    )
}

pub(super) fn attach_custom_headers(
    mut req: RequestBuilder,
    headers: &HashMap<String, String>,
) -> RequestBuilder {
    for (k, v) in headers {
        if !k.trim().is_empty() {
            req = req.header(k.trim(), v.trim());
        }
    }
    req
}

pub(super) fn clamp_timeout_secs(seconds: u64, min_secs: u64, max_secs: u64) -> Duration {
    Duration::from_secs(seconds.clamp(min_secs, max_secs))
}
