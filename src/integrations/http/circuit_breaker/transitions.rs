use super::state::{CircuitBreakerPolicy, CircuitEntry, CircuitState};
use std::time::{Duration, Instant};

pub(super) fn open_remaining(state: &CircuitState) -> Option<Duration> {
    match *state {
        CircuitState::Closed { .. } => None,
        CircuitState::Open {
            opened_at,
            cooldown,
        } => cooldown
            .checked_sub(opened_at.elapsed())
            .filter(|r| !r.is_zero()),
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
            if let Some(remaining) = cooldown
                .checked_sub(opened_at.elapsed())
                .filter(|r| !r.is_zero())
            {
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::integrations::http::circuit_breaker::state::circuit_breaker_target_key;

    #[test]
    fn circuit_breaker_target_key_normalizes_case_port_and_path() {
        assert_eq!(
            circuit_breaker_target_key("  HTTPS://API.Example.COM:8443/v1/ "),
            "https://api.example.com:8443/v1"
        );
        assert_eq!(
            circuit_breaker_target_key("http://LocalHost/rc/"),
            "http://localhost/rc"
        );
        assert_eq!(circuit_breaker_target_key("  Not-A-Url///  "), "not-a-url");
    }

    #[test]
    fn circuit_transitions_clamp_zero_threshold_and_retry_after_bounds() {
        let now = Instant::now();
        let mut entry = CircuitEntry {
            state: CircuitState::Closed {
                consecutive_failures: 0,
            },
            updated_at: now,
        };
        let policy = CircuitBreakerPolicy {
            failure_threshold: 0,
            base_cooldown: Duration::from_secs(10),
            max_cooldown: Duration::from_secs(30),
        };

        apply_failure(
            &mut entry,
            policy,
            false,
            Some(Duration::from_secs(120)),
            now,
        );
        match entry.state {
            CircuitState::Open { cooldown, .. } => {
                assert_eq!(cooldown, Duration::from_secs(30));
            }
            other => panic!("expected Open after clamped threshold=1, got {other:?}"),
        }
        assert!(open_remaining(&entry.state).is_some());
        assert!(try_acquire_existing(&mut entry, now).is_err());

        // Simulate expired cooldown to transition Open -> HalfOpen.
        entry.state = CircuitState::Open {
            opened_at: now.checked_sub(Duration::from_secs(60)).unwrap_or(now),
            cooldown: Duration::ZERO,
        };
        assert_eq!(try_acquire_existing(&mut entry, now), Ok(true));
        assert!(open_remaining(&entry.state).is_some());
        assert_eq!(
            try_acquire_existing(&mut entry, now),
            Err(Duration::from_secs(1))
        );

        release_probe_if_in_flight(&mut entry, now);
        assert!(open_remaining(&entry.state).is_none());
        assert_eq!(try_acquire_existing(&mut entry, now), Ok(true));

        // Half-open failure immediately re-opens with retry_after floored by base_cooldown.
        apply_failure(&mut entry, policy, true, Some(Duration::from_secs(2)), now);
        match entry.state {
            CircuitState::Open { cooldown, .. } => {
                assert_eq!(cooldown, Duration::from_secs(10));
            }
            other => panic!("expected Open after half-open failure, got {other:?}"),
        }

        // Zero cooldown expires immediately even when opened_at.elapsed() is zero.
        let fresh_now = Instant::now();
        entry.state = CircuitState::Open {
            opened_at: fresh_now,
            cooldown: Duration::ZERO,
        };
        assert!(open_remaining(&entry.state).is_none());
        assert_eq!(try_acquire_existing(&mut entry, fresh_now), Ok(true));

        apply_success(&mut entry, now);
        assert!(matches!(
            entry.state,
            CircuitState::Closed {
                consecutive_failures: 0
            }
        ));
    }
}
