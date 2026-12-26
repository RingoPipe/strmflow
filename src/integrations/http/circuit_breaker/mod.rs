mod permit;
mod registry;
mod state;
mod transitions;

pub(in crate::integrations) use registry::CircuitBreakerRegistry;
#[cfg(test)]
pub(in crate::integrations) use state::CIRCUIT_BREAKER_MAX_ENTRIES;
pub(in crate::integrations) use state::{circuit_breaker_target_key, CircuitBreakerPolicy};
