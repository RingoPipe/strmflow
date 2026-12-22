#![warn(clippy::too_many_lines)]

mod config;
mod emit;
mod maintenance;
mod policy;

#[cfg(test)]
#[allow(clippy::too_many_lines)]
mod tests;

pub(super) use config::LoggingRuntimeState;
