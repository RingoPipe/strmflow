mod permit;
mod registry;
mod state;
mod transitions;

pub(in crate::integrations) use permit::CircuitPermit;
pub(in crate::integrations) use registry::CircuitBreakerRegistry;
pub(in crate::integrations) use state::{
    circuit_breaker_target_key, CircuitBreakerPolicy, CIRCUIT_BREAKER_MAX_ENTRIES,
};
