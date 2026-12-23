use crate::models::CircuitBreakerMeta;

/// Disk-scan requirement for evaluating [`crate::engine::SyncCoordinator::should_trigger_circuit_breaker`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CircuitBreakerScanRequirement {
    /// `total_existing_strms` cannot change the circuit breaker outcome or alert message.
    NotNeeded,
    /// Counting surviving `.strm` files can stop once this many files are observed.
    Bounded(usize),
    /// A full count across all mapping roots is required for an exact trigger message or bound.
    Unbounded,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CircuitBreakerReason {
    Wipeout,
    Count,
    Ratio,
}

impl CircuitBreakerReason {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Wipeout => "wipeout",
            Self::Count => "count",
            Self::Ratio => "ratio",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct CircuitBreakerTrigger {
    pub reason: CircuitBreakerReason,
    pub message: String,
    pub meta: CircuitBreakerMeta,
}
