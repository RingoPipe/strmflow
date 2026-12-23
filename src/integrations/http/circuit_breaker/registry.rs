use super::super::metrics::IntegrationTarget;
use super::permit::CircuitPermit;
use super::state::{
    CircuitBreakerPolicy, CircuitEntry, CircuitKey, CircuitState, CIRCUIT_BREAKER_MAX_ENTRIES,
};
use super::transitions::{
    apply_failure, apply_success, open_remaining, release_probe_if_in_flight, try_acquire_existing,
};
use parking_lot::Mutex;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

#[derive(Debug, Default)]
pub(in crate::integrations) struct CircuitBreakerRegistry {
    entries: Mutex<HashMap<CircuitKey, CircuitEntry>>,
}

impl CircuitBreakerRegistry {
    pub(in crate::integrations) fn new() -> Self {
        Self {
            entries: Mutex::new(HashMap::new()),
        }
    }

    pub(in crate::integrations) fn clear(&self) {
        self.entries.lock().clear();
    }

    #[cfg(test)]
    pub(in crate::integrations) fn entry_count(&self) -> usize {
        self.entries.lock().len()
    }

    fn evict_oldest_if_full(guard: &mut HashMap<CircuitKey, CircuitEntry>) {
        while guard.len() >= CIRCUIT_BREAKER_MAX_ENTRIES {
            let Some(oldest_key) = guard
                .iter()
                .min_by_key(|(_, entry)| entry.updated_at)
                .map(|(k, _)| k.clone())
            else {
                break;
            };
            guard.remove(&oldest_key);
        }
    }

    pub(in crate::integrations) fn is_open(
        &self,
        target: IntegrationTarget,
        host: &str,
    ) -> Option<Duration> {
        let key = CircuitKey {
            target,
            host: host.to_string(),
        };
        let guard = self.entries.lock();
        let entry = guard.get(&key)?;
        open_remaining(&entry.state)
    }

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
        let now = Instant::now();
        let mut guard = self.entries.lock();
        if let Some(entry) = guard.get_mut(&key) {
            let is_half_open = try_acquire_existing(entry, now)?;
            return Ok(CircuitPermit::new(
                Arc::clone(self),
                key,
                policy,
                is_half_open,
            ));
        }

        Self::evict_oldest_if_full(&mut guard);
        guard.insert(
            key.clone(),
            CircuitEntry {
                state: CircuitState::Closed {
                    consecutive_failures: 0,
                },
                updated_at: now,
            },
        );
        Ok(CircuitPermit::new(Arc::clone(self), key, policy, false))
    }

    pub(super) fn record_success(&self, key: &CircuitKey) {
        let mut guard = self.entries.lock();
        if let Some(entry) = guard.get_mut(key) {
            apply_success(entry, Instant::now());
        }
    }

    pub(super) fn record_failure(
        &self,
        key: &CircuitKey,
        policy: CircuitBreakerPolicy,
        is_half_open: bool,
        retry_after: Option<Duration>,
    ) {
        let now = Instant::now();
        let mut guard = self.entries.lock();
        if !guard.contains_key(key) {
            Self::evict_oldest_if_full(&mut guard);
        }
        let entry = guard.entry(key.clone()).or_insert(CircuitEntry {
            state: CircuitState::Closed {
                consecutive_failures: 0,
            },
            updated_at: now,
        });
        apply_failure(entry, policy, is_half_open, retry_after, now);
    }

    pub(super) fn release_half_open_probe(&self, key: &CircuitKey) {
        let mut guard = self.entries.lock();
        if let Some(entry) = guard.get_mut(key) {
            release_probe_if_in_flight(entry, Instant::now());
        }
    }
}
