use super::super::helpers::{compute_exact_archive_size, parse_single_byte_range};
use super::super::{FmArchiveFormat, FmDownloadStream, PreparedArchivePlan};
use super::runner::spawn_archive_producer;
use crate::engine::SyncCoordinator;
use axum::body::Body;
use axum::http::StatusCode;
use std::sync::Arc;
use tokio::sync::OwnedSemaphorePermit;

fn resolve_total_archive_size(plan: &PreparedArchivePlan) -> Option<u64> {
    match plan.format {
        FmArchiveFormat::Tar => plan
            .tar_layout
            .as_ref()
            .map(|l| l.total_size)
            .or_else(|| compute_exact_archive_size(plan.format, &plan.entries, plan.use_zip64)),
        _ => compute_exact_archive_size(plan.format, &plan.entries, plan.use_zip64),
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
    let total_exact = resolve_total_archive_size(&plan);

    if plan.format == FmArchiveFormat::Tar {
        if let Some(total_size) = total_exact {
            if let Some(raw_range) = range_header
                .map(str::trim)
                .filter(|s| s.starts_with("bytes=") && !s.contains(','))
            {
                if let Some((start, end)) = parse_single_byte_range(raw_range, total_size) {
                    let chunk_len = end.saturating_sub(start).saturating_add(1);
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
