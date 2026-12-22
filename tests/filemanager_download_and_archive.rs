mod common;

use common::TestHarness;
use crc32fast::Hasher as Crc32Hasher;
use flate2::read::{DeflateDecoder, GzDecoder};
use parking_lot::Mutex;
use reqwest::header::{
    ACCEPT_RANGES, AUTHORIZATION, CACHE_CONTROL, CONTENT_DISPOSITION, CONTENT_LENGTH,
    CONTENT_RANGE, CONTENT_SECURITY_POLICY, COOKIE, ORIGIN, RANGE, SET_COOKIE,
    X_CONTENT_TYPE_OPTIONS,
};
use reqwest::{Client, StatusCode};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::Read;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use strmflow::api::{
    build_router_with_archive_token_config, ApiState, LoginRateLimiter,
    ARCHIVE_DOWNLOAD_CONCURRENCY, BLOCKING_FS_CONCURRENCY, LOGIN_VERIFY_CONCURRENCY,
    SYNC_ALL_INCREMENTAL_CONCURRENCY, WORKFLOW_WEBHOOK_ASYNC_CONCURRENCY,
};
use strmflow::models::{hash_password, CloudNode, FileManagerRoot};
use tempfile::TempDir;

struct AbortOnDrop(tokio::task::JoinHandle<()>);

impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        self.0.abort();
    }
}

struct DownloadTestServer {
    base_url: String,
    origin: String,
    client: Client,
    media_root: PathBuf,
    outside_root: PathBuf,
    _server_handle: AbortOnDrop,
    _shutdown_tx: tokio::sync::watch::Sender<bool>,
    harness: TestHarness,
    // Keep TempDir fields last so SQLite and coordinator drop before directory cleanup on Windows.
    _outside_dir: TempDir,
    _media_dir: TempDir,
}

impl DownloadTestServer {
    async fn start() -> Self {
        Self::start_with_archive_config(Duration::from_secs(60), 256).await
    }

    async fn start_with_archive_config(ttl: Duration, capacity: usize) -> Self {
        let media_dir = TempDir::new().expect("create media temp dir");
        let outside_dir = TempDir::new().expect("create outside temp dir");
        let media_root = media_dir.path().join("media");
        let outside_root = outside_dir.path().join("outside");
        std::fs::create_dir_all(&media_root).expect("create media root");
        std::fs::create_dir_all(&outside_root).expect("create outside root");

        let harness = TestHarness::new_with_allowed_local_roots(vec![media_root.clone()]).await;
        let mut cfg = harness.db.load_config().expect("load default config");
        cfg.auth.enabled = false;
        cfg.logging.log_save_enabled = false;
        cfg.file_manager_roots.push(FileManagerRoot {
            id: "fmroot-media".into(),
            name: "Media".into(),
            path: media_root.to_string_lossy().to_string(),
        });
        harness.db.save_config(&cfg).await.expect("save config");
        harness.coord.update_logging_config(cfg.logging.clone());

        let (shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
        let api_state = ApiState {
            coord: harness.coord.clone(),
            webhook_debouncer: Arc::new(Mutex::new(HashMap::new())),
            webhook_tasks: Arc::new(Mutex::new(tokio::task::JoinSet::new())),
            webhook_grace: Arc::new(Mutex::new(strmflow::api::WebhookGraceState::default())),
            oauth_states: Arc::new(Mutex::new(HashMap::new())),
            allowed_local_roots: vec![media_root.clone()],
            auth_sessions: Arc::new(Mutex::new(HashMap::new())),
            login_rate_limiter: Arc::new(Mutex::new(LoginRateLimiter::new())),
            login_verify_semaphore: Arc::new(tokio::sync::Semaphore::new(LOGIN_VERIFY_CONCURRENCY)),
            metrics_handle: strmflow::metrics::install_prometheus_recorder()
                .expect("install prometheus recorder"),
            metrics_overrides: strmflow::metrics::MetricsRuntimeOverrides::default(),
            import_root: harness.temp_dir.path().to_path_buf(),
            sync_all_semaphore: Arc::new(tokio::sync::Semaphore::new(
                SYNC_ALL_INCREMENTAL_CONCURRENCY,
            )),
            workflow_webhook_semaphore: Arc::new(tokio::sync::Semaphore::new(
                WORKFLOW_WEBHOOK_ASYNC_CONCURRENCY,
            )),
            blocking_fs_semaphore: Arc::new(tokio::sync::Semaphore::new(BLOCKING_FS_CONCURRENCY)),
            archive_download_semaphore: Arc::new(tokio::sync::Semaphore::new(
                ARCHIVE_DOWNLOAD_CONCURRENCY,
            )),
            shutdown_rx,
        };

        let app = build_router_with_archive_token_config(api_state, ttl, capacity);
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind download test server");
        let addr = listener.local_addr().expect("local addr");
        let handle = tokio::spawn(async move {
            let _ = axum::serve(
                listener,
                app.into_make_service_with_connect_info::<SocketAddr>(),
            )
            .await;
        });

        let origin = format!("http://{}", addr);
        Self {
            base_url: origin.clone(),
            origin,
            client: Client::new(),
            media_root,
            outside_root,
            _server_handle: AbortOnDrop(handle),
            _shutdown_tx: shutdown_tx,
            harness,
            _outside_dir: outside_dir,
            _media_dir: media_dir,
        }
    }

    fn url(&self, path: &str) -> String {
        format!("{}{}", self.base_url, path)
    }

    async fn enable_auth(&self, username: &str, password: &str, api_token: &str) {
        let mut cfg = self.harness.db.load_config().expect("load config");
        cfg.auth.enabled = true;
        cfg.auth.username = username.to_string();
        cfg.auth.password = hash_password(password);
        cfg.auth.api_token = api_token.to_string();
        self.harness
            .db
            .save_config(&cfg)
            .await
            .expect("save auth config");
    }

    async fn seed_cloud_drive(
        &self,
        drive_id: &str,
        acc_id: &str,
    ) -> strmflow::models::DriveRecord {
        self.harness.seed_account(acc_id).await;
        self.harness.seed_drive(drive_id, acc_id, "tok_1").await
    }

    async fn upsert_node(&self, node: CloudNode) {
        self.harness
            .db
            .upsert_node(&node)
            .await
            .expect("upsert cloud node");
    }
}

fn make_cloud_node(
    id: &str,
    drive_id: &str,
    parent_id: &str,
    name: &str,
    is_dir: bool,
    size: i64,
) -> CloudNode {
    CloudNode {
        id: id.into(),
        drive_id: drive_id.into(),
        parent_id: parent_id.into(),
        name: name.into(),
        mime_type: if is_dir {
            "application/vnd.google-apps.folder".into()
        } else {
            "application/octet-stream".into()
        },
        is_dir,
        size,
        md5_checksum: String::new(),
        modified_time: 1_700_000_000,
        trashed: false,
        shortcut_target_id: String::new(),
        shortcut_target_mime: String::new(),
    }
}

fn extract_session_cookie(resp: &reqwest::Response) -> Option<String> {
    resp.headers()
        .get_all(SET_COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .find_map(|raw| {
            let pair = raw.split(';').next()?.trim();
            pair.starts_with("strmflow_session=")
                .then(|| pair.to_string())
        })
}

fn assert_download_security_headers(headers: &reqwest::header::HeaderMap) {
    assert_eq!(
        headers
            .get(X_CONTENT_TYPE_OPTIONS)
            .and_then(|v| v.to_str().ok()),
        Some("nosniff")
    );
    assert_eq!(
        headers
            .get(CONTENT_SECURITY_POLICY)
            .and_then(|v| v.to_str().ok()),
        Some("default-src 'none'; sandbox")
    );
    assert_eq!(
        headers.get(CACHE_CONTROL).and_then(|v| v.to_str().ok()),
        Some("no-store, no-transform")
    );
    assert_eq!(
        headers
            .get("x-accel-buffering")
            .and_then(|v| v.to_str().ok()),
        Some("no")
    );
    let disp = headers
        .get(CONTENT_DISPOSITION)
        .and_then(|v| v.to_str().ok())
        .expect("Content-Disposition header must exist");
    assert!(
        disp.starts_with("attachment; filename=\""),
        "unexpected Content-Disposition: {}",
        disp
    );
    assert!(
        disp.contains("filename*=UTF-8''"),
        "missing UTF-8 filename* in Content-Disposition: {}",
        disp
    );
}

fn read_u16_le(data: &[u8], off: usize) -> u16 {
    u16::from_le_bytes(data[off..off + 2].try_into().expect("u16 slice"))
}

fn read_u32_le(data: &[u8], off: usize) -> u32 {
    u32::from_le_bytes(data[off..off + 4].try_into().expect("u32 slice"))
}

/// Parses a ZIP32 archive in memory using `flate2` and `crc32fast`, validating
/// local headers, data descriptors, central directory records, and CRC32 checksums.
fn parse_zip_entries(data: &[u8]) -> HashMap<String, (u16, Vec<u8>)> {
    let eocd_sig = 0x0605_4b50u32.to_le_bytes();
    let eocd_pos = data
        .windows(4)
        .rposition(|w| w == eocd_sig)
        .expect("ZIP EOCD signature not found");
    let entry_count = read_u16_le(data, eocd_pos + 10) as usize;
    let cd_size = read_u32_le(data, eocd_pos + 12) as usize;
    let cd_offset = read_u32_le(data, eocd_pos + 16) as usize;
    assert!(
        cd_offset + cd_size <= eocd_pos,
        "central directory out of bounds"
    );

    let mut out = HashMap::new();
    let mut pos = cd_offset;
    for _ in 0..entry_count {
        assert_eq!(read_u32_le(data, pos), 0x0201_4b50, "invalid CD signature");
        let method = read_u16_le(data, pos + 10);
        let expected_crc = read_u32_le(data, pos + 16);
        let comp_size = read_u32_le(data, pos + 20) as usize;
        let uncomp_size = read_u32_le(data, pos + 24) as usize;
        let name_len = read_u16_le(data, pos + 28) as usize;
        let extra_len = read_u16_le(data, pos + 30) as usize;
        let comment_len = read_u16_le(data, pos + 32) as usize;
        let local_off = read_u32_le(data, pos + 42) as usize;
        let name = std::str::from_utf8(&data[pos + 46..pos + 46 + name_len])
            .expect("UTF-8 ZIP entry name")
            .to_string();
        pos += 46 + name_len + extra_len + comment_len;

        assert_eq!(
            read_u32_le(data, local_off),
            0x0403_4b50,
            "invalid local header signature for {}",
            name
        );
        let local_name_len = read_u16_le(data, local_off + 26) as usize;
        let local_extra_len = read_u16_le(data, local_off + 28) as usize;
        let data_start = local_off + 30 + local_name_len + local_extra_len;
        let comp_slice = &data[data_start..data_start + comp_size];

        let dd_off = data_start + comp_size;
        assert_eq!(
            read_u32_le(data, dd_off),
            0x0807_4b50,
            "missing data descriptor signature for {}",
            name
        );
        assert_eq!(read_u32_le(data, dd_off + 4), expected_crc);
        assert_eq!(read_u32_le(data, dd_off + 8) as usize, comp_size);
        assert_eq!(read_u32_le(data, dd_off + 12) as usize, uncomp_size);

        let payload = match method {
            0 => comp_slice.to_vec(),
            8 => {
                let mut dec = DeflateDecoder::new(comp_slice);
                let mut buf = Vec::with_capacity(uncomp_size);
                dec.read_to_end(&mut buf).expect("deflate decode");
                buf
            }
            other => panic!("unexpected ZIP compression method {} for {}", other, name),
        };
        assert_eq!(
            payload.len(),
            uncomp_size,
            "uncompressed size mismatch for {}",
            name
        );
        let mut crc = Crc32Hasher::new();
        crc.update(&payload);
        assert_eq!(crc.finalize(), expected_crc, "CRC32 mismatch for {}", name);
        out.insert(name, (method, payload));
    }
    out
}

fn parse_tar_octal(field: &[u8]) -> u64 {
    let trimmed = std::str::from_utf8(field)
        .expect("octal UTF-8")
        .trim_matches(|c| c == '\0' || c == ' ');
    if trimmed.is_empty() {
        0
    } else {
        u64::from_str_radix(trimmed, 8).expect("valid octal")
    }
}

/// Parses a POSIX/GNU TAR stream in memory, validating header checksums and GNU `@LongLink` names.
fn parse_tar_entries(data: &[u8]) -> HashMap<String, Vec<u8>> {
    assert_eq!(
        data.len() % 512,
        0,
        "TAR stream length must be a multiple of 512"
    );
    let mut out = HashMap::new();
    let mut pos = 0usize;
    let mut pending_long_name: Option<String> = None;

    while pos + 512 <= data.len() {
        let hdr = &data[pos..pos + 512];
        if hdr.iter().all(|&b| b == 0) {
            break;
        }
        let stored_chk = parse_tar_octal(&hdr[148..156]);
        let computed_chk: u64 = hdr
            .iter()
            .enumerate()
            .map(|(i, &b)| {
                if (148..156).contains(&i) {
                    b' ' as u64
                } else {
                    b as u64
                }
            })
            .sum();
        assert_eq!(
            stored_chk, computed_chk,
            "TAR header checksum mismatch at {}",
            pos
        );

        let size = parse_tar_octal(&hdr[124..136]) as usize;
        let typeflag = hdr[156];
        let payload_start = pos + 512;
        let payload_end = payload_start + size;
        let payload = &data[payload_start..payload_end];
        let padded_blocks = size.div_ceil(512) * 512;
        pos = payload_start + padded_blocks;

        if typeflag == b'L' {
            let name_bytes = payload.strip_suffix(&[0]).unwrap_or(payload);
            pending_long_name = Some(
                std::str::from_utf8(name_bytes)
                    .expect("UTF-8 GNU LongLink name")
                    .to_string(),
            );
            continue;
        }

        let name = pending_long_name.take().unwrap_or_else(|| {
            let end = hdr[..100].iter().position(|&b| b == 0).unwrap_or(100);
            std::str::from_utf8(&hdr[..end])
                .expect("UTF-8 TAR entry name")
                .to_string()
        });
        out.insert(name, payload.to_vec());
    }
    out
}

fn parse_tar_gz_entries(data: &[u8]) -> HashMap<String, Vec<u8>> {
    let mut dec = GzDecoder::new(data);
    let mut raw_tar = Vec::new();
    dec.read_to_end(&mut raw_tar).expect("gzip decode");
    parse_tar_entries(&raw_tar)
}

#[tokio::test]
async fn test_auth_and_csrf_middleware_on_download_and_archive_routes() {
    let srv = DownloadTestServer::start().await;
    srv.enable_auth("admin", "secret-pass", "tok-secret-123")
        .await;

    let sample = srv.media_root.join("note.txt");
    std::fs::write(&sample, b"hello auth").unwrap();
    let sample_str = sample.to_string_lossy().to_string();

    // Unauthenticated requests to all three routes must fail with 401.
    let r_dl = srv
        .client
        .get(srv.url("/api/fm/download"))
        .query(&[("medium", "local"), ("item_id", sample_str.as_str())])
        .send()
        .await
        .unwrap();
    assert_eq!(r_dl.status(), StatusCode::UNAUTHORIZED);

    let r_prep = srv
        .client
        .post(srv.url("/api/fm/download-archive/prepare"))
        .json(&json!({
            "medium": "local",
            "item_ids": [sample_str],
            "format": "zip"
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(r_prep.status(), StatusCode::UNAUTHORIZED);

    let r_arc = srv
        .client
        .get(srv.url("/api/fm/download-archive/nonexistent"))
        .send()
        .await
        .unwrap();
    assert_eq!(r_arc.status(), StatusCode::UNAUTHORIZED);

    // Log in to acquire a session cookie and verify CSRF same-origin enforcement on POST prepare.
    let login = srv
        .client
        .post(srv.url("/api/auth/login"))
        .json(&json!({ "username": "admin", "password": "secret-pass" }))
        .send()
        .await
        .unwrap();
    assert_eq!(login.status(), StatusCode::OK);
    let cookie = extract_session_cookie(&login).expect("session cookie");

    let csrf_missing_origin = srv
        .client
        .post(srv.url("/api/fm/download-archive/prepare"))
        .header(COOKIE, &cookie)
        .json(&json!({
            "medium": "local",
            "item_ids": [sample.to_string_lossy()],
            "format": "zip"
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(csrf_missing_origin.status(), StatusCode::FORBIDDEN);

    let csrf_cross_origin = srv
        .client
        .post(srv.url("/api/fm/download-archive/prepare"))
        .header(COOKIE, &cookie)
        .header(ORIGIN, "https://evil.example")
        .json(&json!({
            "medium": "local",
            "item_ids": [sample.to_string_lossy()],
            "format": "zip"
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(csrf_cross_origin.status(), StatusCode::FORBIDDEN);

    let csrf_same_origin = srv
        .client
        .post(srv.url("/api/fm/download-archive/prepare"))
        .header(COOKIE, &cookie)
        .header(ORIGIN, &srv.origin)
        .json(&json!({
            "medium": "local",
            "item_ids": [sample.to_string_lossy()],
            "format": "zip"
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(csrf_same_origin.status(), StatusCode::OK);
    let prep_body: Value = csrf_same_origin.json().await.unwrap();
    let token = prep_body["token"].as_str().expect("archive token");

    // Bearer token auth works across all three routes.
    let auth_hdr = "Bearer tok-secret-123";
    let ok_dl = srv
        .client
        .get(srv.url("/api/fm/download"))
        .header(AUTHORIZATION, auth_hdr)
        .query(&[
            ("medium", "local"),
            ("item_id", sample.to_string_lossy().as_ref()),
        ])
        .send()
        .await
        .unwrap();
    assert_eq!(ok_dl.status(), StatusCode::OK);
    assert_eq!(ok_dl.bytes().await.unwrap().as_ref(), b"hello auth");

    let ok_arc = srv
        .client
        .get(srv.url(&format!("/api/fm/download-archive/{}", token)))
        .header(AUTHORIZATION, auth_hdr)
        .send()
        .await
        .unwrap();
    assert_eq!(ok_arc.status(), StatusCode::OK);
    let entries = parse_zip_entries(&ok_arc.bytes().await.unwrap());
    assert_eq!(
        entries.get("note.txt").map(|(_, b)| b.as_slice()),
        Some(b"hello auth".as_slice())
    );
}

#[tokio::test]
async fn test_download_single_local_file_confinement_headers_and_range() {
    let srv = DownloadTestServer::start().await;

    let sub_dir = srv.media_root.join("sub");
    std::fs::create_dir_all(&sub_dir).unwrap();
    let unicode_file = sub_dir.join("剧集;01.txt");
    let payload = b"0123456789abcdef-strmflow-local-download";
    std::fs::write(&unicode_file, payload).unwrap();

    let outside_secret = srv.outside_root.join("secret.txt");
    std::fs::write(&outside_secret, b"top-secret").unwrap();

    let traversal_path = format!("{}/../../outside/secret.txt", srv.media_root.display());
    #[cfg_attr(not(unix), allow(unused_mut))]
    let mut forbidden_paths = vec![
        outside_secret.to_string_lossy().to_string(),
        traversal_path,
        srv.harness.db_path.to_string_lossy().to_string(),
    ];

    #[cfg(unix)]
    {
        let escape_link = srv.media_root.join("escape_link.txt");
        std::os::unix::fs::symlink(&outside_secret, &escape_link).unwrap();
        forbidden_paths.push(escape_link.to_string_lossy().to_string());
    }

    for bad in &forbidden_paths {
        let resp = srv
            .client
            .get(srv.url("/api/fm/download"))
            .query(&[("medium", "local"), ("item_id", bad.as_str())])
            .send()
            .await
            .unwrap();
        assert!(
            resp.status() == StatusCode::FORBIDDEN || resp.status() == StatusCode::BAD_REQUEST,
            "expected rejection for {}, got {}",
            bad,
            resp.status()
        );
    }

    // Directories must be rejected with 400.
    let dir_resp = srv
        .client
        .get(srv.url("/api/fm/download"))
        .query(&[
            ("medium", "local"),
            ("item_id", sub_dir.to_string_lossy().as_ref()),
        ])
        .send()
        .await
        .unwrap();
    assert_eq!(dir_resp.status(), StatusCode::BAD_REQUEST);

    // Full download returns exact bytes, Content-Length, and hardened headers.
    let ok_resp = srv
        .client
        .get(srv.url("/api/fm/download"))
        .query(&[
            ("medium", "local"),
            ("item_id", unicode_file.to_string_lossy().as_ref()),
        ])
        .send()
        .await
        .unwrap();
    assert_eq!(ok_resp.status(), StatusCode::OK);
    assert_download_security_headers(ok_resp.headers());
    assert_eq!(
        ok_resp
            .headers()
            .get(CONTENT_LENGTH)
            .and_then(|v| v.to_str().ok()),
        Some(payload.len().to_string().as_str())
    );
    assert_eq!(
        ok_resp
            .headers()
            .get(ACCEPT_RANGES)
            .and_then(|v| v.to_str().ok()),
        Some("bytes")
    );
    let disp = ok_resp
        .headers()
        .get(CONTENT_DISPOSITION)
        .unwrap()
        .to_str()
        .unwrap();
    assert!(disp.contains("filename=\"___01.txt\""));
    assert!(disp.contains("filename*=UTF-8''%E5%89%A7%E9%9B%86%3B01%2Etxt"));
    assert_eq!(ok_resp.bytes().await.unwrap().as_ref(), payload);

    // Valid byte range returns 206 Partial Content.
    let range_resp = srv
        .client
        .get(srv.url("/api/fm/download"))
        .header(RANGE, "bytes=4-15")
        .query(&[
            ("medium", "local"),
            ("item_id", unicode_file.to_string_lossy().as_ref()),
        ])
        .send()
        .await
        .unwrap();
    assert_eq!(range_resp.status(), StatusCode::PARTIAL_CONTENT);
    assert_eq!(
        range_resp
            .headers()
            .get(CONTENT_RANGE)
            .and_then(|v| v.to_str().ok()),
        Some(format!("bytes 4-15/{}", payload.len()).as_str())
    );
    assert_eq!(range_resp.bytes().await.unwrap().as_ref(), &payload[4..=15]);

    // Unsatisfiable range returns 416.
    let bad_range = srv
        .client
        .get(srv.url("/api/fm/download"))
        .header(RANGE, "bytes=99999-")
        .query(&[
            ("medium", "local"),
            ("item_id", unicode_file.to_string_lossy().as_ref()),
        ])
        .send()
        .await
        .unwrap();
    assert_eq!(bad_range.status(), StatusCode::RANGE_NOT_SATISFIABLE);
}

#[tokio::test]
async fn test_download_single_cloud_file_isolation_headers_and_errors() {
    let srv = DownloadTestServer::start().await;
    srv.seed_cloud_drive("drv_a", "acc_a").await;
    srv.seed_cloud_drive("drv_b", "acc_b").await;

    let cloud_bytes = b"cloud-file-payload-bytes".to_vec();
    srv.upsert_node(make_cloud_node(
        "file_a1",
        "drv_a",
        "drv_a",
        "episode 01.mkv",
        false,
        cloud_bytes.len() as i64,
    ))
    .await;
    srv.upsert_node(make_cloud_node(
        "dir_a1", "drv_a", "drv_a", "Season 1", true, 0,
    ))
    .await;
    srv.upsert_node(make_cloud_node(
        "file_b1",
        "drv_b",
        "drv_b",
        "private.mkv",
        false,
        16,
    ))
    .await;
    srv.upsert_node(make_cloud_node(
        "file_err",
        "drv_a",
        "drv_a",
        "broken.bin",
        false,
        1024,
    ))
    .await;

    srv.harness
        .mock
        .set_file_media("file_a1", axum::http::StatusCode::OK, cloud_bytes.clone());
    srv.harness.mock.set_file_media(
        "file_b1",
        axum::http::StatusCode::OK,
        b"secret-drive-b".to_vec(),
    );
    srv.harness.mock.set_file_media(
        "file_err",
        axum::http::StatusCode::INTERNAL_SERVER_ERROR,
        b"upstream failure".to_vec(),
    );

    // Valid cloud download streams exact bytes with security headers.
    let ok = srv
        .client
        .get(srv.url("/api/fm/download"))
        .query(&[
            ("medium", "gdrive"),
            ("drive_id", "drv_a"),
            ("item_id", "file_a1"),
        ])
        .send()
        .await
        .unwrap();
    assert_eq!(ok.status(), StatusCode::OK);
    assert_download_security_headers(ok.headers());
    assert_eq!(
        ok.headers()
            .get(CONTENT_LENGTH)
            .and_then(|v| v.to_str().ok()),
        Some(cloud_bytes.len().to_string().as_str())
    );
    assert_eq!(ok.bytes().await.unwrap().as_ref(), cloud_bytes.as_slice());

    // Cross-drive node access must be rejected with 403.
    let cross = srv
        .client
        .get(srv.url("/api/fm/download"))
        .query(&[
            ("medium", "gdrive"),
            ("drive_id", "drv_a"),
            ("item_id", "file_b1"),
        ])
        .send()
        .await
        .unwrap();
    assert_eq!(cross.status(), StatusCode::FORBIDDEN);

    // Invalid cloud IDs must be rejected with 403.
    for bad_id in ["../file_a1", "a/b", "id?foo=1", "   "] {
        let resp = srv
            .client
            .get(srv.url("/api/fm/download"))
            .query(&[
                ("medium", "gdrive"),
                ("drive_id", "drv_a"),
                ("item_id", bad_id),
            ])
            .send()
            .await
            .unwrap();
        assert_eq!(
            resp.status(),
            StatusCode::FORBIDDEN,
            "invalid cloud id '{}' must return 403",
            bad_id
        );
    }

    // Cloud folder download must be rejected with 400.
    let folder = srv
        .client
        .get(srv.url("/api/fm/download"))
        .query(&[
            ("medium", "gdrive"),
            ("drive_id", "drv_a"),
            ("item_id", "dir_a1"),
        ])
        .send()
        .await
        .unwrap();
    assert_eq!(folder.status(), StatusCode::BAD_REQUEST);

    // Upstream failure must surface as an error response rather than 200.
    let upstream_fail = srv
        .client
        .get(srv.url("/api/fm/download"))
        .query(&[
            ("medium", "gdrive"),
            ("drive_id", "drv_a"),
            ("item_id", "file_err"),
        ])
        .send()
        .await
        .unwrap();
    assert_eq!(upstream_fail.status(), StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn test_prepare_archive_confinement_symlink_skipping_dedup_and_sanitization() {
    let srv = DownloadTestServer::start().await;
    srv.seed_cloud_drive("drv_a", "acc_a").await;
    srv.seed_cloud_drive("drv_b", "acc_b").await;
    srv.upsert_node(make_cloud_node(
        "node_b",
        "drv_b",
        "drv_b",
        "other.txt",
        false,
        5,
    ))
    .await;

    let outside_secret = srv.outside_root.join("outside_secret.txt");
    std::fs::write(&outside_secret, b"must-not-leak").unwrap();

    // Outside paths, traversal, and data_dir must be rejected.
    let traversal = format!(
        "{}/../../outside/outside_secret.txt",
        srv.media_root.display()
    );
    for bad in [
        outside_secret.to_string_lossy().to_string(),
        traversal,
        srv.harness.db_path.to_string_lossy().to_string(),
    ] {
        let resp = srv
            .client
            .post(srv.url("/api/fm/download-archive/prepare"))
            .json(&json!({
                "medium": "local",
                "item_ids": [bad],
                "format": "zip"
            }))
            .send()
            .await
            .unwrap();
        assert!(
            resp.status() == StatusCode::FORBIDDEN || resp.status() == StatusCode::BAD_REQUEST,
            "expected confinement rejection, got {}",
            resp.status()
        );
    }

    // Empty directory must be rejected with 400.
    let empty_dir = srv.media_root.join("empty_folder");
    std::fs::create_dir_all(&empty_dir).unwrap();
    let empty_resp = srv
        .client
        .post(srv.url("/api/fm/download-archive/prepare"))
        .json(&json!({
            "medium": "local",
            "item_ids": [empty_dir.to_string_lossy()],
            "format": "zip"
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(empty_resp.status(), StatusCode::BAD_REQUEST);

    // WalkDir must skip direct file symlinks and symlinked directories inside an allowed folder.
    let pack_dir = srv.media_root.join("pack_dir");
    std::fs::create_dir_all(&pack_dir).unwrap();
    let safe_file = pack_dir.join("safe.txt");
    std::fs::write(&safe_file, b"safe-content").unwrap();

    #[cfg(unix)]
    {
        let link_file = pack_dir.join("linked_secret.txt");
        let link_dir = pack_dir.join("linked_outside_dir");
        std::os::unix::fs::symlink(&outside_secret, &link_file).unwrap();
        std::os::unix::fs::symlink(&srv.outside_root, &link_dir).unwrap();

        // Direct escaping symlink as top-level item must also be rejected.
        let direct_escape = srv
            .client
            .post(srv.url("/api/fm/download-archive/prepare"))
            .json(&json!({
                "medium": "local",
                "item_ids": [link_file.to_string_lossy()],
                "format": "zip"
            }))
            .send()
            .await
            .unwrap();
        assert_eq!(direct_escape.status(), StatusCode::FORBIDDEN);
    }

    let prep_pack = srv
        .client
        .post(srv.url("/api/fm/download-archive/prepare"))
        .json(&json!({
            "medium": "local",
            "item_ids": [pack_dir.to_string_lossy()],
            "format": "zip",
            "archive_name": "  bad:name/test*  "
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(prep_pack.status(), StatusCode::OK);
    let pack_json: Value = prep_pack.json().await.unwrap();
    assert_eq!(pack_json["file_count"], 1);
    assert_eq!(pack_json["filename"], "bad_name_test_.zip");

    let dl_pack = srv
        .client
        .get(srv.url(pack_json["download_url"].as_str().unwrap()))
        .send()
        .await
        .unwrap();
    assert_eq!(dl_pack.status(), StatusCode::OK);
    let parsed_pack = parse_zip_entries(&dl_pack.bytes().await.unwrap());
    assert_eq!(parsed_pack.len(), 1);
    assert_eq!(
        parsed_pack
            .get("pack_dir/safe.txt")
            .map(|(_, b)| b.as_slice()),
        Some(b"safe-content".as_slice())
    );

    // Duplicate entry paths from two directories with identical filenames are deduplicated.
    let dup_a = srv.media_root.join("dup_a");
    let dup_b = srv.media_root.join("dup_b");
    std::fs::create_dir_all(&dup_a).unwrap();
    std::fs::create_dir_all(&dup_b).unwrap();
    let file_a = dup_a.join("same.txt");
    let file_b = dup_b.join("same.txt");
    std::fs::write(&file_a, b"first-copy").unwrap();
    std::fs::write(&file_b, b"second-copy").unwrap();

    let prep_dup = srv
        .client
        .post(srv.url("/api/fm/download-archive/prepare"))
        .json(&json!({
            "medium": "local",
            "item_ids": [file_a.to_string_lossy(), file_b.to_string_lossy()],
            "format": "zip_store"
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(prep_dup.status(), StatusCode::OK);
    let dup_json: Value = prep_dup.json().await.unwrap();
    assert_eq!(dup_json["file_count"], 2);
    let dl_dup = srv
        .client
        .get(srv.url(dup_json["download_url"].as_str().unwrap()))
        .send()
        .await
        .unwrap();
    assert_eq!(dl_dup.status(), StatusCode::OK);
    let parsed_dup = parse_zip_entries(&dl_dup.bytes().await.unwrap());
    assert_eq!(
        parsed_dup.get("same.txt").map(|(_, b)| b.as_slice()),
        Some(b"first-copy".as_slice())
    );
    assert_eq!(
        parsed_dup.get("same (2).txt").map(|(_, b)| b.as_slice()),
        Some(b"second-copy".as_slice())
    );

    // Cloud cross-drive and invalid ID must be rejected with 403.
    let cloud_cross = srv
        .client
        .post(srv.url("/api/fm/download-archive/prepare"))
        .json(&json!({
            "medium": "gdrive",
            "drive_id": "drv_a",
            "item_ids": ["node_b"],
            "format": "zip"
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(cloud_cross.status(), StatusCode::FORBIDDEN);

    let cloud_bad_id = srv
        .client
        .post(srv.url("/api/fm/download-archive/prepare"))
        .json(&json!({
            "medium": "gdrive",
            "drive_id": "drv_a",
            "item_ids": ["bad/node"],
            "format": "zip"
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(cloud_bad_id.status(), StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn test_prepare_archive_limits_files_folders_and_zip64() {
    let srv = DownloadTestServer::start().await;
    let drv_files = srv.seed_cloud_drive("drv_files", "acc_lim").await;

    // Seed 2,000 files under root_2000 (allowed) and 2,001 files under root_2001 (rejected).
    let mut nodes = Vec::with_capacity(4003);
    nodes.push(make_cloud_node(
        "root_2000",
        "drv_files",
        "drv_files",
        "exact_2000",
        true,
        0,
    ));
    for i in 0..2000 {
        nodes.push(make_cloud_node(
            &format!("f2000_{}", i),
            "drv_files",
            "root_2000",
            &format!("file_{:04}.txt", i),
            false,
            10,
        ));
    }
    nodes.push(make_cloud_node(
        "root_2001",
        "drv_files",
        "drv_files",
        "over_2001",
        true,
        0,
    ));
    for i in 0..2001 {
        nodes.push(make_cloud_node(
            &format!("f2001_{}", i),
            "drv_files",
            "root_2001",
            &format!("file_{:04}.txt", i),
            false,
            10,
        ));
    }
    // Virtual 5 GiB file to verify ZIP64 and TAR acceptance without creating a 5 GiB disk file.
    let five_gib: i64 = 5 * 1024 * 1024 * 1024;
    nodes.push(make_cloud_node(
        "huge_5gib",
        "drv_files",
        "drv_files",
        "4k_remux.mkv",
        false,
        five_gib,
    ));
    srv.harness
        .db
        .replace_drive_tree(&drv_files, &nodes)
        .await
        .expect("seed file limit nodes");

    let ok_2000 = srv
        .client
        .post(srv.url("/api/fm/download-archive/prepare"))
        .json(&json!({
            "medium": "gdrive",
            "drive_id": "drv_files",
            "item_ids": ["root_2000"],
            "format": "zip"
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(ok_2000.status(), StatusCode::OK);
    let body_2000: Value = ok_2000.json().await.unwrap();
    assert_eq!(body_2000["file_count"], 2000);

    let err_2001 = srv
        .client
        .post(srv.url("/api/fm/download-archive/prepare"))
        .json(&json!({
            "medium": "gdrive",
            "drive_id": "drv_files",
            "item_ids": ["root_2001"],
            "format": "zip"
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(err_2001.status(), StatusCode::BAD_REQUEST);

    // 5 GiB virtual cloud file is accepted across zip (ZIP64), zip_store (ZIP64), tar, and tar.gz.
    for fmt in ["zip", "zip_store", "tar", "tar.gz"] {
        let resp = srv
            .client
            .post(srv.url("/api/fm/download-archive/prepare"))
            .json(&json!({
                "medium": "gdrive",
                "drive_id": "drv_files",
                "item_ids": ["huge_5gib"],
                "format": fmt
            }))
            .send()
            .await
            .unwrap();
        assert_eq!(
            resp.status(),
            StatusCode::OK,
            "5 GiB virtual file should prepare for format {}",
            fmt
        );
        let body: Value = resp.json().await.unwrap();
        assert_eq!(body["total_bytes"], five_gib as u64);
    }

    // Seed 4,097 folders under root_folders to verify MAX_ARCHIVE_FOLDERS (4,096) enforcement.
    let drv_folders = srv.seed_cloud_drive("drv_folders", "acc_lim").await;
    let mut folder_nodes = Vec::with_capacity(4099);
    folder_nodes.push(make_cloud_node(
        "root_folders",
        "drv_folders",
        "drv_folders",
        "too_many_dirs",
        true,
        0,
    ));
    for i in 0..4097 {
        folder_nodes.push(make_cloud_node(
            &format!("d_{}", i),
            "drv_folders",
            "root_folders",
            &format!("dir_{:04}", i),
            true,
            0,
        ));
    }
    srv.harness
        .db
        .replace_drive_tree(&drv_folders, &folder_nodes)
        .await
        .expect("seed folder limit nodes");

    let err_folders = srv
        .client
        .post(srv.url("/api/fm/download-archive/prepare"))
        .json(&json!({
            "medium": "gdrive",
            "drive_id": "drv_folders",
            "item_ids": ["root_folders"],
            "format": "tar"
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(err_folders.status(), StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn test_download_archive_all_four_formats_local_and_cloud_with_long_paths_and_tar_range() {
    let srv = DownloadTestServer::start().await;
    let drv = srv.seed_cloud_drive("drv_arc", "acc_arc").await;

    let long_segment = "long_directory_segment_for_gnu_longlink_testing_0123456789".repeat(2);
    assert!(long_segment.len() > 100);

    let text_payload = "StrmFlow archive regression payload line\n"
        .repeat(64)
        .into_bytes();
    let bin_payload: Vec<u8> = (0..4096).map(|i| ((i * 37 + 13) % 251) as u8).collect();

    // Prepare local files (including a >100 byte path).
    let local_root = srv.media_root.join("bundle");
    let local_nested = local_root.join(&long_segment);
    std::fs::create_dir_all(&local_nested).unwrap();
    std::fs::write(local_root.join("readme.txt"), &text_payload).unwrap();
    std::fs::write(local_nested.join("sample.bin"), &bin_payload).unwrap();

    // Prepare cloud files (including a >100 byte path).
    srv.harness
        .db
        .replace_drive_tree(
            &drv,
            &[
                make_cloud_node("c_root", "drv_arc", "drv_arc", "bundle", true, 0),
                make_cloud_node("c_long", "drv_arc", "c_root", &long_segment, true, 0),
                make_cloud_node(
                    "c_txt",
                    "drv_arc",
                    "c_root",
                    "readme.txt",
                    false,
                    text_payload.len() as i64,
                ),
                make_cloud_node(
                    "c_bin",
                    "drv_arc",
                    "c_long",
                    "sample.bin",
                    false,
                    bin_payload.len() as i64,
                ),
            ],
        )
        .await
        .unwrap();
    srv.harness
        .mock
        .set_file_media("c_txt", axum::http::StatusCode::OK, text_payload.clone());
    srv.harness
        .mock
        .set_file_media("c_bin", axum::http::StatusCode::OK, bin_payload.clone());

    let expected_txt_path = "bundle/readme.txt".to_string();
    let expected_bin_path = format!("bundle/{}/sample.bin", long_segment);

    let sources = [
        (
            "local",
            json!({
                "medium": "local",
                "item_ids": [local_root.to_string_lossy()],
            }),
        ),
        (
            "cloud",
            json!({
                "medium": "gdrive",
                "drive_id": "drv_arc",
                "item_ids": ["c_root"],
            }),
        ),
    ];

    for (src_label, base_req) in sources {
        for fmt in ["zip", "zip_store", "tar", "tar.gz"] {
            let mut req_body = base_req.clone();
            req_body["format"] = json!(fmt);
            req_body["archive_name"] = json!(format!("{}_pack", src_label));

            let prep = srv
                .client
                .post(srv.url("/api/fm/download-archive/prepare"))
                .json(&req_body)
                .send()
                .await
                .unwrap();
            assert_eq!(prep.status(), StatusCode::OK, "{} {}", src_label, fmt);
            let prep_json: Value = prep.json().await.unwrap();
            assert_eq!(prep_json["file_count"], 2);
            let dl_url = srv.url(prep_json["download_url"].as_str().unwrap());

            let dl = srv.client.get(&dl_url).send().await.unwrap();
            assert_eq!(dl.status(), StatusCode::OK, "{} {}", src_label, fmt);
            assert_download_security_headers(dl.headers());
            let exact_len_hdr = dl
                .headers()
                .get(CONTENT_LENGTH)
                .and_then(|v| v.to_str().ok())
                .and_then(|s| s.parse::<usize>().ok());
            let raw_bytes = dl.bytes().await.unwrap();
            if matches!(fmt, "zip_store" | "tar") {
                assert_eq!(
                    exact_len_hdr,
                    Some(raw_bytes.len()),
                    "exact Content-Length mismatch for {} {}",
                    src_label,
                    fmt
                );
            }

            match fmt {
                "zip" | "zip_store" => {
                    let entries = parse_zip_entries(&raw_bytes);
                    assert_eq!(entries.len(), 2);
                    let (txt_method, txt_bytes) =
                        entries.get(&expected_txt_path).expect("readme.txt in zip");
                    let (_, bin_bytes) = entries
                        .get(&expected_bin_path)
                        .expect("long-path sample.bin in zip");
                    assert_eq!(txt_bytes, &text_payload);
                    assert_eq!(bin_bytes, &bin_payload);
                    if fmt == "zip" {
                        assert_eq!(*txt_method, 8, "text file in zip should use Deflate");
                    } else {
                        assert_eq!(*txt_method, 0, "zip_store should use Store method");
                    }
                }
                "tar" => {
                    let entries = parse_tar_entries(&raw_bytes);
                    assert_eq!(entries.len(), 2);
                    assert_eq!(entries.get(&expected_txt_path), Some(&text_payload));
                    assert_eq!(entries.get(&expected_bin_path), Some(&bin_payload));

                    // Verify TAR HEAD + Range 206 partial reassembly on the same archive token.
                    let head_resp = srv.client.head(&dl_url).send().await.unwrap();
                    assert_eq!(head_resp.status(), StatusCode::OK);
                    assert_eq!(
                        head_resp
                            .headers()
                            .get(ACCEPT_RANGES)
                            .and_then(|v| v.to_str().ok()),
                        Some("bytes")
                    );
                    let mid = raw_bytes.len() / 2;
                    let part1 = srv
                        .client
                        .get(&dl_url)
                        .header(RANGE, format!("bytes=0-{}", mid - 1))
                        .send()
                        .await
                        .unwrap();
                    assert_eq!(part1.status(), StatusCode::PARTIAL_CONTENT);
                    let part2 = srv
                        .client
                        .get(&dl_url)
                        .header(RANGE, format!("bytes={}-{}", mid, raw_bytes.len() - 1))
                        .send()
                        .await
                        .unwrap();
                    assert_eq!(part2.status(), StatusCode::PARTIAL_CONTENT);
                    let mut reassembled = part1.bytes().await.unwrap().to_vec();
                    reassembled.extend_from_slice(&part2.bytes().await.unwrap());
                    assert_eq!(reassembled, raw_bytes.as_ref());
                }
                "tar.gz" => {
                    let entries = parse_tar_gz_entries(&raw_bytes);
                    assert_eq!(entries.len(), 2);
                    assert_eq!(entries.get(&expected_txt_path), Some(&text_payload));
                    assert_eq!(entries.get(&expected_bin_path), Some(&bin_payload));
                }
                _ => unreachable!(),
            }
        }
    }
}

#[tokio::test]
async fn test_archive_token_lifecycle_router_isolation_ttl_eviction_and_mid_stream_error() {
    // Router-scoped isolation: token from server A is 404 on server B.
    let srv_a = DownloadTestServer::start_with_archive_config(Duration::from_millis(200), 2).await;
    let srv_b = DownloadTestServer::start_with_archive_config(Duration::from_secs(60), 2).await;

    let file_a = srv_a.media_root.join("alpha.txt");
    std::fs::write(&file_a, b"alpha-data").unwrap();

    let prep_a = srv_a
        .client
        .post(srv_a.url("/api/fm/download-archive/prepare"))
        .json(&json!({
            "medium": "local",
            "item_ids": [file_a.to_string_lossy()],
            "format": "zip"
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(prep_a.status(), StatusCode::OK);
    let tok_a = prep_a.json::<Value>().await.unwrap()["token"]
        .as_str()
        .unwrap()
        .to_string();

    let cross_router = srv_b
        .client
        .get(srv_b.url(&format!("/api/fm/download-archive/{}", tok_a)))
        .send()
        .await
        .unwrap();
    assert_eq!(cross_router.status(), StatusCode::NOT_FOUND);

    // Immediately downloading on server A succeeds; after generous TTL slack it expires with 404.
    let ok_before_ttl = srv_a
        .client
        .get(srv_a.url(&format!("/api/fm/download-archive/{}", tok_a)))
        .send()
        .await
        .unwrap();
    assert_eq!(ok_before_ttl.status(), StatusCode::OK);
    let _ = ok_before_ttl.bytes().await.unwrap();

    tokio::time::sleep(Duration::from_millis(550)).await;

    let expired = srv_a
        .client
        .get(srv_a.url(&format!("/api/fm/download-archive/{}", tok_a)))
        .send()
        .await
        .unwrap();
    assert_eq!(expired.status(), StatusCode::NOT_FOUND);

    // Capacity-cap eviction on server B (capacity = 2): T1, T2, T3 -> T1 evicted (404), T2 & T3 valid (200).
    let file_b = srv_b.media_root.join("beta.txt");
    std::fs::write(&file_b, b"beta-data").unwrap();
    let mut tokens = Vec::new();
    for _ in 0..3 {
        let resp = srv_b
            .client
            .post(srv_b.url("/api/fm/download-archive/prepare"))
            .json(&json!({
                "medium": "local",
                "item_ids": [file_b.to_string_lossy()],
                "format": "zip"
            }))
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        tokens.push(
            resp.json::<Value>().await.unwrap()["token"]
                .as_str()
                .unwrap()
                .to_string(),
        );
    }

    let r_evicted = srv_b
        .client
        .get(srv_b.url(&format!("/api/fm/download-archive/{}", tokens[0])))
        .send()
        .await
        .unwrap();
    assert_eq!(r_evicted.status(), StatusCode::NOT_FOUND);

    for active_tok in &tokens[1..] {
        let r_ok = srv_b
            .client
            .get(srv_b.url(&format!("/api/fm/download-archive/{}", active_tok)))
            .send()
            .await
            .unwrap();
        assert_eq!(r_ok.status(), StatusCode::OK);
        let parsed = parse_zip_entries(&r_ok.bytes().await.unwrap());
        assert_eq!(
            parsed.get("beta.txt").map(|(_, b)| b.as_slice()),
            Some(b"beta-data".as_slice())
        );
    }

    // Mid-stream cloud error propagation during archive streaming.
    let drv_err = srv_b.seed_cloud_drive("drv_stream_err", "acc_err").await;
    srv_b
        .harness
        .db
        .replace_drive_tree(
            &drv_err,
            &[make_cloud_node(
                "mid_err_node",
                "drv_stream_err",
                "drv_stream_err",
                "broken.txt",
                false,
                1024 * 256,
            )],
        )
        .await
        .unwrap();
    srv_b
        .harness
        .mock
        .set_file_media_mid_stream_error("mid_err_node", vec![b'A'; 4096]);

    let prep_err = srv_b
        .client
        .post(srv_b.url("/api/fm/download-archive/prepare"))
        .json(&json!({
            "medium": "gdrive",
            "drive_id": "drv_stream_err",
            "item_ids": ["mid_err_node"],
            "format": "zip"
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(prep_err.status(), StatusCode::OK);
    let err_url = srv_b.url(
        prep_err.json::<Value>().await.unwrap()["download_url"]
            .as_str()
            .unwrap(),
    );

    let stream_resp = srv_b.client.get(&err_url).send().await.unwrap();
    assert_eq!(stream_resp.status(), StatusCode::OK);
    match stream_resp.bytes().await {
        Err(_) => {}
        Ok(partial) => {
            let eocd_sig = 0x0605_4b50u32.to_le_bytes();
            assert!(
                !partial.windows(4).any(|w| w == eocd_sig),
                "mid-stream error must not emit a valid ZIP EOCD trailer"
            );
        }
    }
}
