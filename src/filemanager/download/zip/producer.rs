use super::super::helpers::is_precompressed_media_ext;
use super::super::io_pipe::{
    broken_pipe_io_error, cancelled_io_error, check_cancelled, feed_cloud_stream_chunks,
    feed_local_chunks, send_raw_msg, wait_cancelled,
};
use super::super::{
    ArchiveSourceCtx, ArchiveSourceEntry, FmArchiveFormat, ARCHIVE_CHANNEL_CAPACITY,
};
use super::encoder::{run_zip_encoder_blocking, ZipEncoderMsg};
use crate::job_control::JobControl;
use anyhow::{anyhow, bail, Result};
use axum::body::Bytes;
use std::sync::Arc;
use tokio::sync::mpsc;

async fn feed_zip_entry(
    ctx: &ArchiveSourceCtx<'_>,
    entry: &ArchiveSourceEntry,
    exact_size: Option<u64>,
    raw_tx: &mpsc::Sender<ZipEncoderMsg>,
) -> Result<()> {
    let (archive_path, expected_min, written) = match entry {
        ArchiveSourceEntry::Local {
            archive_path,
            disk_path,
            size,
        } => {
            let mut file = tokio::fs::File::open(disk_path).await?;
            let file_len = file.metadata().await?.len();
            let expected_min = exact_size.unwrap_or_else(|| file_len.max(*size));
            let written = feed_local_chunks(
                &mut file,
                exact_size,
                raw_tx,
                ctx.cancel,
                ZipEncoderMsg::Data,
            )
            .await?;
            (archive_path.as_str(), Some(expected_min), written)
        }
        ArchiveSourceEntry::Cloud {
            archive_path,
            node_id,
            size,
        } => {
            let Some(coord) = ctx.coord else {
                bail!("缺少云端调度上下文");
            };
            let Some((drive, acc)) = ctx.cloud_ctx.as_ref() else {
                bail!("缺少云端网盘上下文");
            };
            let resp = tokio::select! {
                biased;
                _ = wait_cancelled(ctx.cancel) => return Err(cancelled_io_error().into()),
                _ = raw_tx.closed() => return Err(broken_pipe_io_error().into()),
                res = coord.download_cloud_file_stream(drive, acc, node_id) => res?,
            };
            let expected_min = exact_size
                .or_else(|| resp.content_length())
                .or((*size > 0).then_some(*size));
            let written =
                feed_cloud_stream_chunks(resp, exact_size, raw_tx, ctx.cancel, ZipEncoderMsg::Data)
                    .await?;
            (archive_path.as_str(), expected_min, written)
        }
    };
    if let Some(expected) = expected_min {
        if written < expected {
            bail!(
                "归档条目 '{}' 读取提前结束（预期 {} 字节，实际 {} 字节）",
                archive_path,
                expected,
                written
            );
        }
    }
    Ok(())
}

pub(in crate::filemanager::download) async fn produce_zip_archive(
    ctx: &ArchiveSourceCtx<'_>,
    format: FmArchiveFormat,
    use_zip64: bool,
    entries: &[ArchiveSourceEntry],
    tx: mpsc::Sender<std::result::Result<Bytes, std::io::Error>>,
    cancel_arc: Option<Arc<JobControl>>,
) -> Result<()> {
    let (raw_tx, raw_rx) = mpsc::channel::<ZipEncoderMsg>(ARCHIVE_CHANNEL_CAPACITY);
    let entry_count = entries.len();
    let byte_tracker = ctx.byte_tracker.clone();
    let worker = tokio::task::spawn_blocking(move || {
        run_zip_encoder_blocking(raw_rx, tx, use_zip64, entry_count, cancel_arc, byte_tracker)
    });

    let feed_result: Result<()> = async {
        for entry in entries {
            check_cancelled(ctx.cancel)?;
            let (archive_path, planned_size) = match entry {
                ArchiveSourceEntry::Local {
                    archive_path, size, ..
                }
                | ArchiveSourceEntry::Cloud {
                    archive_path, size, ..
                } => (archive_path, *size),
            };
            let use_deflate =
                format == FmArchiveFormat::Zip && !is_precompressed_media_ext(archive_path);
            let exact_size = if format == FmArchiveFormat::ZipStore {
                Some(planned_size)
            } else {
                None
            };
            send_raw_msg(
                &raw_tx,
                ZipEncoderMsg::StartEntry {
                    name: archive_path.as_bytes().to_vec(),
                    use_deflate,
                },
                ctx.cancel,
            )
            .await?;
            feed_zip_entry(ctx, entry, exact_size, &raw_tx).await?;
            send_raw_msg(&raw_tx, ZipEncoderMsg::EndEntry, ctx.cancel).await?;
        }
        send_raw_msg(&raw_tx, ZipEncoderMsg::Finish, ctx.cancel).await?;
        Ok(())
    }
    .await;

    drop(raw_tx);
    let worker_res = worker
        .await
        .map_err(|e| anyhow!("归档压缩任务异常退出: {}", e))?;
    feed_result?;
    worker_res?;
    Ok(())
}
