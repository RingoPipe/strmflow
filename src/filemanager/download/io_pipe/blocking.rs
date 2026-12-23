use super::super::DOWNLOAD_CHUNK_BYTES;
use super::buffer::{broken_pipe_io_error, cancelled_io_error, check_cancelled, wait_cancelled};
use crate::job_control::JobControl;
use axum::body::Bytes;
use tokio::sync::mpsc;

pub(in crate::filemanager::download) fn send_chunk_blocking(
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

pub(in crate::filemanager::download) fn drain_out_buf_blocking(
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

pub(in crate::filemanager::download) fn recv_msg_blocking<T>(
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
