use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PathRule {
    pub from_prefix: String,
    pub to_prefix: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RegexMappingRule {
    pub regex: String,
    pub replacement: String,
}

pub(super) fn default_timeout_60() -> u64 {
    60
}

pub(super) fn is_false(v: &bool) -> bool {
    !*v
}

pub(super) fn redacted_secret_str(value: &str) -> &'static str {
    if value.trim().is_empty() {
        ""
    } else {
        "[REDACTED]"
    }
}

pub(super) struct RedactedHeaders<'a>(pub &'a HashMap<String, String>);

impl fmt::Debug for RedactedHeaders<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut map = f.debug_map();
        let mut keys: Vec<&String> = self.0.keys().collect();
        keys.sort();
        for key in keys {
            let val = self.0.get(key).map_or("", String::as_str);
            map.entry(&key, &redacted_secret_str(val));
        }
        map.finish()
    }
}
