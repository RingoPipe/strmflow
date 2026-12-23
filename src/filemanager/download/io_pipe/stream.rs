use super::super::DOWNLOAD_CHUNK_BYTES;
use super::buffer::{broken_pipe_io_error, cancelled_io_error, check_cancelled, wait_cancelled};
use crate::job_control::JobControl;
use anyhow::{anyhow, Result};
use axum::body::Bytes;
use futures::StreamExt;
use tokio::io::AsyncReadExt;
use tokio::sync::mpsc;

pub(in crate::filemanager::download) async fn send_stream_chunk(
    tx: &mpsc::Sender<std::result::Result<Bytes, std::io::Error>>,
    chunk: Bytes,
    cancel: Option<&JobControl>,
    byte_tracker: Option<&crate::metrics::ArchiveByteTracker>,
) -> Result<()> {
    check_cancelled(cancel)?;
    let chunk_len = chunk.len() as u64;
    let res = tokio::select! {
        biased;
        _ = wait_cancelled(cancel) => Err(cancelled_io_error().into()),
        res = tx.send(Ok(chunk)) => res.map_err(|_| broken_pipe_io_error().into()),
    };
    if res.is_ok() {
        if let Some(tracker) = byte_tracker {
            tracker.add(chunk_len);
        }
    }
    res
}

pub(in crate::filemanager::download) async fn send_raw_msg<T>(
    tx: &mpsc::Sender<T>,
    msg: T,
    cancel: Option<&JobControl>,
) -> Result<()> {
    check_cancelled(cancel)?;
    tokio::select! {
        biased;
        _ = wait_cancelled(cancel) => Err(cancelled_io_error().into()),
        res = tx.send(msg) => res.map_err(|_| broken_pipe_io_error().into()),
    }
}

pub(in crate::filemanager::download) async fn feed_local_chunks<T, F>(
    file: &mut tokio::fs::File,
    limit: Option<u64>,
    raw_tx: &mpsc::Sender<T>,
    cancel: Option<&JobControl>,
    mut wrap: F,
) -> Result<u64>
where
    F: FnMut(Bytes) -> T,
{
    let mut written: u64 = 0;
    let mut remaining = limit;
    let mut buf = vec![0u8; DOWNLOAD_CHUNK_BYTES];
    loop {
        check_cancelled(cancel)?;
        let n = tokio::select! {
            biased;
            _ = wait_cancelled(cancel) => return Err(cancelled_io_error().into()),
            _ = raw_tx.closed() => return Err(broken_pipe_io_error().into()),
            res = file.read(&mut buf) => res?,
        };
        if n == 0 {
            break;
        }
        let take = match remaining {
            Some(rem) => (n as u64).min(rem) as usize,
            None => n,
        };
        if take > 0 {
            send_raw_msg(raw_tx, wrap(Bytes::copy_from_slice(&buf[..take])), cancel).await?;
            written = written.saturating_add(take as u64);
            if let Some(rem) = remaining.as_mut() {
                *rem = rem.saturating_sub(take as u64);
            }
        }
        if remaining == Some(0) {
            break;
        }
    }
    Ok(written)
}

pub(in crate::filemanager::download) async fn feed_cloud_stream_chunks<T, F>(
    resp: reqwest::Response,
    limit: Option<u64>,
    raw_tx: &mpsc::Sender<T>,
    cancel: Option<&JobControl>,
    mut wrap: F,
) -> Result<u64>
where
    F: FnMut(Bytes) -> T,
{
    let mut written: u64 = 0;
    let mut remaining = limit;
    let mut stream = resp.bytes_stream();
    loop {
        check_cancelled(cancel)?;
        let next_item = tokio::select! {
            biased;
            _ = wait_cancelled(cancel) => return Err(cancelled_io_error().into()),
            _ = raw_tx.closed() => return Err(broken_pipe_io_error().into()),
            item = stream.next() => item,
        };
        let Some(item) = next_item else {
            break;
        };
        let chunk = item.map_err(|e| anyhow!("云端文件流中断: {}", e.without_url()))?;
        let take = match remaining {
            Some(rem) => (chunk.len() as u64).min(rem) as usize,
            None => chunk.len(),
        };
        if take > 0 {
            send_raw_msg(raw_tx, wrap(chunk.slice(0..take)), cancel).await?;
            written = written.saturating_add(take as u64);
            if let Some(rem) = remaining.as_mut() {
                *rem = rem.saturating_sub(take as u64);
            }
        }
        if remaining == Some(0) {
            break;
        }
    }
    Ok(written)
}
