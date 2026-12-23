use super::super::io_pipe::is_client_aborted_error;
use super::super::{PreparedArchivePlan, ARCHIVE_CHANNEL_CAPACITY};
use super::producer::produce_archive_stream;
use crate::engine::SyncCoordinator;
use axum::body::Bytes;
use std::sync::Arc;
use tokio::sync::{mpsc, OwnedSemaphorePermit};

pub(in crate::filemanager::download) fn spawn_archive_producer(
    coord: SyncCoordinator,
    plan: Arc<PreparedArchivePlan>,
    range: Option<(u64, u64)>,
    permit: Option<OwnedSemaphorePermit>,
    log_label: &'static str,
) -> Option<mpsc::Receiver<std::result::Result<Bytes, std::io::Error>>> {
    if coord.is_shutting_down() {
        return None;
    }
    let (tx, rx) =
        mpsc::channel::<std::result::Result<Bytes, std::io::Error>>(ARCHIVE_CHANNEL_CAPACITY);
    let err_tx = tx.clone();
    let coord_for_task = coord.clone();
    let format = plan.format.code();
    let mode = if range.is_some() { "range" } else { "full" };
    let spawned = coord.spawn_background_task(async move {
        let _permit = permit;
        let guard = crate::metrics::ArchiveDownloadGuard::new(format, mode);
        let byte_tracker = guard.byte_tracker();
        let shutdown_guard = coord_for_task.shutdown_linked_control();
        let cancel = shutdown_guard.control_arc();
        match produce_archive_stream(
            coord_for_task,
            plan,
            range,
            tx,
            Arc::clone(&cancel),
            Some(byte_tracker),
        )
        .await
        {
            Ok(()) => {
                let (bytes_sent, elapsed) = guard.finish("completed");
                tracing::info!(
                    component = "filemanager",
                    format = format,
                    mode = mode,
                    outcome = "completed",
                    bytes_sent = bytes_sent,
                    duration_ms = elapsed.as_millis() as u64,
                    "File manager archive stream completed"
                );
            }
            Err(err) => {
                let outcome = if is_client_aborted_error(&err) {
                    "client_aborted"
                } else {
                    "error"
                };
                let (bytes_sent, elapsed) = guard.finish(outcome);
                if outcome == "client_aborted" {
                    tracing::info!(
                        component = "filemanager",
                        format = format,
                        mode = mode,
                        outcome = outcome,
                        bytes_sent = bytes_sent,
                        duration_ms = elapsed.as_millis() as u64,
                        "File manager archive stream aborted by client"
                    );
                } else if !cancel.is_cancelled() {
                    tracing::warn!(
                        component = "filemanager",
                        format = format,
                        mode = mode,
                        outcome = outcome,
                        bytes_sent = bytes_sent,
                        duration_ms = elapsed.as_millis() as u64,
                        error = %err,
                        "{}",
                        log_label
                    );
                    tokio::select! {
                        biased;
                        _ = cancel.cancelled() => {}
                        _ = err_tx.send(Err(std::io::Error::other(err.to_string()))) => {}
                    }
                } else {
                    tracing::info!(
                        component = "filemanager",
                        format = format,
                        mode = mode,
                        outcome = outcome,
                        bytes_sent = bytes_sent,
                        duration_ms = elapsed.as_millis() as u64,
                        "File manager archive stream cancelled during shutdown"
                    );
                }
            }
        }
    });
    if spawned {
        Some(rx)
    } else {
        None
    }
}
