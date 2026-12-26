#![warn(clippy::too_many_lines)]

mod async_api;
mod mutations;
mod queries;
mod recovery;

#[cfg(test)]
#[allow(clippy::too_many_lines)]
mod tests;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct WorkflowRecoveryReport {
    pub interrupted_runs: usize,
    pub updated_workflows: usize,
}
