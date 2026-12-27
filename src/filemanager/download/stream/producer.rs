use super::super::tar::{
    produce_tar_gz_archive, produce_tar_range_entries, try_build_tar_virtual_layout,
    TarVirtualLayout,
};
use super::super::zip::produce_zip_archive;
use super::super::{ArchiveSourceCtx, ArchiveSourceEntry, FmArchiveFormat, PreparedArchivePlan};
use crate::engine::SyncCoordinator;
use crate::job_control::JobControl;
use anyhow::Result;
use axum::body::Bytes;
use std::sync::Arc;
use tokio::sync::mpsc;

pub(in crate::filemanager::download) struct ArchiveProduceSpec<'a> {
    pub(in crate::filemanager::download) format: FmArchiveFormat,
    pub(in crate::filemanager::download) use_zip64: bool,
    pub(in crate::filemanager::download) mtime: u64,
    pub(in crate::filemanager::download) entries: &'a [ArchiveSourceEntry],
    pub(in crate::filemanager::download) tar_layout: Option<&'a TarVirtualLayout>,
}

pub(in crate::filemanager::download) async fn produce_archive_entries(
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
                    owned_layout = try_build_tar_virtual_layout(spec.entries, spec.mtime)?;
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

pub(super) async fn produce_archive_stream(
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
                    owned_layout = try_build_tar_virtual_layout(&plan.entries, plan.created_mtime)?;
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
