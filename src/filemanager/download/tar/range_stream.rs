use super::super::io_pipe::{
    broken_pipe_io_error, cancelled_io_error, check_cancelled, send_stream_chunk, wait_cancelled,
};
use super::super::{ArchiveSourceCtx, ArchiveSourceEntry, DOWNLOAD_CHUNK_BYTES};
use super::layout::{TarVirtualLayout, TarVirtualSegment};
use anyhow::{anyhow, bail, Result};
use axum::body::Bytes;
use axum::http::StatusCode;
use futures::StreamExt;
use std::io::SeekFrom;
use std::path::Path;
use tokio::io::{AsyncReadExt, AsyncSeekExt};
use tokio::sync::mpsc;

async fn stream_tar_local_entry_slice(
    ctx: &ArchiveSourceCtx<'_>,
    archive_path: &str,
    disk_path: &Path,
    slice_start: u64,
    want_len: u64,
    tx: &mpsc::Sender<std::result::Result<Bytes, std::io::Error>>,
) -> Result<()> {
    let mut file = tokio::fs::File::open(disk_path).await?;
    if slice_start > 0 {
        file.seek(SeekFrom::Start(slice_start)).await?;
    }
    let mut remaining = want_len;
    let mut buf = vec![0u8; DOWNLOAD_CHUNK_BYTES];
    while remaining > 0 {
        check_cancelled(ctx.cancel)?;
        let to_read = remaining.min(buf.len() as u64) as usize;
        let n = tokio::select! {
            biased;
            _ = wait_cancelled(ctx.cancel) => return Err(cancelled_io_error().into()),
            _ = tx.closed() => return Err(broken_pipe_io_error().into()),
            res = file.read(&mut buf[..to_read]) => res?,
        };
        if n == 0 {
            break;
        }
        send_stream_chunk(
            tx,
            Bytes::copy_from_slice(&buf[..n]),
            ctx.cancel,
            ctx.byte_tracker.as_ref(),
        )
        .await?;
        remaining -= n as u64;
    }
    if remaining > 0 {
        bail!(
            "归档条目 '{}' 读取提前结束（预期 {} 字节，缺少 {} 字节）",
            archive_path,
            want_len,
            remaining
        );
    }
    Ok(())
}

async fn stream_tar_cloud_entry_slice(
    ctx: &ArchiveSourceCtx<'_>,
    archive_path: &str,
    node_id: &str,
    slice_start: u64,
    slice_end_excl: u64,
    want_len: u64,
    tx: &mpsc::Sender<std::result::Result<Bytes, std::io::Error>>,
) -> Result<()> {
    let Some(coord) = ctx.coord else {
        bail!("缺少云端调度上下文");
    };
    let Some((drive, acc)) = ctx.cloud_ctx.as_ref() else {
        bail!("缺少云端网盘上下文");
    };
    let cloud_range = format!("bytes={}-{}", slice_start, slice_end_excl - 1);
    let resp = tokio::select! {
        biased;
        _ = wait_cancelled(ctx.cancel) => return Err(cancelled_io_error().into()),
        _ = tx.closed() => return Err(broken_pipe_io_error().into()),
        res = coord.download_cloud_file_stream_range(
            drive,
            acc,
            node_id,
            Some(&cloud_range),
        ) => res?,
    };
    let mut skip = if resp.status() == StatusCode::OK {
        slice_start
    } else {
        0
    };
    let mut remaining = want_len;
    let mut stream = resp.bytes_stream();
    while remaining > 0 {
        check_cancelled(ctx.cancel)?;
        let next_item = tokio::select! {
            biased;
            _ = wait_cancelled(ctx.cancel) => return Err(cancelled_io_error().into()),
            _ = tx.closed() => return Err(broken_pipe_io_error().into()),
            item = stream.next() => item,
        };
        let Some(item) = next_item else {
            break;
        };
        let chunk = item.map_err(|e| anyhow!("云端文件流中断: {}", e.without_url()))?;
        let mut slice = chunk;
        if skip > 0 {
            let drop_n = (slice.len() as u64).min(skip) as usize;
            skip -= drop_n as u64;
            if drop_n >= slice.len() {
                continue;
            }
            slice = slice.slice(drop_n..);
        }
        let take = (slice.len() as u64).min(remaining) as usize;
        if take > 0 {
            send_stream_chunk(
                tx,
                slice.slice(0..take),
                ctx.cancel,
                ctx.byte_tracker.as_ref(),
            )
            .await?;
            remaining -= take as u64;
        }
    }
    if remaining > 0 {
        bail!(
            "云端归档条目 '{}' 读取提前结束（预期 {} 字节，缺少 {} 字节）",
            archive_path,
            want_len,
            remaining
        );
    }
    Ok(())
}

pub(in crate::filemanager::download) async fn produce_tar_range_entries(
    ctx: &ArchiveSourceCtx<'_>,
    entries: &[ArchiveSourceEntry],
    layout: &TarVirtualLayout,
    range: (u64, u64),
    tx: mpsc::Sender<std::result::Result<Bytes, std::io::Error>>,
) -> Result<()> {
    let (range_start, range_end) = range;
    let target_end_excl = range_end.saturating_add(1);
    let start_idx = layout
        .segments
        .partition_point(|seg| seg.offset().saturating_add(seg.len()) <= range_start);

    for seg in &layout.segments[start_idx..] {
        check_cancelled(ctx.cancel)?;
        let seg_start = seg.offset();
        let seg_end_excl = seg_start.saturating_add(seg.len());
        if seg_start >= target_end_excl {
            break;
        }
        let slice_start = range_start.saturating_sub(seg_start);
        let slice_end_excl = target_end_excl.min(seg_end_excl).saturating_sub(seg_start);
        let want_len = slice_end_excl.saturating_sub(slice_start);
        if want_len == 0 {
            continue;
        }

        match seg {
            TarVirtualSegment::Bytes { data, .. } => {
                let mut pos = slice_start as usize;
                let end = slice_end_excl as usize;
                while pos < end {
                    let next = (pos + DOWNLOAD_CHUNK_BYTES).min(end);
                    send_stream_chunk(
                        &tx,
                        Bytes::copy_from_slice(&data[pos..next]),
                        ctx.cancel,
                        ctx.byte_tracker.as_ref(),
                    )
                    .await?;
                    pos = next;
                }
            }
            TarVirtualSegment::Entry { entry_idx, .. } => match &entries[*entry_idx] {
                ArchiveSourceEntry::Local {
                    archive_path,
                    disk_path,
                    ..
                } => {
                    stream_tar_local_entry_slice(
                        ctx,
                        archive_path,
                        disk_path,
                        slice_start,
                        want_len,
                        &tx,
                    )
                    .await?;
                }
                ArchiveSourceEntry::Cloud {
                    archive_path,
                    node_id,
                    ..
                } => {
                    stream_tar_cloud_entry_slice(
                        ctx,
                        archive_path,
                        node_id,
                        slice_start,
                        slice_end_excl,
                        want_len,
                        &tx,
                    )
                    .await?;
                }
            },
        }
    }
    Ok(())
}
