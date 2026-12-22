use super::hub::GoogleDriveHub;
use crate::outbound::OutboundPolicy;
use reqwest::Client;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

impl GoogleDriveHub {
    pub fn set_test_drive_api_base(&self, base_url: impl Into<String>) {
        self.inner.test_overrides.write().drive_api_base = Some(base_url.into());
    }

    pub fn set_test_token_uri_override(&self, token_uri: impl Into<String>) {
        self.inner.test_overrides.write().token_uri_override = Some(token_uri.into());
    }

    pub fn set_test_iam_api_base(&self, base_url: impl Into<String>) {
        self.inner.test_overrides.write().iam_api_base = Some(base_url.into());
    }

    pub fn set_test_admin_api_base(&self, base_url: impl Into<String>) {
        self.inner.test_overrides.write().admin_api_base = Some(base_url.into());
    }

    pub fn set_test_cloud_identity_api_base(&self, base_url: impl Into<String>) {
        self.inner.test_overrides.write().cloud_identity_api_base = Some(base_url.into());
    }

    pub fn set_test_cloud_resource_manager_api_base(&self, base_url: impl Into<String>) {
        self.inner
            .test_overrides
            .write()
            .cloud_resource_manager_api_base = Some(base_url.into());
    }

    pub fn set_test_service_usage_api_base(&self, base_url: impl Into<String>) {
        self.inner.test_overrides.write().service_usage_api_base = Some(base_url.into());
    }

    pub fn seed_test_access_token(&self, account_id: &str, token: &str) {
        self.auth().seed_access_token(account_id, token);
    }

    pub fn has_cached_access_token(&self, account_id: &str) -> bool {
        self.inner.tokens.read().contains_key(account_id)
    }

    pub fn get_transfer_client(&self) -> Client {
        self.inner.get_transfer_client()
    }

    pub(crate) fn set_test_retry_backoff_ms(&self, ms: u64) {
        self.set_retry_backoff_ms(ms);
    }

    #[doc(hidden)]
    pub fn set_retry_after_cap(&self, cap: Duration) {
        *self.inner.retry_after_cap.write() = cap;
    }

    pub(in crate::gdrive) fn set_test_rate_limit_cooldown(&self, dur: Duration) {
        self.inner
            .test_overrides
            .write()
            .rate_limit_cooldown_override = Some(dur);
    }

    pub(crate) fn current_proxy_url(&self) -> String {
        self.inner.transport.read().proxy_url.clone()
    }

    pub(crate) fn current_qps_limit(&self) -> f64 {
        f64::from_bits(self.inner.qps_limit.load(Ordering::Acquire))
    }

    pub(crate) fn current_outbound_policy(&self) -> OutboundPolicy {
        self.inner.outbound_policy.read().clone()
    }

    pub(in crate::gdrive) fn account_cooldown_until(&self, account_id: &str) -> Option<Instant> {
        self.inner
            .pool
            .lock()
            .health
            .get(account_id)
            .and_then(|s| s.cooldown_until)
    }
}

pub(crate) fn test_sa_private_key_pem() -> &'static str {
    use rsa::pkcs8::EncodePrivateKey;
    use rsa::RsaPrivateKey;
    use std::sync::OnceLock;

    static TEST_RSA_PKCS8_PEM: OnceLock<String> = OnceLock::new();
    TEST_RSA_PKCS8_PEM
        .get_or_init(|| {
            let mut rng = rand::thread_rng();
            let pk = RsaPrivateKey::new(&mut rng, 2048).expect("generate 2048-bit test RSA key");
            pk.to_pkcs8_pem(rsa::pkcs8::LineEnding::LF)
                .expect("encode test RSA key as PKCS#8 PEM")
                .to_string()
        })
        .as_str()
}
