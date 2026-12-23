use super::state::{CircuitBreakerPolicy, CircuitEntry, CircuitState};
use std::time::{Duration, Instant};

pub(super) fn open_remaining(state: &CircuitState) -> Option<Duration> {
    match *state {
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

pub(super) fn try_acquire_existing(
    entry: &mut CircuitEntry,
    now: Instant,
) -> std::result::Result<bool, Duration> {
    match entry.state {
        CircuitState::Closed { .. } => {
            entry.updated_at = now;
            Ok(false)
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
            Ok(true)
        }
        CircuitState::HalfOpen { probe_in_flight } => {
            if probe_in_flight {
                return Err(Duration::from_secs(1));
            }
            entry.state = CircuitState::HalfOpen {
                probe_in_flight: true,
            };
            entry.updated_at = now;
            Ok(true)
        }
    }
}

pub(super) fn apply_success(entry: &mut CircuitEntry, now: Instant) {
    entry.state = CircuitState::Closed {
        consecutive_failures: 0,
    };
    entry.updated_at = now;
}

pub(super) fn apply_failure(
    entry: &mut CircuitEntry,
    policy: CircuitBreakerPolicy,
    is_half_open: bool,
    retry_after: Option<Duration>,
    now: Instant,
) {
    let cooldown = retry_after
        .map(|ra| ra.max(policy.base_cooldown).min(policy.max_cooldown))
        .unwrap_or(policy.base_cooldown)
        .min(policy.max_cooldown);
    let threshold = policy.failure_threshold.max(1);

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

pub(super) fn release_probe_if_in_flight(entry: &mut CircuitEntry, now: Instant) {
    if matches!(
        entry.state,
        CircuitState::HalfOpen {
            probe_in_flight: true
        }
    ) {
        entry.state = CircuitState::HalfOpen {
            probe_in_flight: false,
        };
        entry.updated_at = now;
    }
}
