use axum::{
    body::Bytes,
    extract::{Path as AxumPath, Query, State},
    http::{header, HeaderMap, Method, StatusCode},
    response::IntoResponse,
    routing::{get, post},
    Json, Router,
};
use base64::Engine as _;
use chrono::{Local, TimeZone, Utc};
use hmac::{Hmac, Mac};
use parking_lot::Mutex;
use serde_json::{json, Value};
use sha2::Sha256;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use strmflow::db::Database;
use strmflow::engine::SyncCoordinator;
use strmflow::filemanager::validate_log_dir;
use strmflow::gdrive::{GoogleDriveHub, PoolErrorKind};
use strmflow::integrations::{
    optimize_deep_refresh_paths, optimize_downstream_events, IntegrationDispatcher,
    RcloneRefreshHint,
};
use strmflow::logging::{
    build_http_trace_layer, cleanup_expired_logs_in_dir, clear_log_files_in_dir,
    env_filter_from_log_level, is_strmflow_log_file, sanitize_request_path,
    should_run_log_retention_cleanup, AsyncLogWriter,
};
use strmflow::metrics::{
    dec_active_job, dec_sqlite_active_readers, http_status_class, inc_active_job,
    inc_sqlite_active_readers, install_prometheus_recorder, normalize_http_method,
    pool_error_kind_label, record_gdrive_api_call, record_gdrive_pool_error,
    record_gdrive_rate_slot_wait, record_gdrive_retry, record_http_request,
    record_sqlite_reader_wait, record_sqlite_writer_wait, record_sync_incremental_overflow,
    record_sync_run, record_workflow_run, refresh_scrape_gauges, set_pending_approval_batches,
};
use strmflow::models::{
    AlistTarget, AppConfig, CustomMessageNotifyConfig, DownstreamChangeEvent, EmbyServerConfig,
    LoggingConfig, OutboundWebhookConfig, PathRule, RcloneTarget, RegexMappingRule,
    SyncExecutionStats, WeChatChannelConfig, WebhookFormat,
};
use tempfile::TempDir;
use tower::ServiceExt;
use tracing_subscriber::layer::SubscriberExt;

// ---------------------------------------------------------------------------
// Shared Helpers & Local Mock HTTP Server Utilities
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
struct CapturedRequest {
    method: String,
    path: String,
    query: HashMap<String, String>,
    headers: HashMap<String, String>,
    body: Vec<u8>,
}

impl CapturedRequest {
    fn json_body(&self) -> Value {
        serde_json::from_slice(&self.body).expect("captured request body should be valid JSON")
    }
}

async fn spawn_axum_server(app: Router) -> (String, tokio::task::JoinHandle<()>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind local mock listener");
    let addr = listener.local_addr().expect("mock listener local_addr");
    let handle = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    (format!("http://{}", addr), handle)
}

fn headers_to_map(headers: &HeaderMap) -> HashMap<String, String> {
    headers
        .iter()
        .filter_map(|(k, v)| {
            v.to_str()
                .ok()
                .map(|val| (k.as_str().to_ascii_lowercase(), val.to_string()))
        })
        .collect()
}

fn make_event(
    action: &str,
    media_kind: &str,
    is_dir: bool,
    cloud_rel_path: &str,
    local_path: &str,
    file_size: i64,
) -> DownstreamChangeEvent {
    DownstreamChangeEvent {
        action: action.to_string(),
        media_kind: media_kind.to_string(),
        is_dir,
        cloud_rel_path: cloud_rel_path.to_string(),
        local_path: local_path.to_string(),
        file_size,
    }
}

fn make_coordinator(temp_dir: &TempDir, allowed_roots: Vec<std::path::PathBuf>) -> SyncCoordinator {
    let db_path = temp_dir.path().join("data").join("strmflow_test.db");
    std::fs::create_dir_all(db_path.parent().unwrap()).expect("create db dir");
    let db = Database::open(&db_path).expect("open sqlite db");
    let gdrive =
        GoogleDriveHub::new_with_base_urls("", 100.0, "http://127.0.0.1:1", "http://127.0.0.1:1")
            .expect("create GoogleDriveHub");
    let dispatcher = IntegrationDispatcher::new().expect("create IntegrationDispatcher");
    SyncCoordinator::new(db, gdrive, dispatcher).with_allowed_local_roots(allowed_roots)
}

// ===========================================================================
// 1. Path Mapping, Event Optimization & Refresh Planning
// ===========================================================================

#[test]
fn test_path_mapping_prefix_regex_and_combined_rules() {
    let prefix_rules = vec![
        PathRule {
            from_prefix: "/strm/movies".to_string(),
            to_prefix: "/media/movies/".to_string(),
        },
        PathRule {
            from_prefix: "/strm/tv".to_string(),
            to_prefix: "/media/tv".to_string(),
        },
    ];
    assert_eq!(
        IntegrationDispatcher::apply_prefix_rules(
            r"\strm\movies\Inception\movie.strm",
            &prefix_rules
        ),
        "/media/movies/Inception/movie.strm"
    );
    assert_eq!(
        IntegrationDispatcher::apply_prefix_rules("/unmatched/path/file.strm", &prefix_rules),
        "/unmatched/path/file.strm"
    );

    let shared_regex = vec![
        RegexMappingRule {
            regex: r"^/cloud/driveA/".to_string(),
            replacement: "/mnt/gd_a/".to_string(),
        },
        // Invalid regex should be safely ignored without panicking.
        RegexMappingRule {
            regex: r"[unclosed".to_string(),
            replacement: "/broken/".to_string(),
        },
    ];
    let own_regex = vec![RegexMappingRule {
        regex: r"^/mnt/gd_a/Anime/".to_string(),
        replacement: "/media/anime/".to_string(),
    }];

    let (mapped, matched) = IntegrationDispatcher::apply_combined_mappings(
        r"\cloud\driveA\Anime\Frieren\E01.mkv",
        &shared_regex,
        &own_regex,
        &prefix_rules,
    );
    assert!(matched);
    assert_eq!(mapped, "/media/anime/Frieren/E01.mkv");

    let (unmapped, matched_none) = IntegrationDispatcher::apply_combined_mappings(
        "/cloud/driveB/Other/file.mkv",
        &shared_regex,
        &own_regex,
        &prefix_rules,
    );
    assert!(!matched_none);
    assert_eq!(unmapped, "/cloud/driveB/Other/file.mkv");

    // Title normalization & poster content-type validation
    assert_eq!(
        IntegrationDispatcher::normalize_media_title_key(
            "  【Frieren: Beyond Journey's End】 (2023) "
        ),
        "frierenbeyondjourney'send"
    );
    assert_eq!(
        IntegrationDispatcher::validate_poster_content_type(Some("image/jpeg; charset=binary"))
            .unwrap(),
        "image/jpeg"
    );
    assert_eq!(
        IntegrationDispatcher::validate_poster_content_type(Some("IMAGE/WEBP")).unwrap(),
        "image/webp"
    );
    assert!(IntegrationDispatcher::validate_poster_content_type(None).is_err());
    assert!(IntegrationDispatcher::validate_poster_content_type(Some("text/html")).is_err());
    assert!(IntegrationDispatcher::validate_poster_content_type(Some("image/svg+xml")).is_err());
}

#[test]
fn test_optimize_downstream_events_coalescing_ordering_and_protections() {
    let protected_roots = vec!["/strm/TV".to_string()];

    let events = vec![
        // 3 creates under a non-protected show season folder -> should collapse into 1 folder create
        make_event(
            "create",
            "strm",
            false,
            "/TV/ShowA/S01/E01.mkv",
            "/strm/TV/ShowA/S01/E01.strm",
            100,
        ),
        make_event(
            "create",
            "strm",
            false,
            "/TV/ShowA/S01/E02.mkv",
            "/strm/TV/ShowA/S01/E02.strm",
            100,
        ),
        make_event(
            "create",
            "strm",
            false,
            "/TV/ShowA/S01/E03.mkv",
            "/strm/TV/ShowA/S01/E03.strm",
            100,
        ),
        // Sibling metadata create in same dir -> suppressed because strm/folder activity exists
        make_event(
            "create",
            "metadata",
            false,
            "/TV/ShowA/S01/E01.nfo",
            "/strm/TV/ShowA/S01/E01.nfo",
            5,
        ),
        // Exact duplicate create (Windows backslash variant) -> deduplicated
        make_event(
            "create",
            "strm",
            false,
            "/TV/ShowA/S01/E01.mkv",
            r"\strm\TV\ShowA\S01\E01.strm",
            100,
        ),
        // 3 creates directly under protected root `/strm/TV` -> MUST NOT collapse into `/strm/TV`
        make_event(
            "create",
            "strm",
            false,
            "/TV/Movie1.mkv",
            "/strm/TV/Movie1.strm",
            100,
        ),
        make_event(
            "create",
            "strm",
            false,
            "/TV/Movie2.mkv",
            "/strm/TV/Movie2.strm",
            100,
        ),
        make_event(
            "create",
            "strm",
            false,
            "/TV/Movie3.mkv",
            "/strm/TV/Movie3.strm",
            100,
        ),
        // Ancestor folder delete + child file delete -> child pruned
        make_event(
            "delete",
            "folder",
            true,
            "/TV/OldShow",
            "/strm/TV/OldShow",
            0,
        ),
        make_event(
            "delete",
            "strm",
            false,
            "/TV/OldShow/E01.mkv",
            "/strm/TV/OldShow/E01.strm",
            100,
        ),
        // 3 individual file deletes in same folder -> MUST NEVER collapse into parent folder delete
        make_event(
            "delete",
            "strm",
            false,
            "/TV/ShowB/E01.mkv",
            "/strm/TV/ShowB/E01.strm",
            100,
        ),
        make_event(
            "delete",
            "strm",
            false,
            "/TV/ShowB/E02.mkv",
            "/strm/TV/ShowB/E02.strm",
            100,
        ),
        make_event(
            "delete",
            "strm",
            false,
            "/TV/ShowB/E03.mkv",
            "/strm/TV/ShowB/E03.strm",
            100,
        ),
        // Upgrade event -> placed after deletes and creates
        make_event(
            "wash_upgrade",
            "strm",
            false,
            "/TV/ShowC/E01.mkv",
            "/strm/TV/ShowC/E01.strm",
            200,
        ),
    ];

    let optimized = optimize_downstream_events(&events, &protected_roots);

    // Ordering check: all deletes first, then creates, then wash_upgrade
    let actions: Vec<&str> = optimized.iter().map(|e| e.action.as_str()).collect();
    let first_create = actions.iter().position(|&a| a == "create").unwrap();
    let first_upgrade = actions.iter().position(|&a| a == "wash_upgrade").unwrap();
    assert!(actions[..first_create].iter().all(|&a| a == "delete"));
    assert!(actions[first_create..first_upgrade]
        .iter()
        .all(|&a| a == "create"));
    assert!(actions[first_upgrade..]
        .iter()
        .all(|&a| a == "wash_upgrade"));

    // OldShow child delete pruned; 3 individual ShowB deletes preserved without parent collapse
    assert!(optimized
        .iter()
        .any(|e| e.action == "delete" && e.local_path == "/strm/TV/OldShow" && e.is_dir));
    assert!(!optimized
        .iter()
        .any(|e| e.local_path == "/strm/TV/OldShow/E01.strm"));
    assert_eq!(
        optimized
            .iter()
            .filter(|e| e.action == "delete" && e.local_path.starts_with("/strm/TV/ShowB/"))
            .count(),
        3
    );
    assert!(!optimized
        .iter()
        .any(|e| e.action == "delete" && e.local_path == "/strm/TV/ShowB"));

    // ShowA/S01 collapsed into single folder create; sibling metadata suppressed
    assert!(optimized.iter().any(|e| {
        e.action == "create"
            && e.is_dir
            && e.media_kind == "folder"
            && e.local_path == "/strm/TV/ShowA/S01"
            && e.cloud_rel_path == "/TV/ShowA/S01"
    }));
    assert!(!optimized
        .iter()
        .any(|e| e.local_path.starts_with("/strm/TV/ShowA/S01/")));

    // Protected root `/strm/TV` did NOT collapse the 3 direct Movie*.strm creates
    assert_eq!(
        optimized
            .iter()
            .filter(|e| e.action == "create" && e.local_path.starts_with("/strm/TV/Movie"))
            .count(),
        3
    );
    assert!(!optimized
        .iter()
        .any(|e| e.action == "create" && e.local_path == "/strm/TV"));
}

#[test]
fn test_optimize_deep_refresh_paths_and_rclone_alist_planning() {
    let paths: HashSet<String> = [
        "/media/TV/ShowA/S01/E01.strm",
        "/media/TV/ShowA/S01/E02.strm",
        "/media/TV/ShowA/S01/E03.strm",
        "/media/TV/ShowA/S01/Extra/clip.strm",
        "/media/Protected/A.strm",
        "/media/Protected/B.strm",
        "/media/Protected/C.strm",
    ]
    .into_iter()
    .map(String::from)
    .collect();

    let deep = optimize_deep_refresh_paths(&paths, &["/media/Protected".to_string()]);
    assert!(deep.contains(&"/media/TV/ShowA/S01".to_string()));
    assert!(!deep.iter().any(|p| p.starts_with("/media/TV/ShowA/S01/")));
    assert_eq!(
        deep.iter()
            .filter(|p| p.starts_with("/media/Protected/"))
            .count(),
        3
    );

    // Rclone planning: multi-drive mapping safety + depth-based recursion
    let rclone_target = RcloneTarget {
        id: "rc1".to_string(),
        name: "RC1".to_string(),
        enabled: true,
        host: "http://127.0.0.1:5572".to_string(),
        endpoint: "/vfs/refresh".to_string(),
        username: String::new(),
        password: String::new(),
        clear_password: false,
        timeout_seconds: 30,
        wait_sync: true,
        mappings: vec![PathRule {
            from_prefix: "/DriveA/".to_string(),
            to_prefix: "/".to_string(),
        }],
        regex_mappings: Vec::new(),
    };
    let hints = vec![
        // Foreign drive path -> skipped because target has mapping rules
        RcloneRefreshHint {
            path: "/DriveB/Movie/test.mkv".to_string(),
            is_dir: false,
            is_deleted: false,
        },
        // Shallow top-level dir -> non-recursive
        RcloneRefreshHint {
            path: "/DriveA/Anime".to_string(),
            is_dir: true,
            is_deleted: false,
        },
        // Nested dir (depth >= 2) -> recursive, and covers its descendants
        RcloneRefreshHint {
            path: "/DriveA/Anime/Frieren".to_string(),
            is_dir: true,
            is_deleted: false,
        },
        RcloneRefreshHint {
            path: "/DriveA/Anime/Frieren/S01/E01.mkv".to_string(),
            is_dir: false,
            is_deleted: false,
        },
    ];
    let planned_rc = IntegrationDispatcher::plan_rclone_refreshes(&[], &rclone_target, &hints);
    assert!(planned_rc.contains(&("Anime/Frieren".to_string(), true)));
    assert!(planned_rc.contains(&("Anime".to_string(), false)));
    assert!(!planned_rc.iter().any(|(d, _)| d.contains("DriveB")));
    assert!(!planned_rc.iter().any(|(d, _)| d == "Anime/Frieren/S01"));

    // AList planning: multi-drive mapping safety + directory deduplication
    let alist_target = AlistTarget {
        id: "al1".to_string(),
        name: "AL1".to_string(),
        enabled: true,
        host: "http://127.0.0.1:5244".to_string(),
        token: "tok".to_string(),
        timeout_seconds: 30,
        mappings: vec![PathRule {
            from_prefix: "/DriveA".to_string(),
            to_prefix: "/gd".to_string(),
        }],
        regex_mappings: Vec::new(),
    };
    let planned_al = IntegrationDispatcher::plan_alist_refreshes(
        &alist_target,
        &[
            ("/DriveA/Movies/Matrix/Matrix.mkv".to_string(), false),
            ("/DriveA/Movies/Matrix".to_string(), true),
            ("/DriveB/Ignored/file.mkv".to_string(), false),
        ],
    );
    assert_eq!(
        planned_al,
        vec!["/gd/Movies".to_string(), "/gd/Movies/Matrix".to_string()]
    );
}

// ===========================================================================
// 2. Concurrent HTTP Dispatchers (Emby, Rclone, AList, Webhook, Alerts)
// ===========================================================================

#[tokio::test]
async fn test_emby_dispatcher_notify_manual_refresh_dashboard_poster_and_partial_failure() {
    let ok_requests = Arc::new(Mutex::new(Vec::<CapturedRequest>::new()));
    let ok_state = ok_requests.clone();

    let ok_app = Router::new()
        .route(
            "/emby/System/Info",
            get(
                |State(st): State<Arc<Mutex<Vec<CapturedRequest>>>>,
                 Query(q): Query<HashMap<String, String>>,
                 headers: HeaderMap| async move {
                    st.lock().push(CapturedRequest {
                        method: "GET".into(),
                        path: "/emby/System/Info".into(),
                        query: q,
                        headers: headers_to_map(&headers),
                        body: Vec::new(),
                    });
                    Json(json!({
                        "Id": "srv_uid_001",
                        "ServerName": "MockEmby",
                        "Version": "4.8.10",
                        "OperatingSystemDisplayName": "Linux"
                    }))
                },
            ),
        )
        .route(
            "/emby/Items/Counts",
            get(|| async {
                Json(json!({
                    "MovieCount": 12,
                    "SeriesCount": 5,
                    "EpisodeCount": 88
                }))
            }),
        )
        .route(
            "/emby/Library/VirtualFolders",
            get(|| async {
                Json(json!([
                    {
                        "Name": "Anime",
                        "ItemId": "lib_1",
                        "Locations": ["/media/anime"]
                    }
                ]))
            }),
        )
        .route(
            "/emby/Library/Media/Updated",
            post(
                |State(st): State<Arc<Mutex<Vec<CapturedRequest>>>>,
                 Query(q): Query<HashMap<String, String>>,
                 headers: HeaderMap,
                 body: Bytes| async move {
                    st.lock().push(CapturedRequest {
                        method: "POST".into(),
                        path: "/emby/Library/Media/Updated".into(),
                        query: q,
                        headers: headers_to_map(&headers),
                        body: body.to_vec(),
                    });
                    StatusCode::NO_CONTENT
                },
            ),
        )
        .route(
            "/emby/Items",
            get(
                |State(st): State<Arc<Mutex<Vec<CapturedRequest>>>>,
                 Query(q): Query<HashMap<String, String>>,
                 headers: HeaderMap| async move {
                    let path_q = q.get("Path").cloned().unwrap_or_default();
                    st.lock().push(CapturedRequest {
                        method: "GET".into(),
                        path: "/emby/Items".into(),
                        query: q,
                        headers: headers_to_map(&headers),
                        body: Vec::new(),
                    });
                    if path_q == "/media/anime/MissingShow" {
                        Json(json!({ "Items": [] }))
                    } else {
                        Json(json!({
                            "Items": [
                                {
                                    "Id": "item_42",
                                    "Name": "Frieren (2023)",
                                    "Type": "Series",
                                    "ProductionYear": 2023,
                                    "CommunityRating": 9.1,
                                    "RecursiveItemCount": 28,
                                    "DateCreated": "2026-01-01T00:00:00Z",
                                    "ImageTags": { "Primary": "tag123" },
                                    "Path": "/media/anime/Frieren"
                                }
                            ]
                        }))
                    }
                },
            ),
        )
        .route(
            "/emby/Items/:id/Refresh",
            post(
                |State(st): State<Arc<Mutex<Vec<CapturedRequest>>>>,
                 AxumPath(id): AxumPath<String>,
                 Query(q): Query<HashMap<String, String>>,
                 headers: HeaderMap| async move {
                    st.lock().push(CapturedRequest {
                        method: "POST".into(),
                        path: format!("/emby/Items/{}/Refresh", id),
                        query: q,
                        headers: headers_to_map(&headers),
                        body: Vec::new(),
                    });
                    StatusCode::NO_CONTENT
                },
            ),
        )
        .route(
            "/emby/Items/:id/Images/Primary",
            get(|AxumPath(id): AxumPath<String>| async move {
                if id == "bad_ctype" {
                    (
                        StatusCode::OK,
                        [(header::CONTENT_TYPE, "text/html")],
                        b"<html>not an image</html>".to_vec(),
                    )
                        .into_response()
                } else {
                    (
                        StatusCode::OK,
                        [(header::CONTENT_TYPE, "image/png")],
                        vec![0x89, b'P', b'N', b'G'],
                    )
                        .into_response()
                }
            }),
        )
        .with_state(ok_state);

    let fail_app = Router::new().fallback(|| async { (StatusCode::INTERNAL_SERVER_ERROR, "boom") });

    let (ok_base, ok_handle) = spawn_axum_server(ok_app).await;
    let (fail_base, fail_handle) = spawn_axum_server(fail_app).await;

    let dispatcher = IntegrationDispatcher::new().unwrap();
    let srv_ok = EmbyServerConfig {
        id: "emby-ok".to_string(),
        name: "EmbyOK".to_string(),
        enabled: true,
        host: ok_base.clone(),
        public_host: String::new(),
        api_key: "secret_emby_key".to_string(),
        time_delay: 0,
        refresh_on_strm: true,
        refresh_on_metadata: true,
        refresh_on_wash: true,
        path_mappings: vec![PathRule {
            from_prefix: "/strm".to_string(),
            to_prefix: "/media".to_string(),
        }],
    };
    let srv_fail = EmbyServerConfig {
        id: "emby-fail".to_string(),
        name: "EmbyFail".to_string(),
        host: fail_base,
        ..srv_ok.clone()
    };
    let srv_blocked = EmbyServerConfig {
        id: "emby-blocked".to_string(),
        name: "EmbyBlocked".to_string(),
        host: "http://169.254.169.254".to_string(),
        ..srv_ok.clone()
    };

    // 1) test_emby_server success & failure
    let info = dispatcher.test_emby_server(&srv_ok).await.unwrap();
    assert_eq!(info.server_name, "MockEmby");
    assert_eq!(info.version, "4.8.10");
    assert_eq!(info.libraries.len(), 1);
    assert!(dispatcher.test_emby_server(&srv_fail).await.is_err());

    // 2) Concurrent notify_emby_changes with partial-failure isolation
    ok_requests.lock().clear();
    let events = vec![
        make_event(
            "create",
            "strm",
            false,
            "/anime/Frieren/E01.mkv",
            "/strm/anime/Frieren/E01.strm",
            100,
        ),
        make_event(
            "wash_upgrade",
            "strm",
            false,
            "/anime/Frieren/E02.mkv",
            "/strm/anime/Frieren/E02.strm",
            200,
        ),
    ];
    let logs = dispatcher
        .notify_emby_changes(
            &[srv_ok.clone(), srv_fail.clone(), srv_blocked.clone()],
            &events,
            &[],
        )
        .await;

    assert!(logs.iter().any(|l| l.contains("Emby [EmbyOK] 已通知扫库")));
    assert!(logs
        .iter()
        .any(|l| l.contains("Emby [EmbyOK] 深度刷新成功 ItemId=[item_42]")));
    assert!(logs.iter().any(|l| l.contains("Emby [EmbyFail] HTTP 500")));
    assert!(logs
        .iter()
        .any(|l| l.contains("Emby [EmbyBlocked] URL 校验失败")));

    // Verify request payload & api_key query param on healthy server
    let recorded = ok_requests.lock().clone();
    let updated_req = recorded
        .iter()
        .find(|r| r.path == "/emby/Library/Media/Updated")
        .expect("expected /emby/Library/Media/Updated request");
    assert_eq!(
        updated_req.query.get("api_key").map(String::as_str),
        Some("secret_emby_key")
    );
    let updates = updated_req.json_body()["Updates"]
        .as_array()
        .unwrap()
        .clone();
    assert_eq!(updates.len(), 2);
    assert_eq!(updates[0]["Path"], "/media/anime/Frieren/E01.strm");
    assert_eq!(updates[0]["UpdateType"], "Created");
    assert_eq!(updates[1]["Path"], "/media/anime/Frieren/E02.strm");
    assert_eq!(updates[1]["UpdateType"], "Modified");

    let refresh_req = recorded
        .iter()
        .find(|r| r.path == "/emby/Items/item_42/Refresh")
        .expect("expected deep refresh request");
    assert_eq!(
        refresh_req
            .query
            .get("ReplaceAllImages")
            .map(String::as_str),
        Some("true")
    );

    // 3) manual_force_refresh_emby: ItemId hit + fallback to /Library/Media/Updated
    let manual_hit = dispatcher
        .manual_force_refresh_emby(
            std::slice::from_ref(&srv_ok),
            Some("emby-ok"),
            "/strm/anime/Frieren",
            true,
            true,
        )
        .await
        .unwrap();
    assert!(manual_hit[0].contains("ItemId=[item_42]"));

    let manual_fallback = dispatcher
        .manual_force_refresh_emby(
            std::slice::from_ref(&srv_ok),
            Some("emby-ok"),
            "/strm/anime/MissingShow",
            false,
            false,
        )
        .await
        .unwrap();
    assert!(manual_fallback[0].contains("/Library/Media/Updated"));

    // 4) Dashboard snapshot & poster proxy validation
    let (summaries, posters, title_map) = dispatcher
        .fetch_emby_dashboard_snapshot(&[srv_ok.clone(), srv_fail.clone()], 10)
        .await;
    assert_eq!(summaries.len(), 1);
    assert_eq!(summaries[0].movie_count, 12);
    assert_eq!(posters.len(), 1);
    assert_eq!(posters[0].library_name, "Anime");
    assert!(title_map.contains_key("frieren"));

    let (bytes, ctype) = dispatcher
        .proxy_emby_poster(&srv_ok, "item_42")
        .await
        .unwrap();
    assert_eq!(ctype, "image/png");
    assert_eq!(bytes, vec![0x89, b'P', b'N', b'G']);
    assert!(dispatcher
        .proxy_emby_poster(&srv_ok, "bad_ctype")
        .await
        .is_err());
    assert!(dispatcher
        .proxy_emby_poster(&srv_ok, "../escape")
        .await
        .is_err());

    ok_handle.abort();
    fail_handle.abort();
}

#[tokio::test]
async fn test_rclone_dispatcher_concurrent_auth_payloads_and_partial_failure() {
    let captured = Arc::new(Mutex::new(Vec::<CapturedRequest>::new()));
    let state = captured.clone();

    let ok_app = Router::new()
        .route(
            "/vfs/refresh",
            post(
                |State(st): State<Arc<Mutex<Vec<CapturedRequest>>>>,
                 Query(q): Query<HashMap<String, String>>,
                 headers: HeaderMap,
                 body: Bytes| async move {
                    st.lock().push(CapturedRequest {
                        method: "POST".into(),
                        path: "/vfs/refresh".into(),
                        query: q,
                        headers: headers_to_map(&headers),
                        body: body.to_vec(),
                    });
                    Json(json!({ "result": { "": "OK" } }))
                },
            ),
        )
        .route(
            "/rc/noop",
            post(
                |State(st): State<Arc<Mutex<Vec<CapturedRequest>>>>,
                 Query(q): Query<HashMap<String, String>>,
                 headers: HeaderMap,
                 body: Bytes| async move {
                    st.lock().push(CapturedRequest {
                        method: "POST".into(),
                        path: "/rc/noop".into(),
                        query: q,
                        headers: headers_to_map(&headers),
                        body: body.to_vec(),
                    });
                    Json(json!({ "ping": "strmflow" }))
                },
            ),
        )
        .with_state(state);

    let fail_app = Router::new().fallback(|| async { (StatusCode::BAD_GATEWAY, "rclone down") });

    let (ok_base, ok_handle) = spawn_axum_server(ok_app).await;
    let (fail_base, fail_handle) = spawn_axum_server(fail_app).await;

    let dispatcher = IntegrationDispatcher::new().unwrap();
    let rc_sync = RcloneTarget {
        id: "rc-sync".to_string(),
        name: "RCSync".to_string(),
        enabled: true,
        host: ok_base.clone(),
        endpoint: "/vfs/refresh".to_string(),
        username: "rcuser".to_string(),
        password: "rcpassword".to_string(),
        clear_password: false,
        timeout_seconds: 15,
        wait_sync: true,
        mappings: Vec::new(),
        regex_mappings: Vec::new(),
    };
    let rc_async = RcloneTarget {
        id: "rc-async".to_string(),
        name: "RCAsync".to_string(),
        wait_sync: false,
        ..rc_sync.clone()
    };
    let rc_fail = RcloneTarget {
        id: "rc-fail".to_string(),
        name: "RCFail".to_string(),
        host: fail_base,
        ..rc_sync.clone()
    };
    let rc_blocked = RcloneTarget {
        id: "rc-blocked".to_string(),
        name: "RCBlocked".to_string(),
        host: "http://169.254.169.254".to_string(),
        ..rc_sync.clone()
    };

    let hints = vec![RcloneRefreshHint {
        path: "/TV/ShowA/S01/E01.mkv".to_string(),
        is_dir: false,
        is_deleted: false,
    }];

    let logs = dispatcher
        .notify_rclone(
            &[],
            &[rc_sync.clone(), rc_async, rc_fail.clone(), rc_blocked],
            &hints,
            false,
        )
        .await;

    assert!(logs
        .iter()
        .any(|l| l.contains("Rclone [RCSync] 刷新成功") && l.contains("sync=true")));
    assert!(logs
        .iter()
        .any(|l| l.contains("Rclone [RCAsync] 刷新成功") && l.contains("sync=false")));
    assert!(logs.iter().any(|l| l.contains("Rclone [RCFail] HTTP 502")));
    assert!(logs
        .iter()
        .any(|l| l.contains("Rclone [RCBlocked] URL 校验失败")));

    // Verify Basic Auth header & `_async=true` on async target
    let expected_auth = format!(
        "Basic {}",
        base64::engine::general_purpose::STANDARD.encode("rcuser:rcpassword")
    );
    let reqs = captured.lock().clone();
    assert_eq!(reqs.len(), 2);
    for r in &reqs {
        assert_eq!(r.headers.get("authorization"), Some(&expected_auth));
        assert_eq!(r.json_body()["dir"], "TV/ShowA/S01");
        assert_eq!(r.json_body()["recursive"], "false");
    }
    assert!(reqs
        .iter()
        .any(|r| r.query.get("_async").map(String::as_str) == Some("true")));
    assert!(reqs.iter().any(|r| !r.query.contains_key("_async")));

    // Ping & full refresh endpoints
    let ping_msg = dispatcher
        .test_or_full_refresh_rclone(&rc_sync, false)
        .await
        .unwrap();
    assert!(ping_msg.contains("RC 连通正常"));
    let full_logs = dispatcher
        .full_refresh_rclone_targets(&[rc_sync, rc_fail])
        .await;
    assert_eq!(full_logs.len(), 2);
    assert!(full_logs[0].contains("全盘强制刷新"));
    assert!(full_logs[1].contains("失败"));

    ok_handle.abort();
    fail_handle.abort();
}

#[tokio::test]
async fn test_alist_dispatcher_concurrent_auth_payloads_and_partial_failure() {
    let captured = Arc::new(Mutex::new(Vec::<CapturedRequest>::new()));
    let state = captured.clone();

    let ok_app = Router::new()
        .route(
            "/api/fs/list",
            post(
                |State(st): State<Arc<Mutex<Vec<CapturedRequest>>>>,
                 Query(q): Query<HashMap<String, String>>,
                 headers: HeaderMap,
                 body: Bytes| async move {
                    st.lock().push(CapturedRequest {
                        method: "POST".into(),
                        path: "/api/fs/list".into(),
                        query: q,
                        headers: headers_to_map(&headers),
                        body: body.to_vec(),
                    });
                    Json(json!({ "code": 200, "message": "success" }))
                },
            ),
        )
        .route(
            "/api/public/settings",
            get(|| async { Json(json!({ "code": 200, "data": { "version": "v3.40.0" } })) }),
        )
        .with_state(state);

    let fail_app =
        Router::new().fallback(|| async { (StatusCode::SERVICE_UNAVAILABLE, "unavailable") });

    let (ok_base, ok_handle) = spawn_axum_server(ok_app).await;
    let (fail_base, fail_handle) = spawn_axum_server(fail_app).await;

    let dispatcher = IntegrationDispatcher::new().unwrap();
    let al_ok = AlistTarget {
        id: "al-ok".to_string(),
        name: "AlistOK".to_string(),
        enabled: true,
        host: ok_base,
        token: "alist_secret_token".to_string(),
        timeout_seconds: 15,
        mappings: Vec::new(),
        regex_mappings: Vec::new(),
    };
    let al_fail = AlistTarget {
        id: "al-fail".to_string(),
        name: "AlistFail".to_string(),
        host: fail_base,
        ..al_ok.clone()
    };
    let al_blocked = AlistTarget {
        id: "al-blocked".to_string(),
        name: "AlistBlocked".to_string(),
        host: "http://metadata.google.internal".to_string(),
        ..al_ok.clone()
    };

    let test_msg = dispatcher.test_alist(&al_ok).await.unwrap();
    assert!(test_msg.contains("v3.40.0"));
    assert!(dispatcher.test_alist(&al_fail).await.is_err());

    let logs = dispatcher
        .notify_alist(
            &[al_ok, al_fail, al_blocked],
            &[("/Movies/Dune/Dune.mkv".to_string(), false)],
        )
        .await;
    assert!(logs
        .iter()
        .any(|l| l.contains("Alist [AlistOK] 刷新目录缓存 '/Movies/Dune'")));
    assert!(logs
        .iter()
        .any(|l| l.contains("Alist [AlistFail] HTTP 503")));
    assert!(logs
        .iter()
        .any(|l| l.contains("Alist [AlistBlocked] URL 校验失败")));

    let reqs = captured.lock().clone();
    assert_eq!(reqs.len(), 1);
    assert_eq!(
        reqs[0].headers.get("authorization").map(String::as_str),
        Some("alist_secret_token")
    );
    let body = reqs[0].json_body();
    assert_eq!(body["path"], "/Movies/Dune");
    assert_eq!(body["refresh"], true);

    ok_handle.abort();
    fail_handle.abort();
}

#[tokio::test]
async fn test_outbound_webhooks_formats_hmac_chunking_filtering_and_partial_failure() {
    let captured = Arc::new(Mutex::new(Vec::<CapturedRequest>::new()));
    let state = captured.clone();

    let app = Router::new()
        .route(
            "/hook/:name",
            post(
                |State(st): State<Arc<Mutex<Vec<CapturedRequest>>>>,
                 AxumPath(name): AxumPath<String>,
                 Query(q): Query<HashMap<String, String>>,
                 headers: HeaderMap,
                 body: Bytes| async move {
                    let status = if name == "failing" {
                        StatusCode::INTERNAL_SERVER_ERROR
                    } else {
                        StatusCode::OK
                    };
                    st.lock().push(CapturedRequest {
                        method: "POST".into(),
                        path: format!("/hook/{}", name),
                        query: q,
                        headers: headers_to_map(&headers),
                        body: body.to_vec(),
                    });
                    (status, "ack")
                },
            ),
        )
        .with_state(state);

    let (base, handle) = spawn_axum_server(app).await;
    let dispatcher = IntegrationDispatcher::new().unwrap();

    // Verify CloudDrive2 compat payload builder ignores non-create/delete actions
    let only_upgrade = vec![make_event(
        "wash_upgrade",
        "strm",
        false,
        "/a.mkv",
        "/strm/a.strm",
        10,
    )];
    assert!(IntegrationDispatcher::build_clouddrive2_compat_payload(&only_upgrade).is_none());

    let mut custom_headers = HashMap::new();
    custom_headers.insert("X-Custom-Token".to_string(), "tok_999".to_string());

    let native_hook = OutboundWebhookConfig {
        id: "wh-native".to_string(),
        name: "NativeHook".to_string(),
        enabled: true,
        url: format!("{}/hook/native", base),
        timeout_seconds: 15,
        secret: "hmac_super_secret".to_string(),
        clear_secret: false,
        format: WebhookFormat::NativeJson,
        notify_unmatched: false,
        expand_folder_delete: false,
        headers: custom_headers,
        custom_body_template: String::new(),
        path_mappings: vec![PathRule {
            from_prefix: "/DriveA".to_string(),
            to_prefix: "/MappedA".to_string(),
        }],
        regex_mappings: Vec::new(),
    };
    let cd2_hook = OutboundWebhookConfig {
        id: "wh-cd2".to_string(),
        name: "CD2Hook".to_string(),
        enabled: true,
        url: format!("{}/hook/cd2", base),
        timeout_seconds: 15,
        secret: String::new(),
        clear_secret: false,
        format: WebhookFormat::Clouddrive2Compat,
        notify_unmatched: true,
        expand_folder_delete: false,
        headers: HashMap::new(),
        custom_body_template: String::new(),
        path_mappings: Vec::new(),
        regex_mappings: Vec::new(),
    };
    let tpl_hook = OutboundWebhookConfig {
        id: "wh-tpl".to_string(),
        name: "TemplateHook".to_string(),
        enabled: true,
        url: format!("{}/hook/tpl", base),
        timeout_seconds: 15,
        secret: String::new(),
        clear_secret: false,
        format: WebhookFormat::CustomTemplate,
        notify_unmatched: false,
        expand_folder_delete: false,
        headers: HashMap::new(),
        custom_body_template:
            r#"{"act":"{{ACTION}}","p":"{{FILE_PATH}}","sz":{{FILE_SIZE}},"t":"{{TASK_NAME}}"}"#
                .to_string(),
        path_mappings: vec![PathRule {
            from_prefix: "/DriveA".to_string(),
            to_prefix: "/TplA".to_string(),
        }],
        regex_mappings: Vec::new(),
    };
    let failing_hook = OutboundWebhookConfig {
        id: "wh-fail".to_string(),
        name: "FailingHook".to_string(),
        enabled: true,
        url: format!("{}/hook/failing", base),
        timeout_seconds: 15,
        secret: String::new(),
        clear_secret: false,
        format: WebhookFormat::NativeJson,
        notify_unmatched: true,
        expand_folder_delete: false,
        headers: HashMap::new(),
        custom_body_template: String::new(),
        path_mappings: Vec::new(),
        regex_mappings: Vec::new(),
    };
    let blocked_hook = OutboundWebhookConfig {
        id: "wh-blocked".to_string(),
        name: "BlockedHook".to_string(),
        enabled: true,
        url: "http://user:pass@127.0.0.1:9999/hook".to_string(),
        timeout_seconds: 15,
        secret: String::new(),
        clear_secret: false,
        format: WebhookFormat::NativeJson,
        notify_unmatched: true,
        expand_folder_delete: false,
        headers: HashMap::new(),
        custom_body_template: String::new(),
        path_mappings: Vec::new(),
        regex_mappings: Vec::new(),
    };

    // Build 22 distinct events across separate folders (so bulk-create collapse does not merge them)
    let mut events = vec![make_event(
        "create",
        "strm",
        false,
        "/DriveA/Show1/E01.mkv",
        "/strm/Show1/E01.strm",
        1234,
    )];
    for i in 0..21 {
        events.push(make_event(
            "create",
            "strm",
            false,
            &format!("/DriveB/Dir{}/ep.mkv", i),
            &format!("/strm/Dir{}/ep.strm", i),
            500,
        ));
    }

    let logs = dispatcher
        .notify_outbound_webhooks(
            &[native_hook, cd2_hook, tpl_hook, failing_hook, blocked_hook],
            "SyncTask1",
            "drive_01",
            &events,
            &[],
        )
        .await;

    assert!(logs
        .iter()
        .any(|l| l.contains("下游管道 [NativeHook] 投递成功")));
    assert!(logs
        .iter()
        .any(|l| l.contains("下游管道 [CD2Hook] 投递成功 (批次 1/2)")));
    assert!(logs
        .iter()
        .any(|l| l.contains("下游管道 [CD2Hook] 投递成功 (批次 2/2)")));
    assert!(logs
        .iter()
        .any(|l| l.contains("下游管道 [TemplateHook] 投递成功")));
    assert!(logs
        .iter()
        .any(|l| l.contains("下游管道 [FailingHook] HTTP 500")));
    assert!(logs
        .iter()
        .any(|l| l.contains("下游管道 [BlockedHook] URL 校验失败")));

    let reqs = captured.lock().clone();

    // Verify NativeHook HMAC-SHA256 signature, custom header, and notify_unmatched=false filtering
    let native_req = reqs
        .iter()
        .find(|r| r.path == "/hook/native")
        .expect("native webhook request");
    assert_eq!(
        native_req.headers.get("x-custom-token").map(String::as_str),
        Some("tok_999")
    );
    let mut mac = Hmac::<Sha256>::new_from_slice(b"hmac_super_secret").unwrap();
    mac.update(&native_req.body);
    let expected_sig: String = mac
        .finalize()
        .into_bytes()
        .iter()
        .map(|b| format!("{:02x}", b))
        .collect();
    assert_eq!(
        native_req
            .headers
            .get("x-strmflow-signature")
            .map(String::as_str),
        Some(format!("sha256={}", expected_sig).as_str())
    );
    let native_json = native_req.json_body();
    assert_eq!(native_json["task_name"], "SyncTask1");
    assert_eq!(native_json["changes"].as_array().unwrap().len(), 1);
    assert_eq!(
        native_json["changes"][0]["cloud_path"],
        "/MappedA/Show1/E01.mkv"
    );

    // Verify CD2Hook split 22 events into 2 chunks (20 + 2)
    let cd2_reqs: Vec<&CapturedRequest> = reqs.iter().filter(|r| r.path == "/hook/cd2").collect();
    assert_eq!(cd2_reqs.len(), 2);
    let mut chunk_sizes: Vec<usize> = cd2_reqs
        .iter()
        .map(|r| r.json_body()["data"].as_array().unwrap().len())
        .collect();
    chunk_sizes.sort_unstable();
    assert_eq!(
        chunk_sizes,
        vec![2, IntegrationDispatcher::CLOUDDRIVE2_WEBHOOK_CHUNK_SIZE]
    );

    // Verify TemplateHook rendered variables
    let tpl_req = reqs.iter().find(|r| r.path == "/hook/tpl").unwrap();
    let tpl_json = tpl_req.json_body();
    assert_eq!(tpl_json["act"], "create");
    assert_eq!(tpl_json["p"], "/TplA/Show1/E01.mkv");
    assert_eq!(tpl_json["sz"], 1234);
    assert_eq!(tpl_json["t"], "SyncTask1");

    handle.abort();
}

#[tokio::test]
async fn test_alert_channels_wechat_token_cache_retry_custom_notify_and_broadcast() {
    let gettoken_calls = Arc::new(AtomicUsize::new(0));
    let send_calls = Arc::new(AtomicUsize::new(0));
    let captured = Arc::new(Mutex::new(Vec::<CapturedRequest>::new()));

    let gt_counter = gettoken_calls.clone();
    let send_counter = send_calls.clone();
    let cap_state = captured.clone();

    let app = Router::new()
        .route(
            "/cgi-bin/gettoken",
            get({
                let gt_counter = gt_counter.clone();
                let cap_state = cap_state.clone();
                move |Query(q): Query<HashMap<String, String>>, headers: HeaderMap| {
                    let gt_counter = gt_counter.clone();
                    let cap_state = cap_state.clone();
                    async move {
                        let n = gt_counter.fetch_add(1, Ordering::SeqCst) + 1;
                        cap_state.lock().push(CapturedRequest {
                            method: "GET".into(),
                            path: "/cgi-bin/gettoken".into(),
                            query: q,
                            headers: headers_to_map(&headers),
                            body: Vec::new(),
                        });
                        Json(json!({
                            "errcode": 0,
                            "access_token": format!("wc_tok_{}", n),
                            "expires_in": 7200
                        }))
                    }
                }
            }),
        )
        .route(
            "/cgi-bin/message/send",
            post({
                let send_counter = send_counter.clone();
                let cap_state = cap_state.clone();
                move |Query(q): Query<HashMap<String, String>>, headers: HeaderMap, body: Bytes| {
                    let send_counter = send_counter.clone();
                    let cap_state = cap_state.clone();
                    async move {
                        let n = send_counter.fetch_add(1, Ordering::SeqCst) + 1;
                        let tok = q.get("access_token").cloned().unwrap_or_default();
                        cap_state.lock().push(CapturedRequest {
                            method: "POST".into(),
                            path: "/cgi-bin/message/send".into(),
                            query: q,
                            headers: headers_to_map(&headers),
                            body: body.to_vec(),
                        });
                        // Call #2 simulates an expired/revoked cached token (42001) to trigger invalidation + retry
                        if n == 2 && tok == "wc_tok_1" {
                            Json(json!({ "errcode": 42001, "errmsg": "access_token expired" }))
                        } else {
                            Json(json!({ "errcode": 0, "errmsg": "ok" }))
                        }
                    }
                }
            }),
        )
        .route(
            "/cgi-bin/webhook/send",
            post({
                let cap_state = cap_state.clone();
                move |Query(q): Query<HashMap<String, String>>, headers: HeaderMap, body: Bytes| {
                    let cap_state = cap_state.clone();
                    async move {
                        let key = q.get("key").cloned().unwrap_or_default();
                        cap_state.lock().push(CapturedRequest {
                            method: "POST".into(),
                            path: "/cgi-bin/webhook/send".into(),
                            query: q,
                            headers: headers_to_map(&headers),
                            body: body.to_vec(),
                        });
                        if key == "bad_key" {
                            Json(json!({ "errcode": 93000, "errmsg": "invalid webhook url" }))
                        } else {
                            Json(json!({ "errcode": 0, "errmsg": "ok" }))
                        }
                    }
                }
            }),
        )
        .route(
            "/notify/custom",
            post({
                let cap_state = cap_state.clone();
                move |Query(q): Query<HashMap<String, String>>, headers: HeaderMap, body: Bytes| {
                    let cap_state = cap_state.clone();
                    async move {
                        cap_state.lock().push(CapturedRequest {
                            method: "POST".into(),
                            path: "/notify/custom".into(),
                            query: q,
                            headers: headers_to_map(&headers),
                            body: body.to_vec(),
                        });
                        (StatusCode::OK, "ok")
                    }
                }
            })
            .get({
                let cap_state = cap_state.clone();
                move |Query(q): Query<HashMap<String, String>>, headers: HeaderMap| {
                    let cap_state = cap_state.clone();
                    async move {
                        cap_state.lock().push(CapturedRequest {
                            method: "GET".into(),
                            path: "/notify/custom".into(),
                            query: q,
                            headers: headers_to_map(&headers),
                            body: Vec::new(),
                        });
                        (StatusCode::OK, "ok")
                    }
                }
            }),
        );

    let (base, handle) = spawn_axum_server(app).await;
    let dispatcher = IntegrationDispatcher::new().unwrap();

    // 1) format_tree_summary smoke test
    let stats = SyncExecutionStats {
        task_name: "AnimeSync".to_string(),
        mode: "incremental".to_string(),
        duration_ms: 42,
        strm_created: 2,
        strm_deleted: 1,
        ..Default::default()
    };
    let summary = IntegrationDispatcher::format_tree_summary(
        "同步完成",
        &stats,
        &[make_event(
            "create",
            "strm",
            false,
            "/Anime/Frieren/E01.mkv",
            "/strm/Frieren/E01.strm",
            100,
        )],
    );
    assert!(summary.contains("同步完成"));
    assert!(summary.contains("AnimeSync"));
    assert!(summary.contains("Frieren"));
    assert!(summary.contains("E01.strm"));

    // 2) WeChat app mode: token cached on first call, invalidated & refreshed on 42001 retry
    let wc_app = WeChatChannelConfig {
        enabled: true,
        mode: "app".to_string(),
        corpid: "corp_123".to_string(),
        appsecret: "super_secret_app_key".to_string(),
        agentid: "1000009".to_string(),
        touser: "alice".to_string(),
        proxy_url: base.clone(),
        ..Default::default()
    };
    dispatcher.send_wechat(&wc_app, "hello 1").await.unwrap();
    assert_eq!(gettoken_calls.load(Ordering::SeqCst), 1);

    // Second send hits cached token, receives 42001, invalidates cache, fetches wc_tok_2, and succeeds
    dispatcher.send_wechat(&wc_app, "hello 2").await.unwrap();
    assert_eq!(gettoken_calls.load(Ordering::SeqCst), 2);
    assert_eq!(send_calls.load(Ordering::SeqCst), 3);

    // Third send reuses cached wc_tok_2 without calling gettoken again
    dispatcher.send_wechat(&wc_app, "hello 3").await.unwrap();
    assert_eq!(gettoken_calls.load(Ordering::SeqCst), 2);

    // 3) WeChat webhook_bot mode success & error handling
    let wc_bot_ok = WeChatChannelConfig {
        enabled: true,
        mode: "webhook_bot".to_string(),
        proxy_url: base.clone(),
        bot_webhook_key: "good_key".to_string(),
        ..Default::default()
    };
    assert!(dispatcher.send_wechat(&wc_bot_ok, "bot msg").await.is_ok());

    let wc_bot_bad = WeChatChannelConfig {
        bot_webhook_key: "bad_key".to_string(),
        ..wc_bot_ok.clone()
    };
    let bot_err = dispatcher
        .send_wechat(&wc_bot_bad, "bot msg")
        .await
        .unwrap_err();
    assert!(bot_err.to_string().contains("93000"));
    assert!(!bot_err.to_string().contains("bad_key"));

    // 4) Custom notify POST + GET URL-encoded + outbound URL validation
    let mut notify_headers = HashMap::new();
    notify_headers.insert("X-Notify-Key".to_string(), "nkey_1".to_string());
    let cm_post = CustomMessageNotifyConfig {
        enabled: true,
        name: "MyCustom".to_string(),
        method: "POST".to_string(),
        url: format!("{}/notify/custom", base),
        headers: notify_headers,
        body_template: r#"{"t":"{{title}}","c":"{{content}}"}"#.to_string(),
    };
    dispatcher
        .send_custom_notify(&cm_post, "Alert \"1\"", "Line1\nLine2")
        .await
        .unwrap();

    let cm_get = CustomMessageNotifyConfig {
        enabled: true,
        name: "BarkGet".to_string(),
        method: "GET".to_string(),
        url: format!("{}/notify/custom?t={{{{title}}}}&c={{{{content}}}}", base),
        headers: HashMap::new(),
        body_template: String::new(),
    };
    dispatcher
        .send_custom_notify(&cm_get, "Hello World", "A&B")
        .await
        .unwrap();

    let cm_blocked = CustomMessageNotifyConfig {
        enabled: true,
        name: "Blocked".to_string(),
        method: "POST".to_string(),
        url: "http://169.254.169.254/latest/meta-data/".to_string(),
        headers: HashMap::new(),
        body_template: r#"{"t":"{{title}}"}"#.to_string(),
    };
    assert!(dispatcher
        .send_custom_notify(&cm_blocked, "T", "C")
        .await
        .is_err());

    // 5) broadcast_notification: category gating, filter_words, and partial-failure isolation
    let mut cfg = AppConfig::default();
    cfg.telegram.enabled = true;
    cfg.telegram.bot_token = "12345:unused".to_string();
    cfg.telegram.chat_id = "999".to_string();
    // Disable sync_task on Telegram so no external request to api.telegram.org is ever attempted
    cfg.telegram.notify_sync_task = false;
    cfg.wechat = WeChatChannelConfig {
        enabled: true,
        mode: "webhook_bot".to_string(),
        proxy_url: base.clone(),
        bot_webhook_key: "bad_key".to_string(), // will fail with errcode 93000
        filter_words: "ignore_me".to_string(),
        ..Default::default()
    };
    cfg.custom_notify = cm_post.clone();

    let proxy_client = reqwest::Client::new();
    // Filtered message: WeChat suppressed by filter_words, CustomNotify still delivers
    let filtered_logs = dispatcher
        .broadcast_notification(
            &cfg,
            &proxy_client,
            "sync_task",
            "Title",
            "please ignore_me now",
        )
        .await;
    assert_eq!(filtered_logs.len(), 1);
    assert!(filtered_logs[0].contains("MyCustom 推送成功"));

    // Unfiltered message: WeChat fails (isolated) while CustomNotify still succeeds
    let mixed_logs = dispatcher
        .broadcast_notification(
            &cfg,
            &proxy_client,
            "sync_task",
            "Title",
            "important update",
        )
        .await;
    assert_eq!(mixed_logs.len(), 2);
    assert!(mixed_logs.iter().any(|l| l.contains("企业微信发送失败")));
    assert!(mixed_logs.iter().any(|l| l.contains("MyCustom 推送成功")));

    // Verify captured custom notify GET query parameters were properly URL-decoded
    let reqs = captured.lock().clone();
    let get_notify = reqs
        .iter()
        .find(|r| r.method == "GET" && r.path == "/notify/custom")
        .expect("expected GET /notify/custom");
    assert_eq!(
        get_notify.query.get("t").map(String::as_str),
        Some("Hello World")
    );
    assert_eq!(get_notify.query.get("c").map(String::as_str), Some("A&B"));

    handle.abort();
}

#[tokio::test]
async fn test_outbound_policy_strict_private_block_and_dynamic_allowlist_update() {
    let app = Router::new().route("/ping", get(|| async { (StatusCode::OK, "pong") }));
    let (base, handle) = spawn_axum_server(app).await;
    let url = format!("{}/ping", base);

    // Strict mode blocks loopback by default
    let dispatcher = IntegrationDispatcher::new_with_policy(true, &[]).unwrap();
    assert!(dispatcher.validate_outbound_url(&url).is_err());
    assert!(dispatcher
        .send_workflow_http_request("GET", &url, &[], None)
        .await
        .is_err());

    // Updating policy to allowlist 127.0.0.1 permits loopback, while still blocking IMDS & credentials
    dispatcher.update_outbound_policy(true, &["127.0.0.1".to_string()]);
    let (status, body) = dispatcher
        .send_workflow_http_request("GET", &url, &[], None)
        .await
        .unwrap();
    assert_eq!(status, reqwest::StatusCode::OK);
    assert_eq!(body, "pong");

    assert!(dispatcher
        .validate_outbound_url("http://169.254.169.254/latest/meta-data/")
        .is_err());
    assert!(dispatcher
        .validate_outbound_url(&format!(
            "http://user:pass@{}",
            base.trim_start_matches("http://")
        ))
        .is_err());

    handle.abort();
}

// ===========================================================================
// 3. Logging Subsystem (Filtering, Buffered Writes, Confinement, Ring Buffer)
// ===========================================================================

#[test]
fn test_log_level_env_filter_and_filename_helpers() {
    assert_eq!(env_filter_from_log_level("").to_string(), "info");
    assert_eq!(env_filter_from_log_level("quiet").to_string(), "warn");
    assert_eq!(env_filter_from_log_level("QUIET").to_string(), "warn");
    assert_eq!(env_filter_from_log_level("warning").to_string(), "warn");
    assert_eq!(env_filter_from_log_level("debug").to_string(), "debug");
    assert_eq!(env_filter_from_log_level("trace").to_string(), "trace");
    assert_eq!(env_filter_from_log_level("error").to_string(), "error");
    assert_eq!(env_filter_from_log_level("off").to_string(), "off");
    let multi = env_filter_from_log_level("strmflow=debug,tower_http=warn").to_string();
    let mut parts: Vec<&str> = multi.split(',').collect();
    parts.sort_unstable();
    assert_eq!(parts, vec!["strmflow=debug", "tower_http=warn"]);
    // Invalid directive falls back safely to "info"
    assert_eq!(env_filter_from_log_level("[[[invalid").to_string(), "info");

    assert!(is_strmflow_log_file("strmflow-2026-03-20.log"));
    assert!(is_strmflow_log_file("strmflow-2026-03-20.1.log"));
    assert!(!is_strmflow_log_file("other-2026-03-20.log"));
    assert!(!is_strmflow_log_file("strmflow-2026-03-20.txt"));

    let uri: axum::http::Uri = "/api/emby/poster/1?api_key=secret&token=xyz"
        .parse()
        .unwrap();
    assert_eq!(sanitize_request_path(&uri), "/api/emby/poster/1");
}

#[tokio::test]
async fn test_logging_level_filtering_reloader_and_in_memory_ring_buffer() {
    let tmp = TempDir::new().unwrap();
    let allowed_logs = tmp.path().join("allowed_logs");
    std::fs::create_dir_all(&allowed_logs).unwrap();

    let reloaded_filters = Arc::new(Mutex::new(Vec::<String>::new()));
    let reloaded_clone = reloaded_filters.clone();

    let coord = make_coordinator(&tmp, vec![allowed_logs.clone()]).with_log_filter_reloader(
        Arc::new(move |filter| {
            reloaded_clone.lock().push(filter.to_string());
            Ok(())
        }),
    );

    // Subscribe to real-time broadcast channel
    let mut rx = coord.log_tx.subscribe();

    // Switch to quiet mode -> reloader fires with "warn", and INFO/DEBUG events are filtered out
    coord.update_logging_config(LoggingConfig {
        log_level: "quiet".to_string(),
        log_save_enabled: false,
        log_dir: allowed_logs.to_string_lossy().to_string(),
        ..Default::default()
    });
    assert_eq!(reloaded_filters.lock().as_slice(), &["warn".to_string()]);

    coord.emit_log("INFO", "sync", "should be suppressed");
    coord.emit_log("DEBUG", "sync", "also suppressed");
    coord.emit_log("WARN", "sync", "warn survives quiet");
    coord.emit_log("ERROR", "sync", "error survives quiet");

    let buffered = coord.get_buffered_logs();
    assert_eq!(buffered.len(), 2);
    assert_eq!(buffered[0].level, "WARN");
    assert_eq!(buffered[1].level, "ERROR");
    assert!(buffered[0].id < buffered[1].id);

    let first_rx = rx.try_recv().expect("broadcast should receive WARN");
    let second_rx = rx.try_recv().expect("broadcast should receive ERROR");
    assert_eq!(first_rx.message, "warn survives quiet");
    assert_eq!(second_rx.message, "error survives quiet");
    assert!(rx.try_recv().is_err());

    // Switch back to debug -> reloader fires, ring buffer caps at 500 entries
    coord.update_logging_config(LoggingConfig {
        log_level: "debug".to_string(),
        log_save_enabled: false,
        log_dir: allowed_logs.to_string_lossy().to_string(),
        ..Default::default()
    });
    assert_eq!(
        reloaded_filters.lock().as_slice(),
        &["warn".to_string(), "debug".to_string()]
    );

    coord.clear_buffered_logs();
    assert!(coord.get_buffered_logs().is_empty());

    for i in 0..520 {
        coord.emit_log("INFO", "ring", format!("msg-{:03}", i));
    }
    let capped = coord.get_buffered_logs();
    assert_eq!(capped.len(), 500);
    assert_eq!(capped.first().unwrap().message, "msg-020");
    assert_eq!(capped.last().unwrap().message, "msg-519");

    coord.shutdown_log_writer().await;
}

#[tokio::test]
async fn test_buffered_file_log_writes_confinement_and_safe_clearing() {
    let tmp = TempDir::new().unwrap();
    let allowed_root = tmp.path().join("allowed_root");
    let confined_logs = allowed_root.join("logs");
    let outside_logs = tmp.path().join("outside_logs");
    std::fs::create_dir_all(&confined_logs).unwrap();
    std::fs::create_dir_all(&outside_logs).unwrap();

    let coord = make_coordinator(&tmp, vec![allowed_root.clone()]);

    // Confinement checks via validate_log_dir
    assert!(validate_log_dir(&coord, &confined_logs.to_string_lossy()).is_ok());
    assert!(validate_log_dir(&coord, &outside_logs.to_string_lossy()).is_err());
    assert!(validate_log_dir(&coord, "").is_err());
    assert!(validate_log_dir(&coord, "/etc").is_err());
    assert!(validate_log_dir(&coord, &tmp.path().join("data").to_string_lossy()).is_err());

    #[cfg(unix)]
    {
        let symlink_dir = allowed_root.join("sym_logs");
        std::os::unix::fs::symlink(&confined_logs, &symlink_dir).unwrap();
        assert!(validate_log_dir(&coord, &symlink_dir.to_string_lossy()).is_err());
    }

    // 1) Write buffered file logs to confined directory
    coord.update_logging_config(LoggingConfig {
        log_level: "info".to_string(),
        log_save_enabled: true,
        log_dir: confined_logs.to_string_lossy().to_string(),
        log_max_size_mb: 10,
        ..Default::default()
    });
    coord.emit_log("INFO", "writer", "buffered-disk-line-1");
    coord.emit_log("WARN", "writer", "buffered-disk-line-2");
    coord.flush_and_close_log_writer().await;
    assert_eq!(coord.dropped_log_events(), 0);

    let today_name = format!("strmflow-{}.log", Utc::now().format("%Y-%m-%d"));
    let today_file = confined_logs.join(&today_name);
    let content = std::fs::read_to_string(&today_file).expect("daily log file should exist");
    assert!(content.contains("buffered-disk-line-1"));
    assert!(content.contains("buffered-disk-line-2"));

    // Seed unrelated files, nested dir, and (on Unix) a symlink inside confined_logs
    let unrelated = confined_logs.join("keep_me.txt");
    let other_log = confined_logs.join("nginx.log");
    let nested_dir = confined_logs.join("strmflow-2026-01-01.log");
    std::fs::write(&unrelated, "keep").unwrap();
    std::fs::write(&other_log, "keep").unwrap();
    std::fs::create_dir_all(&nested_dir).unwrap();

    #[cfg(unix)]
    let sym_target = tmp.path().join("external_secret.txt");
    #[cfg(unix)]
    let sym_log = confined_logs.join("strmflow-2026-01-02.log");
    #[cfg(unix)]
    {
        std::fs::write(&sym_target, "do not delete").unwrap();
        std::os::unix::fs::symlink(&sym_target, &sym_log).unwrap();
    }

    // 2) Safe clearing: deletes only regular non-symlink strmflow-*.log files
    let cleared = coord.clear_file_logs(confined_logs.clone()).await;
    assert_eq!(cleared, 1);
    assert!(!today_file.exists());
    assert!(unrelated.exists());
    assert!(other_log.exists());
    assert!(nested_dir.exists());
    #[cfg(unix)]
    {
        assert!(sym_log.symlink_metadata().is_ok());
        assert!(sym_target.exists());
    }

    // 3) Refuses to clear or write to an unconfined directory outside allowed_local_roots
    let outside_log = outside_logs.join("strmflow-2026-03-01.log");
    std::fs::write(&outside_log, "outside").unwrap();
    assert_eq!(coord.clear_file_logs(outside_logs.clone()).await, 0);
    assert!(outside_log.exists());

    coord.update_logging_config(LoggingConfig {
        log_level: "info".to_string(),
        log_save_enabled: true,
        log_dir: outside_logs.to_string_lossy().to_string(),
        ..Default::default()
    });
    coord.emit_log("INFO", "writer", "must-not-be-written-outside");
    coord.flush_and_close_log_writer().await;
    assert!(!outside_logs.join(&today_name).exists());

    // 4) Direct clear_log_files_in_dir, cleanup_expired_logs_in_dir & cron retention helper
    let direct_dir = tmp.path().join("direct_logs");
    std::fs::create_dir_all(&direct_dir).unwrap();
    std::fs::write(direct_dir.join("strmflow-2026-03-01.log"), "old").unwrap();
    std::fs::write(direct_dir.join("strmflow-2026-03-19.log"), "recent").unwrap();
    std::fs::write(direct_dir.join("readme.md"), "keep").unwrap();

    let now = Utc.with_ymd_and_hms(2026, 3, 20, 4, 0, 0).unwrap();
    assert_eq!(cleanup_expired_logs_in_dir(&direct_dir, 7, now), 1);
    assert!(!direct_dir.join("strmflow-2026-03-01.log").exists());
    assert!(direct_dir.join("strmflow-2026-03-19.log").exists());
    assert!(direct_dir.join("readme.md").exists());
    assert_eq!(clear_log_files_in_dir(&direct_dir), 1);
    assert!(direct_dir.join("readme.md").exists());

    let cfg = LoggingConfig {
        cleanup_enabled: true,
        cleanup_cron: "15 4 * * *".to_string(),
        ..Default::default()
    };
    let dt = Local.with_ymd_and_hms(2026, 3, 20, 4, 15, 5).unwrap();
    let mut last_minute = None;
    assert!(should_run_log_retention_cleanup(
        &cfg,
        &dt,
        &mut last_minute
    ));
    assert!(!should_run_log_retention_cleanup(
        &cfg,
        &dt,
        &mut last_minute
    ));

    // AsyncLogWriter lifecycle smoke test
    let standalone_writer = AsyncLogWriter::spawn(16);
    assert_eq!(standalone_writer.dropped_count(), 0);
    standalone_writer.flush_and_close().await;
    standalone_writer.shutdown().await;

    coord.shutdown_log_writer().await;
}

#[tokio::test]
async fn test_http_trace_layer_sanitizes_query_secrets() {
    #[derive(Clone, Default)]
    struct CaptureWriter(Arc<Mutex<Vec<u8>>>);

    impl std::io::Write for CaptureWriter {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.0.lock().extend_from_slice(buf);
            Ok(buf.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    impl<'a> tracing_subscriber::fmt::MakeWriter<'a> for CaptureWriter {
        type Writer = CaptureWriter;
        fn make_writer(&'a self) -> Self::Writer {
            self.clone()
        }
    }

    let writer = CaptureWriter::default();
    let subscriber = tracing_subscriber::registry()
        .with(env_filter_from_log_level("info"))
        .with(
            tracing_subscriber::fmt::layer()
                .json()
                .with_writer(writer.clone()),
        );

    let app = Router::new()
        .route("/api/ping", get(|| async { (StatusCode::OK, "ok") }))
        .layer(build_http_trace_layer());

    let _guard = tracing::subscriber::set_default(subscriber);
    let req = axum::http::Request::builder()
        .method(Method::GET)
        .uri("/api/ping?token=TOP_SECRET_QUERY_TOKEN")
        .header("authorization", "Bearer TOP_SECRET_BEARER")
        .body(axum::body::Body::empty())
        .unwrap();
    let resp = app.oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);

    let output = String::from_utf8(writer.0.lock().clone()).unwrap();
    assert!(output.contains("/api/ping"));
    assert!(output.contains("http request completed"));
    assert!(!output.contains("TOP_SECRET_QUERY_TOKEN"));
    assert!(!output.contains("TOP_SECRET_BEARER"));
}

// ===========================================================================
// 4. Metrics Subsystem (Labels, Updates & Prometheus Snapshot Serialization)
// ===========================================================================

#[test]
fn test_metrics_label_normalizers() {
    assert_eq!(normalize_http_method("GET"), "GET");
    assert_eq!(normalize_http_method("POST"), "POST");
    assert_eq!(normalize_http_method("PUT"), "PUT");
    assert_eq!(normalize_http_method("PATCH"), "PATCH");
    assert_eq!(normalize_http_method("DELETE"), "DELETE");
    assert_eq!(normalize_http_method("HEAD"), "HEAD");
    assert_eq!(normalize_http_method("OPTIONS"), "OPTIONS");
    assert_eq!(normalize_http_method("PROPFIND"), "OTHER");

    assert_eq!(http_status_class(101), "1xx");
    assert_eq!(http_status_class(200), "2xx");
    assert_eq!(http_status_class(302), "3xx");
    assert_eq!(http_status_class(404), "4xx");
    assert_eq!(http_status_class(503), "5xx");
    assert_eq!(http_status_class(999), "other");

    assert_eq!(
        pool_error_kind_label(PoolErrorKind::RateLimited),
        "rate_limited"
    );
    assert_eq!(
        pool_error_kind_label(PoolErrorKind::DailyQuota),
        "daily_quota"
    );
    assert_eq!(
        pool_error_kind_label(PoolErrorKind::DownloadQuota),
        "download_quota"
    );
    assert_eq!(pool_error_kind_label(PoolErrorKind::AuthDead), "auth_dead");
    assert_eq!(
        pool_error_kind_label(PoolErrorKind::DriveDenied),
        "drive_denied"
    );
    assert_eq!(pool_error_kind_label(PoolErrorKind::Transient), "transient");
    assert_eq!(pool_error_kind_label(PoolErrorKind::Fatal), "fatal");
}

#[test]
fn test_metrics_updates_and_prometheus_snapshot_serialization() {
    let handle1 = install_prometheus_recorder().expect("install prometheus recorder");
    // Second call must be idempotent and return a working handle
    let handle2 = install_prometheus_recorder().expect("idempotent prometheus recorder");

    record_http_request(
        normalize_http_method("POST"),
        "/api/test-metrics-route".to_string(),
        http_status_class(201),
        Duration::from_millis(25),
    );
    record_http_request(
        normalize_http_method("POST"),
        "/api/test-metrics-route".to_string(),
        http_status_class(201),
        Duration::from_millis(75),
    );

    record_gdrive_api_call("ok", Duration::from_millis(12));
    record_gdrive_rate_slot_wait(Duration::from_millis(3));
    record_gdrive_retry("GET", "rate_limited");
    record_gdrive_pool_error(PoolErrorKind::RateLimited);

    record_sync_run("incremental", "success", 1.25);
    record_sync_incremental_overflow();

    record_workflow_run("success", 0.5);
    record_workflow_run("unexpected_state", -2.0);

    inc_active_job("metrics_suite_job");
    inc_active_job("metrics_suite_job");
    dec_active_job("metrics_suite_job");
    set_pending_approval_batches(3);

    record_sqlite_reader_wait(Duration::from_millis(1));
    inc_sqlite_active_readers();
    inc_sqlite_active_readers();
    dec_sqlite_active_readers();
    record_sqlite_writer_wait(Duration::from_millis(2));

    refresh_scrape_gauges(Instant::now() - Duration::from_secs(5), 4096);

    let snapshot = handle1.render();
    let snapshot2 = handle2.render();
    assert!(!snapshot.is_empty());
    assert!(snapshot2.contains("strmflow_http_requests_total"));

    // Verify Prometheus HELP/TYPE metadata and exact serialized metric lines
    assert!(snapshot.contains("# TYPE strmflow_http_requests_total counter"));
    assert!(snapshot.contains(
        r#"strmflow_http_requests_total{method="POST",route="/api/test-metrics-route",status_class="2xx"} 2"#
    ));
    assert!(snapshot.contains("# TYPE strmflow_http_request_duration_seconds histogram"));
    assert!(snapshot.contains(
        r#"strmflow_http_request_duration_seconds_count{method="POST",route="/api/test-metrics-route",status_class="2xx"} 2"#
    ));

    assert!(snapshot.contains(r#"strmflow_gdrive_api_calls_total{outcome="ok"} 1"#));
    assert!(snapshot.contains("strmflow_gdrive_rate_slot_wait_seconds_count 1"));
    assert!(
        snapshot.contains(r#"strmflow_gdrive_retries_total{method="GET",reason="rate_limited"} 1"#)
    );
    assert!(snapshot.contains(r#"strmflow_gdrive_pool_errors_total{kind="rate_limited"} 1"#));

    assert!(
        snapshot.contains(r#"strmflow_sync_runs_total{mode="incremental",outcome="success"} 1"#)
    );
    assert!(snapshot.contains("strmflow_sync_incremental_overflow_total 1"));

    assert!(snapshot.contains(r#"strmflow_workflow_runs_total{status="success"} 1"#));
    assert!(snapshot.contains(r#"strmflow_workflow_runs_total{status="other"} 1"#));

    assert!(snapshot.contains(r#"strmflow_active_jobs{kind="metrics_suite_job"} 1"#));
    assert!(snapshot.contains("strmflow_pending_approval_batches 3"));

    assert!(snapshot.contains("strmflow_sqlite_reader_wait_seconds_count 1"));
    assert!(snapshot.contains("strmflow_sqlite_active_readers 1"));
    assert!(snapshot.contains("strmflow_sqlite_writer_wait_seconds_count 1"));
    assert!(snapshot.contains("strmflow_sqlite_wal_size_bytes 4096"));
    assert!(snapshot.contains("strmflow_process_uptime_seconds "));
}
