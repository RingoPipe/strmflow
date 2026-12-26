use super::budgets::clamp_timer_budget;
use anyhow::Result;
use std::time::Duration;

pub(crate) async fn serve_with_bounded_shutdown<F>(
    server_fut: F,
    signal_fired_rx: tokio::sync::oneshot::Receiver<()>,
    http_drain_cap: Duration,
) -> Result<bool>
where
    F: std::future::IntoFuture<Output = std::io::Result<()>>,
{
    let http_drain_cap = clamp_timer_budget(http_drain_cap);
    let server_fut = server_fut.into_future();
    tokio::pin!(server_fut);
    tokio::select! {
        biased;
        res = &mut server_fut => {
            res?;
            Ok(true)
        }
        _ = signal_fired_rx => {
            if let Ok(res) = tokio::time::timeout(http_drain_cap, server_fut).await {
                res?;
                Ok(true)
            } else {
                tracing::warn!(
                    "HTTP graceful drain exceeded {:?} cap; proceeding with background teardown",
                    http_drain_cap
                );
                Ok(false)
            }
        }
    }
}

pub(crate) async fn shutdown_signal() {
    let ctrl_c = async {
        match tokio::signal::ctrl_c().await {
            Ok(()) => {}
            Err(err) => {
                tracing::warn!(
                    error = %err,
                    "Failed to install Ctrl+C signal handler; waiting on other shutdown triggers"
                );
                std::future::pending::<()>().await;
            }
        }
    };

    #[cfg(unix)]
    let terminate = async {
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(mut sig) => {
                if sig.recv().await.is_none() {
                    std::future::pending::<()>().await;
                }
            }
            Err(err) => {
                tracing::warn!(
                    error = %err,
                    "Failed to install SIGTERM signal handler; waiting on other shutdown triggers"
                );
                std::future::pending::<()>().await;
            }
        }
    };

    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    tokio::select! {
        () = ctrl_c => {
            tracing::info!("Received Ctrl+C (SIGINT), shutting down StrmFlow gracefully...");
        }
        () = terminate => {
            tracing::info!("Received SIGTERM, shutting down StrmFlow gracefully...");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::serve_with_bounded_shutdown;
    use std::io;
    use std::sync::Arc;
    use std::time::Duration;
    use tokio::sync::Notify;

    #[tokio::test]
    async fn server_completes_before_signal_returns_true() {
        let (_tx, rx) = tokio::sync::oneshot::channel::<()>();
        let drained = serve_with_bounded_shutdown(
            async { Ok::<(), io::Error>(()) },
            rx,
            Duration::from_secs(5),
        )
        .await
        .expect("server ok should return Ok(true)");
        assert!(drained);
    }

    #[tokio::test]
    async fn server_error_before_signal_propagates_error() {
        let (_tx, rx) = tokio::sync::oneshot::channel::<()>();
        let err = serve_with_bounded_shutdown(
            async { Err::<(), io::Error>(io::Error::other("bind failed")) },
            rx,
            Duration::from_secs(5),
        )
        .await
        .expect_err("server error should propagate");
        assert!(err.to_string().contains("bind failed"));
    }

    #[tokio::test]
    async fn server_finishes_within_cap_after_signal_returns_true() {
        let (signal_tx, signal_rx) = tokio::sync::oneshot::channel::<()>();
        let finish_server = Arc::new(Notify::new());
        let finish_c = Arc::clone(&finish_server);

        let handle = tokio::spawn(serve_with_bounded_shutdown(
            async move {
                finish_c.notified().await;
                Ok::<(), io::Error>(())
            },
            signal_rx,
            Duration::from_secs(5),
        ));

        signal_tx.send(()).unwrap();
        tokio::task::yield_now().await;
        finish_server.notify_one();

        let drained = handle
            .await
            .expect("task should join")
            .expect("clean drain should succeed");
        assert!(drained);
    }

    #[tokio::test]
    async fn server_error_after_signal_within_cap_propagates_error() {
        let (signal_tx, signal_rx) = tokio::sync::oneshot::channel::<()>();
        let finish_server = Arc::new(Notify::new());
        let finish_c = Arc::clone(&finish_server);

        let handle = tokio::spawn(serve_with_bounded_shutdown(
            async move {
                finish_c.notified().await;
                Err::<(), io::Error>(io::Error::other("drain io error"))
            },
            signal_rx,
            Duration::from_secs(5),
        ));

        signal_tx.send(()).unwrap();
        tokio::task::yield_now().await;
        finish_server.notify_one();

        let err = handle
            .await
            .expect("task should join")
            .expect_err("server error during drain should propagate");
        assert!(err.to_string().contains("drain io error"));
    }

    #[tokio::test(start_paused = true)]
    async fn stalled_server_hits_http_drain_cap_on_signal_or_dropped_sender() {
        let (signal_tx, signal_rx) = tokio::sync::oneshot::channel::<()>();
        signal_tx.send(()).unwrap();
        let drained = serve_with_bounded_shutdown(
            std::future::pending::<io::Result<()>>(),
            signal_rx,
            Duration::from_secs(5),
        )
        .await
        .expect("timeout should return Ok(false)");
        assert!(!drained);

        // Dropping the signal sender also enters the bounded timeout branch.
        let (dropped_tx, dropped_rx) = tokio::sync::oneshot::channel::<()>();
        drop(dropped_tx);
        let drained_on_drop = serve_with_bounded_shutdown(
            std::future::pending::<io::Result<()>>(),
            dropped_rx,
            Duration::from_secs(2),
        )
        .await
        .expect("timeout after dropped sender should return Ok(false)");
        assert!(!drained_on_drop);
    }

    #[tokio::test]
    async fn server_ready_with_signal_and_duration_max_cap_completes_without_panic() {
        let (signal_tx, signal_rx) = tokio::sync::oneshot::channel::<()>();
        signal_tx.send(()).unwrap();
        let drained = serve_with_bounded_shutdown(
            async { Ok::<(), io::Error>(()) },
            signal_rx,
            Duration::ZERO,
        )
        .await
        .expect("already-ready server should resolve Ok(true)");
        assert!(drained);

        let (signal_tx2, signal_rx2) = tokio::sync::oneshot::channel::<()>();
        let finish_server = Arc::new(Notify::new());
        let finish_c = Arc::clone(&finish_server);
        let handle = tokio::spawn(serve_with_bounded_shutdown(
            async move {
                finish_c.notified().await;
                Ok::<(), io::Error>(())
            },
            signal_rx2,
            Duration::MAX,
        ));
        signal_tx2.send(()).unwrap();
        tokio::task::yield_now().await;
        finish_server.notify_one();
        let drained_max = handle
            .await
            .expect("task should join")
            .expect("Duration::MAX cap must be clamped safely");
        assert!(drained_max);
    }
}
