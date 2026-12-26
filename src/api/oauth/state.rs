use crate::models::OAuthAppDraft;
use chrono::Utc;
use std::collections::HashMap;

pub(super) const OAUTH_STATE_TTL_SECS: i64 = 10 * 60;
pub(super) const MAX_OAUTH_STATES: usize = 128;
pub(super) const MAX_OAUTH_REDIRECT_URI_LEN: usize = 2048;
pub(super) const MAX_OAUTH_CREDENTIAL_LEN: usize = 512;
pub(super) const MAX_OAUTH_LOGIN_HINT_LEN: usize = 320;

pub(super) fn generate_oauth_state_token() -> String {
    use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
    use rand::{rngs::OsRng, RngCore};

    let mut bytes = [0u8; 32];
    OsRng.fill_bytes(&mut bytes);
    URL_SAFE_NO_PAD.encode(bytes)
}

pub(super) fn validate_oauth_redirect_uri(raw: &str) -> Result<(), String> {
    if raw.chars().any(char::is_control) {
        return Err("OAuth redirect_uri 包含非法控制字符".to_string());
    }
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(());
    }
    if trimmed.len() > MAX_OAUTH_REDIRECT_URI_LEN {
        return Err(format!(
            "OAuth redirect_uri 长度不能超过 {MAX_OAUTH_REDIRECT_URI_LEN} 字符"
        ));
    }
    let parsed =
        url::Url::parse(trimmed).map_err(|_| "OAuth redirect_uri 不是有效的 URL".to_string())?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return Err("OAuth redirect_uri 仅支持 http 或 https 协议".to_string());
    }
    if parsed.host_str().is_none_or(str::is_empty) {
        return Err("OAuth redirect_uri 缺少有效主机名".to_string());
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err("OAuth redirect_uri 不允许包含内嵌认证信息".to_string());
    }
    if parsed.fragment().is_some() {
        return Err("OAuth redirect_uri 不允许包含 # fragment".to_string());
    }
    Ok(())
}

pub(super) fn validate_oauth_text_field(
    field_name: &str,
    value: &str,
    max_len: usize,
) -> Result<(), String> {
    if value.chars().any(char::is_control) {
        return Err(format!("{field_name} 包含非法控制字符"));
    }
    let trimmed = value.trim();
    if trimmed.len() > max_len {
        return Err(format!("{field_name} 长度不能超过 {max_len} 字符"));
    }
    Ok(())
}

#[derive(Debug, Clone)]
pub struct PendingOAuthState {
    pub draft: OAuthAppDraft,
    pub created_at: chrono::DateTime<Utc>,
}

impl PendingOAuthState {
    pub(super) fn is_expired(&self, now: chrono::DateTime<Utc>) -> bool {
        now.signed_duration_since(self.created_at)
            >= chrono::Duration::seconds(OAUTH_STATE_TTL_SECS)
    }
}

pub(super) fn prune_oauth_states(
    states: &mut HashMap<String, PendingOAuthState>,
    now: chrono::DateTime<Utc>,
    max_entries: usize,
) {
    states.retain(|_, entry| !entry.is_expired(now));
    while states.len() > max_entries {
        let Some(oldest_key) = states
            .iter()
            .min_by(|(k1, v1), (k2, v2)| v1.created_at.cmp(&v2.created_at).then_with(|| k1.cmp(k2)))
            .map(|(k, _)| k.clone())
        else {
            break;
        };
        states.remove(&oldest_key);
    }
}

pub(super) fn insert_oauth_state(
    states: &mut HashMap<String, PendingOAuthState>,
    state_token: String,
    draft: OAuthAppDraft,
    now: chrono::DateTime<Utc>,
) {
    let target_cap = if states.contains_key(&state_token) {
        MAX_OAUTH_STATES
    } else {
        MAX_OAUTH_STATES.saturating_sub(1)
    };
    prune_oauth_states(states, now, target_cap);
    states.insert(
        state_token,
        PendingOAuthState {
            draft,
            created_at: now,
        },
    );
}

#[cfg(test)]
mod unit_tests {
    use super::*;

    #[test]
    fn insert_existing_key_at_capacity_does_not_evict_other_entries() {
        let mut states = HashMap::new();
        let base = Utc::now();
        let draft = OAuthAppDraft::default();

        for i in 0..MAX_OAUTH_STATES {
            let ts = base + chrono::Duration::seconds(i as i64);
            insert_oauth_state(&mut states, format!("k-{i:03}"), draft.clone(), ts);
        }
        assert_eq!(states.len(), MAX_OAUTH_STATES);

        // Updating an existing key at full capacity preserves all peers.
        let refresh_ts = base + chrono::Duration::seconds(MAX_OAUTH_STATES as i64);
        insert_oauth_state(&mut states, "k-000".to_string(), draft, refresh_ts);
        assert_eq!(states.len(), MAX_OAUTH_STATES);
        assert!(states.contains_key("k-000"));
        assert!(states.contains_key("k-001"));
    }

    #[test]
    fn prune_oauth_states_tie_breaks_lexicographically_and_handles_zero_cap() {
        let mut states = HashMap::new();
        let ts = Utc::now();
        for key in ["state-c", "state-a", "state-b"] {
            states.insert(
                key.to_string(),
                PendingOAuthState {
                    draft: OAuthAppDraft::default(),
                    created_at: ts,
                },
            );
        }

        prune_oauth_states(&mut states, ts, 2);
        assert_eq!(states.len(), 2);
        assert!(!states.contains_key("state-a"));
        assert!(states.contains_key("state-b"));
        assert!(states.contains_key("state-c"));

        prune_oauth_states(&mut states, ts, 0);
        assert!(states.is_empty());
    }

    #[test]
    fn pending_oauth_state_expiry_handles_exact_boundary_and_future_clock_skew() {
        let base = Utc::now();
        let entry = PendingOAuthState {
            draft: OAuthAppDraft::default(),
            created_at: base,
        };
        assert!(!entry.is_expired(base - chrono::Duration::seconds(5)));
        assert!(!entry.is_expired(base + chrono::Duration::seconds(OAUTH_STATE_TTL_SECS - 1)));
        assert!(entry.is_expired(base + chrono::Duration::seconds(OAUTH_STATE_TTL_SECS)));
    }

    #[test]
    fn insert_oauth_state_prunes_expired_entries_before_evicting_active_peers() {
        let mut states = HashMap::new();
        let now = Utc::now();
        let expired_ts = now - chrono::Duration::seconds(OAUTH_STATE_TTL_SECS + 1);
        let active_ts = now - chrono::Duration::seconds(30);

        states.insert(
            "expired-slot".to_string(),
            PendingOAuthState {
                draft: OAuthAppDraft::default(),
                created_at: expired_ts,
            },
        );
        for i in 1..MAX_OAUTH_STATES {
            states.insert(
                format!("active-{i:03}"),
                PendingOAuthState {
                    draft: OAuthAppDraft::default(),
                    created_at: active_ts + chrono::Duration::milliseconds(i as i64),
                },
            );
        }
        assert_eq!(states.len(), MAX_OAUTH_STATES);

        insert_oauth_state(
            &mut states,
            "fresh-state".to_string(),
            OAuthAppDraft::default(),
            now,
        );
        assert_eq!(states.len(), MAX_OAUTH_STATES);
        assert!(!states.contains_key("expired-slot"));
        assert!(states.contains_key("active-001"));
        assert!(states.contains_key("fresh-state"));
    }

    #[test]
    fn oauth_state_token_and_validators_enforce_entropy_and_boundaries() {
        let t1 = generate_oauth_state_token();
        let t2 = generate_oauth_state_token();
        assert_eq!(t1.len(), 43);
        assert_ne!(t1, t2);
        assert!(!t1.contains('='));

        assert!(validate_oauth_redirect_uri("").is_ok());
        assert!(
            validate_oauth_redirect_uri("https://panel.example.com/api/oauth/callback").is_ok()
        );
        assert!(validate_oauth_redirect_uri("http://127.0.0.1:8686/api/oauth/callback").is_ok());
        assert!(validate_oauth_redirect_uri("javascript:alert(1)").is_err());
        assert!(validate_oauth_redirect_uri("file:///etc/passwd").is_err());
        assert!(validate_oauth_redirect_uri("https://user:pass@panel.example.com/cb").is_err());
        assert!(validate_oauth_redirect_uri("https://panel.example.com/cb#frag").is_err());
        assert!(validate_oauth_redirect_uri("https://panel.example.com/cb\r\n").is_err());
        let long_uri = format!(
            "https://panel.example.com/{}",
            "a".repeat(MAX_OAUTH_REDIRECT_URI_LEN)
        );
        assert!(validate_oauth_redirect_uri(&long_uri).is_err());

        assert!(validate_oauth_text_field("client_id", "cid-ok", 64).is_ok());
        assert!(validate_oauth_text_field("client_id", "cid\nbad", 64).is_err());
        assert!(validate_oauth_text_field("client_id", &"x".repeat(65), 64).is_err());
    }
}
