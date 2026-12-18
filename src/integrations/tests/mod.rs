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
