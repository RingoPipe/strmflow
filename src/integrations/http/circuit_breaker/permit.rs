use super::super::metrics::IntegrationTarget;
use super::registry::CircuitBreakerRegistry;
use super::state::{CircuitBreakerPolicy, CircuitKey};
use std::sync::Arc;
use std::time::{Duration, Instant};

pub(in crate::integrations) struct CircuitPermit {
    registry: Arc<CircuitBreakerRegistry>,
    key: CircuitKey,
    policy: CircuitBreakerPolicy,
    is_half_open: bool,
    resolved: bool,
}

impl CircuitPermit {
    fn new(
        registry: Arc<CircuitBreakerRegistry>,
        key: CircuitKey,
        policy: CircuitBreakerPolicy,
        is_half_open: bool,
    ) -> Self {
        Self {
            registry,
            key,
            policy,
            is_half_open,
            resolved: false,
        }
    }

    pub(in crate::integrations::http) fn is_half_open(&self) -> bool {
        self.is_half_open
    }

    pub(in crate::integrations) fn record_success(mut self) {
        self.resolved = true;
        self.registry.record_success(&self.key);
    }

    pub(in crate::integrations) fn record_reachable(mut self) {
        self.resolved = true;
        if self.is_half_open {
            self.registry.record_success(&self.key);
        }
    }

    pub(in crate::integrations) fn record_failure(mut self, retry_after: Option<Duration>) {
        self.resolved = true;
        self.registry
            .record_failure(&self.key, self.policy, self.is_half_open, retry_after);
    }
}

impl Drop for CircuitPermit {
    fn drop(&mut self) {
        if !self.resolved && self.is_half_open {
            self.registry.release_half_open_probe(&self.key);
        }
    }
}

impl CircuitBreakerRegistry {
    pub(in crate::integrations) fn acquire(
        self: &Arc<Self>,
        target: IntegrationTarget,
        host: &str,
        policy: CircuitBreakerPolicy,
    ) -> std::result::Result<CircuitPermit, Duration> {
        let key = CircuitKey {
            target,
            host: host.to_string(),
        };
        let is_half_open = self.try_acquire_entry(&key, Instant::now())?;
        Ok(CircuitPermit::new(
            Arc::clone(self),
            key,
            policy,
            is_half_open,
        ))
    }
}
