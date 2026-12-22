#![warn(clippy::too_many_lines)]

mod circuit_breaker;
mod dedupe_format;
mod error_classification;
mod paths;
mod streams;
mod sync_runtime;

pub use circuit_breaker::{
    CircuitBreakerReason, CircuitBreakerScanRequirement, CircuitBreakerTrigger,
};
#[cfg(test)]
pub(crate) use error_classification::is_non_retryable_apply_error;
pub(crate) use error_classification::{count_retryable_apply_errors, has_retryable_apply_errors};
pub(crate) use sync_runtime::{is_pure_attribute_touch, should_use_sync_rclone_barrier};
