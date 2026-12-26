use anyhow::Result;
use std::net::SocketAddr;
use std::time::Duration;

use super::shutdown::{shutdown_runtime_bounded, SHUTDOWN_RUNTIME_TEARDOWN_BUFFER};

const HEALTHCHECK_TIMEOUT: Duration = Duration::from_secs(5);

pub(crate) fn build_healthcheck_url(listen: &str) -> Result<String> {
    let addr: SocketAddr = listen.parse()?;
    let host = if addr.ip().is_unspecified() {
        if addr.is_ipv6() {
            "[::1]".to_string()
        } else {
            "127.0.0.1".to_string()
        }
    } else if addr.is_ipv6() {
        format!("[{}]", addr.ip())
    } else {
        addr.ip().to_string()
    };
    Ok(format!("http://{}:{}/readyz", host, addr.port()))
}

pub(crate) async fn run_healthcheck(listen: &str) -> Result<()> {
    let url = build_healthcheck_url(listen)?;
    let client = reqwest::Client::builder()
        .timeout(HEALTHCHECK_TIMEOUT)
        .no_proxy()
        .build()?;
    let resp = client.get(&url).send().await?;
    if resp.status() == reqwest::StatusCode::OK {
        Ok(())
    } else {
        anyhow::bail!("{} returned HTTP {}", url, resp.status().as_u16())
    }
}

pub(crate) fn execute_healthcheck_mode(
    runtime: tokio::runtime::Runtime,
    listen: &str,
) -> Result<()> {
    let res = runtime.block_on(run_healthcheck(listen));
    let _ = shutdown_runtime_bounded(runtime, SHUTDOWN_RUNTIME_TEARDOWN_BUFFER, None);
    if let Err(err) = res {
        eprintln!("StrmFlow healthcheck failed: {err}");
        std::process::exit(1);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{build_healthcheck_url, run_healthcheck};
    use axum::{http::StatusCode, routing::get, Router};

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
}
