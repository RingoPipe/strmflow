use super::super::io_pipe::{drain_out_buf_blocking, recv_msg_blocking, BufferedOut};
use super::header::{
    write_zip_central_directory, write_zip_data_descriptor, write_zip_local_header, ZipCentralEntry,
};
use crate::job_control::JobControl;
use axum::body::Bytes;
use crc32fast::Hasher as Crc32Hasher;
use flate2::write::DeflateEncoder;
use flate2::Compression;
use std::io::Write;
use std::sync::Arc;
use tokio::sync::mpsc;

pub(in crate::filemanager::download) enum ZipEncoderMsg {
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

pub(in crate::filemanager::download) fn run_zip_encoder_blocking(
    mut raw_rx: mpsc::Receiver<ZipEncoderMsg>,
    tx: mpsc::Sender<std::result::Result<Bytes, std::io::Error>>,
    use_zip64: bool,
    entry_count: usize,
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
