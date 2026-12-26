pub mod api;
pub mod cli;
pub mod cloud_source;
pub mod cron_expr;
pub mod db;
pub mod drive_role;
pub mod engine;
pub mod filemanager;
pub mod gdrive;
pub mod integrations;
pub mod job_control;
pub mod logging;
pub mod media_catalog;
pub mod metadata;
pub mod metadata_transfer;
pub mod metrics;
pub mod models;
pub mod outbound;
pub mod path_confinement;
pub mod path_utils;
pub mod sa_provision;
pub mod strm;
pub mod updater;
pub mod workflow;

/// Builds the default internal event sink that forwards `SyncCoordinator` events
/// (`drive_push_completed`, `task_completed`, `circuit_breaker_triggered`) to the
/// workflow engine without creating a compile-time cycle between `engine` and `workflow`.
pub fn workflow_internal_event_sink() -> engine::InternalEventSink {
    std::sync::Arc::new(|coord, event_type, drive_id, task_id, payload| {
        workflow::dispatch_internal_event(coord, &event_type, drive_id, task_id, payload);
    })
}

#[cfg(test)]
#[path = "unit_tests/module_cycles.rs"]
mod module_cycle_tests;
