use crate::models::OAuthAppDraft;
use chrono::Utc;
use std::collections::HashMap;

pub(super) const OAUTH_STATE_TTL_SECS: i64 = 10 * 60;
pub(super) const MAX_OAUTH_STATES: usize = 128;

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
}
