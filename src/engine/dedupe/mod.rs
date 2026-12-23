mod dir_merge;
mod entry;
mod file_exec;
mod file_plan;
mod orchestrate;
mod prune;
mod setup;
mod state;

#[cfg(test)]
pub(super) use file_exec::acquire_permit_cancellable;
pub(super) use orchestrate::reconcile_drive_duplicates_with_job;
pub(super) use state::{DedupeExecutionContext, DedupePoolConfig};
