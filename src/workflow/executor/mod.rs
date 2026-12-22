#![warn(clippy::too_many_lines)]

mod events;
mod records;
mod runner;
mod state;

pub(crate) const DEFAULT_WORKFLOW_NODE_CONCURRENCY: usize = 8;

pub use events::dispatch_internal_event;
pub(super) use events::log_background_workflow_error;
pub use records::{cancel_prepersisted_run_record, fail_prepersisted_run_record};
#[cfg(test)]
pub(crate) use runner::execute_workflow_with_node_concurrency;
pub use runner::{
    execute_reserved_workflow, execute_reserved_workflow_with_started_at, execute_workflow,
    ReservedWorkflowRun,
};
