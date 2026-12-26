use anyhow::Result;
use std::net::SocketAddr;
use std::time::Duration;

use super::logging::redact_sensitive_text;
use super::shutdown::{shutdown_runtime_bounded, SHUTDOWN_RUNTIME_TEARDOWN_BUFFER};

const HEALTHCHECK_TIMEOUT: Duration = Duration::from_secs(5);
const HEALTHCHECK_MAX_BODY_BYTES: u64 = 64 * 1024;

pub(crate) fn build_healthcheck_url(listen: &str) -> Result<String> {
    let addr: SocketAddr = listen.parse()?;
    let port = addr.port();
    if addr.ip().is_unspecified() {
        if addr.is_ipv6() {
            Ok(format!("http://[::1]:{port}/readyz"))
        } else {
            Ok(format!("http://127.0.0.1:{port}/readyz"))
        }
    } else if addr.is_ipv6() {
        Ok(format!("http://[{}]:{port}/readyz", addr.ip()))
    } else {
        Ok(format!("http://{}:{port}/readyz", addr.ip()))
    }
}

pub(crate) async fn run_healthcheck_with_timeout(listen: &str, timeout: Duration) -> Result<()> {
    if timeout.is_zero() {
        anyhow::bail!("healthcheck timeout must be greater than zero");
    }
    let url = build_healthcheck_url(listen)?;
    let client = reqwest::Client::builder()
        .timeout(timeout)
        .connect_timeout(timeout)
        .redirect(reqwest::redirect::Policy::none())
        .pool_max_idle_per_host(0)
        .no_proxy()
        .build()?;
    let resp = client.get(&url).send().await?;
    if let Some(len) = resp.content_length() {
        if len > HEALTHCHECK_MAX_BODY_BYTES {
            anyhow::bail!(
                "{} returned oversized response body ({} bytes > {} bytes)",
                url,
                len,
                HEALTHCHECK_MAX_BODY_BYTES
            );
        }
    }
    if resp.status() == reqwest::StatusCode::OK {
        Ok(())
    } else {
        anyhow::bail!("{} returned HTTP {}", url, resp.status().as_u16())
    }
}

pub(crate) async fn run_healthcheck(listen: &str) -> Result<()> {
    run_healthcheck_with_timeout(listen, HEALTHCHECK_TIMEOUT).await
}

pub(crate) fn execute_healthcheck_mode(
    runtime: tokio::runtime::Runtime,
    listen: &str,
) -> Result<()> {
    let res = runtime.block_on(run_healthcheck(listen));
    let _ = shutdown_runtime_bounded(runtime, SHUTDOWN_RUNTIME_TEARDOWN_BUFFER, None);
    if let Err(err) = res {
        let safe_err = redact_sensitive_text(&err.to_string());
        eprintln!("StrmFlow healthcheck failed: {safe_err}");
        std::process::exit(1);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{build_healthcheck_url, run_healthcheck, run_healthcheck_with_timeout};
    use axum::{http::StatusCode, routing::get, Router};
    use std::sync::Arc;
    use std::time::Duration;
    use tokio::sync::Notify;

    #[test]
    fn build_healthcheck_url_handles_ipv4_ipv6_and_port_boundaries() {
        assert_eq!(
            build_healthcheck_url("0.0.0.0:8686").unwrap(),
            "http://127.0.0.1:8686/readyz"
        );
        assert_eq!(
            build_healthcheck_url("[::]:8686").unwrap(),
            "http://[::1]:8686/readyz"
        );
        assert_eq!(
            build_healthcheck_url("192.168.1.10:8080").unwrap(),
            "http://192.168.1.10:8080/readyz"
        );
        assert_eq!(
            build_healthcheck_url("[::1]:8686").unwrap(),
            "http://[::1]:8686/readyz"
        );
        assert_eq!(
            build_healthcheck_url("[2001:db8::1]:9000").unwrap(),
            "http://[2001:db8::1]:9000/readyz"
        );
        assert_eq!(
            build_healthcheck_url("127.0.0.1:0").unwrap(),
            "http://127.0.0.1:0/readyz"
        );
        assert_eq!(
            build_healthcheck_url("0.0.0.0:65535").unwrap(),
            "http://127.0.0.1:65535/readyz"
        );
    }

    #[test]
    fn build_healthcheck_url_rejects_invalid_listen_addresses() {
        for invalid in [
            "",
            "localhost:8686",
            "127.0.0.1",
            "127.0.0.1:70000",
            "::1:8686",
            "http://127.0.0.1:8686",
        ] {
            assert!(
                build_healthcheck_url(invalid).is_err(),
                "expected invalid listen address {invalid:?} to fail"
            );
        }
    }

    #[tokio::test]
    async fn run_healthcheck_rejects_invalid_addr_and_non_200_statuses() {
        assert!(run_healthcheck("not-a-valid-addr").await.is_err());

        for status in [
            StatusCode::NO_CONTENT,
            StatusCode::INTERNAL_SERVER_ERROR,
            StatusCode::SERVICE_UNAVAILABLE,
        ] {
            let app = Router::new().route("/readyz", get(move || async move { status }));
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let addr = listener.local_addr().unwrap();
            let server = tokio::spawn(async move {
                let _ = axum::serve(listener, app).await;
            });

            let err = run_healthcheck(&addr.to_string())
                .await
                .expect_err("non-200 /readyz must fail healthcheck");
            let msg = err.to_string();
            assert!(
                msg.contains(&status.as_u16().to_string()) && msg.contains("/readyz"),
                "expected status {} and URL in error, got: {msg}",
                status.as_u16()
            );

            server.abort();
        }
    }

    #[tokio::test]
    async fn run_healthcheck_succeeds_on_200_ok() {
        let app = Router::new().route("/readyz", get(|| async { StatusCode::OK }));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        run_healthcheck(&addr.to_string())
            .await
            .expect("200 OK /readyz must pass healthcheck");

        server.abort();
    }

    #[tokio::test]
    async fn run_healthcheck_maps_unspecified_ipv4_to_loopback() {
        let app = Router::new().route("/readyz", get(|| async { StatusCode::OK }));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let unspecified = format!("0.0.0.0:{port}");
        run_healthcheck(&unspecified)
            .await
            .expect("0.0.0.0:<port> should probe 127.0.0.1:<port>/readyz");

        server.abort();
    }

    #[tokio::test]
    async fn run_healthcheck_with_timeout_fails_on_stalled_handler_and_closed_port() {
        let entered = Arc::new(Notify::new());
        let release = Arc::new(Notify::new());
        let entered_c = Arc::clone(&entered);
        let release_c = Arc::clone(&release);
        let app = Router::new().route(
            "/readyz",
            get(move || {
                let entered = Arc::clone(&entered_c);
                let release = Arc::clone(&release_c);
                async move {
                    entered.notify_one();
                    release.notified().await;
                    StatusCode::OK
                }
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let err = run_healthcheck_with_timeout(&addr.to_string(), Duration::from_millis(250))
            .await
            .expect_err("stalled /readyz handler should time out");
        assert!(
            err.to_string().to_lowercase().contains("timed out")
                || err.to_string().to_lowercase().contains("timeout")
                || err
                    .to_string()
                    .to_lowercase()
                    .contains("error sending request"),
            "unexpected timeout error message: {err}"
        );

        release.notify_one();
        server.abort();

        // Bind and immediately drop a listener to obtain a closed loopback port.
        let closed_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let closed_addr = closed_listener.local_addr().unwrap();
        drop(closed_listener);
        assert!(
            run_healthcheck_with_timeout(&closed_addr.to_string(), Duration::from_millis(250))
                .await
                .is_err(),
            "closed loopback port must fail healthcheck"
        );
    }

    #[tokio::test]
    async fn run_healthcheck_rejects_zero_timeout_redirects_and_oversized_body() {
        let zero_err = run_healthcheck_with_timeout("127.0.0.1:8686", Duration::ZERO)
            .await
            .expect_err("zero timeout must be rejected");
        assert!(zero_err.to_string().contains("greater than zero"));

        let redirect_app = Router::new()
            .route(
                "/readyz",
                get(|| async { axum::response::Redirect::temporary("/ok") }),
            )
            .route("/ok", get(|| async { StatusCode::OK }));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let _ = axum::serve(listener, redirect_app).await;
        });
        let redirect_err = run_healthcheck(&addr.to_string())
            .await
            .expect_err("307 redirect must fail healthcheck without following");
        assert!(redirect_err.to_string().contains("307"));
        server.abort();

        let oversized_body = "x".repeat(65 * 1024);
        let oversized_app = Router::new().route(
            "/readyz",
            get(move || {
                let body = oversized_body.clone();
                async move { (StatusCode::OK, body) }
            }),
        );
        let listener2 = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr2 = listener2.local_addr().unwrap();
        let server2 = tokio::spawn(async move {
            let _ = axum::serve(listener2, oversized_app).await;
        });
        let size_err = run_healthcheck(&addr2.to_string())
            .await
            .expect_err("oversized /readyz body must be rejected");
        assert!(size_err.to_string().contains("oversized"));
        server2.abort();
    }
}
