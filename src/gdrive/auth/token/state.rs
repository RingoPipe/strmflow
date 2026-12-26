use crate::models::GoogleAccount;
use rsa::pkcs1v15::SigningKey;
use sha2::{Digest, Sha256};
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
    #[cfg(test)]
    pub(in crate::gdrive) obtained_at: Instant,
    pub(in crate::gdrive) expires_at: Instant,
    pub(in crate::gdrive) credential_fingerprint: Option<[u8; 32]>,
    pub(in crate::gdrive) generation: u64,
}

pub(super) fn credential_fingerprint(acc: &GoogleAccount) -> [u8; 32] {
    let mut hasher = Sha256::new();
    let write_field = |h: &mut Sha256, val: &[u8]| {
        h.update((val.len() as u64).to_le_bytes());
        h.update(val);
    };
    hasher.update([
        u8::from(acc.is_service_account()),
        u8::from(acc.read_only_lock),
    ]);
    write_field(&mut hasher, acc.client_id.trim().as_bytes());
    write_field(&mut hasher, acc.client_secret.trim().as_bytes());
    write_field(&mut hasher, acc.refresh_token.trim().as_bytes());
    write_field(&mut hasher, acc.email.trim().as_bytes());
    write_field(&mut hasher, acc.sa_private_key.trim().as_bytes());
    write_field(&mut hasher, acc.sa_token_uri.trim().as_bytes());
    hasher.finalize().into()
}

impl CachedToken {
    pub(in crate::gdrive) fn new(
        access_token: String,
        obtained_at: Instant,
        ttl: Duration,
    ) -> Self {
        Self::new_with_metadata(access_token, obtained_at, ttl, None, 0)
    }

    pub(in crate::gdrive) fn new_with_metadata(
        access_token: String,
        obtained_at: Instant,
        ttl: Duration,
        credential_fingerprint: Option<[u8; 32]>,
        generation: u64,
    ) -> Self {
        let expires_at = obtained_at
            .checked_add(ttl)
            .or_else(|| obtained_at.checked_add(Duration::from_secs(DEFAULT_TOKEN_TTL_SECS)))
            .unwrap_or(obtained_at);
        Self {
            access_token,
            #[cfg(test)]
            obtained_at,
            expires_at,
            credential_fingerprint,
            generation,
        }
    }

    pub(in crate::gdrive) fn is_fresh(&self, now: Instant) -> bool {
        now < self.expires_at
    }

    pub(in crate::gdrive) fn matches_fingerprint(&self, fingerprint: [u8; 32]) -> bool {
        self.credential_fingerprint
            .is_none_or(|cached| cached == fingerprint)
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

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn test_token_ttl_from_response_variants_and_bounds() {
        assert_eq!(
            token_ttl_from_response(&json!({ "expires_in": 3600 })),
            Duration::from_secs(3600 - TOKEN_EXPIRY_SAFETY_MARGIN_SECS)
        );
        assert_eq!(
            token_ttl_from_response(&json!({ "expires_in": " 7200 " })),
            Duration::from_secs(7200 - TOKEN_EXPIRY_SAFETY_MARGIN_SECS)
        );
        // Values at or below the safety margin saturate cleanly to zero.
        assert_eq!(
            token_ttl_from_response(&json!({ "expires_in": TOKEN_EXPIRY_SAFETY_MARGIN_SECS })),
            Duration::ZERO
        );
        assert_eq!(
            token_ttl_from_response(&json!({ "expires_in": 30 })),
            Duration::ZERO
        );
        // Oversized values clamp to MAX_TOKEN_TTL_SECS before subtracting the safety margin.
        assert_eq!(
            token_ttl_from_response(&json!({ "expires_in": u64::MAX })),
            Duration::from_secs(MAX_TOKEN_TTL_SECS - TOKEN_EXPIRY_SAFETY_MARGIN_SECS)
        );
        // Missing or unparseable values fall back to DEFAULT_TOKEN_TTL_SECS.
        assert_eq!(
            token_ttl_from_response(&json!({})),
            Duration::from_secs(DEFAULT_TOKEN_TTL_SECS)
        );
        assert_eq!(
            token_ttl_from_response(&json!({ "expires_in": "not-a-number" })),
            Duration::from_secs(DEFAULT_TOKEN_TTL_SECS)
        );
        assert_eq!(
            token_ttl_from_response(&json!({ "expires_in": -60 })),
            Duration::from_secs(DEFAULT_TOKEN_TTL_SECS)
        );
        assert_eq!(
            token_ttl_from_response(&json!({ "expires_in": 3600.5 })),
            Duration::from_secs(DEFAULT_TOKEN_TTL_SECS)
        );
        assert_eq!(
            token_ttl_from_response(&json!({ "expires_in": "0" })),
            Duration::ZERO
        );
    }

    #[test]
    fn test_cached_token_freshness_boundary_and_overflow_fallback() {
        let now = Instant::now();
        let tok = CachedToken::new("tok-a".to_string(), now, Duration::from_secs(60));
        assert!(tok.is_fresh(now));
        assert!(tok.is_fresh(now + Duration::from_secs(59)));
        assert!(!tok.is_fresh(now + Duration::from_secs(60)));

        let zero_ttl = CachedToken::new("tok-zero".to_string(), now, Duration::ZERO);
        assert!(!zero_ttl.is_fresh(now));

        let overflow = CachedToken::new("tok-max".to_string(), now, Duration::MAX);
        assert_eq!(
            overflow.expires_at.saturating_duration_since(now),
            Duration::from_secs(DEFAULT_TOKEN_TTL_SECS)
        );
    }
}
