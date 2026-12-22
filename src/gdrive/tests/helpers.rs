use super::super::*;
use crate::models::{GoogleAccount, GoogleAuthType};
#[allow(unused_imports)]
pub(super) use anyhow::Result;
use chrono::Utc;
#[allow(unused_imports)]
pub(super) use parking_lot::Mutex;
#[allow(unused_imports)]
pub(super) use std::collections::{HashMap, HashSet};
use std::sync::atomic::AtomicUsize;
#[allow(unused_imports)]
pub(super) use std::sync::atomic::{AtomicBool, Ordering};
#[allow(unused_imports)]
pub(super) use std::sync::Arc;
#[allow(unused_imports)]
pub(super) use std::time::{Duration, Instant};

pub(super) fn make_acc(id: &str, read_only: bool) -> GoogleAccount {
    GoogleAccount {
        id: id.into(),
        name: id.into(),
        email: format!("{}@example.com", id),
        auth_type: GoogleAuthType::OAuth,
        client_id: "cid".into(),
        client_secret: "csec".into(),
        refresh_token: "rt".into(),
        sa_private_key: String::new(),
        sa_project_id: String::new(),
        sa_token_uri: String::new(),
        oauth_scopes: String::new(),
        qps_limit: Some(5.0),
        enabled: true,
        read_only_lock: read_only,
        created_at: Utc::now(),
    }
}

pub(super) async fn spawn_mock_http_server<F>(handler: F) -> String
where
    F: Fn(usize) -> (u16, String, u64) + Send + Sync + 'static,
{
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let handler = Arc::new(handler);
    let counter = Arc::new(AtomicUsize::new(0));
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            let h = handler.clone();
            let seq = counter.fetch_add(1, Ordering::SeqCst) + 1;
            tokio::spawn(async move {
                let mut buf = [0u8; 4096];
                let _ = stream.read(&mut buf).await;
                let (status, body, delay_ms) = h(seq);
                if delay_ms > 0 {
                    tokio::time::sleep(Duration::from_millis(delay_ms)).await;
                }
                let reason = match status {
                    200 => "OK",
                    429 => "Too Many Requests",
                    503 => "Service Unavailable",
                    _ => "Error",
                };
                let resp = format!(
                    "HTTP/1.1 {} {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    status,
                    reason,
                    body.len(),
                    body
                );
                let _ = stream.write_all(resp.as_bytes()).await;
                let _ = stream.shutdown().await;
            });
        }
    });
    format!("http://{}", addr)
}

pub(super) async fn spawn_axum_mock_server(router: axum::Router) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(listener, router).await;
    });
    format!("http://{}", addr)
}

pub(super) fn make_sa_account_with_token_uri(
    id: &str,
    read_only: bool,
    token_uri: String,
) -> GoogleAccount {
    let mut acc = make_acc(id, read_only);
    acc.auth_type = GoogleAuthType::ServiceAccount;
    acc.email = format!("{}@demo.iam.gserviceaccount.com", id);
    acc.sa_private_key = test_sa_private_key_pem().to_string();
    acc.sa_token_uri = token_uri;
    acc.qps_limit = Some(100.0);
    acc
}
