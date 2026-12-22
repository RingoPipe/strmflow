use super::metrics::IntegrationTarget;
use super::request::normalize_base_url;
use parking_lot::Mutex;
use std::collections::HashMap;
use std::sync::Arc;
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
struct CircuitKey {
    target: IntegrationTarget,
    host: String,
}

#[derive(Debug, Clone)]
enum CircuitState {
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
struct CircuitEntry {
    state: CircuitState,
    updated_at: Instant,
}

#[derive(Debug, Default)]
pub(in crate::integrations) struct CircuitBreakerRegistry {
    entries: Mutex<HashMap<CircuitKey, CircuitEntry>>,
}

pub(in crate::integrations) struct CircuitPermit {
    registry: Arc<CircuitBreakerRegistry>,
    key: CircuitKey,
    policy: CircuitBreakerPolicy,
    is_half_open: bool,
    resolved: bool,
}

impl CircuitPermit {
    pub(super) fn is_half_open(&self) -> bool {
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
        match entry.state {
            CircuitState::Closed { .. } => None,
            CircuitState::Open {
                opened_at,
                cooldown,
            } => cooldown.checked_sub(opened_at.elapsed()),
            CircuitState::HalfOpen { probe_in_flight } => {
                probe_in_flight.then_some(Duration::from_secs(1))
            }
        }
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
            match entry.state {
                CircuitState::Closed { .. } => {
                    entry.updated_at = now;
                    return Ok(CircuitPermit {
                        registry: Arc::clone(self),
                        key,
                        policy,
                        is_half_open: false,
                        resolved: false,
                    });
                }
                CircuitState::Open {
                    opened_at,
                    cooldown,
                } => {
                    if let Some(remaining) = cooldown.checked_sub(opened_at.elapsed()) {
                        return Err(remaining);
                    }
                    entry.state = CircuitState::HalfOpen {
                        probe_in_flight: true,
                    };
                    entry.updated_at = now;
                    return Ok(CircuitPermit {
                        registry: Arc::clone(self),
                        key,
                        policy,
                        is_half_open: true,
                        resolved: false,
                    });
                }
                CircuitState::HalfOpen { probe_in_flight } => {
                    if probe_in_flight {
                        return Err(Duration::from_secs(1));
                    }
                    entry.state = CircuitState::HalfOpen {
                        probe_in_flight: true,
                    };
                    entry.updated_at = now;
                    return Ok(CircuitPermit {
                        registry: Arc::clone(self),
                        key,
                        policy,
                        is_half_open: true,
                        resolved: false,
                    });
                }
            }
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
        Ok(CircuitPermit {
            registry: Arc::clone(self),
            key,
            policy,
            is_half_open: false,
            resolved: false,
        })
    }

    fn record_success(&self, key: &CircuitKey) {
        let mut guard = self.entries.lock();
        if let Some(entry) = guard.get_mut(key) {
            entry.state = CircuitState::Closed {
                consecutive_failures: 0,
            };
            entry.updated_at = Instant::now();
        }
    }

    fn record_failure(
        &self,
        key: &CircuitKey,
        policy: CircuitBreakerPolicy,
        is_half_open: bool,
        retry_after: Option<Duration>,
    ) {
        let now = Instant::now();
        let cooldown = retry_after
            .map(|ra| ra.max(policy.base_cooldown).min(policy.max_cooldown))
            .unwrap_or(policy.base_cooldown)
            .min(policy.max_cooldown);
        let threshold = policy.failure_threshold.max(1);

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
        entry.updated_at = now;

        if is_half_open {
            entry.state = CircuitState::Open {
                opened_at: now,
                cooldown,
            };
            return;
        }

        match &mut entry.state {
            CircuitState::Closed {
                consecutive_failures,
            } => {
                *consecutive_failures = consecutive_failures.saturating_add(1);
                if *consecutive_failures >= threshold {
                    entry.state = CircuitState::Open {
                        opened_at: now,
                        cooldown,
                    };
                }
            }
            CircuitState::Open {
                opened_at,
                cooldown: cur_cd,
            } => {
                *opened_at = now;
                *cur_cd = (*cur_cd).max(cooldown).min(policy.max_cooldown);
            }
            CircuitState::HalfOpen { .. } => {
                entry.state = CircuitState::Open {
                    opened_at: now,
                    cooldown,
                };
            }
        }
    }

    fn release_half_open_probe(&self, key: &CircuitKey) {
        let mut guard = self.entries.lock();
        if let Some(entry) = guard.get_mut(key) {
            if matches!(
                entry.state,
                CircuitState::HalfOpen {
                    probe_in_flight: true
                }
            ) {
                entry.state = CircuitState::HalfOpen {
                    probe_in_flight: false,
                };
                entry.updated_at = Instant::now();
            }
        }
    }
}
