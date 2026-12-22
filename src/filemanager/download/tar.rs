use super::io_pipe::{
    broken_pipe_io_error, cancelled_io_error, check_cancelled, drain_out_buf_blocking,
    feed_cloud_stream_chunks, feed_local_chunks, recv_msg_blocking, send_raw_msg,
    send_stream_chunk, wait_cancelled, BufferedOut,
};
use super::{ArchiveSourceCtx, ArchiveSourceEntry, ARCHIVE_CHANNEL_CAPACITY, DOWNLOAD_CHUNK_BYTES};
use crate::job_control::JobControl;
use anyhow::{anyhow, bail, Result};
use axum::body::Bytes;
use axum::http::StatusCode;
use flate2::write::GzEncoder;
use flate2::Compression;
use futures::StreamExt;
use std::io::{SeekFrom, Write};
use std::path::Path;
use std::sync::Arc;
use tokio::io::{AsyncReadExt, AsyncSeekExt};
use tokio::sync::mpsc;

fn write_tar_octal(buf: &mut [u8], value: u64) {
    let width = buf.len().saturating_sub(1);
    let formatted = format!("{:0width$o}", value, width = width);
    let bytes = formatted.as_bytes();
    let start = bytes.len().saturating_sub(width);
    buf[..width].copy_from_slice(&bytes[start..]);
    buf[width] = 0;
}

/// Writes a 12-byte TAR size field using octal for <8 GiB and GNU base-256 for >=8 GiB files.
pub(super) fn write_tar_size(buf: &mut [u8], size: u64) {
    if size <= 0o77_777_777_777 {
        write_tar_octal(buf, size);
    } else {
        buf.fill(0);
        buf[0] = 0x80;
        let be = size.to_be_bytes();
        let start = buf.len().saturating_sub(be.len());
        buf[start..].copy_from_slice(&be);
    }
}

fn build_tar_header_block(name_bytes: &[u8], size: u64, typeflag: u8, mtime: u64) -> [u8; 512] {
    let mut hdr = [0u8; 512];
    let copy_len = name_bytes.len().min(100);
    hdr[..copy_len].copy_from_slice(&name_bytes[..copy_len]);
    write_tar_octal(&mut hdr[100..108], 0o644);
    write_tar_octal(&mut hdr[108..116], 0);
    write_tar_octal(&mut hdr[116..124], 0);
    write_tar_size(&mut hdr[124..136], size);
    write_tar_octal(&mut hdr[136..148], mtime);
    hdr[148..156].fill(b' ');
    hdr[156] = typeflag;
    hdr[257..263].copy_from_slice(b"ustar\0");
    hdr[263..265].copy_from_slice(b"00");
    let checksum: u32 = hdr.iter().map(|&b| b as u32).sum();
    let chk_str = format!("{:06o}\0 ", checksum);
    hdr[148..156].copy_from_slice(chk_str.as_bytes());
    hdr
}

fn build_tar_entry_header_bytes(path: &str, size: u64, mtime: u64) -> Vec<u8> {
    let path_bytes = path.as_bytes();
    let mut out = Vec::with_capacity(if path_bytes.len() > 100 { 1536 } else { 512 });
    if path_bytes.len() > 100 {
        let mut long_name = path_bytes.to_vec();
        long_name.push(0);
        let long_hdr =
            build_tar_header_block(b"././@LongLink", long_name.len() as u64, b'L', mtime);
        out.extend_from_slice(&long_hdr);
        out.extend_from_slice(&long_name);
        let pad = (512 - (long_name.len() % 512)) % 512;
        if pad > 0 {
            out.resize(out.len() + pad, 0);
        }
    }
    let hdr = build_tar_header_block(path_bytes, size, b'0', mtime);
    out.extend_from_slice(&hdr);
    out
}

pub(super) fn write_tar_entry_header<W: Write>(
    w: &mut W,
    path: &str,
    size: u64,
    mtime: u64,
) -> std::io::Result<()> {
    let bytes = build_tar_entry_header_bytes(path, size, mtime);
    w.write_all(&bytes)
}

pub(super) fn write_tar_padding<W: Write>(w: &mut W, size: u64) -> std::io::Result<()> {
    let rem = (size % 512) as usize;
    if rem > 0 {
        w.write_all(&vec![0u8; 512 - rem])?;
    }
    Ok(())
}

#[derive(Debug, Clone)]
pub(super) enum TarVirtualSegment {
    Bytes {
        offset: u64,
        data: Vec<u8>,
    },
    Entry {
        offset: u64,
        entry_idx: usize,
        size: u64,
    },
}

impl TarVirtualSegment {
    fn offset(&self) -> u64 {
        match self {
            Self::Bytes { offset, .. } | Self::Entry { offset, .. } => *offset,
        }
    }

    fn len(&self) -> u64 {
        match self {
            Self::Bytes { data, .. } => data.len() as u64,
            Self::Entry { size, .. } => *size,
        }
    }
}

#[derive(Debug, Clone)]
pub(super) struct TarVirtualLayout {
    pub(super) segments: Vec<TarVirtualSegment>,
    pub(super) total_size: u64,
}

pub(super) fn build_tar_virtual_layout(
    entries: &[ArchiveSourceEntry],
    mtime: u64,
) -> TarVirtualLayout {
    let mut segments = Vec::with_capacity(entries.len() * 3 + 1);
    let mut cursor: u64 = 0;
    for (entry_idx, entry) in entries.iter().enumerate() {
        let (archive_path, size) = match entry {
            ArchiveSourceEntry::Local {
                archive_path, size, ..
            }
            | ArchiveSourceEntry::Cloud {
                archive_path, size, ..
            } => (archive_path.as_str(), *size),
        };
        let hdr = build_tar_entry_header_bytes(archive_path, size, mtime);
        let hdr_len = hdr.len() as u64;
        segments.push(TarVirtualSegment::Bytes {
            offset: cursor,
            data: hdr,
        });
        cursor = cursor.saturating_add(hdr_len);

        if size > 0 {
            segments.push(TarVirtualSegment::Entry {
                offset: cursor,
                entry_idx,
                size,
            });
            cursor = cursor.saturating_add(size);
        }

        let pad = (512 - (size % 512)) % 512;
        if pad > 0 {
            segments.push(TarVirtualSegment::Bytes {
                offset: cursor,
                data: vec![0u8; pad as usize],
            });
            cursor = cursor.saturating_add(pad);
        }
    }
    segments.push(TarVirtualSegment::Bytes {
        offset: cursor,
        data: vec![0u8; 1024],
    });
    cursor = cursor.saturating_add(1024);
    TarVirtualLayout {
        segments,
        total_size: cursor,
    }
}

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

pub(super) async fn produce_tar_range_entries(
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

pub(super) enum TarGzEncoderMsg {
    StartEntry { archive_path: String, size: u64 },
    Data(Bytes),
    EndEntry { size: u64 },
    Finish,
}

pub(super) fn run_tar_gz_encoder_blocking(
    mut raw_rx: mpsc::Receiver<TarGzEncoderMsg>,
    tx: mpsc::Sender<std::result::Result<Bytes, std::io::Error>>,
    mtime: u64,
    cancel: Option<Arc<JobControl>>,
    byte_tracker: Option<crate::metrics::ArchiveByteTracker>,
) -> std::io::Result<()> {
    #[cfg(test)]
    {
        *super::io_pipe::LAST_BLOCKING_ENCODER_THREAD.lock() = Some(std::thread::current().id());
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

pub(super) async fn produce_tar_gz_archive(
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
