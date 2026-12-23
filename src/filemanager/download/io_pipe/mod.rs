mod blocking;
mod buffer;
mod stream;

#[cfg(test)]
mod tests;

#[cfg(test)]
pub(super) static LAST_BLOCKING_ENCODER_THREAD: parking_lot::Mutex<Option<std::thread::ThreadId>> =
    parking_lot::Mutex::new(None);

#[allow(unused_imports)]
pub(super) use blocking::send_chunk_blocking;
pub(super) use blocking::{drain_out_buf_blocking, recv_msg_blocking};
pub(super) use buffer::{
    broken_pipe_io_error, cancelled_io_error, check_cancelled, is_client_aborted_error,
    wait_cancelled, BufferedOut,
};
pub(super) use stream::{
    feed_cloud_stream_chunks, feed_local_chunks, send_raw_msg, send_stream_chunk,
};
