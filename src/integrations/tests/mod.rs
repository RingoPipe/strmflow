mod emby_dashboard_poster;
mod emby_protective;
mod emby_refresh;
mod events_rclone_alist;
mod http_resilience;
mod metrics;
mod mount_probes;
mod notifications;
mod security_outbound;
mod webhooks;
mod webhooks_formats;
mod wechat_cache;

use super::{mapping, notifications as notif, webhooks as wh, wechat, IntegrationDispatcher};
use anyhow::Result;
use std::time::Duration;

pub(super) struct AbortOnDrop(pub(super) tokio::task::JoinHandle<()>);

impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        self.0.abort();
    }
}

pub(super) fn parse_metric_value(
    snapshot: &str,
    metric_name: &str,
    labels: &[(&str, &str)],
) -> f64 {
    for line in snapshot.lines() {
        if line.starts_with('#') || line.trim().is_empty() {
            continue;
        }
        let Some((head, val_str)) = line.rsplit_once(' ') else {
            continue;
        };
        if labels.is_empty() {
            if head == metric_name {
                return val_str.parse::<f64>().unwrap_or(0.0);
            }
            continue;
        }
        let Some(rest) = head.strip_prefix(metric_name) else {
            continue;
        };
        if !rest.starts_with('{') || !rest.ends_with('}') {
            continue;
        }
        let inner = &rest[1..rest.len() - 1];
        if labels
            .iter()
            .all(|(k, v)| inner.contains(&format!(r#"{}="{}""#, k, v)))
        {
            return val_str.parse::<f64>().unwrap_or(0.0);
        }
    }
    0.0
}

impl IntegrationDispatcher {
    pub(super) const MAX_CONCURRENT_WEBHOOK_BATCHES_PER_TARGET: usize =
        wh::MAX_CONCURRENT_WEBHOOK_BATCHES_PER_TARGET;
    pub(super) const WECHAT_TOKEN_CACHE_MAX_ENTRIES: usize = wechat::WECHAT_TOKEN_CACHE_MAX_ENTRIES;

    pub(super) async fn probe_local_with_timeout<F>(
        &self,
        sign_file: &str,
        timeout: Duration,
        probe_fn: F,
    ) -> Result<String>
    where
        F: FnOnce() -> bool + Send + 'static,
    {
        mapping::probe_local_with_timeout(self, sign_file, timeout, probe_fn).await
    }

    pub(super) fn hit_filter_words(text: &str, filter_words: &str) -> bool {
        notif::hit_filter_words(text, filter_words)
    }

    pub(super) fn invalidate_wechat_token(
        &self,
        proxy: &str,
        corpid: &str,
        appsecret: &str,
        failed_token: &str,
    ) {
        wechat::invalidate_wechat_token(self, proxy, corpid, appsecret, failed_token);
    }
}
