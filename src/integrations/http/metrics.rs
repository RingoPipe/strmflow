use crate::integrations::IntegrationDispatcher;
use crate::metrics::record_integration_request;
use anyhow::Result;
use reqwest::{RequestBuilder, Response, StatusCode};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(in crate::integrations) enum IntegrationTarget {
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
    pub(in crate::integrations) const fn as_str(self) -> &'static str {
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
pub(in crate::integrations) enum IntegrationOutcome {
    Success,
    Http4xx,
    Http5xx,
    Timeout,
    Network,
    AppError,
    PolicyBlocked,
    Aborted,
}

impl IntegrationOutcome {
    pub(in crate::integrations) const fn as_str(self) -> &'static str {
        match self {
            Self::Success => "success",
            Self::Http4xx => "http_4xx",
            Self::Http5xx => "http_5xx",
            Self::Timeout => "timeout",
            Self::Network => "network",
            Self::AppError => "app_error",
            Self::PolicyBlocked => "policy_blocked",
            Self::Aborted => "aborted",
        }
    }
}

#[derive(Debug)]
pub(in crate::integrations) struct PendingMeasurement {
    target: IntegrationTarget,
    started: Instant,
    recorded: bool,
}

impl PendingMeasurement {
    pub(in crate::integrations) fn record(mut self, outcome: IntegrationOutcome) {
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

impl Drop for PendingMeasurement {
    fn drop(&mut self) {
        if !self.recorded {
            self.recorded = true;
            record_integration_request(
                self.target.as_str(),
                IntegrationOutcome::Aborted.as_str(),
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

pub(in crate::integrations) fn classify_reqwest_error(err: &reqwest::Error) -> IntegrationOutcome {
    if err.is_timeout() {
        IntegrationOutcome::Timeout
    } else {
        IntegrationOutcome::Network
    }
}

pub(in crate::integrations) fn outcome_for_body_error(err: &anyhow::Error) -> IntegrationOutcome {
    if let Some(req_err) = err.downcast_ref::<reqwest::Error>() {
        classify_reqwest_error(req_err)
    } else {
        IntegrationOutcome::AppError
    }
}

pub(in crate::integrations) fn validate_target_url(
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

pub(in crate::integrations) async fn send_measured_deferred(
    target: IntegrationTarget,
    req: RequestBuilder,
) -> std::result::Result<(Response, Option<PendingMeasurement>), reqwest::Error> {
    let pending = PendingMeasurement {
        target,
        started: Instant::now(),
        recorded: false,
    };
    match req.send().await {
        Ok(resp) => {
            let defer_status = resp.status().is_success()
                || (target == IntegrationTarget::MountProbe && resp.status().is_redirection());
            if defer_status {
                Ok((resp, Some(pending)))
            } else {
                let outcome = classify_http_status(resp.status());
                pending.record(outcome);
                Ok((resp, None))
            }
        }
        Err(err) => {
            let outcome = classify_reqwest_error(&err);
            pending.record(outcome);
            Err(err.without_url())
        }
    }
}

pub(in crate::integrations) async fn send_measured(
    target: IntegrationTarget,
    req: RequestBuilder,
) -> std::result::Result<Response, reqwest::Error> {
    let (resp, pending) = send_measured_deferred(target, req).await?;
    if let Some(p) = pending {
        p.record(IntegrationOutcome::Success);
    }
    Ok(resp)
}
