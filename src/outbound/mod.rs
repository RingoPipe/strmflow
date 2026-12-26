mod allowlist;
mod http;
mod ip;
mod policy;

pub use http::{
    build_redirect_policy, http_origin_matches, truncate_body_for_log, ValidatingDnsResolver,
    MAX_REDIRECT_HOPS,
};
pub use policy::{OutboundPolicy, BLOCK_PRIVATE_OUTBOUND_ENV, OUTBOUND_ALLOWLIST_ENV};

#[cfg(test)]
mod tests;
