use super::super::metrics::IntegrationTarget;
use super::super::request::normalize_base_url;
use std::time::{Duration, Instant};

pub(in crate::integrations) const CIRCUIT_BREAKER_MAX_ENTRIES: usize = 256;

pub(in crate::integrations) fn circuit_breaker_target_key(raw_url: &str) -> String {
    if let Ok(parsed) = url::Url::parse(raw_url.trim()) {
        let scheme = parsed.scheme().to_ascii_lowercase();
        let host = parsed.host_str().unwrap_or_default().to_ascii_lowercase();
        if !host.is_empty() {
            let path = parsed.path().trim_end_matches('/');
            return match parsed.port() {
                Some(port) => format!("{}://{}:{}{}", scheme, host, port, path),
                None => format!("{}://{}{}", scheme, host, path),
            };
        }
    }
    normalize_base_url(raw_url).to_ascii_lowercase()
}

#[derive(Debug, Clone, Copy)]
pub(in crate::integrations) struct CircuitBreakerPolicy {
    pub(in crate::integrations) failure_threshold: u32,
    pub(in crate::integrations) base_cooldown: Duration,
    pub(in crate::integrations) max_cooldown: Duration,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(super) struct CircuitKey {
    pub(super) target: IntegrationTarget,
    pub(super) host: String,
}

#[derive(Debug, Clone)]
pub(super) enum CircuitState {
    Closed {
        consecutive_failures: u32,
    },
    Open {
        opened_at: Instant,
        cooldown: Duration,
    },
    HalfOpen {
        probe_in_flight: bool,
    },
}

#[derive(Debug, Clone)]
pub(super) struct CircuitEntry {
    pub(super) state: CircuitState,
    pub(super) updated_at: Instant,
}
