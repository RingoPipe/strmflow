use super::helpers::{compute_exact_archive_size, parse_single_byte_range};
use super::io_pipe::is_client_aborted_error;
use super::tar::{
    build_tar_virtual_layout, produce_tar_gz_archive, produce_tar_range_entries, TarVirtualLayout,
};
use super::zip::produce_zip_archive;
use super::{
    ArchiveSourceCtx, ArchiveSourceEntry, FmArchiveFormat, FmDownloadStream, PreparedArchivePlan,
    ARCHIVE_CHANNEL_CAPACITY,
};
use crate::engine::SyncCoordinator;
use crate::job_control::JobControl;
use anyhow::Result;
use axum::body::{Body, Bytes};
use axum::http::StatusCode;
use std::sync::Arc;
use tokio::sync::{mpsc, OwnedSemaphorePermit};

pub(super) struct ArchiveProduceSpec<'a> {
    pub(super) format: FmArchiveFormat,
    pub(super) use_zip64: bool,
    pub(super) mtime: u64,
    pub(super) entries: &'a [ArchiveSourceEntry],
    pub(super) tar_layout: Option<&'a TarVirtualLayout>,
}

pub(super) async fn produce_archive_entries(
    ctx: &ArchiveSourceCtx<'_>,
    spec: ArchiveProduceSpec<'_>,
    tx: mpsc::Sender<std::result::Result<Bytes, std::io::Error>>,
    cancel_arc: Option<Arc<JobControl>>,
) -> Result<()> {
    match spec.format {
        FmArchiveFormat::Zip | FmArchiveFormat::ZipStore => {
            produce_zip_archive(
                ctx,
                spec.format,
                spec.use_zip64,
                spec.entries,
                tx,
                cancel_arc,
            )
            .await
        }
        FmArchiveFormat::Tar => {
            let owned_layout;
            let layout = match spec.tar_layout {
                Some(cached) => cached,
                None => {
                    owned_layout = build_tar_virtual_layout(spec.entries, spec.mtime);
                    &owned_layout
                }
            };
            if layout.total_size > 0 {
                produce_tar_range_entries(
                    ctx,
                    spec.entries,
                    layout,
                    (0, layout.total_size - 1),
                    tx,
                )
                .await?;
            }
            Ok(())
        }
        FmArchiveFormat::TarGz => {
            produce_tar_gz_archive(ctx, spec.mtime, spec.entries, tx, cancel_arc).await
        }
    }
}

async fn produce_archive_stream(
    coord: SyncCoordinator,
    plan: Arc<PreparedArchivePlan>,
    range: Option<(u64, u64)>,
    tx: mpsc::Sender<std::result::Result<Bytes, std::io::Error>>,
    cancel: Arc<JobControl>,
    byte_tracker: Option<crate::metrics::ArchiveByteTracker>,
) -> Result<()> {
    let ctx = ArchiveSourceCtx {
        coord: Some(&coord),
        cloud_ctx: &plan.cloud_ctx,
        cancel: Some(cancel.as_ref()),
        byte_tracker,
    };
    if plan.format == FmArchiveFormat::Tar {
        if let Some((start, end)) = range {
            let owned_layout;
            let layout = match plan.tar_layout.as_deref() {
                Some(cached) => cached,
                None => {
                    owned_layout = build_tar_virtual_layout(&plan.entries, plan.created_mtime);
                    &owned_layout
                }
            };
            return produce_tar_range_entries(&ctx, &plan.entries, layout, (start, end), tx).await;
        }
    }
    produce_archive_entries(
        &ctx,
        ArchiveProduceSpec {
            format: plan.format,
            use_zip64: plan.use_zip64,
            mtime: plan.created_mtime,
            entries: &plan.entries,
            tar_layout: plan.tar_layout.as_deref(),
        },
        tx,
        Some(Arc::clone(&cancel)),
    )
    .await
}

pub(super) fn spawn_archive_producer(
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

pub fn stream_prepared_archive(
    coord: SyncCoordinator,
    plan: Arc<PreparedArchivePlan>,
    range_header: Option<&str>,
    head_only: bool,
    permit: Option<OwnedSemaphorePermit>,
) -> Option<FmDownloadStream> {
    let filename = plan.filename.clone();
    let content_type = plan.format.content_type().to_string();
    let total_exact = match plan.format {
        FmArchiveFormat::Tar => plan
            .tar_layout
            .as_ref()
            .map(|l| l.total_size)
            .or_else(|| compute_exact_archive_size(plan.format, &plan.entries, plan.use_zip64)),
        _ => compute_exact_archive_size(plan.format, &plan.entries, plan.use_zip64),
    };

    if plan.format == FmArchiveFormat::Tar {
        if let Some(total_size) = total_exact {
            if let Some(raw_range) = range_header
                .map(str::trim)
                .filter(|s| s.starts_with("bytes=") && !s.contains(','))
            {
                if let Some((start, end)) = parse_single_byte_range(raw_range, total_size) {
                    let chunk_len = end - start + 1;
                    if head_only {
                        return Some(FmDownloadStream {
                            body: Body::empty(),
                            filename,
                            content_type,
                            content_length: Some(chunk_len),
                            status: StatusCode::PARTIAL_CONTENT,
                            content_range: Some(format!("bytes {}-{}/{}", start, end, total_size)),
                            accept_ranges: true,
                        });
                    }
                    let rx = spawn_archive_producer(
                        coord,
                        plan,
                        Some((start, end)),
                        permit,
                        "File manager TAR range stream failed",
                    )?;
                    return Some(FmDownloadStream {
                        body: Body::from_stream(tokio_stream::wrappers::ReceiverStream::new(rx)),
                        filename,
                        content_type,
                        content_length: Some(chunk_len),
                        status: StatusCode::PARTIAL_CONTENT,
                        content_range: Some(format!("bytes {}-{}/{}", start, end, total_size)),
                        accept_ranges: true,
                    });
                }
                return Some(FmDownloadStream {
                    body: Body::empty(),
                    filename,
                    content_type,
                    content_length: Some(0),
                    status: StatusCode::RANGE_NOT_SATISFIABLE,
                    content_range: Some(format!("bytes */{}", total_size)),
                    accept_ranges: true,
                });
            }
        }
    }

    let accept_ranges = plan.format == FmArchiveFormat::Tar && total_exact.is_some();
    if head_only {
        return Some(FmDownloadStream {
            body: Body::empty(),
            filename,
            content_type,
            content_length: total_exact,
            status: StatusCode::OK,
            content_range: None,
            accept_ranges,
        });
    }
    let rx = spawn_archive_producer(
        coord,
        plan,
        None,
        permit,
        "File manager archive stream failed",
    )?;
    let body_stream = tokio_stream::wrappers::ReceiverStream::new(rx);
    Some(FmDownloadStream {
        body: Body::from_stream(body_stream),
        filename,
        content_type,
        content_length: total_exact,
        status: StatusCode::OK,
        content_range: None,
        accept_ranges,
    })
}
