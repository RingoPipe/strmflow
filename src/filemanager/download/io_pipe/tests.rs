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

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn blocking_send_and_recv_handle_backpressure_cancellation_and_byte_tracking() {
    let guard = crate::metrics::ArchiveDownloadGuard::new("zip", "full");
    let tracker = guard.byte_tracker();

    // Fast path increments tracker; pre-cancelled send fails without touching tracker.
    let (tx, mut rx) = mpsc::channel(1);
    let ctrl = std::sync::Arc::new(JobControl::new());
    let tx_c = tx.clone();
    let tracker_c = tracker.clone();
    let ctrl_c = std::sync::Arc::clone(&ctrl);
    tokio::task::spawn_blocking(move || {
        send_chunk_blocking(
            &tx_c,
            Bytes::from_static(b"12345"),
            Some(&ctrl_c),
            Some(&tracker_c),
        )
    })
    .await
    .expect("join")
    .expect("fast-path send");
    assert_eq!(tracker.total_bytes(), 5);

    // Channel is now full (capacity 1): cancel while blocked on send.
    let (entered_tx, entered_rx) = tokio::sync::oneshot::channel();
    let tx_c = tx.clone();
    let tracker_c = tracker.clone();
    let ctrl_c = std::sync::Arc::clone(&ctrl);
    let blocked_send = tokio::task::spawn_blocking(move || {
        let _ = entered_tx.send(());
        send_chunk_blocking(
            &tx_c,
            Bytes::from_static(b"67890"),
            Some(&ctrl_c),
            Some(&tracker_c),
        )
    });
    entered_rx.await.expect("entered blocked send");
    ctrl.cancel();
    let cancel_err = tokio::time::timeout(std::time::Duration::from_secs(5), blocked_send)
        .await
        .expect("blocked send must wake on cancel")
        .expect("join")
        .expect_err("cancelled backpressure send must error");
    assert_eq!(cancel_err.kind(), std::io::ErrorKind::Interrupted);
    assert_eq!(
        tracker.total_bytes(),
        5,
        "failed send must not increment byte tracker"
    );

    // Drain slot and test uncancelled backpressure with cancel=None waking on consumer drop.
    let first = rx.recv().await.expect("first item").expect("ok bytes");
    assert_eq!(first, Bytes::from_static(b"12345"));
    tx.send(Ok(Bytes::from_static(b"fill")))
        .await
        .expect("fill channel");
    let (entered_tx2, entered_rx2) = tokio::sync::oneshot::channel();
    let tx_c = tx.clone();
    let tracker_c = tracker.clone();
    let blocked_none = tokio::task::spawn_blocking(move || {
        let _ = entered_tx2.send(());
        send_chunk_blocking(&tx_c, Bytes::from_static(b"dropme"), None, Some(&tracker_c))
    });
    entered_rx2.await.expect("entered cancel=None send");
    drop(rx);
    let drop_err = tokio::time::timeout(std::time::Duration::from_secs(5), blocked_none)
        .await
        .expect("blocked send must wake on receiver drop")
        .expect("join")
        .expect_err("dropped receiver must return broken pipe");
    assert_eq!(drop_err.kind(), std::io::ErrorKind::BrokenPipe);
    assert_eq!(tracker.total_bytes(), 5);

    // recv_msg_blocking wakes on cancellation while empty.
    let (out_tx, _out_rx) = mpsc::channel(2);
    let (_in_tx, mut in_rx) = mpsc::channel::<u32>(2);
    let recv_ctrl = std::sync::Arc::new(JobControl::new());
    let recv_ctrl_c = std::sync::Arc::clone(&recv_ctrl);
    let (recv_entered_tx, recv_entered_rx) = tokio::sync::oneshot::channel();
    let blocked_recv = tokio::task::spawn_blocking(move || {
        let _ = recv_entered_tx.send(());
        recv_msg_blocking(&mut in_rx, &out_tx, Some(&recv_ctrl_c))
    });
    recv_entered_rx.await.expect("entered recv");
    recv_ctrl.cancel();
    let recv_err = tokio::time::timeout(std::time::Duration::from_secs(5), blocked_recv)
        .await
        .expect("recv must wake on cancel")
        .expect("join")
        .expect_err("cancelled recv must fail");
    assert_eq!(recv_err.kind(), std::io::ErrorKind::Interrupted);

    // Already-closed downstream tx takes precedence over buffered inbound messages.
    let (closed_tx, closed_rx) = mpsc::channel(1);
    drop(closed_rx);
    let (buf_in_tx, mut buf_in_rx) = mpsc::channel::<u32>(2);
    buf_in_tx.send(99).await.expect("queue msg");
    let precedence_err =
        tokio::task::spawn_blocking(move || recv_msg_blocking(&mut buf_in_rx, &closed_tx, None))
            .await
            .expect("join")
            .expect_err("closed downstream tx must fail immediately");
    assert_eq!(precedence_err.kind(), std::io::ErrorKind::BrokenPipe);

    let _ = guard.finish("completed");
}

#[tokio::test]
async fn drain_and_feed_local_chunks_cover_multi_chunk_zero_limit_and_error_paths() {
    let guard = crate::metrics::ArchiveDownloadGuard::new("tar", "full");
    let tracker = guard.byte_tracker();

    // Multi-chunk drain leaves remainder when flush_all=false, and empty flush is a no-op.
    let (tx, mut rx) = mpsc::channel(4);
    let mut buf = vec![0xAB; DOWNLOAD_CHUNK_BYTES * 2 + 5];
    let tx_c = tx.clone();
    let tracker_c = tracker.clone();
    let leftover = tokio::task::spawn_blocking(move || {
        drain_out_buf_blocking(&mut buf, &tx_c, false, None, Some(&tracker_c))?;
        Ok::<Vec<u8>, std::io::Error>(buf)
    })
    .await
    .expect("join")
    .expect("multi-chunk drain");
    assert_eq!(leftover.len(), 5);
    assert_eq!(tracker.total_bytes(), (DOWNLOAD_CHUNK_BYTES * 2) as u64);
    assert_eq!(
        rx.recv().await.unwrap().unwrap().len(),
        DOWNLOAD_CHUNK_BYTES
    );
    assert_eq!(
        rx.recv().await.unwrap().unwrap().len(),
        DOWNLOAD_CHUNK_BYTES
    );

    let tx_c = tx.clone();
    let tracker_c = tracker.clone();
    tokio::task::spawn_blocking(move || {
        let mut empty = Vec::new();
        drain_out_buf_blocking(&mut empty, &tx_c, true, None, Some(&tracker_c))
    })
    .await
    .expect("join")
    .expect("empty flush should succeed");
    assert!(rx.try_recv().is_err());

    // send_stream_chunk increments tracker on success and not on BrokenPipe.
    send_stream_chunk(&tx, Bytes::from_static(b"hello"), None, Some(&tracker))
        .await
        .expect("send stream chunk");
    assert_eq!(tracker.total_bytes(), (DOWNLOAD_CHUNK_BYTES * 2 + 5) as u64);
    drop(rx);
    let bp_err = send_stream_chunk(&tx, Bytes::from_static(b"nope"), None, Some(&tracker))
        .await
        .expect_err("closed rx must fail");
    assert!(is_client_aborted_error(&bp_err));
    assert_eq!(tracker.total_bytes(), (DOWNLOAD_CHUNK_BYTES * 2 + 5) as u64);

    // feed_local_chunks: unlimited multi-chunk, limit=Some(0), limit>file_len, closed receiver.
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("multi.bin");
    let payload = vec![0x3Cu8; DOWNLOAD_CHUNK_BYTES + 17];
    tokio::fs::write(&path, &payload).await.expect("write");

    let (raw_tx, mut raw_rx) = mpsc::channel::<Bytes>(8);
    let mut f1 = tokio::fs::File::open(&path).await.expect("open 1");
    let written_all = feed_local_chunks(&mut f1, None, &raw_tx, None, |b| b)
        .await
        .expect("unlimited read");
    assert_eq!(written_all, payload.len() as u64);
    let mut collected = Vec::new();
    while let Ok(chunk) = raw_rx.try_recv() {
        collected.extend_from_slice(&chunk);
    }
    assert_eq!(collected, payload);

    let mut f2 = tokio::fs::File::open(&path).await.expect("open 2");
    let written_zero = feed_local_chunks(&mut f2, Some(0), &raw_tx, None, |b| b)
        .await
        .expect("zero limit read");
    assert_eq!(written_zero, 0);
    assert!(raw_rx.try_recv().is_err());

    let mut f3 = tokio::fs::File::open(&path).await.expect("open 3");
    let written_over = feed_local_chunks(
        &mut f3,
        Some(payload.len() as u64 + 500),
        &raw_tx,
        None,
        |b| b,
    )
    .await
    .expect("limit > file_len read");
    assert_eq!(written_over, payload.len() as u64);

    drop(raw_rx);
    let mut f4 = tokio::fs::File::open(&path).await.expect("open 4");
    let closed_feed_err = feed_local_chunks(&mut f4, None, &raw_tx, None, |b| b)
        .await
        .expect_err("closed receiver must fail");
    assert!(is_client_aborted_error(&closed_feed_err));

    let _ = guard.finish("completed");
}
