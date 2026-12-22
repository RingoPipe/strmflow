use super::DOWNLOAD_CHUNK_BYTES;
use crate::job_control::JobControl;
use anyhow::{anyhow, Result};
use axum::body::Bytes;
use futures::StreamExt;
use std::io::Write;
use tokio::io::AsyncReadExt;
use tokio::sync::mpsc;

#[cfg(test)]
pub(super) static LAST_BLOCKING_ENCODER_THREAD: parking_lot::Mutex<Option<std::thread::ThreadId>> =
    parking_lot::Mutex::new(None);

/// Pure in-memory byte sink used by ZIP/TAR/GZIP encoders before async chunked draining.
pub(super) struct BufferedOut {
    pub(super) buf: Vec<u8>,
    pub(super) written: u64,
}

impl BufferedOut {
    pub(super) fn new() -> Self {
        Self {
            buf: Vec::with_capacity(DOWNLOAD_CHUNK_BYTES * 2),
            written: 0,
        }
    }
}

impl Write for BufferedOut {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        self.written = self.written.saturating_add(data.len() as u64);
        self.buf.extend_from_slice(data);
        Ok(data.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

pub(super) fn cancelled_io_error() -> std::io::Error {
    std::io::Error::new(
        std::io::ErrorKind::Interrupted,
        "服务正在关闭，归档流已取消",
    )
}

pub(super) fn broken_pipe_io_error() -> std::io::Error {
    std::io::Error::new(std::io::ErrorKind::BrokenPipe, "下载连接已关闭")
}

pub(super) fn is_client_aborted_error(err: &anyhow::Error) -> bool {
    err.chain().any(|cause| {
        cause
            .downcast_ref::<std::io::Error>()
            .is_some_and(|io_err| io_err.kind() == std::io::ErrorKind::BrokenPipe)
    })
}

pub(super) fn check_cancelled(cancel: Option<&JobControl>) -> std::io::Result<()> {
    if cancel.is_some_and(JobControl::is_cancelled) {
        Err(cancelled_io_error())
    } else {
        Ok(())
    }
}

pub(super) async fn wait_cancelled(cancel: Option<&JobControl>) {
    match cancel {
        Some(ctrl) => ctrl.cancelled().await,
        None => std::future::pending::<()>().await,
    }
}

pub(super) fn send_chunk_blocking(
    tx: &mpsc::Sender<std::result::Result<Bytes, std::io::Error>>,
    chunk: Bytes,
    cancel: Option<&JobControl>,
    byte_tracker: Option<&crate::metrics::ArchiveByteTracker>,
) -> std::io::Result<()> {
    check_cancelled(cancel)?;
    let chunk_len = chunk.len() as u64;
    let send_res = match tx.try_send(Ok(chunk)) {
        Ok(()) => Ok(()),
        Err(mpsc::error::TrySendError::Closed(_)) => Err(broken_pipe_io_error()),
        Err(mpsc::error::TrySendError::Full(item)) => {
            let Some(ctrl) = cancel else {
                return tx
                    .blocking_send(item)
                    .map(|()| {
                        if let Some(tracker) = byte_tracker {
                            tracker.add(chunk_len);
                        }
                    })
                    .map_err(|_| broken_pipe_io_error());
            };
            tokio::runtime::Handle::current().block_on(async {
                tokio::select! {
                    biased;
                    _ = ctrl.cancelled() => Err(cancelled_io_error()),
                    res = tx.send(item) => res.map_err(|_| broken_pipe_io_error()),
                }
            })
        }
    };
    if send_res.is_ok() {
        if let Some(tracker) = byte_tracker {
            tracker.add(chunk_len);
        }
    }
    send_res
}

pub(super) fn drain_out_buf_blocking(
    buf: &mut Vec<u8>,
    tx: &mpsc::Sender<std::result::Result<Bytes, std::io::Error>>,
    flush_all: bool,
    cancel: Option<&JobControl>,
    byte_tracker: Option<&crate::metrics::ArchiveByteTracker>,
) -> std::io::Result<()> {
    while buf.len() >= DOWNLOAD_CHUNK_BYTES {
        let rest = buf.split_off(DOWNLOAD_CHUNK_BYTES);
        let chunk = std::mem::replace(buf, rest);
        send_chunk_blocking(tx, Bytes::from(chunk), cancel, byte_tracker)?;
    }
    if flush_all && !buf.is_empty() {
        let chunk = std::mem::take(buf);
        send_chunk_blocking(tx, Bytes::from(chunk), cancel, byte_tracker)?;
    }
    Ok(())
}

pub(super) fn recv_msg_blocking<T>(
    rx: &mut mpsc::Receiver<T>,
    tx: &mpsc::Sender<std::result::Result<Bytes, std::io::Error>>,
    cancel: Option<&JobControl>,
) -> std::io::Result<Option<T>> {
    check_cancelled(cancel)?;
    if tx.is_closed() {
        return Err(broken_pipe_io_error());
    }
    match rx.try_recv() {
        Ok(msg) => Ok(Some(msg)),
        Err(mpsc::error::TryRecvError::Disconnected) => Ok(None),
        Err(mpsc::error::TryRecvError::Empty) => {
            tokio::runtime::Handle::current().block_on(async {
                tokio::select! {
                    biased;
                    _ = wait_cancelled(cancel) => Err(cancelled_io_error()),
                    _ = tx.closed() => Err(broken_pipe_io_error()),
                    msg = rx.recv() => Ok(msg),
                }
            })
        }
    }
}

pub(super) async fn send_stream_chunk(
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

pub(super) async fn send_raw_msg<T>(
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

pub(super) async fn feed_local_chunks<T, F>(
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

pub(super) async fn feed_cloud_stream_chunks<T, F>(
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
