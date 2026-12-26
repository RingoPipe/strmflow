use super::OutboundPolicy;
use crate::outbound::allowlist::{parse_allowlist_entry, parse_bool_str};

/// Environment variable for supplying additional trusted LAN hosts or CIDR ranges
/// (comma- or semicolon-separated) when strict private outbound blocking is enabled.
pub const OUTBOUND_ALLOWLIST_ENV: &str = "STRMFLOW_OUTBOUND_ALLOWLIST";

/// Environment variable for enabling opt-in strict blocking of private LAN / Docker /
/// CGNAT / loopback outbound targets (`true`/`1`/`yes`/`on` or `false`/`0`/`no`/`off`).
pub const BLOCK_PRIVATE_OUTBOUND_ENV: &str = "STRMFLOW_BLOCK_PRIVATE_OUTBOUND";

fn extend_entries(entries: &mut Vec<crate::outbound::allowlist::AllowlistEntry>, raw: &str) {
    for token in raw.split([',', ';', '\n']) {
        if let Some(parsed) = parse_allowlist_entry(token) {
            entries.push(parsed);
        }
    }
}

impl OutboundPolicy {
    pub fn from_options(block_private_outbound: bool, raw_entries: &[String]) -> Self {
        let mut entries = Vec::new();
        for raw in raw_entries {
            extend_entries(&mut entries, raw);
        }
        Self {
            block_private_outbound,
            entries,
        }
    }

    #[cfg(test)]
    pub fn from_entries(raw_entries: &[String]) -> Self {
        Self::from_options(false, raw_entries)
    }

    pub fn from_config_and_env(block_private_outbound: bool, config_entries: &[String]) -> Self {
        Self::from_config_and_env_with(block_private_outbound, config_entries, |key| {
            std::env::var(key).ok()
        })
    }

    pub(crate) fn from_config_and_env_with<F>(
        block_private_outbound: bool,
        config_entries: &[String],
        mut env_lookup: F,
    ) -> Self
    where
        F: FnMut(&str) -> Option<String>,
    {
        let effective_block_private = env_lookup(BLOCK_PRIVATE_OUTBOUND_ENV)
            .as_deref()
            .and_then(parse_bool_str)
            .unwrap_or(block_private_outbound);
        let mut entries = Vec::new();
        for raw in config_entries {
            extend_entries(&mut entries, raw);
        }
        if let Some(env_val) = env_lookup(OUTBOUND_ALLOWLIST_ENV) {
            if !env_val.trim().is_empty() {
                extend_entries(&mut entries, &env_val);
            }
        }
        Self {
            block_private_outbound: effective_block_private,
            entries,
        }
    }
}
