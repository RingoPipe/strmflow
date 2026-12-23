mod config;
mod ip_eval;
mod url_validation;

pub use config::{BLOCK_PRIVATE_OUTBOUND_ENV, OUTBOUND_ALLOWLIST_ENV};

use super::allowlist::AllowlistEntry;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OutboundPolicy {
    block_private_outbound: bool,
    entries: Vec<AllowlistEntry>,
}
