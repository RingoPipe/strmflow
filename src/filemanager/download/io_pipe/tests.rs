use super::super::DOWNLOAD_CHUNK_BYTES;
use super::{
    broken_pipe_io_error, cancelled_io_error, check_cancelled, drain_out_buf_blocking,
    feed_local_chunks, is_client_aborted_error, recv_msg_blocking, send_chunk_blocking,
    send_raw_msg, send_stream_chunk, wait_cancelled, BufferedOut,
};
use crate::job_control::JobControl;
use anyhow::anyhow;
use axum::body::Bytes;
use std::io::Write;
use tokio::sync::mpsc;

#[test]
fn buffered_out_tracks_written_bytes_and_flushes() {
    let mut out = BufferedOut::new();
    assert_eq!(out.written, 0);
    assert!(out.buf.is_empty());

    let n1 = out.write(b"hello ").expect("write 1");
    let n2 = out.write(b"world").expect("write 2");
    out.flush().expect("flush");

    assert_eq!(n1, 6);
    assert_eq!(n2, 5);
    assert_eq!(out.written, 11);
    assert_eq!(&out.buf, b"hello world");
}

#[test]
fn error_and_cancellation_helpers_classify_expected_kinds() {
    assert_eq!(cancelled_io_error().kind(), std::io::ErrorKind::Interrupted);
    assert_eq!(
        broken_pipe_io_error().kind(),
        std::io::ErrorKind::BrokenPipe
    );

    let aborted: anyhow::Error = broken_pipe_io_error().into();
    assert!(is_client_aborted_error(&aborted));
    let wrapped = aborted.context("downstream stream closed");
    assert!(is_client_aborted_error(&wrapped));

    let other: anyhow::Error = cancelled_io_error().into();
    assert!(!is_client_aborted_error(&other));
    assert!(!is_client_aborted_error(&anyhow!("generic failure")));

    let ctrl = JobControl::new();
    assert!(check_cancelled(None).is_ok());
    assert!(check_cancelled(Some(&ctrl)).is_ok());
    ctrl.cancel();
    let err = check_cancelled(Some(&ctrl)).expect_err("cancelled control should fail");
    assert_eq!(err.kind(), std::io::ErrorKind::Interrupted);
}

#[tokio::test]
async fn blocking_helpers_drain_and_receive_respecting_cancellation() {
    let (tx, mut rx) = mpsc::channel(4);
    let mut buf = vec![7u8; DOWNLOAD_CHUNK_BYTES + 12];
    let tx_clone = tx.clone();

    let remaining = tokio::task::spawn_blocking(move || {
        drain_out_buf_blocking(&mut buf, &tx_clone, false, None, None)?;
        Ok::<Vec<u8>, std::io::Error>(buf)
    })
    .await
    .expect("join")
    .expect("drain partial");

    assert_eq!(remaining.len(), 12);
    let first = rx.recv().await.expect("first chunk").expect("ok bytes");
    assert_eq!(first.len(), DOWNLOAD_CHUNK_BYTES);

    let tx_clone = tx.clone();
    let remaining_after_flush = tokio::task::spawn_blocking(move || {
        let mut buf = remaining;
        drain_out_buf_blocking(&mut buf, &tx_clone, true, None, None)?;
        Ok::<Vec<u8>, std::io::Error>(buf)
    })
    .await
    .expect("join")
    .expect("drain flush");
    assert!(remaining_after_flush.is_empty());

    let tail = rx.recv().await.expect("tail chunk").expect("ok bytes");
    assert_eq!(tail.len(), 12);

    let (msg_tx, mut msg_rx) = mpsc::channel::<u32>(2);
    msg_tx.send(42).await.expect("send msg");
    drop(msg_tx);
    let tx_for_recv = tx.clone();
    let msgs = tokio::task::spawn_blocking(move || {
        let first = recv_msg_blocking(&mut msg_rx, &tx_for_recv, None)?;
        let eof = recv_msg_blocking(&mut msg_rx, &tx_for_recv, None)?;
        Ok::<(Option<u32>, Option<u32>), std::io::Error>((first, eof))
    })
    .await
    .expect("join")
    .expect("recv");
    assert_eq!(msgs, (Some(42), None));

    drop(rx);
    let closed_err = tokio::task::spawn_blocking(move || {
        send_chunk_blocking(&tx, Bytes::from_static(b"x"), None, None)
    })
    .await
    .expect("join")
    .expect_err("closed channel should return broken pipe");
    assert_eq!(closed_err.kind(), std::io::ErrorKind::BrokenPipe);
}

#[tokio::test]
async fn async_stream_helpers_feed_local_chunks_with_limit_and_cancellation() {
    let ctrl = JobControl::new();
    let (tx, mut rx) = mpsc::channel(4);

    send_stream_chunk(&tx, Bytes::from_static(b"abc"), Some(&ctrl), None)
        .await
        .expect("send stream chunk");
    assert_eq!(
        rx.recv().await.expect("chunk").expect("ok"),
        Bytes::from_static(b"abc")
    );

    let (raw_tx, mut raw_rx) = mpsc::channel::<Bytes>(4);
    send_raw_msg(&raw_tx, Bytes::from_static(b"raw"), Some(&ctrl))
        .await
        .expect("send raw msg");
    assert_eq!(
        raw_rx.recv().await.expect("raw"),
        Bytes::from_static(b"raw")
    );

    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("sample.bin");
    tokio::fs::write(&path, b"0123456789abcdef")
        .await
        .expect("write sample");

    let mut file = tokio::fs::File::open(&path).await.expect("open sample");
    let written = feed_local_chunks(&mut file, Some(6), &raw_tx, Some(&ctrl), |b| b)
        .await
        .expect("feed local chunks");
    assert_eq!(written, 6);
    assert_eq!(
        raw_rx.recv().await.expect("limited chunk"),
        Bytes::from_static(b"012345")
    );

    ctrl.cancel();
    wait_cancelled(Some(&ctrl)).await;
    let err = send_raw_msg(&raw_tx, Bytes::from_static(b"late"), Some(&ctrl))
        .await
        .expect_err("cancelled send should fail");
    assert!(!is_client_aborted_error(&err));
}
