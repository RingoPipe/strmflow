use crate::integrations::emby::client::{test_emby_server, EmbyClient};
use crate::integrations::emby::refresh::manual_force_refresh_emby_report;
use crate::integrations::emby::subtitles::sync_external_subtitles_for_events;
use crate::integrations::emby::EmbyManualRefreshOptions;
use crate::integrations::emby_dashboard::proxy_emby_image_variant;
use crate::integrations::IntegrationDispatcher;
use crate::models::{DownstreamChangeEvent, EmbyServerConfig, MediaServerType};
use axum::extract::Request;
use axum::http::StatusCode;
use axum::response::IntoResponse;
use axum::routing::any;
use axum::{Json, Router};
use parking_lot::Mutex;
use serde_json::json;
use std::sync::Arc;
use tokio::net::TcpListener;

#[derive(Debug, Clone)]
struct RecordedReq {
    path: String,
    query: Option<String>,
    token_header: Option<String>,
}

async fn spawn_mock_media_server(
    records: Arc<Mutex<Vec<RecordedReq>>>,
    sync_media_info_hits: Arc<Mutex<usize>>,
) -> (String, tokio::task::JoinHandle<()>) {
    let app = Router::new().fallback(any(move |req: Request| {
        let records = Arc::clone(&records);
        let sync_hits = Arc::clone(&sync_media_info_hits);
        async move {
            let path = req.uri().path().to_string();
            let query = req.uri().query().map(str::to_string);
            let token_header = req
                .headers()
                .get("x-emby-token")
                .and_then(|v| v.to_str().ok())
                .map(str::to_string);
            records.lock().push(RecordedReq {
                path: path.clone(),
                query,
                token_header,
            });
            if path.contains("SyncMediaInfo") {
                *sync_hits.lock() += 1;
            }
            if path.ends_with("/System/Info") {
                return (
                    StatusCode::OK,
                    Json(json!({
                        "ServerName": "MockJF",
                        "Version": "10.10.0",
                        "OperatingSystem": "Linux"
                    })),
                )
                    .into_response();
            }
            if path.ends_with("/Library/VirtualFolders") {
                return (
                    StatusCode::OK,
                    Json(json!([
                        { "Name": "Movies", "ItemId": "lib-1", "Locations": ["/media/movies"] }
                    ])),
                )
                    .into_response();
            }
            if path.contains("/Images/") {
                // Minimal 1x1 PNG bytes
                let png: Vec<u8> = vec![
                    0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49,
                    0x48, 0x44, 0x52, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06,
                    0x00, 0x00, 0x00, 0x1F, 0x15, 0xC4, 0x89,
                ];
                return (StatusCode::OK, [("content-type", "image/png")], png).into_response();
            }
            if path.ends_with("/Items") {
                return (
                    StatusCode::OK,
                    Json(json!({ "Items": [], "TotalRecordCount": 0 })),
                )
                    .into_response();
            }
            (StatusCode::NO_CONTENT, "").into_response()
        }
    }));

    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind mock");
    let addr = listener.local_addr().expect("local addr");
    let handle = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    (format!("http://{}", addr), handle)
}

fn make_server(host: String, server_type: MediaServerType) -> EmbyServerConfig {
    EmbyServerConfig {
        id: "srv-1".to_string(),
        name: "TestServer".to_string(),
        server_type,
        enabled: true,
        host,
        public_host: String::new(),
        api_key: "secret-key-123".to_string(),
        time_delay: 0,
        refresh_on_strm: true,
        refresh_on_metadata: true,
        refresh_on_wash: true,
        sync_subtitles_via_strm_assistant: true,
        path_mappings: Vec::new(),
    }
}

#[test]
fn legacy_emby_server_config_defaults_server_type_to_emby() {
    let raw = json!({
        "id": "emby-legacy",
        "name": "Legacy Emby",
        "enabled": true,
        "host": "http://127.0.0.1:8096",
        "api_key": "k"
    });
    let parsed: EmbyServerConfig = serde_json::from_value(raw).expect("deserialize legacy config");
    assert_eq!(parsed.server_type, MediaServerType::Emby);

    let jf_raw = json!({
        "id": "jf-1",
        "name": "Jellyfin",
        "server_type": "jellyfin",
        "enabled": true,
        "host": "http://127.0.0.1:8096/jellyfin",
        "api_key": "k"
    });
    let jf: EmbyServerConfig = serde_json::from_value(jf_raw).expect("deserialize jellyfin config");
    assert_eq!(jf.server_type, MediaServerType::Jellyfin);
}

#[tokio::test]
async fn jellyfin_client_strips_emby_prefix_preserves_custom_base_and_uses_header_auth() {
    let records = Arc::new(Mutex::new(Vec::new()));
    let sync_hits = Arc::new(Mutex::new(0usize));
    let (base_url, handle) =
        spawn_mock_media_server(Arc::clone(&records), Arc::clone(&sync_hits)).await;
    let dispatcher = IntegrationDispatcher::new().expect("dispatcher");

    let jf_srv = make_server(format!("{}/jellyfin", base_url), MediaServerType::Jellyfin);

    let test_res = test_emby_server(&dispatcher, &jf_srv)
        .await
        .expect("jellyfin test_emby_server");
    assert_eq!(test_res.server_name, "MockJF");
    assert_eq!(test_res.libraries.len(), 1);

    let client = EmbyClient::from_server(&dispatcher, &jf_srv);
    let (items_resp, _) = client
        .get("/emby/Items", &[("Recursive", "true")], None)
        .await
        .expect("jellyfin Items");
    assert!(items_resp.status().is_success());

    let (upd_resp, _) = client
        .post_json(
            "/emby/Library/Media/Updated",
            &json!({ "Updates": [] }),
            std::time::Duration::from_secs(5),
        )
        .await
        .expect("jellyfin Library/Media/Updated");
    assert!(upd_resp.status().is_success());

    let _ = proxy_emby_image_variant(&dispatcher, &jf_srv, "item-42", "Primary", 320, 80)
        .await
        .expect("jellyfin image proxy");

    let captured = records.lock().clone();
    let paths: Vec<String> = captured.iter().map(|r| r.path.clone()).collect();
    assert!(paths.contains(&"/jellyfin/System/Info".to_string()));
    assert!(paths.contains(&"/jellyfin/Library/VirtualFolders".to_string()));
    assert!(paths.contains(&"/jellyfin/Items".to_string()));
    assert!(paths.contains(&"/jellyfin/Library/Media/Updated".to_string()));
    assert!(paths.contains(&"/jellyfin/Items/item-42/Images/Primary".to_string()));
    assert!(paths.iter().all(|p| !p.contains("/emby/")));

    for req in &captured {
        assert_eq!(req.token_header.as_deref(), Some("secret-key-123"));
        assert!(
            !req.query
                .as_deref()
                .unwrap_or_default()
                .contains("api_key="),
            "Jellyfin request must omit api_key query param: {:?}",
            req
        );
    }

    // Verify Emby keeps /emby prefix and sends both X-Emby-Token and api_key query
    records.lock().clear();
    let emby_srv = make_server(base_url, MediaServerType::Emby);
    let _ = test_emby_server(&dispatcher, &emby_srv)
        .await
        .expect("emby test_emby_server");
    let emby_captured = records.lock().clone();
    assert!(emby_captured.iter().any(|r| r.path == "/emby/System/Info"));
    for req in &emby_captured {
        assert_eq!(req.token_header.as_deref(), Some("secret-key-123"));
        assert!(req
            .query
            .as_deref()
            .unwrap_or_default()
            .contains("api_key=secret-key-123"));
    }

    handle.abort();
}

#[tokio::test]
async fn jellyfin_subtitle_sync_skips_sync_media_info_without_error() {
    let records = Arc::new(Mutex::new(Vec::new()));
    let sync_hits = Arc::new(Mutex::new(0usize));
    let (base_url, handle) =
        spawn_mock_media_server(Arc::clone(&records), Arc::clone(&sync_hits)).await;
    let dispatcher = IntegrationDispatcher::new().expect("dispatcher");
    let jf_srv = make_server(base_url, MediaServerType::Jellyfin);

    let msg = sync_external_subtitles_for_events(
        &dispatcher,
        &jf_srv,
        &[("/media/show/ep01.zh.ass".to_string(), false)],
    )
    .await
    .expect("should return skipped message");
    assert!(msg.contains("跳过"));
    assert_eq!(*sync_hits.lock(), 0);

    let report = manual_force_refresh_emby_report(
        &dispatcher,
        std::slice::from_ref(&jf_srv),
        Some(&jf_srv.id),
        "/media/show/ep01.strm",
        EmbyManualRefreshOptions {
            refresh_mode: Some(crate::integrations::EmbyManualRefreshMode::SubtitlesOnly),
            replace_all_metadata: false,
            replace_all_images: false,
            sync_external_subtitles: true,
            extract_missing_media_info: false,
        },
    )
    .await
    .expect("manual subtitles-only refresh should not fail on Jellyfin");
    assert_eq!(report.failed_count, 0);
    assert!(report.entries.iter().any(|e| e.message.contains("跳过")));
    assert_eq!(*sync_hits.lock(), 0);

    // Also verify notify_emby_changes with subtitle event doesn't hit SyncMediaInfo
    let _ = dispatcher
        .notify_emby_changes(
            &[jf_srv],
            &[DownstreamChangeEvent {
                local_path: "/media/show/ep01.zh.ass".to_string(),
                cloud_rel_path: "show/ep01.zh.ass".to_string(),
                action: "create".to_string(),
                media_kind: "metadata".to_string(),
                is_dir: false,
                file_size: 128,
            }],
            &[],
        )
        .await;
    assert_eq!(*sync_hits.lock(), 0);

    handle.abort();
}

#[test]
fn path_within_any_root_returns_false_when_roots_empty() {
    assert!(!super::path_within_any_root(
        "/data/strm/Movies/A.strm",
        &[]
    ));
}

#[test]
fn sanitize_audit_target_url_strips_userinfo_and_sensitive_query_params() {
    let raw = "https://alice:s3cr3t@cdn.example.com/d/movie.mkv?sign=abc123&token=tok999&api_key=k1&id=42&format=mkv";
    let sanitized = super::sanitize_audit_target_url(raw);
    assert_eq!(
        sanitized,
        "https://cdn.example.com/d/movie.mkv?id=42&format=mkv"
    );

    let only_secret = "http://user:pass@127.0.0.1:5244/d/video.mkv?sign=xyz";
    assert_eq!(
        super::sanitize_audit_target_url(only_secret),
        "http://127.0.0.1:5244/d/video.mkv"
    );
}

#[cfg(unix)]
#[test]
fn symlinked_audit_root_preserves_logical_prefix_for_local_scan_and_mapping() {
    use std::os::unix::fs::symlink;
    use tempfile::TempDir;

    let tmp = TempDir::new().expect("tempdir");
    let real_root = tmp.path().join("real_strm");
    std::fs::create_dir_all(real_root.join("Movies")).expect("create real_strm");
    std::fs::write(
        real_root.join("Movies/Dune.strm"),
        "https://user:pass@cdn.example.com/d/dune.mkv?sign=secret&v=1\n",
    )
    .expect("write strm");

    let link_root = tmp.path().join("link_strm");
    symlink(&real_root, &link_root).expect("create symlink");

    let allowed =
        vec![crate::path_utils::canonicalize_clean(tmp.path()).expect("canonicalize tmp")];
    let scoped =
        super::resolve_confined_audit_roots(std::slice::from_ref(&link_root), None, &allowed);
    assert_eq!(scoped.len(), 1);
    assert_eq!(scoped[0].logical_root, link_root);

    let scan =
        super::scan_local_strms_sync(&scoped, None, &allowed, || Ok(())).expect("scan local strms");
    assert_eq!(scan.valid_strms.len(), 1);
    let expected_logical =
        crate::path_confinement::path_to_display_slash(&link_root.join("Movies/Dune.strm"));
    assert_eq!(scan.valid_strms[0].local_path, expected_logical);
    assert!(super::path_within_any_root(&expected_logical, &scoped));

    let canonical_item = crate::path_confinement::path_to_display_slash(
        &scoped[0].canonical_root.join("Movies/Dune.strm"),
    );
    assert!(super::path_within_any_root(&canonical_item, &scoped));
    assert_eq!(
        super::normalize_to_logical_root(&canonical_item, &scoped),
        crate::path_utils::norm_slash_path(&expected_logical)
    );
}

#[test]
fn local_scan_classifies_strm_variants_ignores_non_strm_and_honors_cancellation() {
    use tempfile::TempDir;

    let tmp = TempDir::new().expect("tempdir");
    let root_dir = tmp.path().join("media");
    std::fs::create_dir_all(&root_dir).expect("create root");
    std::fs::write(
        root_dir.join("http.strm"),
        "\n  https://example.com/v.mkv \n",
    )
    .unwrap();
    std::fs::write(root_dir.join("local.strm"), "/mnt/video/movie.mkv\n").unwrap();
    std::fs::write(root_dir.join("win.strm"), "D:\\Movies\\film.mkv\n").unwrap();
    std::fs::write(root_dir.join("smb.strm"), "smb://nas.local/share/a.mkv\n").unwrap();
    std::fs::write(root_dir.join("empty.strm"), "   \n\t  ").unwrap();
    std::fs::write(root_dir.join("bad_http.strm"), "http://:bad-url\n").unwrap();
    std::fs::write(root_dir.join("bad_rel.strm"), "relative/no-root.mkv\n").unwrap();
    std::fs::write(root_dir.join("bad_utf8.strm"), [0xFFu8, 0xFE, 0xFD]).unwrap();
    std::fs::write(root_dir.join("ignore.nfo"), "<movie/>").unwrap();

    let allowed =
        vec![crate::path_utils::canonicalize_clean(tmp.path()).expect("canonicalize tmp")];
    let file_path = root_dir.join("ignore.nfo");
    let scoped = super::resolve_confined_audit_roots(
        &[
            std::path::PathBuf::from("   "),
            file_path,
            root_dir.clone(),
            root_dir.clone(),
        ],
        None,
        &allowed,
    );
    assert_eq!(
        scoped.len(),
        1,
        "must skip empty, non-dir, and duplicate roots"
    );

    let scan =
        super::scan_local_strms_sync(&scoped, None, &allowed, || Ok(())).expect("scan local strms");
    assert_eq!(scan.valid_strms.len(), 4);
    assert_eq!(scan.invalid_strms.len(), 4);
    assert!(scan
        .valid_strms
        .iter()
        .any(|e| e.http_target_url.as_deref() == Some("https://example.com/v.mkv")));
    assert!(scan.invalid_strms.iter().any(|e| e.reason.contains("为空")));
    assert!(scan
        .invalid_strms
        .iter()
        .any(|e| e.reason.contains("UTF-8")));

    let cancel_err = super::scan_local_strms_sync(&scoped, None, &allowed, || {
        anyhow::bail!("cancelled by user")
    });
    assert!(cancel_err.is_err());

    // Unparseable URL passes through sanitize_audit_target_url unchanged.
    assert_eq!(
        super::sanitize_audit_target_url("not a valid url"),
        "not a valid url"
    );
}

#[tokio::test]
async fn probe_302_enforces_outbound_ssrf_policy_and_handles_status_categories_and_429_abort() {
    use super::probe_302::run_302_probes;
    use super::{AuditProbeCategory, AUDIT_MAX_SAMPLE_LIMIT, AUDIT_MIN_TIMEOUT_MS};
    use axum::routing::head;

    let app = Router::new()
        .route("/ok", head(|| async { StatusCode::FOUND }))
        .route("/broken", head(|| async { StatusCode::NOT_FOUND }))
        .route("/rl", head(|| async { StatusCode::TOO_MANY_REQUESTS }));

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let handle = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    // Strict outbound policy blocks loopback SSRF targets and clamps limit/timeout.
    let strict_disp = IntegrationDispatcher::new().unwrap();
    *strict_disp.outbound_policy.write() = crate::outbound::OutboundPolicy::from_options(true, &[]);
    let (ssrf_summary, ssrf_dead) = run_302_probes(
        &strict_disp,
        vec![("/m/a.strm".to_string(), format!("http://{}/ok", addr))],
        999,
        10,
    )
    .await
    .expect("run probes with strict policy");
    assert_eq!(ssrf_summary.sample_limit, AUDIT_MAX_SAMPLE_LIMIT);
    assert_eq!(ssrf_summary.timeout_ms, AUDIT_MIN_TIMEOUT_MS);
    assert_eq!(ssrf_summary.timeout_or_network_error, 1);
    assert_eq!(ssrf_dead.len(), 1);
    assert!(ssrf_dead[0]
        .error
        .as_deref()
        .unwrap_or_default()
        .contains("SSRF"));

    // With loopback permitted, 302 succeeds, 404 is broken, and consecutive 429s trigger abort.
    let open_disp = IntegrationDispatcher::new().unwrap();
    *open_disp.outbound_policy.write() = crate::outbound::OutboundPolicy::from_options(false, &[]);
    let (summary, dead) = run_302_probes(
        &open_disp,
        vec![
            ("/m/ok.strm".to_string(), format!("http://{}/ok", addr)),
            (
                "/m/broken.strm".to_string(),
                format!("http://{}/broken", addr),
            ),
        ],
        10,
        2000,
    )
    .await
    .expect("run probes with open policy");
    assert_eq!(summary.sampled_count, 2);
    assert_eq!(summary.ok_2xx_3xx, 1);
    assert_eq!(summary.broken_4xx_5xx, 1);
    assert!(!summary.aborted_due_to_429);
    assert_eq!(dead.len(), 1);
    assert_eq!(dead[0].category, AuditProbeCategory::Broken4xx5xx);
    assert_eq!(dead[0].status, Some(404));

    let rl_candidates: Vec<(String, String)> = (0..6)
        .map(|i| (format!("/m/rl{i}.strm"), format!("http://{}/rl", addr)))
        .collect();
    let (rl_summary, _) = run_302_probes(&open_disp, rl_candidates, 10, 2000)
        .await
        .expect("run 429 probes");
    assert!(rl_summary.aborted_due_to_429);

    handle.abort();
}

#[tokio::test]
async fn fetch_server_strm_items_stops_promptly_on_dispatcher_shutdown() {
    use super::server_items::fetch_server_strm_items;
    use axum::routing::get;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;
    use tokio::sync::watch;

    let page_hits = Arc::new(AtomicUsize::new(0));
    let (shutdown_tx, shutdown_rx) = watch::channel(false);
    let page_hits_srv = Arc::clone(&page_hits);

    let app = Router::new().route(
        "/emby/Items",
        get(move || {
            let hits = Arc::clone(&page_hits_srv);
            let tx = shutdown_tx.clone();
            async move {
                let n = hits.fetch_add(1, Ordering::SeqCst);
                if n == 0 {
                    tx.send_replace(true);
                }
                let batch: Vec<serde_json::Value> = (0..500)
                    .map(|i| {
                        json!({
                            "Id": format!("id-{}", i),
                            "Name": format!("Item {}", i),
                            "Path": format!("/media/show/ep{:03}.strm", i)
                        })
                    })
                    .collect();
                Json(json!({
                    "Items": batch,
                    "TotalRecordCount": 2000
                }))
            }
        }),
    );

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let handle = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let dispatcher = IntegrationDispatcher::new()
        .unwrap()
        .with_shutdown_rx(shutdown_rx);
    let srv = make_server(format!("http://{}", addr), MediaServerType::Emby);

    let err = match tokio::time::timeout(
        Duration::from_millis(600),
        fetch_server_strm_items(&dispatcher, &srv, None),
    )
    .await
    .expect("paginated Emby audit should cancel promptly")
    {
        Err(err) => err,
        Ok(items) => panic!("expected cancellation error, got {} items", items.len()),
    };
    assert!(
        err.to_string().contains("已取消"),
        "expected cancellation error, got: {}",
        err
    );
    assert_eq!(
        page_hits.load(Ordering::SeqCst),
        1,
        "audit must stop after page 1 once shutdown is signalled"
    );

    handle.abort();
}

#[tokio::test]
async fn emby_client_redacts_api_key_and_server_test_cancels_stalled_response() {
    use axum::body::Body;
    use axum::routing::get;
    use futures::stream;
    use std::time::Duration;
    use tokio::sync::{watch, Notify};

    let body_started = Arc::new(Notify::new());
    let body_started_srv = Arc::clone(&body_started);
    let app = Router::new().route(
        "/emby/System/Info",
        get(move || {
            let notify = Arc::clone(&body_started_srv);
            async move {
                let body = Body::from_stream(stream::unfold(Some(notify), |state| async move {
                    if let Some(n) = state {
                        n.notify_one();
                        return Some((Ok::<Vec<u8>, std::io::Error>(b"{".to_vec()), None));
                    }
                    std::future::pending::<Option<(Result<Vec<u8>, std::io::Error>, _)>>().await
                }));
                axum::response::Response::builder()
                    .status(StatusCode::OK)
                    .body(body)
                    .unwrap()
            }
        }),
    );

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let handle = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let (shutdown_tx, shutdown_rx) = watch::channel(false);
    let dispatcher = IntegrationDispatcher::new()
        .unwrap()
        .with_shutdown_rx(shutdown_rx);
    let srv = make_server(format!("http://{}", addr), MediaServerType::Emby);

    let client = EmbyClient::from_server(&dispatcher, &srv);
    assert_eq!(
        client.redact_secret("upstream rejected key secret-key-123 in query"),
        "upstream rejected key *** in query"
    );

    let body_wait = Arc::clone(&body_started);
    let canceller = tokio::spawn(async move {
        body_wait.notified().await;
        shutdown_tx.send_replace(true);
    });

    let err = tokio::time::timeout(
        Duration::from_millis(600),
        test_emby_server(&dispatcher, &srv),
    )
    .await
    .expect("stalled Emby System/Info test should cancel promptly")
    .unwrap_err();
    assert!(
        err.to_string().contains("已取消"),
        "expected cancellation error, got: {}",
        err
    );

    canceller.await.unwrap();
    handle.abort();
}
