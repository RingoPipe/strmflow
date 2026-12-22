#![warn(clippy::too_many_lines)]

mod background;
mod descriptions;
mod http_delivery;
mod registry;
mod storage_process;
mod sync_gdrive;
mod updater_archive;

pub use background::{
    drain_join_set, reap_join_set_finished, record_background_error, record_background_task_panic,
    record_join_error, record_join_result, record_watch_renewal, BackgroundPanicLogSink,
};
pub use http_delivery::{
    dec_sse_active_clients, http_status_class, inc_sse_active_clients, normalize_http_method,
    record_http_request, record_integration_request, record_notify_delivery, record_notify_dropped,
    record_sse_dropped_events, set_notify_queue_depth,
};
pub use registry::{install_prometheus_recorder, MetricsRuntimeOverrides};
pub use storage_process::{
    dec_sqlite_active_readers, inc_sqlite_active_readers, record_db_json_deserialize_error,
    record_log_dropped_event, record_log_write_error, record_sqlite_reader_wait,
    record_sqlite_writer_wait, refresh_scrape_gauges,
};
pub use sync_gdrive::{
    dec_active_job, inc_active_job, record_circuit_breaker_trigger, record_gdrive_api_call,
    record_gdrive_download_size_limit_rejection, record_gdrive_pool_error,
    record_gdrive_rate_slot_wait, record_gdrive_retry, record_oversized_meta_action,
    record_oversized_meta_skipped, record_sync_incremental_overflow, record_sync_run,
    record_workflow_run, set_pending_approval_batches, set_pending_oversized_meta_batches,
};
pub use updater_archive::{
    dec_archive_downloads_active, inc_archive_downloads_active, record_archive_download_bytes,
    record_archive_download_finished, record_updater_apply, record_updater_check,
    record_updater_restart_lease_expiration, updater_channel_label, ArchiveByteTracker,
    ArchiveDownloadGuard,
};
