use serde::{Deserialize, Serialize};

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
