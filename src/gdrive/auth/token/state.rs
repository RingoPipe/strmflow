use rsa::pkcs1v15::SigningKey;
use sha2::Sha256;
use std::sync::Arc;
use std::time::{Duration, Instant};

pub(in crate::gdrive) const DEFAULT_TOKEN_TTL_SECS: u64 = 2400;
pub(in crate::gdrive) const MAX_TOKEN_TTL_SECS: u64 = 86_400;
pub(in crate::gdrive) const TOKEN_EXPIRY_SAFETY_MARGIN_SECS: u64 = 120;

pub(in crate::gdrive) struct CachedSigningKey {
    pub(in crate::gdrive) key_hash: [u8; 32],
    pub(in crate::gdrive) signing_key: Arc<SigningKey<Sha256>>,
}

#[derive(Clone, Copy)]
pub(in crate::gdrive) struct AuthBackoffState {
    pub(in crate::gdrive) until: Instant,
    pub(in crate::gdrive) rate_limited: bool,
}

#[derive(Clone)]
pub(in crate::gdrive) struct CachedToken {
    pub(in crate::gdrive) access_token: String,
    pub(in crate::gdrive) obtained_at: Instant,
    pub(in crate::gdrive) expires_at: Instant,
}

impl CachedToken {
    pub(in crate::gdrive) fn new(
        access_token: String,
        obtained_at: Instant,
        ttl: Duration,
    ) -> Self {
        let expires_at = obtained_at
            .checked_add(ttl)
            .or_else(|| obtained_at.checked_add(Duration::from_secs(DEFAULT_TOKEN_TTL_SECS)))
            .unwrap_or(obtained_at);
        Self {
            access_token,
            obtained_at,
            expires_at,
        }
    }

    pub(in crate::gdrive) fn is_fresh(&self, now: Instant) -> bool {
        now < self.expires_at
    }
}

pub(super) fn token_ttl_from_response(val: &serde_json::Value) -> Duration {
    let expires_in = val.get("expires_in").and_then(|v| {
        v.as_u64()
            .or_else(|| v.as_str().and_then(|s| s.trim().parse::<u64>().ok()))
    });
    match expires_in {
        Some(secs) => {
            let clamped = secs.min(MAX_TOKEN_TTL_SECS);
            Duration::from_secs(clamped.saturating_sub(TOKEN_EXPIRY_SAFETY_MARGIN_SECS))
        }
        None => Duration::from_secs(DEFAULT_TOKEN_TTL_SECS),
    }
}
