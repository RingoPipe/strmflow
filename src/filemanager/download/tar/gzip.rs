use super::super::io_pipe::{
    broken_pipe_io_error, cancelled_io_error, check_cancelled, drain_out_buf_blocking,
    feed_cloud_stream_chunks, feed_local_chunks, recv_msg_blocking, send_raw_msg, wait_cancelled,
    BufferedOut,
};
use super::super::{ArchiveSourceCtx, ArchiveSourceEntry, ARCHIVE_CHANNEL_CAPACITY};
use super::header::{write_tar_entry_header, write_tar_padding};
use crate::job_control::JobControl;
use anyhow::{anyhow, bail, Result};
use axum::body::Bytes;
use flate2::write::GzEncoder;
use flate2::Compression;
use std::io::Write;
use std::sync::Arc;
use tokio::sync::mpsc;

pub(in crate::filemanager::download) enum TarGzEncoderMsg {
    StartEntry { archive_path: String, size: u64 },
    Data(Bytes),
    EndEntry { size: u64 },
    Finish,
}

pub(in crate::filemanager::download) fn run_tar_gz_encoder_blocking(
    mut raw_rx: mpsc::Receiver<TarGzEncoderMsg>,
    tx: mpsc::Sender<std::result::Result<Bytes, std::io::Error>>,
    mtime: u64,
    cancel: Option<Arc<JobControl>>,
    byte_tracker: Option<crate::metrics::ArchiveByteTracker>,
) -> std::io::Result<()> {
    #[cfg(test)]
    {
        *super::super::io_pipe::LAST_BLOCKING_ENCODER_THREAD.lock() =
            Some(std::thread::current().id());
    }
    let cancel_ref = cancel.as_deref();
    let tracker_ref = byte_tracker.as_ref();
    let mut gz = GzEncoder::new(BufferedOut::new(), Compression::fast());

    while let Some(msg) = recv_msg_blocking(&mut raw_rx, &tx, cancel_ref)? {
        match msg {
            TarGzEncoderMsg::StartEntry { archive_path, size } => {
                write_tar_entry_header(&mut gz, &archive_path, size, mtime)?;
                drain_out_buf_blocking(&mut gz.get_mut().buf, &tx, false, cancel_ref, tracker_ref)?;
            }
            TarGzEncoderMsg::Data(chunk) => {
                gz.write_all(&chunk)?;
                drain_out_buf_blocking(&mut gz.get_mut().buf, &tx, false, cancel_ref, tracker_ref)?;
            }
            TarGzEncoderMsg::EndEntry { size } => {
                write_tar_padding(&mut gz, size)?;
                drain_out_buf_blocking(&mut gz.get_mut().buf, &tx, false, cancel_ref, tracker_ref)?;
            }
            TarGzEncoderMsg::Finish => {
                gz.write_all(&[0u8; 1024])?;
                let mut out = gz.finish()?;
                drain_out_buf_blocking(&mut out.buf, &tx, true, cancel_ref, tracker_ref)?;
                return Ok(());
            }
        }
    }
    Ok(())
}

async fn feed_tar_gz_entry(
    ctx: &ArchiveSourceCtx<'_>,
    entry: &ArchiveSourceEntry,
    raw_tx: &mpsc::Sender<TarGzEncoderMsg>,
) -> Result<()> {
    match entry {
        ArchiveSourceEntry::Local {
            archive_path,
            disk_path,
            size,
        } => {
            let mut file = tokio::fs::File::open(disk_path).await?;
            let file_len = file.metadata().await?.len();
            let actual_size = file_len.max(*size);
            send_raw_msg(
                raw_tx,
                TarGzEncoderMsg::StartEntry {
                    archive_path: archive_path.clone(),
                    size: actual_size,
                },
                ctx.cancel,
            )
            .await?;
            let written = feed_local_chunks(
                &mut file,
                Some(actual_size),
                raw_tx,
                ctx.cancel,
                TarGzEncoderMsg::Data,
            )
            .await?;
            let remaining = actual_size.saturating_sub(written);
            if remaining > 0 {
                bail!(
                    "归档条目 '{}' 读取提前结束（预期 {} 字节，缺少 {} 字节）",
                    archive_path,
                    actual_size,
                    remaining
                );
            }
            send_raw_msg(
                raw_tx,
                TarGzEncoderMsg::EndEntry { size: actual_size },
                ctx.cancel,
            )
            .await?;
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
            let actual_size = resp.content_length().unwrap_or(*size);
            send_raw_msg(
                raw_tx,
                TarGzEncoderMsg::StartEntry {
                    archive_path: archive_path.clone(),
                    size: actual_size,
                },
                ctx.cancel,
            )
            .await?;
            let written = feed_cloud_stream_chunks(
                resp,
                Some(actual_size),
                raw_tx,
                ctx.cancel,
                TarGzEncoderMsg::Data,
            )
            .await?;
            let remaining = actual_size.saturating_sub(written);
            if remaining > 0 {
                bail!(
                    "云端归档条目 '{}' 读取提前结束（预期 {} 字节，缺少 {} 字节）",
                    archive_path,
                    actual_size,
                    remaining
                );
            }
            send_raw_msg(
                raw_tx,
                TarGzEncoderMsg::EndEntry { size: actual_size },
                ctx.cancel,
            )
            .await?;
        }
    }
    Ok(())
}

pub(in crate::filemanager::download) async fn produce_tar_gz_archive(
    ctx: &ArchiveSourceCtx<'_>,
    mtime: u64,
    entries: &[ArchiveSourceEntry],
    tx: mpsc::Sender<std::result::Result<Bytes, std::io::Error>>,
    cancel_arc: Option<Arc<JobControl>>,
) -> Result<()> {
    let (raw_tx, raw_rx) = mpsc::channel::<TarGzEncoderMsg>(ARCHIVE_CHANNEL_CAPACITY);
    let byte_tracker = ctx.byte_tracker.clone();
    let worker = tokio::task::spawn_blocking(move || {
        run_tar_gz_encoder_blocking(raw_rx, tx, mtime, cancel_arc, byte_tracker)
    });

    let feed_result: Result<()> = async {
        for entry in entries {
            check_cancelled(ctx.cancel)?;
            feed_tar_gz_entry(ctx, entry, &raw_tx).await?;
        }
        send_raw_msg(&raw_tx, TarGzEncoderMsg::Finish, ctx.cancel).await?;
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
