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
        eprintln!("StrmFlow healthcheck failed: {}", err);
        std::process::exit(1);
    }
    Ok(())
}
