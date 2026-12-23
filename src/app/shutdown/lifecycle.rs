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
    let server_fut = server_fut.into_future();
    tokio::pin!(server_fut);
    tokio::select! {
        res = &mut server_fut => {
            res?;
            Ok(true)
        }
        _ = signal_fired_rx => {
            match tokio::time::timeout(http_drain_cap, server_fut).await {
                Ok(res) => {
                    res?;
                    Ok(true)
                }
                Err(_) => {
                    tracing::warn!(
                        "HTTP graceful drain exceeded {:?} cap; proceeding with background teardown",
                        http_drain_cap
                    );
                    Ok(false)
                }
            }
        }
    }
}

pub(crate) async fn shutdown_signal() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };

    #[cfg(unix)]
    let terminate = async {
        if let Ok(mut sig) =
            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        {
            sig.recv().await;
        } else {
            std::future::pending::<()>().await;
        }
    };

    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    tokio::select! {
        _ = ctrl_c => {
            tracing::info!("Received Ctrl+C (SIGINT), shutting down StrmFlow gracefully...");
        }
        _ = terminate => {
            tracing::info!("Received SIGTERM, shutting down StrmFlow gracefully...");
        }
    }
}
