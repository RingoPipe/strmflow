use super::IntegrationDispatcher;
use crate::outbound::OutboundPolicy;
use anyhow::Result;

impl IntegrationDispatcher {
    pub fn update_outbound_policy(&self, block_private_outbound: bool, allowlist: &[String]) {
        *self.outbound_policy.write() =
            OutboundPolicy::from_config_and_env(block_private_outbound, allowlist);
        self.poster_cache.lock().clear();
        self.dashboard_snapshot_cache.lock().clear();
        self.emby_library_folders_cache.write().clear();
        self.moviepilot_recognize_cache.write().clear();
        self.wechat_token_cache.write().clear();
        self.circuit_breakers.clear();
    }

    pub fn validate_outbound_url(&self, raw_url: &str) -> Result<url::Url> {
        self.outbound_policy.read().validate_url(raw_url)
    }

    pub(crate) fn validate_openlist_url(&self, raw_url: &str) -> Result<url::Url> {
        crate::integrations::http::validate_target_url(
            self,
            crate::integrations::http::IntegrationTarget::Alist,
            raw_url,
        )
    }

    #[cfg(test)]
    pub(crate) fn current_outbound_policy(&self) -> OutboundPolicy {
        self.outbound_policy.read().clone()
    }
}
