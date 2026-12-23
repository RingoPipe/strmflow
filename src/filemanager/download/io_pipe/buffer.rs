use super::super::DOWNLOAD_CHUNK_BYTES;
use crate::job_control::JobControl;
use std::io::Write;

/// Pure in-memory byte sink used by ZIP/TAR/GZIP encoders before async chunked draining.
pub(in crate::filemanager::download) struct BufferedOut {
    pub(in crate::filemanager::download) buf: Vec<u8>,
    pub(in crate::filemanager::download) written: u64,
}

impl BufferedOut {
    pub(in crate::filemanager::download) fn new() -> Self {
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

pub(in crate::filemanager::download) fn cancelled_io_error() -> std::io::Error {
    std::io::Error::new(
        std::io::ErrorKind::Interrupted,
        "服务正在关闭，归档流已取消",
    )
}

pub(in crate::filemanager::download) fn broken_pipe_io_error() -> std::io::Error {
    std::io::Error::new(std::io::ErrorKind::BrokenPipe, "下载连接已关闭")
}

pub(in crate::filemanager::download) fn is_client_aborted_error(err: &anyhow::Error) -> bool {
    err.chain().any(|cause| {
        cause
            .downcast_ref::<std::io::Error>()
            .is_some_and(|io_err| io_err.kind() == std::io::ErrorKind::BrokenPipe)
    })
}

pub(in crate::filemanager::download) fn check_cancelled(
    cancel: Option<&JobControl>,
) -> std::io::Result<()> {
    if cancel.is_some_and(JobControl::is_cancelled) {
        Err(cancelled_io_error())
    } else {
        Ok(())
    }
}

pub(in crate::filemanager::download) async fn wait_cancelled(cancel: Option<&JobControl>) {
    match cancel {
        Some(ctrl) => ctrl.cancelled().await,
        None => std::future::pending::<()>().await,
    }
}
