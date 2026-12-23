mod execute;
mod prepare;
mod reconcile;
mod task_config;

pub use execute::sync_selected_from_cloud;

#[cfg(test)]
pub(super) use task_config::{build_adhoc_sync_task, resolve_sync_task_and_paths};
