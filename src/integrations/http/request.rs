use crate::integrations::IntegrationDispatcher;
use crate::job_control::JobControl;
use reqwest::RequestBuilder;
use std::collections::HashMap;
use std::time::Duration;

pub(in crate::integrations) fn normalize_base_url(raw: &str) -> &str {
    raw.trim().trim_end_matches('/')
}

pub(in crate::integrations) fn join_url(base: &str, path: &str) -> String {
    format!(
        "{}/{}",
        normalize_base_url(base),
        path.trim().trim_start_matches('/')
    )
}

pub(in crate::integrations) fn attach_custom_headers(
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

pub(in crate::integrations) fn clamp_timeout_secs(
    seconds: u64,
    min_secs: u64,
    max_secs: u64,
) -> Duration {
    Duration::from_secs(seconds.clamp(min_secs, max_secs))
}

pub(in crate::integrations) struct CancelSignal<'a> {
    shutdown_rx: tokio::sync::watch::Receiver<bool>,
    job_ctrl: Option<&'a JobControl>,
}

impl<'a> CancelSignal<'a> {
    pub(in crate::integrations) fn from_dispatcher(
        dispatcher: &IntegrationDispatcher,
        job_ctrl: Option<&'a JobControl>,
    ) -> Self {
        Self {
            shutdown_rx: dispatcher.shutdown_rx(),
            job_ctrl,
        }
    }

    pub(in crate::integrations) fn is_cancelled(&self) -> bool {
        *self.shutdown_rx.borrow() || self.job_ctrl.is_some_and(|c| c.is_cancelled())
    }

    pub(in crate::integrations) async fn cancelled(&mut self) {
        if self.is_cancelled() {
            return;
        }
        let shutdown_fut = async {
            if self.shutdown_rx.wait_for(|v| *v).await.is_err() {
                std::future::pending::<()>().await;
            }
        };
        if let Some(ctrl) = self.job_ctrl {
            tokio::select! {
                biased;
                _ = ctrl.cancelled() => {}
                _ = shutdown_fut => {}
            }
        } else {
            shutdown_fut.await;
        }
    }

    pub(in crate::integrations) async fn sleep_cancellable(&mut self, dur: Duration) -> bool {
        if self.is_cancelled() {
            return false;
        }
        if dur.is_zero() {
            return true;
        }
        tokio::select! {
            biased;
            _ = self.cancelled() => false,
            _ = tokio::time::sleep(dur) => !self.is_cancelled(),
        }
    }
}
