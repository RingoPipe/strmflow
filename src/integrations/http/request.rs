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
        *self.shutdown_rx.borrow() || self.job_ctrl.is_some_and(JobControl::is_cancelled)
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_and_join_url_trim_whitespace_and_slashes() {
        assert_eq!(
            normalize_base_url("  https://example.com/// "),
            "https://example.com"
        );
        assert_eq!(
            join_url(" https://example.com/api/ ", " /v1/items "),
            "https://example.com/api/v1/items"
        );
        assert_eq!(
            join_url("https://example.com", "///ping"),
            "https://example.com/ping"
        );
    }

    #[test]
    fn clamp_timeout_secs_enforces_lower_and_upper_bounds() {
        assert_eq!(clamp_timeout_secs(0, 5, 60), Duration::from_secs(5));
        assert_eq!(clamp_timeout_secs(25, 5, 60), Duration::from_secs(25));
        assert_eq!(clamp_timeout_secs(999, 5, 60), Duration::from_secs(60));
    }

    #[test]
    fn attach_custom_headers_trims_and_skips_blank_keys() {
        let client = reqwest::Client::new();
        let mut headers = HashMap::new();
        headers.insert("  X-Custom  ".to_string(), "  value-1  ".to_string());
        headers.insert("   ".to_string(), "ignored".to_string());

        let req = attach_custom_headers(client.get("https://example.com"), &headers)
            .build()
            .unwrap();
        assert_eq!(req.headers().get("X-Custom").unwrap(), "value-1");
        assert_eq!(req.headers().len(), 1);
    }

    #[tokio::test]
    async fn cancel_signal_handles_zero_sleep_and_job_cancellation() {
        let (_tx, rx) = tokio::sync::watch::channel(false);
        let ctrl = JobControl::new();
        let mut sig = CancelSignal {
            shutdown_rx: rx,
            job_ctrl: Some(&ctrl),
        };
        assert!(!sig.is_cancelled());
        assert!(sig.sleep_cancellable(Duration::ZERO).await);

        ctrl.cancel();
        assert!(sig.is_cancelled());
        assert!(!sig.sleep_cancellable(Duration::ZERO).await);
        assert!(!sig.sleep_cancellable(Duration::from_secs(60)).await);
    }

    #[tokio::test]
    async fn cancel_signal_aborts_sleep_on_shutdown() {
        let (tx, rx) = tokio::sync::watch::channel(false);
        let mut sig = CancelSignal {
            shutdown_rx: rx,
            job_ctrl: None,
        };
        let sleeper =
            tokio::spawn(async move { sig.sleep_cancellable(Duration::from_secs(60)).await });
        tx.send_replace(true);
        let completed = tokio::time::timeout(Duration::from_secs(2), sleeper)
            .await
            .unwrap()
            .unwrap();
        assert!(!completed);
    }
}
