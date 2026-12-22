use super::helpers::*;
use crate::gdrive::drive::ResumableUploadRequest;
use crate::gdrive::*;
use std::sync::atomic::AtomicUsize;

#[tokio::test]
async fn test_resumable_offset_query_401_refreshes_token_and_recovers() {
    use axum::extract::State as AxState;
    use axum::http::{HeaderMap, HeaderValue, StatusCode};
    use axum::response::IntoResponse;
    use axum::routing::{post, put};

    #[derive(Clone, Default)]
    struct Offset401State {
        token_hits: Arc<AtomicUsize>,
        chunk_hits: Arc<AtomicUsize>,
        query_hits: Arc<AtomicUsize>,
        chunk2_auth: Arc<Mutex<Option<String>>>,
    }

    async fn handle_token(AxState(st): AxState<Offset401State>) -> impl IntoResponse {
        let n = st.token_hits.fetch_add(1, Ordering::SeqCst) + 1;
        (
            StatusCode::OK,
            format!(r#"{{"access_token":"fresh_upload_tok_{}"}}"#, n),
        )
    }

    async fn handle_init() -> impl IntoResponse {
        let mut hdrs = HeaderMap::new();
        hdrs.insert(
            axum::http::header::LOCATION,
            HeaderValue::from_static("/session/offset-401"),
        );
        (StatusCode::OK, hdrs, "")
    }

    async fn handle_session(
        AxState(st): AxState<Offset401State>,
        headers: HeaderMap,
    ) -> impl IntoResponse {
        let auth = headers
            .get("authorization")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_string();
        let cr = headers
            .get("content-range")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("");

        if cr.starts_with("bytes */") {
            st.query_hits.fetch_add(1, Ordering::SeqCst);
            if auth == "Bearer stale_upload_tok" {
                return (
                    StatusCode::UNAUTHORIZED,
                    HeaderMap::new(),
                    r#"{"error":"expired"}"#.to_string(),
                );
            }
            let mut hdrs = HeaderMap::new();
            hdrs.insert(
                axum::http::header::RANGE,
                HeaderValue::from_static("bytes=0-7"),
            );
            return (StatusCode::PERMANENT_REDIRECT, hdrs, String::new());
        }

        let n = st.chunk_hits.fetch_add(1, Ordering::SeqCst);
        if n == 0 {
            return (
                StatusCode::SERVICE_UNAVAILABLE,
                HeaderMap::new(),
                "transient 503 after committing first chunk".to_string(),
            );
        }
        *st.chunk2_auth.lock() = Some(auth);
        (
            StatusCode::OK,
            HeaderMap::new(),
            r#"{"id":"offset-401-ok","name":"data.bin","mimeType":"application/octet-stream","size":"16"}"#
                .to_string(),
        )
    }

    let state = Offset401State::default();
    let router = axum::Router::new()
        .route("/token", post(handle_token))
        .route("/init", post(handle_init))
        .route("/session/offset-401", put(handle_session))
        .with_state(state.clone());

    let base_url = spawn_axum_mock_server(router).await;
    let hub = GoogleDriveHub::new("", 100.0).unwrap();
    hub.set_test_retry_backoff_ms(1);
    hub.set_test_token_uri_override(format!("{}/token", base_url));

    let acc = make_sa_account_with_token_uri("sa-up-401", false, String::new());
    hub.seed_test_access_token(&acc.id, "stale_upload_tok");

    let tmp = tempfile::tempdir().unwrap();
    let data_path = tmp.path().join("data.bin");
    std::fs::write(&data_path, b"0123456789abcdef").unwrap();

    let node = hub
        .drive()
        .upload_file_resumable_to_url(
            &acc,
            ResumableUploadRequest {
                init_url: &format!("{}/init", base_url),
                drive_id: "drv1",
                parent_id: "p1",
                existing_file_id: None,
                file_name: "data.bin",
                source_path: &data_path,
                chunk_size: 8,
                control: None,
            },
        )
        .await
        .expect("offset query 401 should refresh session.token and recover");

    assert_eq!(node.id, "offset-401-ok");
    assert_eq!(state.token_hits.load(Ordering::SeqCst), 1);
    assert_eq!(state.query_hits.load(Ordering::SeqCst), 2);
    assert_eq!(
        state.chunk2_auth.lock().as_deref(),
        Some("Bearer fresh_upload_tok_1")
    );
}

#[tokio::test]
async fn test_resumable_offset_query_403_rate_limit_honors_retry_after_and_cooldown() {
    use axum::extract::State as AxState;
    use axum::http::{HeaderMap, HeaderValue, StatusCode};
    use axum::response::IntoResponse;
    use axum::routing::{post, put};

    #[derive(Clone, Default)]
    struct Offset403State {
        event_times: Arc<Mutex<Vec<Instant>>>,
    }

    async fn handle_init() -> impl IntoResponse {
        let mut hdrs = HeaderMap::new();
        hdrs.insert(
            axum::http::header::LOCATION,
            HeaderValue::from_static("/session/offset-403"),
        );
        (StatusCode::OK, hdrs, "")
    }

    async fn handle_session(
        AxState(st): AxState<Offset403State>,
        headers: HeaderMap,
    ) -> impl IntoResponse {
        let cr = headers
            .get("content-range")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("");
        let mut guard = st.event_times.lock();
        let idx = guard.len();
        guard.push(Instant::now());
        drop(guard);

        if cr.starts_with("bytes */") {
            let mut hdrs = HeaderMap::new();
            hdrs.insert(
                axum::http::header::RETRY_AFTER,
                HeaderValue::from_static("5"),
            );
            return (
                StatusCode::FORBIDDEN,
                hdrs,
                r#"{"error":{"errors":[{"reason":"userRateLimitExceeded"}]}}"#.to_string(),
            );
        }
        if idx == 0 {
            return (
                StatusCode::SERVICE_UNAVAILABLE,
                HeaderMap::new(),
                "transient 503".to_string(),
            );
        }
        (
            StatusCode::OK,
            HeaderMap::new(),
            r#"{"id":"offset-403-ok","name":"data.bin","mimeType":"application/octet-stream","size":"16"}"#
                .to_string(),
        )
    }

    let state = Offset403State::default();
    let router = axum::Router::new()
        .route("/init", post(handle_init))
        .route("/session/offset-403", put(handle_session))
        .with_state(state.clone());

    let base_url = spawn_axum_mock_server(router).await;
    let hub = GoogleDriveHub::new("", 100.0).unwrap();
    hub.set_test_retry_backoff_ms(5);
    hub.set_retry_after_cap(Duration::from_millis(120));

    let mut acc = make_acc("up-offset-403", false);
    acc.qps_limit = Some(100.0);
    hub.seed_test_access_token(&acc.id, "tok");

    let tmp = tempfile::tempdir().unwrap();
    let data_path = tmp.path().join("data.bin");
    std::fs::write(&data_path, b"0123456789abcdef").unwrap();

    let node = hub
        .drive()
        .upload_file_resumable_to_url(
            &acc,
            ResumableUploadRequest {
                init_url: &format!("{}/init", base_url),
                drive_id: "drv1",
                parent_id: "p1",
                existing_file_id: None,
                file_name: "data.bin",
                source_path: &data_path,
                chunk_size: 16,
                control: None,
            },
        )
        .await
        .expect("403 rateLimitExceeded on offset query should sleep and recover");

    assert_eq!(node.id, "offset-403-ok");
    let times = state.event_times.lock().clone();
    assert_eq!(times.len(), 3);
    assert!(
        times[2].saturating_duration_since(times[1]) >= Duration::from_millis(100),
        "403 rate limit on offset query must honor capped Retry-After"
    );
    assert!(
        hub.account_cooldown_until(&acc.id).is_some(),
        "403 rate limit on offset query must update account cooldown"
    );
}

#[tokio::test]
async fn test_resumable_final_chunk_body_disconnect_and_truncated_json_reconcile_completion() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let disconnect_chunk_puts = Arc::new(AtomicUsize::new(0));
    let disconnect_queries = Arc::new(AtomicUsize::new(0));
    let truncated_chunk_puts = Arc::new(AtomicUsize::new(0));
    let truncated_queries = Arc::new(AtomicUsize::new(0));

    let dc_puts = disconnect_chunk_puts.clone();
    let dc_q = disconnect_queries.clone();
    let tr_puts = truncated_chunk_puts.clone();
    let tr_q = truncated_queries.clone();

    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            let dc_puts = dc_puts.clone();
            let dc_q = dc_q.clone();
            let tr_puts = tr_puts.clone();
            let tr_q = tr_q.clone();
            tokio::spawn(async move {
                let mut req_buf = vec![0u8; 8192];
                let n = stream.read(&mut req_buf).await.unwrap_or(0);
                let req_str = String::from_utf8_lossy(&req_buf[..n]);
                let first_line = req_str.lines().next().unwrap_or("");
                let is_status_query = req_str
                    .to_ascii_lowercase()
                    .contains("content-range: bytes */");

                if first_line.starts_with("POST /init-disconnect ") {
                    let resp = "HTTP/1.1 200 OK\r\nLocation: /session/disconnect\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
                    let _ = stream.write_all(resp.as_bytes()).await;
                    let _ = stream.shutdown().await;
                } else if first_line.starts_with("POST /init-truncated ") {
                    let resp = "HTTP/1.1 200 OK\r\nLocation: /session/truncated\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
                    let _ = stream.write_all(resp.as_bytes()).await;
                    let _ = stream.shutdown().await;
                } else if first_line.starts_with("PUT /session/disconnect ") {
                    if is_status_query {
                        dc_q.fetch_add(1, Ordering::SeqCst);
                        let body = r#"{"id":"reconciled-disconnect","name":"data.bin","mimeType":"application/octet-stream","size":"16"}"#;
                        let resp = format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                            body.len(),
                            body
                        );
                        let _ = stream.write_all(resp.as_bytes()).await;
                        let _ = stream.shutdown().await;
                    } else {
                        dc_puts.fetch_add(1, Ordering::SeqCst);
                        let partial = "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 120\r\nConnection: close\r\n\r\n{\"id\":\"reconciled";
                        let _ = stream.write_all(partial.as_bytes()).await;
                        let _ = stream.shutdown().await;
                    }
                } else if first_line.starts_with("PUT /session/truncated ") {
                    if is_status_query {
                        tr_q.fetch_add(1, Ordering::SeqCst);
                        let body = r#"{"id":"reconciled-truncated","name":"data.bin","mimeType":"application/octet-stream","size":"16"}"#;
                        let resp = format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                            body.len(),
                            body
                        );
                        let _ = stream.write_all(resp.as_bytes()).await;
                        let _ = stream.shutdown().await;
                    } else {
                        tr_puts.fetch_add(1, Ordering::SeqCst);
                        let body = "{\"id\":\"reconciled-trun";
                        let resp = format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                            body.len(),
                            body
                        );
                        let _ = stream.write_all(resp.as_bytes()).await;
                        let _ = stream.shutdown().await;
                    }
                }
            });
        }
    });

    let hub = GoogleDriveHub::new("", 500.0).unwrap();
    hub.set_test_retry_backoff_ms(1);
    let mut acc = make_acc("up-final-reconcile", false);
    acc.qps_limit = Some(500.0);
    hub.seed_test_access_token(&acc.id, "tok");

    let tmp = tempfile::tempdir().unwrap();
    let data_path = tmp.path().join("data.bin");
    std::fs::write(&data_path, b"0123456789abcdef").unwrap();

    let node_dc = hub
        .drive()
        .upload_file_resumable_to_url(
            &acc,
            ResumableUploadRequest {
                init_url: &format!("http://{}/init-disconnect", addr),
                drive_id: "drv1",
                parent_id: "p1",
                existing_file_id: None,
                file_name: "data.bin",
                source_path: &data_path,
                chunk_size: 16,
                control: None,
            },
        )
        .await
        .expect("mid-body disconnect on final chunk 200 should reconcile completion");
    assert_eq!(node_dc.id, "reconciled-disconnect");
    assert_eq!(disconnect_chunk_puts.load(Ordering::SeqCst), 1);
    assert_eq!(disconnect_queries.load(Ordering::SeqCst), 1);

    let node_tr = hub
        .drive()
        .upload_file_resumable_to_url(
            &acc,
            ResumableUploadRequest {
                init_url: &format!("http://{}/init-truncated", addr),
                drive_id: "drv1",
                parent_id: "p1",
                existing_file_id: None,
                file_name: "data.bin",
                source_path: &data_path,
                chunk_size: 16,
                control: None,
            },
        )
        .await
        .expect("truncated JSON on final chunk 200 should reconcile completion");
    assert_eq!(node_tr.id, "reconciled-truncated");
    assert_eq!(truncated_chunk_puts.load(Ordering::SeqCst), 1);
    assert_eq!(truncated_queries.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn test_resumable_empty_file_body_disconnect_and_truncated_json_retries() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let put_hits = Arc::new(AtomicUsize::new(0));
    let put_hits_srv = put_hits.clone();

    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            let put_hits = put_hits_srv.clone();
            tokio::spawn(async move {
                let mut req_buf = vec![0u8; 4096];
                let n = stream.read(&mut req_buf).await.unwrap_or(0);
                let req_str = String::from_utf8_lossy(&req_buf[..n]);
                let first_line = req_str.lines().next().unwrap_or("");

                if first_line.starts_with("POST /init-empty ") {
                    let resp = "HTTP/1.1 200 OK\r\nLocation: /session/empty-fault\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
                    let _ = stream.write_all(resp.as_bytes()).await;
                    let _ = stream.shutdown().await;
                } else if first_line.starts_with("PUT /session/empty-fault ") {
                    let attempt = put_hits.fetch_add(1, Ordering::SeqCst) + 1;
                    match attempt {
                        1 => {
                            let partial = "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 100\r\nConnection: close\r\n\r\n{\"id\":\"empty";
                            let _ = stream.write_all(partial.as_bytes()).await;
                            let _ = stream.shutdown().await;
                        }
                        2 => {
                            let body = "{\"id\":\"empty-trunc";
                            let resp = format!(
                                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                                body.len(),
                                body
                            );
                            let _ = stream.write_all(resp.as_bytes()).await;
                            let _ = stream.shutdown().await;
                        }
                        _ => {
                            let body = r#"{"id":"empty-recovered","name":"empty.txt","mimeType":"text/plain","size":"0"}"#;
                            let resp = format!(
                                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                                body.len(),
                                body
                            );
                            let _ = stream.write_all(resp.as_bytes()).await;
                            let _ = stream.shutdown().await;
                        }
                    }
                }
            });
        }
    });

    let hub = GoogleDriveHub::new("", 500.0).unwrap();
    hub.set_test_retry_backoff_ms(1);
    let mut acc = make_acc("up-empty-fault", false);
    acc.qps_limit = Some(500.0);
    hub.seed_test_access_token(&acc.id, "tok");

    let tmp = tempfile::tempdir().unwrap();
    let empty_path = tmp.path().join("empty.txt");
    std::fs::write(&empty_path, b"").unwrap();

    let node = hub
        .drive()
        .upload_file_resumable_to_url(
            &acc,
            ResumableUploadRequest {
                init_url: &format!("http://{}/init-empty", addr),
                drive_id: "drv1",
                parent_id: "p1",
                existing_file_id: None,
                file_name: "empty.txt",
                source_path: &empty_path,
                chunk_size: 16,
                control: None,
            },
        )
        .await
        .expect("empty file upload should retry mid-body disconnect and truncated JSON");

    assert_eq!(node.id, "empty-recovered");
    assert_eq!(put_hits.load(Ordering::SeqCst), 3);
}

#[tokio::test]
async fn test_resumable_truncated_completion_json_exhaustion_classifies_transient() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();

    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            tokio::spawn(async move {
                let mut req_buf = vec![0u8; 4096];
                let n = stream.read(&mut req_buf).await.unwrap_or(0);
                let req_str = String::from_utf8_lossy(&req_buf[..n]);
                let first_line = req_str.lines().next().unwrap_or("");
                let is_status_query = req_str
                    .to_ascii_lowercase()
                    .contains("content-range: bytes */");

                if first_line.starts_with("POST /init-chunk ") {
                    let resp = "HTTP/1.1 200 OK\r\nLocation: /session/trunc-chunk\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
                    let _ = stream.write_all(resp.as_bytes()).await;
                    let _ = stream.shutdown().await;
                } else if first_line.starts_with("POST /init-empty ") {
                    let resp = "HTTP/1.1 200 OK\r\nLocation: /session/trunc-empty\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
                    let _ = stream.write_all(resp.as_bytes()).await;
                    let _ = stream.shutdown().await;
                } else if first_line.starts_with("PUT /session/trunc-chunk ") {
                    if is_status_query {
                        let resp = "HTTP/1.1 308 Resume Incomplete\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
                        let _ = stream.write_all(resp.as_bytes()).await;
                        let _ = stream.shutdown().await;
                    } else {
                        let body = "{\"id\":\"chunk-eof";
                        let resp = format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                            body.len(),
                            body
                        );
                        let _ = stream.write_all(resp.as_bytes()).await;
                        let _ = stream.shutdown().await;
                    }
                } else if first_line.starts_with("PUT /session/trunc-empty ") {
                    let body = "{\"id\":\"empty-eof";
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        body.len(),
                        body
                    );
                    let _ = stream.write_all(resp.as_bytes()).await;
                    let _ = stream.shutdown().await;
                }
            });
        }
    });

    let hub = GoogleDriveHub::new("", 500.0).unwrap();
    hub.set_test_retry_backoff_ms(1);
    let mut acc = make_acc("up-trunc-eof-cls", false);
    acc.qps_limit = Some(500.0);
    hub.seed_test_access_token(&acc.id, "tok");

    let tmp = tempfile::tempdir().unwrap();
    let data_path = tmp.path().join("data.bin");
    std::fs::write(&data_path, b"0123456789abcdef").unwrap();
    let empty_path = tmp.path().join("empty.txt");
    std::fs::write(&empty_path, b"").unwrap();

    let chunk_err = hub
        .drive()
        .upload_file_resumable_to_url(
            &acc,
            ResumableUploadRequest {
                init_url: &format!("http://{}/init-chunk", addr),
                drive_id: "drv1",
                parent_id: "p1",
                existing_file_id: None,
                file_name: "data.bin",
                source_path: &data_path,
                chunk_size: 16,
                control: None,
            },
        )
        .await
        .expect_err("persistent truncated chunk completion JSON should fail after retries");
    let chunk_msg = format!("{:#}", chunk_err);
    assert!(
        chunk_msg.contains("truncated completion JSON (unexpected EOF)"),
        "unexpected chunk error: {}",
        chunk_msg
    );
    assert_eq!(
        crate::gdrive::classify_error_for_op(&chunk_msg, true),
        PoolErrorKind::Transient
    );

    let empty_err = hub
        .drive()
        .upload_file_resumable_to_url(
            &acc,
            ResumableUploadRequest {
                init_url: &format!("http://{}/init-empty", addr),
                drive_id: "drv1",
                parent_id: "p1",
                existing_file_id: None,
                file_name: "empty.txt",
                source_path: &empty_path,
                chunk_size: 16,
                control: None,
            },
        )
        .await
        .expect_err("persistent truncated empty-file completion JSON should fail after retries");
    let empty_msg = format!("{:#}", empty_err);
    assert!(
        empty_msg.contains("truncated completion JSON (unexpected EOF)"),
        "unexpected empty-file error: {}",
        empty_msg
    );
    assert_eq!(
        crate::gdrive::classify_error_for_op(&empty_msg, true),
        PoolErrorKind::Transient
    );
}
