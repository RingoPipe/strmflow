use super::helpers::*;
use crate::gdrive::drive::ResumableUploadRequest;
use crate::gdrive::*;
use crate::models::GoogleAuthType;
use std::sync::atomic::AtomicUsize;

#[tokio::test]
async fn test_streaming_download_to_path_and_part_cleanup_on_failure_and_cancel() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let payload: Vec<u8> = (0..(256 * 1024)).map(|i| (i % 251) as u8).collect();
    let payload_srv = Arc::new(payload.clone());
    let slow_started = Arc::new(tokio::sync::Notify::new());
    let slow_started_srv = slow_started.clone();
    let slow_release = Arc::new(tokio::sync::Notify::new());
    let slow_release_srv = slow_release.clone();

    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            let p = payload_srv.clone();
            let notify = slow_started_srv.clone();
            let release = slow_release_srv.clone();
            tokio::spawn(async move {
                let mut req_buf = [0u8; 4096];
                let n = stream.read(&mut req_buf).await.unwrap_or(0);
                let req_head = String::from_utf8_lossy(&req_buf[..n]);
                if req_head.starts_with("GET /ok") {
                    let hdr = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        p.len()
                    );
                    let _ = stream.write_all(hdr.as_bytes()).await;
                    for chunk in p.chunks(32 * 1024) {
                        let _ = stream.write_all(chunk).await;
                    }
                    let _ = stream.shutdown().await;
                } else if req_head.starts_with("GET /truncated") {
                    let hdr = "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Length: 65536\r\nConnection: close\r\n\r\n";
                    let _ = stream.write_all(hdr.as_bytes()).await;
                    let _ = stream.write_all(&vec![0xABu8; 1024]).await;
                    let _ = stream.shutdown().await;
                } else if req_head.starts_with("GET /http_error") {
                    let body = r#"{"error":"boom"}"#;
                    let hdr = format!(
                        "HTTP/1.1 500 Internal Server Error\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        body.len(),
                        body
                    );
                    let _ = stream.write_all(hdr.as_bytes()).await;
                    let _ = stream.shutdown().await;
                } else if req_head.starts_with("GET /slow_cancel") {
                    let hdr = "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Length: 1048576\r\nConnection: close\r\n\r\n";
                    let _ = stream.write_all(hdr.as_bytes()).await;
                    let _ = stream.write_all(&vec![0x42u8; 4096]).await;
                    let _ = stream.flush().await;
                    notify.notify_one();
                    release.notified().await;
                }
            });
        }
    });

    let hub = GoogleDriveHub::new("", 50.0).unwrap();
    hub.set_test_retry_backoff_ms(5);
    let acc = make_acc("dl-acc", true);
    hub.seed_test_access_token(&acc.id, "test-tok");

    let tmp = tempfile::tempdir().unwrap();

    // 1. Successful multi-chunk streaming download with atomic rename and zero leftover .part files
    let ok_target = tmp.path().join("nested").join("movie.bin");
    let written = hub
        .drive()
        .download_file_to_path_from_url(&acc, &format!("http://{}/ok", addr), "f-ok", &ok_target)
        .await
        .unwrap();
    assert_eq!(written as usize, payload.len());
    assert_eq!(std::fs::read(&ok_target).unwrap(), payload);
    let nested_entries: Vec<String> = std::fs::read_dir(ok_target.parent().unwrap())
        .unwrap()
        .filter_map(|e| e.ok())
        .map(|e| e.file_name().to_string_lossy().to_string())
        .collect();
    assert_eq!(nested_entries, vec!["movie.bin"]);

    // 2. Truncated stream fails, cleans up .part file, and preserves pre-existing target file
    let trunc_dir = tmp.path().join("trunc");
    std::fs::create_dir_all(&trunc_dir).unwrap();
    let trunc_target = trunc_dir.join("broken.bin");
    let sentinel = b"pre-existing-good-content-must-survive";
    std::fs::write(&trunc_target, sentinel).unwrap();
    let err = hub
        .drive()
        .download_file_to_path_from_url(
            &acc,
            &format!("http://{}/truncated", addr),
            "f-trunc",
            &trunc_target,
        )
        .await
        .expect_err("truncated stream must fail");
    assert!(
        crate::gdrive::classify_error(&format!("{:#}", err)) == PoolErrorKind::Transient,
        "mid-stream truncation must classify as Transient, got: {:#}",
        err
    );
    assert_eq!(
        std::fs::read(&trunc_target).unwrap(),
        sentinel,
        "pre-existing target must remain untouched when overwrite download fails mid-stream"
    );
    let trunc_leftovers: Vec<String> = std::fs::read_dir(&trunc_dir)
        .unwrap()
        .filter_map(|e| e.ok())
        .map(|e| e.file_name().to_string_lossy().to_string())
        .collect();
    assert_eq!(
        trunc_leftovers,
        vec!["broken.bin"],
        "failed download must leave no .part files: {:?}",
        trunc_leftovers
    );

    // 3. HTTP error fails before creating target or .part
    let err_target = tmp.path().join("err_case").join("fail.bin");
    let http_err = hub
        .drive()
        .download_file_to_path_from_url(
            &acc,
            &format!("http://{}/http_error", addr),
            "f-500",
            &err_target,
        )
        .await
        .expect_err("HTTP 500 must fail");
    assert!(http_err.to_string().contains("500"));
    assert!(!err_target.exists());

    // 4. Task cancellation waits deterministically for .part creation, then verifies offloaded Drop guard cleanup
    let cancel_dir = tmp.path().join("cancel");
    let cancel_target = cancel_dir.join("aborted.bin");
    let hub_c = hub.clone();
    let acc_c = acc.clone();
    let url_c = format!("http://{}/slow_cancel", addr);
    let cancel_target_c = cancel_target.clone();
    let handle = tokio::spawn(async move {
        let _ = hub_c
            .drive()
            .download_file_to_path_from_url(&acc_c, &url_c, "f-cancel", &cancel_target_c)
            .await;
    });
    slow_started.notified().await;
    let part_created = tokio::time::timeout(Duration::from_secs(2), async {
        loop {
            if let Ok(rd) = std::fs::read_dir(&cancel_dir) {
                if rd
                    .filter_map(|e| e.ok())
                    .any(|e| e.file_name().to_string_lossy().ends_with(".part"))
                {
                    return true;
                }
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .unwrap_or(false);
    assert!(
        part_created,
        "expected .part file to be created before abort"
    );

    handle.abort();
    let _ = handle.await;
    assert!(!cancel_target.exists());
    let cleaned = tokio::time::timeout(Duration::from_secs(2), async {
        loop {
            let empty = std::fs::read_dir(&cancel_dir)
                .map(|rd| rd.filter_map(|e| e.ok()).next().is_none())
                .unwrap_or(true);
            if empty {
                return true;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .unwrap_or(false);
    assert!(cleaned, "cancelled download must clean up .part file");
    slow_release.notify_one();
}

#[tokio::test]
async fn test_streaming_download_401_refresh_and_range_resume() {
    use axum::routing::post;
    use axum::Router;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    // Local SA token server that issues "fresh-tok" on force refresh
    let token_hits = Arc::new(AtomicUsize::new(0));
    let token_hits_srv = token_hits.clone();
    let token_app = Router::new().route(
        "/token",
        post(move || {
            let hits = token_hits_srv.clone();
            async move {
                hits.fetch_add(1, Ordering::SeqCst);
                axum::Json(serde_json::json!({ "access_token": "fresh-tok", "expires_in": 3600 }))
            }
        }),
    );
    let tok_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let tok_addr = tok_listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(tok_listener, token_app).await;
    });

    // Build SA account with shared 2048-bit RSA key pointing at local token server
    let mut acc = make_acc("sa-dl-refresh", true);
    acc.auth_type = GoogleAuthType::ServiceAccount;
    acc.sa_private_key = test_sa_private_key_pem().to_string();
    acc.sa_token_uri = String::new();

    let payload: Vec<u8> = (0..(64 * 1024)).map(|i| ((i * 13) % 251) as u8).collect();
    let split_at = 24 * 1024usize;
    let payload_srv = Arc::new(payload.clone());
    let range_seen = Arc::new(Mutex::new(Vec::<String>::new()));
    let range_seen_srv = range_seen.clone();

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            let p = payload_srv.clone();
            let ranges = range_seen_srv.clone();
            tokio::spawn(async move {
                let mut req_buf = [0u8; 4096];
                let n = stream.read(&mut req_buf).await.unwrap_or(0);
                let req_head = String::from_utf8_lossy(&req_buf[..n]);
                if !req_head.contains("authorization: Bearer fresh-tok")
                    && !req_head.contains("Authorization: Bearer fresh-tok")
                {
                    let body = r#"{"error":"unauthorized"}"#;
                    let hdr = format!(
                        "HTTP/1.1 401 Unauthorized\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        body.len(),
                        body
                    );
                    let _ = stream.write_all(hdr.as_bytes()).await;
                    let _ = stream.shutdown().await;
                    return;
                }
                if let Some(range_line) = req_head
                    .lines()
                    .find(|l| l.to_ascii_lowercase().starts_with("range:"))
                {
                    ranges.lock().push(range_line.trim().to_string());
                    let rest = &p[split_at..];
                    let hdr = format!(
                        "HTTP/1.1 206 Partial Content\r\nContent-Type: application/octet-stream\r\nContent-Range: bytes {}-{}/{}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        split_at,
                        p.len() - 1,
                        p.len(),
                        rest.len()
                    );
                    let _ = stream.write_all(hdr.as_bytes()).await;
                    let _ = stream.write_all(rest).await;
                    let _ = stream.shutdown().await;
                } else {
                    // First authenticated attempt: send full Content-Length but drop after split_at bytes
                    let hdr = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        p.len()
                    );
                    let _ = stream.write_all(hdr.as_bytes()).await;
                    let _ = stream.write_all(&p[..split_at]).await;
                    let _ = stream.shutdown().await;
                }
            });
        }
    });

    let hub = GoogleDriveHub::new("", 50.0).unwrap();
    hub.set_test_retry_backoff_ms(5);
    hub.set_test_token_uri_override(format!("http://{}/token", tok_addr));
    hub.seed_test_access_token(&acc.id, "stale-tok");

    let tmp = tempfile::tempdir().unwrap();
    let target = tmp.path().join("resumed.bin");
    let written = hub
        .drive()
        .download_file_to_path_from_url(&acc, &format!("http://{}/file", addr), "f-resume", &target)
        .await
        .unwrap();

    assert_eq!(written as usize, payload.len());
    assert_eq!(std::fs::read(&target).unwrap(), payload);
    assert_eq!(
        token_hits.load(Ordering::SeqCst),
        1,
        "401 must trigger exactly one force-refresh token exchange"
    );
    assert_eq!(
        range_seen.lock().len(),
        1,
        "mid-stream drop must resume with a Range request"
    );
    assert!(range_seen.lock()[0].contains(&format!("bytes={}-", split_at)));
}

#[tokio::test]
async fn test_resumable_upload_401_refresh_offset_recovery_and_308_guards() {
    use axum::body::Bytes;
    use axum::extract::State as AxState;
    use axum::http::{HeaderMap, StatusCode};
    use axum::response::IntoResponse;
    use axum::routing::{post, put};
    use axum::Router;

    let token_hits = Arc::new(AtomicUsize::new(0));
    let token_hits_srv = token_hits.clone();
    let token_app = Router::new().route(
        "/token",
        post(move || {
            let hits = token_hits_srv.clone();
            async move {
                hits.fetch_add(1, Ordering::SeqCst);
                axum::Json(
                    serde_json::json!({ "access_token": "fresh-up-tok", "expires_in": 3600 }),
                )
            }
        }),
    );
    let tok_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let tok_addr = tok_listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(tok_listener, token_app).await;
    });

    let mut rw_acc = make_acc("sa-up-refresh", false);
    rw_acc.auth_type = GoogleAuthType::ServiceAccount;
    rw_acc.sa_private_key = test_sa_private_key_pem().to_string();
    rw_acc.sa_token_uri = String::new();

    #[derive(Clone, Default)]
    struct RecoveryState {
        committed: Arc<Mutex<Vec<u8>>>,
        injected_503: Arc<AtomicBool>,
        status_queries: Arc<AtomicUsize>,
        stall_puts: Arc<AtomicUsize>,
    }

    async fn init_recovery(headers: HeaderMap) -> impl IntoResponse {
        let auth = headers
            .get(axum::http::header::AUTHORIZATION)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("");
        if auth != "Bearer fresh-up-tok" {
            return (
                StatusCode::UNAUTHORIZED,
                HeaderMap::new(),
                "expired token".to_string(),
            );
        }
        let mut hdrs = HeaderMap::new();
        hdrs.insert(
            axum::http::header::LOCATION,
            "/session/recover".parse().unwrap(),
        );
        (StatusCode::OK, hdrs, String::new())
    }

    async fn put_recovery(
        AxState(st): AxState<RecoveryState>,
        headers: HeaderMap,
        body: Bytes,
    ) -> impl IntoResponse {
        let cr = headers
            .get("content-range")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("");
        if cr.starts_with("bytes */") {
            st.status_queries.fetch_add(1, Ordering::SeqCst);
            let len = st.committed.lock().len();
            let mut hdrs = HeaderMap::new();
            if len > 0 {
                hdrs.insert(
                    axum::http::header::RANGE,
                    format!("bytes=0-{}", len - 1).parse().unwrap(),
                );
            }
            return (StatusCode::PERMANENT_REDIRECT, hdrs, String::new());
        }

        let rest = cr.strip_prefix("bytes ").unwrap();
        let (range_part, total_part) = rest.split_once('/').unwrap();
        let (start_s, end_s) = range_part.split_once('-').unwrap();
        let start: usize = start_s.parse().unwrap();
        let end: usize = end_s.parse().unwrap();
        let total: usize = total_part.parse().unwrap();

        // Inject a transient 503 on the second chunk AFTER partially committing half of it
        if start > 0 && !st.injected_503.swap(true, Ordering::SeqCst) {
            let half = body.len() / 2;
            let mut buf = st.committed.lock();
            if buf.len() == start {
                buf.extend_from_slice(&body[..half]);
            }
            return (
                StatusCode::SERVICE_UNAVAILABLE,
                HeaderMap::new(),
                "transient 503".to_string(),
            );
        }

        {
            let mut buf = st.committed.lock();
            assert_eq!(
                buf.len(),
                start,
                "client must resume from exact committed offset"
            );
            buf.extend_from_slice(&body);
        }

        if end + 1 < total {
            let mut hdrs = HeaderMap::new();
            hdrs.insert(
                axum::http::header::RANGE,
                format!("bytes=0-{}", end).parse().unwrap(),
            );
            (StatusCode::PERMANENT_REDIRECT, hdrs, String::new())
        } else {
            let json_body = serde_json::json!({
                "id": "up-recovered",
                "name": "recover.bin",
                "parents": ["p1"],
                "mimeType": "application/octet-stream",
                "size": total.to_string(),
                "md5Checksum": "ok"
            })
            .to_string();
            (StatusCode::OK, HeaderMap::new(), json_body)
        }
    }

    async fn init_stall() -> impl IntoResponse {
        (
            StatusCode::OK,
            [(axum::http::header::LOCATION, "/session/stall")],
            "",
        )
    }

    async fn put_stall_no_range(AxState(st): AxState<RecoveryState>) -> impl IntoResponse {
        st.stall_puts.fetch_add(1, Ordering::SeqCst);
        // 308 without Range header => 0 bytes committed => must not skip ahead or infinite loop
        (
            StatusCode::PERMANENT_REDIRECT,
            HeaderMap::new(),
            String::new(),
        )
    }

    let state = RecoveryState::default();
    let app = Router::new()
        .route("/init_recover", post(init_recovery))
        .route("/session/recover", put(put_recovery))
        .route("/init_stall", post(init_stall))
        .route("/session/stall", put(put_stall_no_range))
        .with_state(state.clone());

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let hub = GoogleDriveHub::new("", 50.0).unwrap();
    hub.set_test_retry_backoff_ms(5);
    hub.set_test_token_uri_override(format!("http://{}/token", tok_addr));
    hub.seed_test_access_token(&rw_acc.id, "stale-up-tok");

    let tmp = tempfile::tempdir().unwrap();
    let src_path = tmp.path().join("recover.bin");
    let data: Vec<u8> = (0..(80 * 1024)).map(|i| ((i * 11) % 251) as u8).collect();
    std::fs::write(&src_path, &data).unwrap();

    // 1. Initiation 401 refresh + chunk 503 offset recovery via `Content-Range: bytes */total`
    let node = hub
        .drive()
        .upload_file_resumable_to_url(
            &rw_acc,
            ResumableUploadRequest {
                init_url: &format!("http://{}/init_recover", addr),
                drive_id: "drv1",
                parent_id: "p1",
                existing_file_id: None,
                file_name: "recover.bin",
                source_path: &src_path,
                chunk_size: 32 * 1024,
                control: None,
            },
        )
        .await
        .unwrap();
    assert_eq!(node.id, "up-recovered");
    assert_eq!(*state.committed.lock(), data);
    assert_eq!(
        token_hits.load(Ordering::SeqCst),
        1,
        "initiation 401 must trigger force-refresh"
    );
    assert_eq!(
        state.status_queries.load(Ordering::SeqCst),
        1,
        "503 must trigger PUT bytes */total status query"
    );

    // 2. 308 without Range header must treat committed offset as 0 and bail on stall limit
    let stall_err = hub
        .drive()
        .upload_file_resumable_to_url(
            &rw_acc,
            ResumableUploadRequest {
                init_url: &format!("http://{}/init_stall", addr),
                drive_id: "drv1",
                parent_id: "p1",
                existing_file_id: None,
                file_name: "recover.bin",
                source_path: &src_path,
                chunk_size: 32 * 1024,
                control: None,
            },
        )
        .await
        .expect_err("308 without Range header must not advance or loop forever");
    assert!(
        stall_err.to_string().contains("停滞"),
        "expected stall error, got: {}",
        stall_err
    );
    assert_eq!(
        state.stall_puts.load(Ordering::SeqCst),
        4,
        "should abort cleanly after RESUMABLE_MAX_STALL_RETRIES + 1 attempts"
    );
}

#[tokio::test]
async fn test_resumable_chunked_upload_multi_chunk_empty_and_readonly_guard() {
    use axum::body::Bytes;
    use axum::extract::State as AxState;
    use axum::http::{HeaderMap, StatusCode};
    use axum::response::IntoResponse;
    use axum::routing::{patch, post, put};
    use axum::Router;

    #[derive(Clone, Default)]
    struct UploadMockState {
        received: Arc<Mutex<Vec<u8>>>,
        ranges: Arc<Mutex<Vec<String>>>,
        init_methods: Arc<Mutex<Vec<String>>>,
    }

    async fn init_post(
        AxState(st): AxState<UploadMockState>,
        headers: HeaderMap,
    ) -> impl IntoResponse {
        st.init_methods.lock().push("POST".into());
        assert!(headers.contains_key("x-upload-content-type"));
        assert!(headers.contains_key("x-upload-content-length"));
        (
            StatusCode::OK,
            [(axum::http::header::LOCATION, "/upload/session-1")],
            "",
        )
    }

    async fn init_patch(
        AxState(st): AxState<UploadMockState>,
        headers: HeaderMap,
    ) -> impl IntoResponse {
        st.init_methods.lock().push("PATCH".into());
        assert!(headers.contains_key("x-upload-content-length"));
        (
            StatusCode::OK,
            [(axum::http::header::LOCATION, "/upload/session-patch")],
            "",
        )
    }

    async fn put_chunk(
        AxState(st): AxState<UploadMockState>,
        headers: HeaderMap,
        body: Bytes,
    ) -> impl IntoResponse {
        let cr = headers
            .get("content-range")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_string();
        st.ranges.lock().push(cr.clone());
        if cr == "bytes */0" {
            let json_body = serde_json::json!({
                "id": "up-empty",
                "name": "empty.txt",
                "parents": ["parent-1"],
                "mimeType": "text/plain",
                "size": "0",
                "md5Checksum": "d41d8cd98f00b204e9800998ecf8427e"
            })
            .to_string();
            return (StatusCode::OK, HeaderMap::new(), json_body);
        }
        st.received.lock().extend_from_slice(&body);
        // Parse "bytes start-end/total"
        let rest = cr.strip_prefix("bytes ").unwrap();
        let (range_part, total_part) = rest.split_once('/').unwrap();
        let (_start_s, end_s) = range_part.split_once('-').unwrap();
        let end: u64 = end_s.parse().unwrap();
        let total: u64 = total_part.parse().unwrap();
        if end + 1 < total {
            let mut hdrs = HeaderMap::new();
            hdrs.insert(
                axum::http::header::RANGE,
                format!("bytes=0-{}", end).parse().unwrap(),
            );
            (StatusCode::PERMANENT_REDIRECT, hdrs, String::new())
        } else {
            let json_body = serde_json::json!({
                "id": "up-multi",
                "name": "large.bin",
                "parents": ["parent-1"],
                "mimeType": "application/octet-stream",
                "size": total.to_string(),
                "md5Checksum": "abc123"
            })
            .to_string();
            (StatusCode::OK, HeaderMap::new(), json_body)
        }
    }

    let state = UploadMockState::default();
    let app = Router::new()
        .route("/init", post(init_post))
        .route("/init_patch", patch(init_patch))
        .route("/upload/session-1", put(put_chunk))
        .route("/upload/session-patch", put(put_chunk))
        .with_state(state.clone());

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let hub = GoogleDriveHub::new("", 50.0).unwrap();
    let rw_acc = make_acc("up-rw", false);
    let ro_acc = make_acc("up-ro", true);
    hub.seed_test_access_token(&rw_acc.id, "test-tok");

    let tmp = tempfile::tempdir().unwrap();
    let src_path = tmp.path().join("large.bin");
    // 100 KiB payload uploaded in 32 KiB chunks -> 4 chunks (32K, 32K, 32K, 4K)
    let data: Vec<u8> = (0..(100 * 1024)).map(|i| ((i * 7) % 256) as u8).collect();
    std::fs::write(&src_path, &data).unwrap();

    // 1. Read-only account is rejected before any network call
    let ro_err = hub
        .drive()
        .upload_file_resumable_to_url(
            &ro_acc,
            ResumableUploadRequest {
                init_url: &format!("http://{}/init", addr),
                drive_id: "drv1",
                parent_id: "parent-1",
                existing_file_id: None,
                file_name: "large.bin",
                source_path: &src_path,
                chunk_size: 32 * 1024,
                control: None,
            },
        )
        .await
        .expect_err("read_only_lock account must be rejected");
    assert!(ro_err.to_string().contains("只读保护"));
    assert!(ro_err.to_string().contains("read_only_lock"));
    assert!(state.init_methods.lock().is_empty());

    // 2. Multi-chunk POST resumable upload reassembles exact bytes
    let node = hub
        .drive()
        .upload_file_resumable_to_url(
            &rw_acc,
            ResumableUploadRequest {
                init_url: &format!("http://{}/init", addr),
                drive_id: "drv1",
                parent_id: "parent-1",
                existing_file_id: None,
                file_name: "large.bin",
                source_path: &src_path,
                chunk_size: 32 * 1024,
                control: None,
            },
        )
        .await
        .unwrap();
    assert_eq!(node.id, "up-multi");
    assert_eq!(node.size, data.len() as i64);
    assert_eq!(*state.received.lock(), data);
    assert_eq!(
        *state.ranges.lock(),
        vec![
            "bytes 0-32767/102400",
            "bytes 32768-65535/102400",
            "bytes 65536-98303/102400",
            "bytes 98304-102399/102400",
        ]
    );
    assert_eq!(*state.init_methods.lock(), vec!["POST"]);

    // 3. Overwrite existing file uses PATCH
    state.received.lock().clear();
    state.ranges.lock().clear();
    let updated = hub
        .drive()
        .upload_file_resumable_to_url(
            &rw_acc,
            ResumableUploadRequest {
                init_url: &format!("http://{}/init_patch", addr),
                drive_id: "drv1",
                parent_id: "parent-1",
                existing_file_id: Some("existing-id"),
                file_name: "large.bin",
                source_path: &src_path,
                chunk_size: 64 * 1024,
                control: None,
            },
        )
        .await
        .unwrap();
    assert_eq!(updated.id, "up-multi");
    assert_eq!(*state.received.lock(), data);
    assert_eq!(state.ranges.lock().len(), 2);
    assert_eq!(
        state.init_methods.lock().last().map(String::as_str),
        Some("PATCH")
    );

    // 4. 0-byte empty file uses Content-Range: bytes */0
    let empty_path = tmp.path().join("empty.txt");
    std::fs::write(&empty_path, b"").unwrap();
    state.ranges.lock().clear();
    let empty_node = hub
        .drive()
        .upload_file_resumable_to_url(
            &rw_acc,
            ResumableUploadRequest {
                init_url: &format!("http://{}/init", addr),
                drive_id: "drv1",
                parent_id: "parent-1",
                existing_file_id: None,
                file_name: "empty.txt",
                source_path: &empty_path,
                chunk_size: 32 * 1024,
                control: None,
            },
        )
        .await
        .unwrap();
    assert_eq!(empty_node.id, "up-empty");
    assert_eq!(*state.ranges.lock(), vec!["bytes */0"]);

    // 5. Dedicated transfer client survives reconfigure
    let _tc1 = hub.get_transfer_client();
    hub.reconfigure("http://127.0.0.1:8888", 10.0, false, &[])
        .unwrap();
    let _tc2 = hub.get_transfer_client();
    hub.reconfigure("", 10.0, false, &[]).unwrap();
}

#[tokio::test]
async fn test_download_and_metadata_upload_honor_retry_after_and_update_cooldown() {
    use axum::http::{HeaderMap, HeaderValue, StatusCode};
    use axum::routing::{get, post};

    let stream_times = Arc::new(Mutex::new(Vec::<Instant>::new()));
    let stream_times_srv = stream_times.clone();

    let router = axum::Router::new()
        .route(
            "/dl-stream",
            get(move || {
                let times = stream_times_srv.clone();
                async move {
                    let mut guard = times.lock();
                    let idx = guard.len();
                    guard.push(Instant::now());
                    drop(guard);
                    if idx == 0 {
                        let mut hdrs = HeaderMap::new();
                        hdrs.insert(
                            axum::http::header::RETRY_AFTER,
                            HeaderValue::from_static("5"),
                        );
                        (StatusCode::TOO_MANY_REQUESTS, hdrs, "rate limited")
                    } else {
                        (StatusCode::OK, HeaderMap::new(), "stream-ok")
                    }
                }
            }),
        )
        .route(
            "/drive/v3/files/f-bytes",
            get(|| async {
                let mut hdrs = HeaderMap::new();
                hdrs.insert(
                    axum::http::header::RETRY_AFTER,
                    HeaderValue::from_static("60"),
                );
                (StatusCode::TOO_MANY_REQUESTS, hdrs, "rate limited")
            }),
        )
        .route(
            "/upload/drive/v3/files",
            post(|| async {
                let mut hdrs = HeaderMap::new();
                hdrs.insert(
                    axum::http::header::RETRY_AFTER,
                    HeaderValue::from_static("60"),
                );
                (StatusCode::TOO_MANY_REQUESTS, hdrs, "rate limited")
            }),
        );

    let base_url = spawn_axum_mock_server(router).await;

    // Streaming download honors capped Retry-After and updates cooldown_until
    let hub = GoogleDriveHub::new_with_base_urls("", 100.0, &base_url, &base_url).unwrap();
    hub.set_test_retry_backoff_ms(5);
    hub.set_retry_after_cap(Duration::from_millis(120));
    let mut acc = make_acc("dl-ra-1", false);
    acc.qps_limit = Some(100.0);
    hub.seed_test_access_token(&acc.id, "tok");

    let resp = hub
        .drive()
        .download_file_stream_from_url(&acc, &format!("{}/dl-stream", base_url), "f-stream")
        .await
        .expect("stream download should recover after Retry-After");
    assert_eq!(resp.text().await.unwrap(), "stream-ok");
    let times = stream_times.lock().clone();
    assert_eq!(times.len(), 2);
    assert!(
        times[1].saturating_duration_since(times[0]) >= Duration::from_millis(100),
        "stream download must honor Retry-After delay"
    );
    assert!(hub.account_cooldown_until(&acc.id).is_some());

    // Retrying download_file_bytes and upload_metadata_file propagate Retry-After cooldown
    let hub_single = GoogleDriveHub::new_with_base_urls("", 100.0, &base_url, &base_url).unwrap();
    hub_single.set_test_retry_backoff_ms(5);
    hub_single.set_retry_after_cap(Duration::from_millis(120));
    let mut acc_bytes = make_acc("dl-bytes-ra", false);
    acc_bytes.qps_limit = Some(100.0);
    let mut acc_meta = make_acc("meta-up-ra", false);
    acc_meta.qps_limit = Some(100.0);
    hub_single.seed_test_access_token(&acc_bytes.id, "tok");
    hub_single.seed_test_access_token(&acc_meta.id, "tok");

    let _ = hub_single
        .drive()
        .download_file_bytes(&acc_bytes, "f-bytes")
        .await
        .expect_err("429 download_file_bytes must error after exhausting retries");
    assert!(
        hub_single.account_cooldown_until(&acc_bytes.id).is_some(),
        "download_file_bytes must propagate Retry-After cooldown"
    );

    let _ = hub_single
        .drive()
        .upload_metadata_file(&acc_meta, "drv1", "p1", None, "movie.nfo", b"<movie/>")
        .await
        .expect_err("429 upload_metadata_file must error after exhausting retries");
    assert!(
        hub_single.account_cooldown_until(&acc_meta.id).is_some(),
        "upload_metadata_file must propagate Retry-After cooldown"
    );
}

#[tokio::test]
async fn test_resumable_upload_honors_retry_after_and_blocks_429_status_query() {
    use axum::extract::State as AxState;
    use axum::http::{HeaderMap, HeaderValue, StatusCode};
    use axum::response::IntoResponse;
    use axum::routing::{post, put};

    #[derive(Clone, Default)]
    struct Upload429State {
        init_times: Arc<Mutex<Vec<Instant>>>,
        empty_times: Arc<Mutex<Vec<Instant>>>,
        chunk_times: Arc<Mutex<Vec<Instant>>>,
        chunk_status_queries: Arc<AtomicUsize>,
        reconcile_times: Arc<Mutex<Vec<Instant>>>,
    }

    async fn handle_init(AxState(st): AxState<Upload429State>) -> impl IntoResponse {
        let mut guard = st.init_times.lock();
        let idx = guard.len();
        guard.push(Instant::now());
        drop(guard);
        let mut hdrs = HeaderMap::new();
        if idx == 0 {
            hdrs.insert(
                axum::http::header::RETRY_AFTER,
                HeaderValue::from_static("5"),
            );
            return (StatusCode::TOO_MANY_REQUESTS, hdrs, "rate limited");
        }
        hdrs.insert(
            axum::http::header::LOCATION,
            HeaderValue::from_static("/session/empty"),
        );
        (StatusCode::OK, hdrs, "")
    }

    async fn handle_empty(AxState(st): AxState<Upload429State>) -> impl IntoResponse {
        let mut guard = st.empty_times.lock();
        let idx = guard.len();
        guard.push(Instant::now());
        drop(guard);
        let mut hdrs = HeaderMap::new();
        if idx == 0 {
            hdrs.insert(
                axum::http::header::RETRY_AFTER,
                HeaderValue::from_static("5"),
            );
            return (
                StatusCode::TOO_MANY_REQUESTS,
                hdrs,
                "rate limited".to_string(),
            );
        }
        (
            StatusCode::OK,
            hdrs,
            r#"{"id":"empty-ok","name":"empty.txt","mimeType":"text/plain","size":"0"}"#
                .to_string(),
        )
    }

    async fn handle_init_chunk(
        axum::extract::Path(kind): axum::extract::Path<String>,
    ) -> impl IntoResponse {
        let mut hdrs = HeaderMap::new();
        let loc = format!("/session/{}", kind);
        hdrs.insert(
            axum::http::header::LOCATION,
            HeaderValue::from_str(&loc).unwrap(),
        );
        (StatusCode::OK, hdrs, "")
    }

    async fn handle_chunk_429(
        AxState(st): AxState<Upload429State>,
        headers: HeaderMap,
    ) -> impl IntoResponse {
        let cr = headers
            .get("content-range")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("");
        if cr.starts_with("bytes */") {
            st.chunk_status_queries.fetch_add(1, Ordering::SeqCst);
            return (
                StatusCode::PERMANENT_REDIRECT,
                HeaderMap::new(),
                String::new(),
            );
        }
        let mut guard = st.chunk_times.lock();
        let idx = guard.len();
        guard.push(Instant::now());
        drop(guard);
        let mut hdrs = HeaderMap::new();
        if idx == 0 {
            hdrs.insert(
                axum::http::header::RETRY_AFTER,
                HeaderValue::from_static("5"),
            );
            return (
                StatusCode::TOO_MANY_REQUESTS,
                hdrs,
                "rate limited".to_string(),
            );
        }
        (
            StatusCode::OK,
            hdrs,
            r#"{"id":"chunk-ok","name":"data.bin","mimeType":"application/octet-stream","size":"16"}"#
                .to_string(),
        )
    }

    async fn handle_chunk_503_then_query_429(
        AxState(st): AxState<Upload429State>,
        headers: HeaderMap,
    ) -> impl IntoResponse {
        let cr = headers
            .get("content-range")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("");
        let mut guard = st.reconcile_times.lock();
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
                StatusCode::TOO_MANY_REQUESTS,
                hdrs,
                "query rate limited".to_string(),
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
            r#"{"id":"reconcile-ok","name":"data.bin","mimeType":"application/octet-stream","size":"16"}"#
                .to_string(),
        )
    }

    let state = Upload429State::default();
    let router = axum::Router::new()
        .route("/init-empty", post(handle_init))
        .route("/session/empty", put(handle_empty))
        .route("/init-chunk/:kind", post(handle_init_chunk))
        .route("/session/chunk429", put(handle_chunk_429))
        .route("/session/query429", put(handle_chunk_503_then_query_429))
        .with_state(state.clone());

    let base_url = spawn_axum_mock_server(router).await;
    let hub = GoogleDriveHub::new("", 100.0).unwrap();
    hub.set_test_retry_backoff_ms(5);
    hub.set_retry_after_cap(Duration::from_millis(120));

    let mut rw_acc = make_acc("up-ra-1", false);
    rw_acc.qps_limit = Some(100.0);
    hub.seed_test_access_token(&rw_acc.id, "tok");

    let tmp = tempfile::tempdir().unwrap();
    let empty_path = tmp.path().join("empty.txt");
    std::fs::write(&empty_path, b"").unwrap();
    let data_path = tmp.path().join("data.bin");
    std::fs::write(&data_path, b"0123456789abcdef").unwrap();

    // Initiation 429 and empty-file upload 429 both honor Retry-After
    let empty_node = hub
        .drive()
        .upload_file_resumable_to_url(
            &rw_acc,
            ResumableUploadRequest {
                init_url: &format!("{}/init-empty", base_url),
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
        .expect("empty upload should recover after Retry-After");
    assert_eq!(empty_node.id, "empty-ok");
    let init_t = state.init_times.lock().clone();
    assert_eq!(init_t.len(), 2);
    assert!(init_t[1].saturating_duration_since(init_t[0]) >= Duration::from_millis(100));
    let empty_t = state.empty_times.lock().clone();
    assert_eq!(empty_t.len(), 2);
    assert!(empty_t[1].saturating_duration_since(empty_t[0]) >= Duration::from_millis(100));

    // Chunk 429 honors Retry-After and does NOT issue a status query
    let chunk_node = hub
        .drive()
        .upload_file_resumable_to_url(
            &rw_acc,
            ResumableUploadRequest {
                init_url: &format!("{}/init-chunk/chunk429", base_url),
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
        .expect("chunk upload should recover after Retry-After");
    assert_eq!(chunk_node.id, "chunk-ok");
    assert_eq!(
        state.chunk_status_queries.load(Ordering::SeqCst),
        0,
        "send_resumable_chunk must not call query_resumable_upload_offset on 429"
    );
    let chunk_t = state.chunk_times.lock().clone();
    assert_eq!(chunk_t.len(), 2);
    assert!(chunk_t[1].saturating_duration_since(chunk_t[0]) >= Duration::from_millis(100));

    // Status query 429 after 503 sleeps for Retry-After instead of zero-sleep retrying
    let rec_node = hub
        .drive()
        .upload_file_resumable_to_url(
            &rw_acc,
            ResumableUploadRequest {
                init_url: &format!("{}/init-chunk/query429", base_url),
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
        .expect("chunk upload should sleep on status-query 429 and recover");
    assert_eq!(rec_node.id, "reconcile-ok");
    let rec_t = state.reconcile_times.lock().clone();
    assert_eq!(rec_t.len(), 3);
    assert!(
        rec_t[2].saturating_duration_since(rec_t[1]) >= Duration::from_millis(100),
        "429 from query_resumable_upload_offset must sleep for Retry-After before retrying chunk"
    );
}

#[tokio::test]
async fn test_upload_metadata_file_401_refresh_retries_and_readonly_guard() {
    use axum::body::Bytes;
    use axum::extract::State as AxState;
    use axum::http::{HeaderMap, StatusCode};
    use axum::response::IntoResponse;
    use axum::routing::post;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    #[derive(Clone, Default)]
    struct MetaUpState {
        token_hits: Arc<AtomicUsize>,
        upload_hits: Arc<AtomicUsize>,
        mode: Arc<Mutex<String>>,
        last_body: Arc<Mutex<Vec<u8>>>,
    }

    async fn handle_token(AxState(st): AxState<MetaUpState>) -> impl IntoResponse {
        st.token_hits.fetch_add(1, Ordering::SeqCst);
        axum::Json(serde_json::json!({ "access_token": "fresh-meta-tok", "expires_in": 3600 }))
    }

    async fn handle_upload(
        AxState(st): AxState<MetaUpState>,
        headers: HeaderMap,
        body: Bytes,
    ) -> impl IntoResponse {
        let hit = st.upload_hits.fetch_add(1, Ordering::SeqCst);
        let mode = st.mode.lock().clone();
        let auth = headers
            .get(axum::http::header::AUTHORIZATION)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("");
        if mode == "401_refresh" && auth != "Bearer fresh-meta-tok" {
            return (
                StatusCode::UNAUTHORIZED,
                r#"{"error":{"code":401,"message":"Invalid Credentials"}}"#.to_string(),
            );
        }
        if mode == "retry_429_403_503" {
            if hit == 0 {
                return (
                    StatusCode::TOO_MANY_REQUESTS,
                    r#"{"error":{"code":429,"message":"rateLimitExceeded"}}"#.to_string(),
                );
            }
            if hit == 1 {
                return (
                    StatusCode::FORBIDDEN,
                    r#"{"error":{"code":403,"message":"userRateLimitExceeded"}}"#.to_string(),
                );
            }
            if hit == 2 {
                return (
                    StatusCode::SERVICE_UNAVAILABLE,
                    r#"{"error":{"code":503,"message":"backend error"}}"#.to_string(),
                );
            }
        }
        if mode == "exhaust_503" {
            return (
                StatusCode::SERVICE_UNAVAILABLE,
                r#"{"error":{"code":503,"message":"always unavailable"}}"#.to_string(),
            );
        }
        *st.last_body.lock() = body.to_vec();
        (
            StatusCode::OK,
            r#"{"id":"meta-1","name":"movie.nfo","parents":["p1"],"mimeType":"text/plain","size":"8"}"#
                .to_string(),
        )
    }

    let state = MetaUpState::default();
    let router = axum::Router::new()
        .route("/token", post(handle_token))
        .route("/upload/drive/v3/files", post(handle_upload))
        .with_state(state.clone());
    let base_url = spawn_axum_mock_server(router).await;

    let hub = GoogleDriveHub::new_with_base_urls("", 100.0, &base_url, &base_url).unwrap();
    hub.set_test_retry_backoff_ms(1);
    hub.set_test_token_uri_override(format!("{}/token", base_url));

    let ro_acc = make_sa_account_with_token_uri("meta-ro", true, String::new());
    let rw_acc = make_sa_account_with_token_uri("meta-rw", false, String::new());

    // Read-only lock rejects immediately before any network call
    let ro_err = hub
        .drive()
        .upload_metadata_file(&ro_acc, "drv1", "p1", None, "movie.nfo", b"<movie/>")
        .await
        .expect_err("read_only_lock must reject metadata upload");
    assert!(ro_err.to_string().contains("只读保护"));
    assert_eq!(state.upload_hits.load(Ordering::SeqCst), 0);

    // Expired token triggers one-shot 401 refresh and keeps account healthy in pool
    *state.mode.lock() = "401_refresh".to_string();
    hub.seed_test_access_token(&rw_acc.id, "stale-meta-tok");
    let node = hub
        .pool()
        .upload_metadata_file_pooled(
            PoolCallCtx {
                candidates: std::slice::from_ref(&rw_acc),
                pool_key: "pool-meta-401",
                strategy: crate::models::PoolScheduleStrategy::Failover,
                cooldown_base_secs: 10,
            },
            UploadFileRequest {
                drive_id: "drv1",
                parent_id: "p1",
                existing_file_id: None,
                file_name: "movie.nfo",
            },
            b"<movie/>",
        )
        .await
        .expect("upload_metadata_file must recover from 401 via token refresh");
    assert_eq!(node.id, "meta-1");
    assert_eq!(state.token_hits.load(Ordering::SeqCst), 1);
    let snap = hub
        .pool()
        .get_account_health_snapshots(std::slice::from_ref(&rw_acc))
        .pop()
        .unwrap();
    assert_eq!(snap.status, "healthy");
    assert!(snap.dead_reason.is_none());

    // Retries 429, retryable 403 rate limit, and 503 up to TRANSFER_MAX_RETRIES reusing multipart body
    state.upload_hits.store(0, Ordering::SeqCst);
    *state.mode.lock() = "retry_429_403_503".to_string();
    let payload = b"<movie><title>RetryTest</title></movie>";
    let retried = hub
        .drive()
        .upload_metadata_file(&rw_acc, "drv1", "p1", None, "movie.nfo", payload)
        .await
        .expect("upload_metadata_file should succeed on 4th attempt after 429/403/503");
    assert_eq!(retried.id, "meta-1");
    assert_eq!(state.upload_hits.load(Ordering::SeqCst), 4);
    assert!(
        state
            .last_body
            .lock()
            .windows(payload.len())
            .any(|w| w == payload),
        "reused multipart body must contain original metadata payload"
    );

    // Persistent 503 exhausts TRANSFER_MAX_RETRIES
    state.upload_hits.store(0, Ordering::SeqCst);
    *state.mode.lock() = "exhaust_503".to_string();
    let err = hub
        .drive()
        .upload_metadata_file(&rw_acc, "drv1", "p1", None, "movie.nfo", payload)
        .await
        .expect_err("persistent 503 must fail after TRANSFER_MAX_RETRIES");
    assert!(err.to_string().contains("HTTP 503"));
    assert_eq!(state.upload_hits.load(Ordering::SeqCst), 4);

    // Transport reset on first attempt retries and succeeds on second attempt
    let net_hits = Arc::new(AtomicUsize::new(0));
    let net_hits_srv = net_hits.clone();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            let hits = net_hits_srv.clone();
            tokio::spawn(async move {
                let mut buf = [0u8; 4096];
                let _ = stream.read(&mut buf).await;
                if hits.fetch_add(1, Ordering::SeqCst) == 0 {
                    drop(stream);
                    return;
                }
                let body = r#"{"id":"meta-net","name":"movie.nfo","parents":["p1"],"mimeType":"text/plain","size":"8"}"#;
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
                let _ = stream.write_all(resp.as_bytes()).await;
                let _ = stream.shutdown().await;
            });
        }
    });
    let net_base = format!("http://{}", addr);
    let net_hub = GoogleDriveHub::new_with_base_urls("", 100.0, &net_base, &net_base).unwrap();
    net_hub.set_test_retry_backoff_ms(1);
    net_hub.seed_test_access_token(&rw_acc.id, "tok");
    let net_node = net_hub
        .drive()
        .upload_metadata_file(&rw_acc, "drv1", "p1", None, "movie.nfo", b"<movie/>")
        .await
        .expect("upload_metadata_file must recover from transport reset");
    assert_eq!(net_node.id, "meta-net");
    assert_eq!(net_hits.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn test_download_file_bytes_401_refresh_retries_and_size_limit() {
    use axum::extract::State as AxState;
    use axum::http::{HeaderMap, StatusCode};
    use axum::response::IntoResponse;
    use axum::routing::{get, post};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    #[derive(Clone, Default)]
    struct DlBytesState {
        token_hits: Arc<AtomicUsize>,
        dl_hits: Arc<AtomicUsize>,
        mode: Arc<Mutex<String>>,
    }

    async fn handle_token(AxState(st): AxState<DlBytesState>) -> impl IntoResponse {
        st.token_hits.fetch_add(1, Ordering::SeqCst);
        axum::Json(serde_json::json!({ "access_token": "fresh-dl-tok", "expires_in": 3600 }))
    }

    async fn handle_dl(
        AxState(st): AxState<DlBytesState>,
        headers: HeaderMap,
    ) -> impl IntoResponse {
        let hit = st.dl_hits.fetch_add(1, Ordering::SeqCst);
        let mode = st.mode.lock().clone();
        let auth = headers
            .get(axum::http::header::AUTHORIZATION)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("");
        if mode == "401_refresh" && auth != "Bearer fresh-dl-tok" {
            return (
                StatusCode::UNAUTHORIZED,
                HeaderMap::new(),
                r#"{"error":{"code":401,"message":"Invalid Credentials"}}"#.to_string(),
            );
        }
        if mode == "retry_429_403_503" {
            if hit == 0 {
                return (
                    StatusCode::TOO_MANY_REQUESTS,
                    HeaderMap::new(),
                    r#"{"error":{"code":429,"message":"rateLimitExceeded"}}"#.to_string(),
                );
            }
            if hit == 1 {
                return (
                    StatusCode::FORBIDDEN,
                    HeaderMap::new(),
                    r#"{"error":{"code":403,"message":"userRateLimitExceeded"}}"#.to_string(),
                );
            }
            if hit == 2 {
                return (
                    StatusCode::SERVICE_UNAVAILABLE,
                    HeaderMap::new(),
                    r#"{"error":{"code":503,"message":"backend error"}}"#.to_string(),
                );
            }
        }
        (
            StatusCode::OK,
            HeaderMap::new(),
            "subtitle-preview-ok".to_string(),
        )
    }

    let state = DlBytesState::default();
    let router = axum::Router::new()
        .route("/token", post(handle_token))
        .route("/drive/v3/files/:id", get(handle_dl))
        .with_state(state.clone());
    let base_url = spawn_axum_mock_server(router).await;

    let hub = GoogleDriveHub::new_with_base_urls("", 100.0, &base_url, &base_url).unwrap();
    hub.set_test_retry_backoff_ms(1);
    hub.set_test_token_uri_override(format!("{}/token", base_url));
    let acc = make_sa_account_with_token_uri("dl-bytes-sa", true, String::new());

    // Expired token refreshes once on 401 and keeps account healthy in pool
    *state.mode.lock() = "401_refresh".to_string();
    hub.seed_test_access_token(&acc.id, "stale-dl-tok");
    let data = hub
        .pool()
        .download_file_bytes_pooled(
            std::slice::from_ref(&acc),
            "pool-dl-401",
            crate::models::PoolScheduleStrategy::Failover,
            10,
            "drv1",
            "f-preview",
        )
        .await
        .expect("download_file_bytes must recover from 401 via token refresh");
    assert_eq!(data, b"subtitle-preview-ok");
    assert_eq!(state.token_hits.load(Ordering::SeqCst), 1);
    let snap = hub
        .pool()
        .get_account_health_snapshots(std::slice::from_ref(&acc))
        .pop()
        .unwrap();
    assert_eq!(snap.status, "healthy");
    assert!(snap.dead_reason.is_none());

    // Retries 429, retryable 403, and 503 up to TRANSFER_MAX_RETRIES
    state.dl_hits.store(0, Ordering::SeqCst);
    *state.mode.lock() = "retry_429_403_503".to_string();
    let retried = hub
        .drive()
        .download_file_bytes(&acc, "f-preview")
        .await
        .expect("download_file_bytes should recover after 429/403/503");
    assert_eq!(retried, b"subtitle-preview-ok");
    assert_eq!(state.dl_hits.load(Ordering::SeqCst), 4);

    // Transport reset retries and MAX_DOWNLOAD_FILE_BYTES fails immediately without retrying
    let raw_hits = Arc::new(AtomicUsize::new(0));
    let raw_hits_srv = raw_hits.clone();
    let oversize_hits = Arc::new(AtomicUsize::new(0));
    let oversize_hits_srv = oversize_hits.clone();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            let rh = raw_hits_srv.clone();
            let oh = oversize_hits_srv.clone();
            tokio::spawn(async move {
                let mut buf = [0u8; 4096];
                let n = stream.read(&mut buf).await.unwrap_or(0);
                let head = String::from_utf8_lossy(&buf[..n]);
                if head.contains("/files/f-oversize") {
                    oh.fetch_add(1, Ordering::SeqCst);
                    let hdr = format!(
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        crate::gdrive::drive::MAX_DOWNLOAD_FILE_BYTES + 1
                    );
                    let _ = stream.write_all(hdr.as_bytes()).await;
                    let _ = stream.shutdown().await;
                    return;
                }
                if rh.fetch_add(1, Ordering::SeqCst) == 0 {
                    drop(stream);
                    return;
                }
                let body = b"recovered-after-reset";
                let hdr = format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = stream.write_all(hdr.as_bytes()).await;
                let _ = stream.write_all(body).await;
                let _ = stream.shutdown().await;
            });
        }
    });
    let raw_base = format!("http://{}", addr);
    let raw_hub = GoogleDriveHub::new_with_base_urls("", 100.0, &raw_base, &raw_base).unwrap();
    raw_hub.set_test_retry_backoff_ms(1);
    raw_hub.seed_test_access_token(&acc.id, "tok");

    let net_data = raw_hub
        .drive()
        .download_file_bytes(&acc, "f-reset")
        .await
        .expect("download_file_bytes must recover from transport reset");
    assert_eq!(net_data, b"recovered-after-reset");
    assert_eq!(raw_hits.load(Ordering::SeqCst), 2);

    let size_err = raw_hub
        .drive()
        .download_file_bytes(&acc, "f-oversize")
        .await
        .expect_err("oversized file must fail MAX_DOWNLOAD_FILE_BYTES check");
    assert!(size_err.to_string().contains("超过内存下载安全上限"));
    assert_eq!(
        oversize_hits.load(Ordering::SeqCst),
        1,
        "MAX_DOWNLOAD_FILE_BYTES violation must not be retried"
    );
}

#[tokio::test]
async fn test_401_transient_oauth_refresh_failure_does_not_poison_auth_dead() {
    use axum::extract::State as AxState;
    use axum::http::StatusCode;
    use axum::response::IntoResponse;
    use axum::routing::{get, post};

    #[derive(Clone, Default)]
    struct RefreshFailState {
        token_status: Arc<Mutex<StatusCode>>,
        token_body: Arc<Mutex<String>>,
    }

    async fn handle_token(AxState(st): AxState<RefreshFailState>) -> impl IntoResponse {
        let code = *st.token_status.lock();
        let body = st.token_body.lock().clone();
        (code, body)
    }

    async fn handle_401() -> impl IntoResponse {
        (
            StatusCode::UNAUTHORIZED,
            r#"{"error":{"code":401,"message":"Invalid Credentials"}}"#,
        )
    }

    let state = RefreshFailState {
        token_status: Arc::new(Mutex::new(StatusCode::SERVICE_UNAVAILABLE)),
        token_body: Arc::new(Mutex::new(
            r#"{"error":"temporarily_unavailable"}"#.to_string(),
        )),
    };
    let router = axum::Router::new()
        .route("/token", post(handle_token))
        .route("/drive/v3/files/:id", get(handle_401))
        .route("/upload/drive/v3/files", post(handle_401))
        .with_state(state.clone());
    let base_url = spawn_axum_mock_server(router).await;

    let hub = GoogleDriveHub::new_with_base_urls("", 100.0, &base_url, &base_url).unwrap();
    hub.set_test_retry_backoff_ms(1);
    hub.set_test_token_uri_override(format!("{}/token", base_url));
    hub.set_test_rate_limit_cooldown(Duration::from_secs(60));
    hub.pool()
        .set_max_pool_cooldown_wait(Duration::from_millis(50));

    let acc_dl = make_sa_account_with_token_uri("oauth-503-dl", true, String::new());
    let acc_up = make_sa_account_with_token_uri("oauth-503-up", false, String::new());

    // HTTP 503 from OAuth token endpoint must classify as Transient, not AuthDead
    hub.seed_test_access_token(&acc_dl.id, "stale-tok");
    let dl_err = hub
        .pool()
        .download_file_bytes_pooled(
            std::slice::from_ref(&acc_dl),
            "pool-oauth-503-dl",
            crate::models::PoolScheduleStrategy::Failover,
            10,
            "drv1",
            "f1",
        )
        .await
        .expect_err("503 OAuth refresh failure must surface error");
    assert_eq!(
        crate::gdrive::classify_error(&format!("{:#}", dl_err)),
        PoolErrorKind::Transient
    );
    let dl_snap = hub
        .pool()
        .get_account_health_snapshots(std::slice::from_ref(&acc_dl))
        .pop()
        .unwrap();
    assert_ne!(dl_snap.status, "dead");
    assert!(dl_snap.dead_reason.is_none());

    hub.seed_test_access_token(&acc_up.id, "stale-tok");
    let up_err = hub
        .pool()
        .upload_metadata_file_pooled(
            PoolCallCtx {
                candidates: std::slice::from_ref(&acc_up),
                pool_key: "pool-oauth-503-up",
                strategy: crate::models::PoolScheduleStrategy::Failover,
                cooldown_base_secs: 10,
            },
            UploadFileRequest {
                drive_id: "drv1",
                parent_id: "p1",
                existing_file_id: None,
                file_name: "movie.nfo",
            },
            b"<movie/>",
        )
        .await
        .expect_err("503 OAuth refresh failure must surface error on upload");
    assert_eq!(
        crate::gdrive::classify_error_for_op(&format!("{:#}", up_err), true),
        PoolErrorKind::Transient
    );
    let up_snap = hub
        .pool()
        .get_account_health_snapshots(std::slice::from_ref(&acc_up))
        .pop()
        .unwrap();
    assert_ne!(up_snap.status, "dead");
    assert!(up_snap.dead_reason.is_none());

    // HTTP 429 from OAuth token endpoint must classify as RateLimited, not AuthDead
    *state.token_status.lock() = StatusCode::TOO_MANY_REQUESTS;
    *state.token_body.lock() = r#"{"error":"rate_limit_exceeded"}"#.to_string();
    let acc_rl = make_sa_account_with_token_uri("oauth-429-dl", true, String::new());
    hub.seed_test_access_token(&acc_rl.id, "stale-tok");
    let rl_err = hub
        .pool()
        .download_file_bytes_pooled(
            std::slice::from_ref(&acc_rl),
            "pool-oauth-429-dl",
            crate::models::PoolScheduleStrategy::Failover,
            10,
            "drv1",
            "f1",
        )
        .await
        .expect_err("429 OAuth refresh failure must surface error");
    assert_eq!(
        crate::gdrive::classify_error(&format!("{:#}", rl_err)),
        PoolErrorKind::RateLimited
    );
    let rl_snap = hub
        .pool()
        .get_account_health_snapshots(std::slice::from_ref(&acc_rl))
        .pop()
        .unwrap();
    assert_eq!(rl_snap.status, "cooling");
    assert!(rl_snap.dead_reason.is_none());

    // Transport disconnect on OAuth token endpoint must classify as Transient via error chain
    let drop_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let drop_addr = drop_listener.local_addr().unwrap();
    tokio::spawn(async move {
        while let Ok((stream, _)) = drop_listener.accept().await {
            drop(stream);
        }
    });
    hub.set_test_token_uri_override(format!("http://{}/token", drop_addr));
    let acc_net = make_sa_account_with_token_uri("oauth-net-up", false, String::new());
    hub.seed_test_access_token(&acc_net.id, "stale-tok");
    let net_err = hub
        .pool()
        .upload_metadata_file_pooled(
            PoolCallCtx {
                candidates: std::slice::from_ref(&acc_net),
                pool_key: "pool-oauth-net-up",
                strategy: crate::models::PoolScheduleStrategy::Failover,
                cooldown_base_secs: 10,
            },
            UploadFileRequest {
                drive_id: "drv1",
                parent_id: "p1",
                existing_file_id: None,
                file_name: "movie.nfo",
            },
            b"<movie/>",
        )
        .await
        .expect_err("transport reset during OAuth refresh must surface error");
    assert_eq!(
        crate::gdrive::classify_error_for_op(&format!("{:#}", net_err), true),
        PoolErrorKind::Transient
    );
    let net_snap = hub
        .pool()
        .get_account_health_snapshots(std::slice::from_ref(&acc_net))
        .pop()
        .unwrap();
    assert_ne!(net_snap.status, "dead");
    assert!(net_snap.dead_reason.is_none());

    // Genuine HTTP 400 invalid_grant from OAuth token endpoint must still mark AuthDead
    hub.set_test_token_uri_override(format!("{}/token", base_url));
    *state.token_status.lock() = StatusCode::BAD_REQUEST;
    *state.token_body.lock() = r#"{"error":"invalid_grant"}"#.to_string();
    let acc_dead = make_sa_account_with_token_uri("oauth-400-dl", true, String::new());
    hub.seed_test_access_token(&acc_dead.id, "stale-tok");
    let dead_err = hub
        .pool()
        .download_file_bytes_pooled(
            std::slice::from_ref(&acc_dead),
            "pool-oauth-400-dl",
            crate::models::PoolScheduleStrategy::Failover,
            10,
            "drv1",
            "f1",
        )
        .await
        .expect_err("400 OAuth refresh failure must fail");
    assert_eq!(
        crate::gdrive::classify_error(&format!("{:#}", dead_err)),
        PoolErrorKind::AuthDead
    );
    let dead_snap = hub
        .pool()
        .get_account_health_snapshots(std::slice::from_ref(&acc_dead))
        .pop()
        .unwrap();
    assert_eq!(dead_snap.status, "dead");
    assert!(dead_snap.dead_reason.is_some());
}

#[tokio::test]
async fn test_watch_channel_register_and_stop_retries_readonly_and_errors() {
    use axum::extract::State as AxState;
    use axum::http::{HeaderMap, HeaderValue, StatusCode};
    use axum::response::IntoResponse;
    use axum::routing::post;

    #[derive(Clone, Default)]
    struct WatchState {
        token_hits: Arc<AtomicUsize>,
        watch_hits: Arc<AtomicUsize>,
        stop_hits: Arc<AtomicUsize>,
        watch_channel_ids: Arc<Mutex<Vec<String>>>,
        watch_mode: Arc<Mutex<String>>,
        stop_mode: Arc<Mutex<String>>,
    }

    async fn handle_token(AxState(st): AxState<WatchState>) -> impl IntoResponse {
        st.token_hits.fetch_add(1, Ordering::SeqCst);
        axum::Json(serde_json::json!({ "access_token": "fresh-watch-tok", "expires_in": 3600 }))
    }

    async fn handle_watch(
        AxState(st): AxState<WatchState>,
        headers: HeaderMap,
        axum::Json(payload): axum::Json<serde_json::Value>,
    ) -> impl IntoResponse {
        let hit = st.watch_hits.fetch_add(1, Ordering::SeqCst);
        if let Some(cid) = payload.get("id").and_then(|v| v.as_str()) {
            st.watch_channel_ids.lock().push(cid.to_string());
        }
        let mode = st.watch_mode.lock().clone();
        let auth = headers
            .get(axum::http::header::AUTHORIZATION)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("");
        match mode.as_str() {
            "retry_401_429_503" => {
                if hit == 0 && auth != "Bearer fresh-watch-tok" {
                    return (
                        StatusCode::UNAUTHORIZED,
                        HeaderMap::new(),
                        r#"{"error":{"code":401,"message":"Invalid Credentials"}}"#.to_string(),
                    );
                }
                if hit == 1 {
                    let mut h = HeaderMap::new();
                    h.insert(
                        axum::http::header::RETRY_AFTER,
                        HeaderValue::from_static("1"),
                    );
                    return (
                        StatusCode::TOO_MANY_REQUESTS,
                        h,
                        r#"{"error":{"code":429,"message":"rateLimitExceeded"}}"#.to_string(),
                    );
                }
                if hit == 2 {
                    return (
                        StatusCode::SERVICE_UNAVAILABLE,
                        HeaderMap::new(),
                        r#"{"error":{"code":503,"message":"backend unavailable"}}"#.to_string(),
                    );
                }
                (
                    StatusCode::OK,
                    HeaderMap::new(),
                    r#"{"resourceId":"res-watch-ok","expiration":"1893456000000"}"#.to_string(),
                )
            }
            "truncated_200" => (
                StatusCode::OK,
                HeaderMap::new(),
                r#"{"resourceId":"res-partial""#.to_string(),
            ),
            "interactive_401_then_ok" => {
                if hit == 0 && auth != "Bearer fresh-watch-tok" {
                    return (
                        StatusCode::UNAUTHORIZED,
                        HeaderMap::new(),
                        r#"{"error":{"code":401,"message":"Invalid Credentials"}}"#.to_string(),
                    );
                }
                (
                    StatusCode::OK,
                    HeaderMap::new(),
                    r#"{"resourceId":"res-interactive-ok","expiration":"1893456000000"}"#
                        .to_string(),
                )
            }
            "always_500" => (
                StatusCode::INTERNAL_SERVER_ERROR,
                HeaderMap::new(),
                r#"{"error":{"code":500,"message":"watch backend failure"}}"#.to_string(),
            ),
            "always_429" => {
                let mut h = HeaderMap::new();
                h.insert(
                    axum::http::header::RETRY_AFTER,
                    HeaderValue::from_static("60"),
                );
                (
                    StatusCode::TOO_MANY_REQUESTS,
                    h,
                    r#"{"error":{"code":429,"message":"rateLimitExceeded"}}"#.to_string(),
                )
            }
            _ => (
                StatusCode::OK,
                HeaderMap::new(),
                r#"{"expiration":"1893456000000"}"#.to_string(),
            ),
        }
    }

    async fn handle_stop(
        AxState(st): AxState<WatchState>,
        headers: HeaderMap,
    ) -> impl IntoResponse {
        let hit = st.stop_hits.fetch_add(1, Ordering::SeqCst);
        let mode = st.stop_mode.lock().clone();
        let auth = headers
            .get(axum::http::header::AUTHORIZATION)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("");
        match mode.as_str() {
            "retry_then_204" => {
                if hit == 0 && auth != "Bearer fresh-watch-tok" {
                    return (
                        StatusCode::UNAUTHORIZED,
                        r#"{"error":"expired"}"#.to_string(),
                    );
                }
                if hit == 1 {
                    return (
                        StatusCode::TOO_MANY_REQUESTS,
                        r#"{"error":"rateLimitExceeded"}"#.to_string(),
                    );
                }
                (StatusCode::NO_CONTENT, String::new())
            }
            "interactive_401_then_204" => {
                if hit == 0 && auth != "Bearer fresh-watch-tok" {
                    return (
                        StatusCode::UNAUTHORIZED,
                        r#"{"error":"expired"}"#.to_string(),
                    );
                }
                (StatusCode::NO_CONTENT, String::new())
            }
            "not_found" => (
                StatusCode::NOT_FOUND,
                r#"{"error":"channel not found"}"#.to_string(),
            ),
            _ => (
                StatusCode::INTERNAL_SERVER_ERROR,
                r#"{"error":{"code":500,"message":"stop backend failure"}}"#.to_string(),
            ),
        }
    }

    let state = WatchState::default();
    let router = axum::Router::new()
        .route("/token", post(handle_token))
        .route("/drive/v3/changes/watch", post(handle_watch))
        .route("/drive/v3/channels/stop", post(handle_stop))
        .with_state(state.clone());
    let base_url = spawn_axum_mock_server(router).await;

    let hub = GoogleDriveHub::new_with_base_urls("", 100.0, &base_url, &base_url).unwrap();
    hub.set_test_retry_backoff_ms(1);
    hub.set_retry_after_cap(Duration::from_millis(10));
    hub.set_test_token_uri_override(format!("{}/token", base_url));

    let ro_acc = make_sa_account_with_token_uri("watch-ro-sa", true, String::new());
    hub.seed_test_access_token(&ro_acc.id, "stale-watch-tok");

    // register_watch_channel retries 401/429/503 with fresh channel_id per attempt and works when read_only_lock = true.
    *state.watch_mode.lock() = "retry_401_429_503".to_string();
    let reg = hub
        .drive()
        .register_watch_channel(
            &ro_acc,
            "drv-watch",
            true,
            "page-1",
            "https://example.com/webhook",
            "secret",
        )
        .await
        .expect("register_watch_channel must recover from 401/429/503 with read_only_lock=true");
    assert_eq!(reg.resource_id, "res-watch-ok");
    assert_eq!(state.token_hits.load(Ordering::SeqCst), 1);
    assert_eq!(state.watch_hits.load(Ordering::SeqCst), 4);
    {
        let ids = state.watch_channel_ids.lock();
        assert_eq!(ids.len(), 4);
        let unique: std::collections::HashSet<&String> = ids.iter().collect();
        assert_eq!(
            unique.len(),
            4,
            "each watch registration retry must use a fresh channel_id"
        );
        assert_eq!(
            ids.last().map(String::as_str),
            Some(reg.channel_id.as_str())
        );
    }

    // Truncated 200 OK body must NOT be retried after headers arrive.
    state.watch_hits.store(0, Ordering::SeqCst);
    *state.watch_mode.lock() = "truncated_200".to_string();
    hub.drive()
        .register_watch_channel(
            &ro_acc,
            "drv-watch",
            true,
            "page-1",
            "https://example.com/webhook",
            "secret",
        )
        .await
        .expect_err("truncated 200 body must fail without retrying");
    assert_eq!(state.watch_hits.load(Ordering::SeqCst), 1);

    // register_watch_channel rejects responses missing resourceId.
    *state.watch_mode.lock() = "missing_resource_id".to_string();
    let missing_err = hub
        .drive()
        .register_watch_channel(
            &ro_acc,
            "drv-watch",
            true,
            "page-1",
            "https://example.com/webhook",
            "secret",
        )
        .await
        .expect_err("missing resourceId must fail");
    assert!(missing_err.to_string().contains("resourceId"));

    // Interactive watch registration refreshes once on 401, but fails in 1 attempt on 500 or 429.
    hub.seed_test_access_token(&ro_acc.id, "stale-interactive-watch-tok");
    state.watch_hits.store(0, Ordering::SeqCst);
    *state.watch_mode.lock() = "interactive_401_then_ok".to_string();
    let interactive_reg = hub
        .drive()
        .register_watch_channel_interactive(
            &ro_acc,
            "drv-watch",
            true,
            "page-1",
            "https://example.com/webhook",
            "secret",
        )
        .await
        .expect("interactive watch register should recover from a single 401");
    assert_eq!(interactive_reg.resource_id, "res-interactive-ok");
    assert_eq!(state.watch_hits.load(Ordering::SeqCst), 2);

    state.watch_hits.store(0, Ordering::SeqCst);
    *state.watch_mode.lock() = "always_500".to_string();
    hub.drive()
        .register_watch_channel_interactive(
            &ro_acc,
            "drv-watch",
            true,
            "page-1",
            "https://example.com/webhook",
            "secret",
        )
        .await
        .expect_err("interactive watch register must fail immediately on 500");
    assert_eq!(state.watch_hits.load(Ordering::SeqCst), 1);

    state.watch_hits.store(0, Ordering::SeqCst);
    *state.watch_mode.lock() = "always_429".to_string();
    hub.drive()
        .register_watch_channel_interactive(
            &ro_acc,
            "drv-watch",
            true,
            "page-1",
            "https://example.com/webhook",
            "secret",
        )
        .await
        .expect_err("interactive watch register must fail immediately on 429");
    assert_eq!(state.watch_hits.load(Ordering::SeqCst), 1);

    // stop_watch_channel retries 401/429 and accepts 204 with read_only_lock = true.
    hub.seed_test_access_token(&ro_acc.id, "stale-stop-tok");
    state.stop_hits.store(0, Ordering::SeqCst);
    *state.stop_mode.lock() = "retry_then_204".to_string();
    hub.drive()
        .stop_watch_channel(&ro_acc, "ch-1", "res-1")
        .await
        .expect("stop_watch_channel must retry transient errors and succeed on 204");
    assert_eq!(state.stop_hits.load(Ordering::SeqCst), 3);

    // stop_watch_channel treats HTTP 404 as Ok(()).
    state.stop_hits.store(0, Ordering::SeqCst);
    *state.stop_mode.lock() = "not_found".to_string();
    hub.drive()
        .stop_watch_channel(&ro_acc, "ch-1", "res-1")
        .await
        .expect("stop_watch_channel must treat 404 as Ok(())");
    assert_eq!(state.stop_hits.load(Ordering::SeqCst), 1);

    // stop_watch_channel propagates persistent HTTP 500 errors with bounded attempts.
    state.stop_hits.store(0, Ordering::SeqCst);
    *state.stop_mode.lock() = "always_500".to_string();
    let stop_err = hub
        .drive()
        .stop_watch_channel(&ro_acc, "ch-1", "res-1")
        .await
        .expect_err("stop_watch_channel must propagate persistent HTTP 500");
    assert!(stop_err.to_string().contains("500"));
    assert_eq!(state.stop_hits.load(Ordering::SeqCst), 3);

    // Interactive watch stop refreshes once on 401, and fails in 1 attempt on 500.
    hub.seed_test_access_token(&ro_acc.id, "stale-interactive-stop-tok");
    state.stop_hits.store(0, Ordering::SeqCst);
    *state.stop_mode.lock() = "interactive_401_then_204".to_string();
    hub.drive()
        .stop_watch_channel_interactive(&ro_acc, "ch-1", "res-1")
        .await
        .expect("interactive watch stop should recover from a single 401");
    assert_eq!(state.stop_hits.load(Ordering::SeqCst), 2);

    state.stop_hits.store(0, Ordering::SeqCst);
    *state.stop_mode.lock() = "always_500".to_string();
    let interactive_stop_err = hub
        .drive()
        .stop_watch_channel_interactive(&ro_acc, "ch-1", "res-1")
        .await
        .expect_err("interactive watch stop must fail immediately on 500");
    assert!(interactive_stop_err.to_string().contains("500"));
    assert_eq!(state.stop_hits.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn test_download_file_bytes_size_limit_content_length_and_stream_overflow() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let content_len_hits = Arc::new(AtomicUsize::new(0));
    let stream_overflow_hits = Arc::new(AtomicUsize::new(0));
    let exact_hits = Arc::new(AtomicUsize::new(0));
    let cl_srv = content_len_hits.clone();
    let so_srv = stream_overflow_hits.clone();
    let ex_srv = exact_hits.clone();

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server_handle = tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            let cl = cl_srv.clone();
            let so = so_srv.clone();
            let ex = ex_srv.clone();
            tokio::spawn(async move {
                let mut buf = [0u8; 4096];
                let n = stream.read(&mut buf).await.unwrap_or(0);
                let head = String::from_utf8_lossy(&buf[..n]);
                if head.contains("/files/f-cl-over") {
                    cl.fetch_add(1, Ordering::SeqCst);
                    let hdr = "HTTP/1.1 200 OK\r\nContent-Length: 65\r\nConnection: close\r\n\r\n";
                    let _ = stream.write_all(hdr.as_bytes()).await;
                    let _ = stream.shutdown().await;
                } else if head.contains("/files/f-stream-over") {
                    so.fetch_add(1, Ordering::SeqCst);
                    // Chunked response omits Content-Length so the streaming byte guard must abort.
                    let hdr = "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n";
                    let _ = stream.write_all(hdr.as_bytes()).await;
                    let chunk = vec![b'x'; 40];
                    let frame = format!("{:x}\r\n", chunk.len());
                    for _ in 0..2 {
                        let _ = stream.write_all(frame.as_bytes()).await;
                        let _ = stream.write_all(&chunk).await;
                        let _ = stream.write_all(b"\r\n").await;
                    }
                    let _ = stream.write_all(b"0\r\n\r\n").await;
                    let _ = stream.shutdown().await;
                } else if head.contains("/files/f-exact") {
                    ex.fetch_add(1, Ordering::SeqCst);
                    let hdr = "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n";
                    let _ = stream.write_all(hdr.as_bytes()).await;
                    let chunk_a = vec![b'a'; 32];
                    let chunk_b = vec![b'b'; 32];
                    for chunk in [&chunk_a, &chunk_b] {
                        let frame = format!("{:x}\r\n", chunk.len());
                        let _ = stream.write_all(frame.as_bytes()).await;
                        let _ = stream.write_all(chunk).await;
                        let _ = stream.write_all(b"\r\n").await;
                    }
                    let _ = stream.write_all(b"0\r\n\r\n").await;
                    let _ = stream.shutdown().await;
                }
            });
        }
    });

    let base_url = format!("http://{}", addr);
    let hub = GoogleDriveHub::new_with_base_urls("", 100.0, &base_url, &base_url).unwrap();
    hub.set_test_retry_backoff_ms(5);
    let acc = make_acc("limit-acc", true);
    hub.seed_test_access_token(&acc.id, "tok-limit");

    let cl_err = hub
        .drive()
        .download_file_bytes_with_limit(&acc, "f-cl-over", 64)
        .await
        .expect_err("Content-Length above max_bytes must be rejected");
    assert!(cl_err.to_string().contains("超过内存下载安全上限"));
    assert_eq!(
        content_len_hits.load(Ordering::SeqCst),
        1,
        "Content-Length rejection must not retry"
    );

    let stream_err = hub
        .drive()
        .download_file_bytes_with_limit(&acc, "f-stream-over", 64)
        .await
        .expect_err("chunked stream exceeding max_bytes must abort");
    assert!(stream_err.to_string().contains("超过内存安全上限"));
    assert_eq!(
        stream_overflow_hits.load(Ordering::SeqCst),
        1,
        "stream overflow abort must not retry"
    );

    let exact_bytes = hub
        .drive()
        .download_file_bytes_with_limit(&acc, "f-exact", 64)
        .await
        .expect("chunked payload at exact max_bytes boundary must succeed");
    assert_eq!(exact_bytes.len(), 64);
    assert_eq!(&exact_bytes[..32], &[b'a'; 32]);
    assert_eq!(&exact_bytes[32..], &[b'b'; 32]);
    assert_eq!(exact_hits.load(Ordering::SeqCst), 1);

    server_handle.abort();
}

#[tokio::test]
async fn test_streaming_download_non_206_and_416_reset_part_writer_recovery() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    // Exceeds the 64 KiB BufWriter capacity so both flushed disk bytes and buffered bytes exist.
    let payload: Vec<u8> = (0..(128 * 1024))
        .map(|i| ((i * 29 + 7) % 251) as u8)
        .collect();
    let split_at = 70 * 1024usize;
    let payload_srv = Arc::new(payload.clone());

    let non206_reqs = Arc::new(Mutex::new(Vec::<Option<String>>::new()));
    let r416_reqs = Arc::new(Mutex::new(Vec::<Option<String>>::new()));
    let non206_srv = non206_reqs.clone();
    let r416_srv = r416_reqs.clone();

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server_handle = tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            let p = payload_srv.clone();
            let non206 = non206_srv.clone();
            let r416 = r416_srv.clone();
            tokio::spawn(async move {
                let mut req_buf = [0u8; 4096];
                let n = stream.read(&mut req_buf).await.unwrap_or(0);
                let req_head = String::from_utf8_lossy(&req_buf[..n]);
                let range_hdr = req_head
                    .lines()
                    .find(|l| l.to_ascii_lowercase().starts_with("range:"))
                    .map(|l| l.trim().to_string());

                if req_head.starts_with("GET /non206") {
                    let seq = {
                        let mut log = non206.lock();
                        log.push(range_hdr.clone());
                        log.len()
                    };
                    let hdr = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        p.len()
                    );
                    let _ = stream.write_all(hdr.as_bytes()).await;
                    if seq == 1 {
                        let _ = stream.write_all(&p[..split_at]).await;
                    } else {
                        let _ = stream.write_all(&p).await;
                    }
                    let _ = stream.shutdown().await;
                } else if req_head.starts_with("GET /http416") {
                    let seq = {
                        let mut log = r416.lock();
                        log.push(range_hdr.clone());
                        log.len()
                    };
                    if seq == 1 {
                        let hdr = format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            p.len()
                        );
                        let _ = stream.write_all(hdr.as_bytes()).await;
                        let _ = stream.write_all(&p[..split_at]).await;
                    } else if range_hdr.is_some() {
                        let body = "range not satisfiable";
                        let hdr = format!(
                            "HTTP/1.1 416 Range Not Satisfiable\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                            body.len(),
                            body
                        );
                        let _ = stream.write_all(hdr.as_bytes()).await;
                    } else {
                        let hdr = format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            p.len()
                        );
                        let _ = stream.write_all(hdr.as_bytes()).await;
                        let _ = stream.write_all(&p).await;
                    }
                    let _ = stream.shutdown().await;
                }
            });
        }
    });

    let hub = GoogleDriveHub::new("", 50.0).unwrap();
    hub.set_test_retry_backoff_ms(5);
    let acc = make_acc("reset-acc", true);
    hub.seed_test_access_token(&acc.id, "tok-reset");

    let tmp = tempfile::tempdir().unwrap();

    let non206_target = tmp.path().join("non206").join("full.bin");
    let non206_written = hub
        .drive()
        .download_file_to_path_from_url(
            &acc,
            &format!("http://{}/non206", addr),
            "f-non206",
            &non206_target,
        )
        .await
        .expect("non-206 fallback must flush, truncate, seek, and rewrite from byte zero");
    assert_eq!(non206_written as usize, payload.len());
    assert_eq!(std::fs::read(&non206_target).unwrap(), payload);
    let non206_log = non206_reqs.lock().clone();
    assert_eq!(non206_log.len(), 2);
    assert!(non206_log[0].is_none());
    assert!(non206_log[1]
        .as_deref()
        .is_some_and(|r| r.contains(&format!("bytes={}-", split_at))));

    let r416_target = tmp.path().join("http416").join("full.bin");
    let r416_written = hub
        .drive()
        .download_file_to_path_from_url(
            &acc,
            &format!("http://{}/http416", addr),
            "f-416",
            &r416_target,
        )
        .await
        .expect("HTTP 416 fallback must flush, truncate, seek, and restart without Range");
    assert_eq!(r416_written as usize, payload.len());
    assert_eq!(std::fs::read(&r416_target).unwrap(), payload);
    let r416_log = r416_reqs.lock().clone();
    assert_eq!(r416_log.len(), 3);
    assert!(r416_log[0].is_none());
    assert!(r416_log[1]
        .as_deref()
        .is_some_and(|r| r.contains(&format!("bytes={}-", split_at))));
    assert!(r416_log[2].is_none());

    for dir in [
        non206_target.parent().unwrap(),
        r416_target.parent().unwrap(),
    ] {
        let entries: Vec<String> = std::fs::read_dir(dir)
            .unwrap()
            .filter_map(|e| e.ok())
            .map(|e| e.file_name().to_string_lossy().to_string())
            .collect();
        assert_eq!(entries, vec!["full.bin"]);
    }

    server_handle.abort();
}
