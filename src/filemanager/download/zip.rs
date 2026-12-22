use super::helpers::is_precompressed_media_ext;
use super::io_pipe::{
    broken_pipe_io_error, cancelled_io_error, check_cancelled, drain_out_buf_blocking,
    feed_cloud_stream_chunks, feed_local_chunks, recv_msg_blocking, send_raw_msg, wait_cancelled,
    BufferedOut,
};
use super::{ArchiveSourceCtx, ArchiveSourceEntry, FmArchiveFormat, ARCHIVE_CHANNEL_CAPACITY};
use crate::job_control::JobControl;
use anyhow::{anyhow, bail, Result};
use axum::body::Bytes;
use crc32fast::Hasher as Crc32Hasher;
use flate2::write::DeflateEncoder;
use flate2::Compression;
use std::io::Write;
use std::sync::Arc;
use tokio::sync::mpsc;

pub(super) struct ZipCentralEntry {
    pub(super) name: Vec<u8>,
    pub(super) method: u16,
    pub(super) crc32: u32,
    pub(super) comp_size: u64,
    pub(super) uncomp_size: u64,
    pub(super) local_header_offset: u64,
}

pub(super) fn write_zip_local_header<W: Write>(
    w: &mut W,
    name: &[u8],
    method: u16,
    use_zip64: bool,
) -> std::io::Result<()> {
    let flags: u16 = (1 << 3) | (1 << 11);
    let version_needed: u16 = if use_zip64 { 45 } else { 20 };
    let extra_len: u16 = if use_zip64 { 20 } else { 0 };
    w.write_all(&0x0403_4b50u32.to_le_bytes())?;
    w.write_all(&version_needed.to_le_bytes())?;
    w.write_all(&flags.to_le_bytes())?;
    w.write_all(&method.to_le_bytes())?;
    w.write_all(&0u16.to_le_bytes())?;
    w.write_all(&0x5421u16.to_le_bytes())?;
    w.write_all(&0u32.to_le_bytes())?;
    w.write_all(&0u32.to_le_bytes())?;
    w.write_all(&0u32.to_le_bytes())?;
    let name_len = u16::try_from(name.len()).map_err(|_| {
        std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "ZIP entry path exceeds 65535 bytes",
        )
    })?;
    w.write_all(&name_len.to_le_bytes())?;
    w.write_all(&extra_len.to_le_bytes())?;
    w.write_all(name)?;
    if use_zip64 {
        w.write_all(&0x0001u16.to_le_bytes())?;
        w.write_all(&16u16.to_le_bytes())?;
        w.write_all(&0u64.to_le_bytes())?;
        w.write_all(&0u64.to_le_bytes())?;
    }
    Ok(())
}

pub(super) fn write_zip_data_descriptor<W: Write>(
    w: &mut W,
    crc32: u32,
    comp_size: u64,
    uncomp_size: u64,
    use_zip64: bool,
) -> std::io::Result<()> {
    w.write_all(&0x0807_4b50u32.to_le_bytes())?;
    w.write_all(&crc32.to_le_bytes())?;
    if use_zip64 {
        w.write_all(&comp_size.to_le_bytes())?;
        w.write_all(&uncomp_size.to_le_bytes())?;
    } else {
        let comp_u32 = u32::try_from(comp_size).map_err(|_| {
            std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "ZIP32 compressed entry exceeded 4 GiB",
            )
        })?;
        let uncomp_u32 = u32::try_from(uncomp_size).map_err(|_| {
            std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "ZIP32 uncompressed entry exceeded 4 GiB",
            )
        })?;
        w.write_all(&comp_u32.to_le_bytes())?;
        w.write_all(&uncomp_u32.to_le_bytes())?;
    }
    Ok(())
}

pub(super) fn write_zip_central_directory<W: Write>(
    w: &mut W,
    entries: &[ZipCentralEntry],
    cd_offset: u64,
    use_zip64: bool,
) -> std::io::Result<()> {
    let mut cd_size: u64 = 0;
    let flags: u16 = (1 << 3) | (1 << 11);
    let version: u16 = if use_zip64 { 45 } else { 20 };
    for e in entries {
        let extra_len: u16 = if use_zip64 { 28 } else { 0 };
        let comp_u32 = if use_zip64 {
            u32::MAX
        } else {
            u32::try_from(e.comp_size).map_err(|_| {
                std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    "ZIP32 central directory comp_size overflow",
                )
            })?
        };
        let uncomp_u32 = if use_zip64 {
            u32::MAX
        } else {
            u32::try_from(e.uncomp_size).map_err(|_| {
                std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    "ZIP32 central directory uncomp_size overflow",
                )
            })?
        };
        let offset_u32 = if use_zip64 {
            u32::MAX
        } else {
            u32::try_from(e.local_header_offset).map_err(|_| {
                std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    "ZIP32 central directory local_header_offset overflow",
                )
            })?
        };
        let name_len = u16::try_from(e.name.len()).map_err(|_| {
            std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "ZIP central directory entry path exceeds 65535 bytes",
            )
        })?;
        w.write_all(&0x0201_4b50u32.to_le_bytes())?;
        w.write_all(&version.to_le_bytes())?;
        w.write_all(&version.to_le_bytes())?;
        w.write_all(&flags.to_le_bytes())?;
        w.write_all(&e.method.to_le_bytes())?;
        w.write_all(&0u16.to_le_bytes())?;
        w.write_all(&0x5421u16.to_le_bytes())?;
        w.write_all(&e.crc32.to_le_bytes())?;
        w.write_all(&comp_u32.to_le_bytes())?;
        w.write_all(&uncomp_u32.to_le_bytes())?;
        w.write_all(&name_len.to_le_bytes())?;
        w.write_all(&extra_len.to_le_bytes())?;
        w.write_all(&0u16.to_le_bytes())?;
        w.write_all(&0u16.to_le_bytes())?;
        w.write_all(&0u16.to_le_bytes())?;
        w.write_all(&0u32.to_le_bytes())?;
        w.write_all(&offset_u32.to_le_bytes())?;
        w.write_all(&e.name)?;
        if use_zip64 {
            w.write_all(&0x0001u16.to_le_bytes())?;
            w.write_all(&24u16.to_le_bytes())?;
            w.write_all(&e.uncomp_size.to_le_bytes())?;
            w.write_all(&e.comp_size.to_le_bytes())?;
            w.write_all(&e.local_header_offset.to_le_bytes())?;
        }
        cd_size = cd_size.saturating_add(46 + e.name.len() as u64 + extra_len as u64);
    }

    if use_zip64 {
        let zip64_eocd_offset = cd_offset.saturating_add(cd_size);
        let entry_count_u64 = entries.len() as u64;
        w.write_all(&0x0606_4b50u32.to_le_bytes())?;
        w.write_all(&44u64.to_le_bytes())?;
        w.write_all(&45u16.to_le_bytes())?;
        w.write_all(&45u16.to_le_bytes())?;
        w.write_all(&0u32.to_le_bytes())?;
        w.write_all(&0u32.to_le_bytes())?;
        w.write_all(&entry_count_u64.to_le_bytes())?;
        w.write_all(&entry_count_u64.to_le_bytes())?;
        w.write_all(&cd_size.to_le_bytes())?;
        w.write_all(&cd_offset.to_le_bytes())?;

        w.write_all(&0x0706_4b50u32.to_le_bytes())?;
        w.write_all(&0u32.to_le_bytes())?;
        w.write_all(&zip64_eocd_offset.to_le_bytes())?;
        w.write_all(&1u32.to_le_bytes())?;

        let count_u16 = entries.len().min(u16::MAX as usize) as u16;
        w.write_all(&0x0605_4b50u32.to_le_bytes())?;
        w.write_all(&0u16.to_le_bytes())?;
        w.write_all(&0u16.to_le_bytes())?;
        w.write_all(&count_u16.to_le_bytes())?;
        w.write_all(&count_u16.to_le_bytes())?;
        w.write_all(&u32::MAX.to_le_bytes())?;
        w.write_all(&u32::MAX.to_le_bytes())?;
        w.write_all(&0u16.to_le_bytes())?;
    } else {
        let count_u16 = u16::try_from(entries.len()).map_err(|_| {
            std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "ZIP32 entry count overflow",
            )
        })?;
        let cd_size_u32 = u32::try_from(cd_size).map_err(|_| {
            std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "ZIP32 central directory size overflow",
            )
        })?;
        let cd_offset_u32 = u32::try_from(cd_offset).map_err(|_| {
            std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "ZIP32 central directory offset overflow",
            )
        })?;
        w.write_all(&0x0605_4b50u32.to_le_bytes())?;
        w.write_all(&0u16.to_le_bytes())?;
        w.write_all(&0u16.to_le_bytes())?;
        w.write_all(&count_u16.to_le_bytes())?;
        w.write_all(&count_u16.to_le_bytes())?;
        w.write_all(&cd_size_u32.to_le_bytes())?;
        w.write_all(&cd_offset_u32.to_le_bytes())?;
        w.write_all(&0u16.to_le_bytes())?;
    }
    Ok(())
}

pub(super) enum ZipEncoderMsg {
    StartEntry { name: Vec<u8>, use_deflate: bool },
    Data(Bytes),
    EndEntry,
    Finish,
}

enum ActiveZipWriter {
    Deflate(DeflateEncoder<BufferedOut>),
    Store(BufferedOut),
}

struct ActiveZipEntry {
    name: Vec<u8>,
    method: u16,
    local_offset: u64,
    data_start: u64,
    uncomp_bytes: u64,
    crc: Crc32Hasher,
    writer: ActiveZipWriter,
}

pub(super) fn run_zip_encoder_blocking(
    mut raw_rx: mpsc::Receiver<ZipEncoderMsg>,
    tx: mpsc::Sender<std::result::Result<Bytes, std::io::Error>>,
    use_zip64: bool,
    entry_count: usize,
    cancel: Option<Arc<JobControl>>,
    byte_tracker: Option<crate::metrics::ArchiveByteTracker>,
) -> std::io::Result<()> {
    #[cfg(test)]
    {
        *super::io_pipe::LAST_BLOCKING_ENCODER_THREAD.lock() = Some(std::thread::current().id());
    }
    let cancel_ref = cancel.as_deref();
    let tracker_ref = byte_tracker.as_ref();
    let mut out = Some(BufferedOut::new());
    let mut central: Vec<ZipCentralEntry> = Vec::with_capacity(entry_count);
    let mut active: Option<ActiveZipEntry> = None;

    while let Some(msg) = recv_msg_blocking(&mut raw_rx, &tx, cancel_ref)? {
        match msg {
            ZipEncoderMsg::StartEntry { name, use_deflate } => {
                let mut sink = out.take().ok_or_else(|| {
                    std::io::Error::new(std::io::ErrorKind::InvalidInput, "nested ZIP entry start")
                })?;
                let method: u16 = if use_deflate { 8 } else { 0 };
                let local_offset = sink.written;
                write_zip_local_header(&mut sink, &name, method, use_zip64)?;
                drain_out_buf_blocking(&mut sink.buf, &tx, false, cancel_ref, tracker_ref)?;
                let data_start = sink.written;
                let writer = if use_deflate {
                    ActiveZipWriter::Deflate(DeflateEncoder::new(sink, Compression::fast()))
                } else {
                    ActiveZipWriter::Store(sink)
                };
                active = Some(ActiveZipEntry {
                    name,
                    method,
                    local_offset,
                    data_start,
                    uncomp_bytes: 0,
                    crc: Crc32Hasher::new(),
                    writer,
                });
            }
            ZipEncoderMsg::Data(chunk) => {
                let entry = active.as_mut().ok_or_else(|| {
                    std::io::Error::new(std::io::ErrorKind::InvalidInput, "ZIP data without entry")
                })?;
                entry.crc.update(&chunk);
                entry.uncomp_bytes = entry.uncomp_bytes.saturating_add(chunk.len() as u64);
                match &mut entry.writer {
                    ActiveZipWriter::Deflate(enc) => {
                        enc.write_all(&chunk)?;
                        drain_out_buf_blocking(
                            &mut enc.get_mut().buf,
                            &tx,
                            false,
                            cancel_ref,
                            tracker_ref,
                        )?;
                    }
                    ActiveZipWriter::Store(sink) => {
                        sink.write_all(&chunk)?;
                        drain_out_buf_blocking(&mut sink.buf, &tx, false, cancel_ref, tracker_ref)?;
                    }
                }
            }
            ZipEncoderMsg::EndEntry => {
                let entry = active.take().ok_or_else(|| {
                    std::io::Error::new(std::io::ErrorKind::InvalidInput, "ZIP end without entry")
                })?;
                let mut sink = match entry.writer {
                    ActiveZipWriter::Deflate(enc) => {
                        let mut finished = enc.finish()?;
                        drain_out_buf_blocking(
                            &mut finished.buf,
                            &tx,
                            false,
                            cancel_ref,
                            tracker_ref,
                        )?;
                        finished
                    }
                    ActiveZipWriter::Store(sink) => sink,
                };
                let comp_bytes = sink.written.saturating_sub(entry.data_start);
                let crc_val = entry.crc.finalize();
                write_zip_data_descriptor(
                    &mut sink,
                    crc_val,
                    comp_bytes,
                    entry.uncomp_bytes,
                    use_zip64,
                )?;
                drain_out_buf_blocking(&mut sink.buf, &tx, false, cancel_ref, tracker_ref)?;
                central.push(ZipCentralEntry {
                    name: entry.name,
                    method: entry.method,
                    crc32: crc_val,
                    comp_size: comp_bytes,
                    uncomp_size: entry.uncomp_bytes,
                    local_header_offset: entry.local_offset,
                });
                out = Some(sink);
            }
            ZipEncoderMsg::Finish => {
                let mut sink = out.take().ok_or_else(|| {
                    std::io::Error::new(std::io::ErrorKind::InvalidInput, "unclosed ZIP entry")
                })?;
                let cd_offset = sink.written;
                write_zip_central_directory(&mut sink, &central, cd_offset, use_zip64)?;
                drain_out_buf_blocking(&mut sink.buf, &tx, true, cancel_ref, tracker_ref)?;
                return Ok(());
            }
        }
    }
    Ok(())
}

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

pub(super) async fn produce_zip_archive(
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
