#![warn(clippy::too_many_lines)]

mod config;
mod emit;
mod maintenance;
mod policy;
mod redact;

#[cfg(test)]
#[allow(clippy::too_many_lines)]
mod tests;

pub(super) use config::LoggingRuntimeState;
pub(in crate::engine) use redact::redact_sensitive_text;
