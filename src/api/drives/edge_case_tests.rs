use super::crud::resolve_openlist_config_input;
use super::watch::stop_cleared_watch_targets;
use super::webhook::{clamp_log_field, WebhookGraceState};
use crate::api::build_router;
use crate::api::test_support::build_test_api_state;
use crate::db::{ClearedWatchChannel, ClearedWatchTarget};
use crate::models::{
    AppConfig, CloudProviderType, DriveRecord, GoogleAccount, GoogleAuthType, OpenListSourceConfig,
};
use axum::body::{to_bytes, Body};
use axum::http::{header, Request, StatusCode};
use chrono::Utc;
use serde_json::json;
use std::time::{Duration, Instant};
use tower::ServiceExt;

const TEST_TOKEN: &str = "drives-edge-token";

fn authed_request(method: &str, uri: &str, body: Option<serde_json::Value>) -> Request<Body> {
    let builder = Request::builder()
        .method(method)
        .uri(uri)
        .header(header::AUTHORIZATION, format!("Bearer {TEST_TOKEN}"));
    match body {
        Some(v) => builder
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(v.to_string()))
            .unwrap(),
        None => builder.body(Body::empty()).unwrap(),
    }
}

async fn response_json(resp: axum::response::Response) -> serde_json::Value {
    let bytes = to_bytes(resp.into_body(), usize::MAX).await.unwrap();
    serde_json::from_slice(&bytes).unwrap_or(serde_json::Value::Null)
}

fn test_config() -> AppConfig {
    let mut cfg = AppConfig::default();
    cfg.auth.enabled = true;
    cfg.auth.api_token = TEST_TOKEN.into();
    cfg
}

fn sample_gd_drive(id: &str, account_id: &str) -> DriveRecord {
    DriveRecord {
        drive_id: id.into(),
        account_id: account_id.into(),
        watch_account_id: String::new(),
        drive_name: format!("Drive {id}"),
        is_team_drive: true,
        start_page_token: "100".into(),
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        total_nodes: 5,
        last_full_sync_at: None,
        last_inc_sync_at: None,
        remark: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 12,
        pull_calibrated_at: Some(Utc::now()),
        pull_stream_cap: 0,
        provider_type: CloudProviderType::GoogleDrive,
        provider_config_json: "{}".into(),
    }
}

fn sample_openlist_drive(id: &str, host: &str, token: &str) -> DriveRecord {
    let cfg = OpenListSourceConfig {
        host: host.into(),
        token: token.into(),
        ..Default::default()
    };
    DriveRecord {
        drive_id: id.into(),
        account_id: String::new(),
        watch_account_id: String::new(),
        drive_name: format!("OpenList {id}"),
        is_team_drive: false,
        start_page_token: String::new(),
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        total_nodes: 0,
        last_full_sync_at: None,
        last_inc_sync_at: None,
        remark: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_calibrated_at: None,
        pull_stream_cap: 0,
        provider_type: CloudProviderType::OpenList,
        provider_config_json: serde_json::to_string(&cfg).unwrap(),
    }
}

#[test]
fn test_resolve_openlist_config_input_edge_cases() {
    let direct = OpenListSourceConfig {
        host: "https://direct.example.com".into(),
        ..Default::default()
    };
    let resolved =
        resolve_openlist_config_input(Some(direct.clone()), Some("not-valid-json")).unwrap();
    assert_eq!(resolved.host, "https://direct.example.com");

    let empty = resolve_openlist_config_input(None, Some("   ")).unwrap();
    assert!(empty.host.is_empty());

    let braces = resolve_openlist_config_input(None, Some("{}")).unwrap();
    assert!(braces.host.is_empty());

    let parsed = resolve_openlist_config_input(
        None,
        Some(r#"{"host":"https://ol.example.com","token":"secret"}"#),
    )
    .unwrap();
    assert_eq!(parsed.host, "https://ol.example.com");
    assert_eq!(parsed.token, "secret");

    let err = resolve_openlist_config_input(None, Some("{invalid")).unwrap_err();
    assert!(err.contains("OpenList 配置 JSON 解析失败"));
}

#[test]
fn test_webhook_grace_state_and_clamp_log_field_boundaries() {
    let mut state = WebhookGraceState::default();
    let t0 = Instant::now();

    // Zero TTL must be ignored without arming grace entries.
    state.record_config_change_at(
        Some("/old-hook".into()),
        Some("old-secret".into()),
        t0,
        Duration::ZERO,
    );
    assert!(!state.matches_grace_path_at("/old-hook", t0));
    assert!(!state.matches_grace_secret_at("old-secret", t0));

    // Whitespace-only values must be ignored.
    state.record_config_change_at(
        Some("   ".into()),
        Some("  \t ".into()),
        t0,
        Duration::from_secs(60),
    );
    assert!(!state.matches_grace_path_at("   ", t0));
    assert!(!state.matches_grace_secret_at("   ", t0));

    // Exact expiry boundary (now == expires_at) must prune and reject.
    state.record_config_change_at(
        Some("/grace-path".into()),
        Some("  grace-secret  ".into()),
        t0,
        Duration::from_secs(30),
    );
    assert!(state.matches_grace_path_at("/grace-path", t0 + Duration::from_secs(29)));
    assert!(state.matches_grace_secret_at("grace-secret", t0 + Duration::from_secs(29)));
    assert!(!state.matches_grace_secret_at("   ", t0 + Duration::from_secs(29)));
    assert!(!state.matches_grace_path_at("/grace-path", t0 + Duration::from_secs(30)));
    assert!(!state.matches_grace_secret_at("grace-secret", t0 + Duration::from_secs(30)));

    // Rate-limited auth reject logging suppresses inside window and resets afterward.
    let interval = Duration::from_secs(60);
    assert_eq!(state.should_log_auth_reject_at(t0, interval), Some(0));
    assert_eq!(
        state.should_log_auth_reject_at(t0 + Duration::from_secs(10), interval),
        None
    );
    assert_eq!(
        state.should_log_auth_reject_at(t0 + Duration::from_secs(59), interval),
        None
    );
    assert_eq!(
        state.should_log_auth_reject_at(t0 + Duration::from_secs(60), interval),
        Some(2)
    );
    assert_eq!(
        state.should_log_auth_reject_at(t0 + Duration::from_secs(120), interval),
        Some(0)
    );

    assert_eq!(clamp_log_field("", 0), "");
    assert_eq!(clamp_log_field("abc", 0), "...");
    assert_eq!(clamp_log_field("abc", 3), "abc");
    assert_eq!(clamp_log_field("abcd", 3), "abc...");
    assert_eq!(clamp_log_field("中文测试通道", 2), "中文...");
}

#[tokio::test]
async fn test_drives_crud_validation_and_provider_guards() {
    let tmp = tempfile::tempdir().unwrap();
    let state = build_test_api_state(tmp.path(), &test_config());
    let app = build_router(state.clone());

    // GoogleDrive test-source returns fast-path guidance.
    let resp = app
        .clone()
        .oneshot(authed_request(
            "POST",
            "/api/drives/test-source",
            Some(json!({ "provider_type": "google_drive", "drive_id": "gd-1" })),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let body = response_json(resp).await;
    assert_eq!(body["ok"], true);
    assert_eq!(body["root_path"], "gd-1");

    // OpenList test-source with invalid provider_config_json returns 400.
    let resp = app
        .clone()
        .oneshot(authed_request(
            "POST",
            "/api/drives/test-source",
            Some(json!({ "provider_type": "openlist", "provider_config_json": "{bad" })),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);

    // GoogleDrive upsert missing drive_id or account_id returns 422.
    let resp = app
        .clone()
        .oneshot(authed_request(
            "POST",
            "/api/drives",
            Some(json!({ "drive_id": "  ", "account_id": "acc-1", "drive_name": "GD" })),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::UNPROCESSABLE_ENTITY);

    // OpenList upsert with empty host returns 400.
    let resp = app
        .clone()
        .oneshot(authed_request(
            "POST",
            "/api/drives",
            Some(json!({
                "provider_type": "openlist",
                "drive_name": "OL",
                "provider_config": { "host": "" }
            })),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);

    // OpenList upsert with empty drive_id generates ol-* ID and forces is_team_drive=false.
    let resp = app
        .clone()
        .oneshot(authed_request(
            "POST",
            "/api/drives",
            Some(json!({
                "provider_type": "openlist",
                "drive_name": "My OpenList",
                "is_team_drive": true,
                "provider_config": { "host": "https://ol.example.com", "token": "ol-tok-1" }
            })),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let created = response_json(resp).await;
    let ol_id = created["drive_id"].as_str().unwrap().to_string();
    assert!(ol_id.starts_with("ol-"));
    assert_eq!(created["is_team_drive"], false);

    // Rejects changing provider_type via upsert or update_drive_remark.
    let resp = app
        .clone()
        .oneshot(authed_request(
            "POST",
            "/api/drives",
            Some(json!({
                "drive_id": ol_id,
                "account_id": "acc-1",
                "drive_name": "Switch",
                "provider_type": "google_drive"
            })),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);

    let resp = app
        .clone()
        .oneshot(authed_request(
            "PUT",
            &format!("/api/drives/{ol_id}"),
            Some(json!({ "provider_type": "google_drive", "remark": "x" })),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);

    // Updating non-existent drive returns 404.
    let resp = app
        .clone()
        .oneshot(authed_request(
            "PUT",
            "/api/drives/no-such-drive",
            Some(json!({ "remark": "test" })),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn test_drives_dedupe_sync_and_browse_edge_cases() {
    let tmp = tempfile::tempdir().unwrap();
    let state = build_test_api_state(tmp.path(), &test_config());

    let writable_acc = GoogleAccount {
        id: "acc-rw".into(),
        name: "RW".into(),
        email: "rw@example.com".into(),
        auth_type: GoogleAuthType::OAuth,
        client_id: "c".into(),
        client_secret: "s".into(),
        refresh_token: "r".into(),
        sa_private_key: String::new(),
        sa_project_id: String::new(),
        sa_token_uri: String::new(),
        oauth_scopes: String::new(),
        qps_limit: None,
        enabled: true,
        read_only_lock: false,
        created_at: Utc::now(),
    };
    state.coord.db.upsert_account(&writable_acc).await.unwrap();
    state
        .coord
        .db
        .upsert_drive(&sample_gd_drive("gd-rw", "acc-rw"))
        .await
        .unwrap();
    state
        .coord
        .db
        .upsert_drive(&sample_gd_drive("gd-orphan-acc", "acc-missing"))
        .await
        .unwrap();
    state
        .coord
        .db
        .upsert_drive(&sample_openlist_drive(
            "ol-1",
            "https://ol.example.com",
            "tok",
        ))
        .await
        .unwrap();

    let app = build_router(state.clone());

    // Missing drive returns 404 across dedupe/sync endpoints.
    for (method, uri, body) in [
        ("GET", "/api/drives/missing/duplicates", None),
        ("POST", "/api/drives/missing/dedupe", Some(json!({}))),
        ("POST", "/api/drives/missing/dedupe/start", Some(json!({}))),
        ("POST", "/api/drives/missing/pull-tree", None),
        ("POST", "/api/drives/missing/recalibrate", None),
        ("POST", "/api/drives/missing/incremental", None),
    ] {
        let resp = app
            .clone()
            .oneshot(authed_request(method, uri, body))
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::NOT_FOUND, "{method} {uri}");
    }

    // OpenList drive rejects Google-only dedupe, recalibrate, and incremental sync.
    for (uri, body) in [
        ("/api/drives/ol-1/dedupe", Some(json!({}))),
        ("/api/drives/ol-1/dedupe/start", Some(json!({}))),
        ("/api/drives/ol-1/recalibrate", None),
        ("/api/drives/ol-1/incremental", None),
    ] {
        let resp = app
            .clone()
            .oneshot(authed_request("POST", uri, body))
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::BAD_REQUEST, "POST {uri}");
    }

    // Duplicate inspection defaults account_read_only=true when owning account is missing.
    let resp_orphan = app
        .clone()
        .oneshot(authed_request(
            "GET",
            "/api/drives/gd-orphan-acc/duplicates",
            None,
        ))
        .await
        .unwrap();
    assert_eq!(resp_orphan.status(), StatusCode::OK);
    assert_eq!(response_json(resp_orphan).await["account_read_only"], true);

    let resp_rw = app
        .clone()
        .oneshot(authed_request("GET", "/api/drives/gd-rw/duplicates", None))
        .await
        .unwrap();
    assert_eq!(resp_rw.status(), StatusCode::OK);
    assert_eq!(response_json(resp_rw).await["account_read_only"], false);

    // Recalibrate GoogleDrive resets pull_concurrency and pull_calibrated_at.
    let resp_recal = app
        .clone()
        .oneshot(authed_request(
            "POST",
            "/api/drives/gd-rw/recalibrate",
            None,
        ))
        .await
        .unwrap();
    assert_eq!(resp_recal.status(), StatusCode::OK);
    let recal_body = response_json(resp_recal).await;
    assert_eq!(recal_body["pull_concurrency"], 0);
    assert!(recal_body["pull_calibrated_at"].is_null());

    // Browse with empty parent_id falls back to drive_id and resolves drive root path.
    let resp_browse = app
        .clone()
        .oneshot(authed_request("GET", "/api/drives/gd-rw/browse", None))
        .await
        .unwrap();
    assert_eq!(resp_browse.status(), StatusCode::OK);
    let browse_body = response_json(resp_browse).await;
    assert_eq!(browse_body["parent_id"], "gd-rw");
    assert_eq!(browse_body["current_path"], "/Drive gd-rw");

    // Browse for an unknown parent_id falls back to "/".
    let resp_browse_unknown = app
        .clone()
        .oneshot(authed_request(
            "GET",
            "/api/drives/gd-rw/browse?parent_id=unknown-node",
            None,
        ))
        .await
        .unwrap();
    assert_eq!(resp_browse_unknown.status(), StatusCode::OK);
    let unknown_body = response_json(resp_browse_unknown).await;
    assert_eq!(unknown_body["parent_id"], "unknown-node");
    assert_eq!(unknown_body["current_path"], "/");
}

#[tokio::test]
async fn test_watch_register_stop_and_cleanup_edge_cases() {
    let tmp = tempfile::tempdir().unwrap();
    let mut cfg = test_config();
    cfg.server.public_url = "http://insecure.example.com".into();
    let state = build_test_api_state(tmp.path(), &cfg);
    let app = build_router(state.clone());

    // Non-https public_url rejected before DB lookup.
    let resp = app
        .clone()
        .oneshot(authed_request("POST", "/api/drives/any/watch", None))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);

    // Update public_url to https:// to test downstream validation guards.
    state
        .coord
        .db
        .update_config(|c| {
            c.server.public_url = "https://strm.example.com".into();
            Ok(())
        })
        .await
        .unwrap();

    // Missing drive returns 404 on both register and stop.
    let resp = app
        .clone()
        .oneshot(authed_request("POST", "/api/drives/missing/watch", None))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::NOT_FOUND);
    let resp = app
        .clone()
        .oneshot(authed_request("DELETE", "/api/drives/missing/watch", None))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::NOT_FOUND);

    // OpenList drive does not support push watch.
    state
        .coord
        .db
        .upsert_drive(&sample_openlist_drive(
            "ol-w",
            "https://ol.example.com",
            "tok",
        ))
        .await
        .unwrap();
    let resp = app
        .clone()
        .oneshot(authed_request("POST", "/api/drives/ol-w/watch", None))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);

    // GoogleDrive with missing watch account returns 404.
    state
        .coord
        .db
        .upsert_drive(&sample_gd_drive("gd-no-acc", "acc-missing"))
        .await
        .unwrap();
    let resp = app
        .clone()
        .oneshot(authed_request("POST", "/api/drives/gd-no-acc/watch", None))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::NOT_FOUND);

    // GoogleDrive with valid account but empty start_page_token or total_nodes <= 0 returns 400.
    let acc = GoogleAccount {
        id: "acc-w".into(),
        name: "Watch".into(),
        email: "w@example.com".into(),
        auth_type: GoogleAuthType::OAuth,
        client_id: "c".into(),
        client_secret: "s".into(),
        refresh_token: "r".into(),
        sa_private_key: String::new(),
        sa_project_id: String::new(),
        sa_token_uri: String::new(),
        oauth_scopes: String::new(),
        qps_limit: None,
        enabled: true,
        read_only_lock: false,
        created_at: Utc::now(),
    };
    state.coord.db.upsert_account(&acc).await.unwrap();

    let mut empty_tree_drive = sample_gd_drive("gd-empty-tree", "acc-w");
    empty_tree_drive.total_nodes = 0;
    state
        .coord
        .db
        .upsert_drive(&empty_tree_drive)
        .await
        .unwrap();
    let resp = app
        .clone()
        .oneshot(authed_request(
            "POST",
            "/api/drives/gd-empty-tree/watch",
            None,
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);

    // Stopping watch on a drive with no active channel succeeds cleanly.
    let resp = app
        .clone()
        .oneshot(authed_request(
            "DELETE",
            "/api/drives/gd-empty-tree/watch",
            None,
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);

    // stop_cleared_watch_targets gracefully handles empty channel IDs and missing accounts.
    stop_cleared_watch_targets(
        &state.coord,
        &[
            ClearedWatchTarget {
                drive_id: "d1".into(),
                watch: ClearedWatchChannel {
                    account_id: "acc-w".into(),
                    channel_id: String::new(),
                    resource_id: "res-1".into(),
                },
                account: None,
            },
            ClearedWatchTarget {
                drive_id: "d2".into(),
                watch: ClearedWatchChannel {
                    account_id: "acc-missing".into(),
                    channel_id: "ch-2".into(),
                    resource_id: "res-2".into(),
                },
                account: None,
            },
        ],
    )
    .await;
}

#[test]
fn test_drive_internal_err_and_webhook_duration_overflow_safety() {
    let (status, axum::Json(body)) =
        super::drive_internal_err("sqlite error: internal_table_name token=secret");
    assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
    let msg = body["error"].as_str().unwrap_or_default();
    assert!(!msg.contains("sqlite"));
    assert!(!msg.contains("secret"));

    let mut state = WebhookGraceState::default();
    let t0 = Instant::now();
    // Huge TTL must not panic on Instant overflow.
    state.record_config_change_at(
        Some("  /hook-overflow  ".into()),
        Some("sec".into()),
        t0,
        Duration::MAX,
    );
    assert!(!state.matches_grace_path_at("/hook-overflow", t0));

    // Leading/trailing whitespace in prev_path is normalized on record.
    state.record_config_change_at(
        Some("  /hook-trimmed  ".into()),
        None,
        t0,
        Duration::from_secs(60),
    );
    assert!(state.matches_grace_path_at("/hook-trimmed", t0));
}

#[tokio::test]
async fn test_drives_input_bounds_and_sanitization_hardening() {
    let tmp = tempfile::tempdir().unwrap();
    let state = build_test_api_state(tmp.path(), &test_config());
    let app = build_router(state.clone());

    // Blank, overlong, or control-char drive_name, invalid drive_id, and oversized config return 400.
    let huge_cfg = " ".repeat(super::MAX_PROVIDER_CONFIG_JSON_BYTES + 1);
    for (label, payload) in [
        (
            "blank drive_name",
            json!({ "drive_id": "gd-1", "account_id": "acc-1", "drive_name": "   " }),
        ),
        (
            "control char in drive_name",
            json!({ "drive_id": "gd-1", "account_id": "acc-1", "drive_name": "Bad\nName" }),
        ),
        (
            "overlong drive_name",
            json!({
                "drive_id": "gd-1",
                "account_id": "acc-1",
                "drive_name": "n".repeat(super::MAX_DRIVE_NAME_CHARS + 1)
            }),
        ),
        (
            "traversal drive_id",
            json!({ "drive_id": "../evil", "account_id": "acc-1", "drive_name": "Valid" }),
        ),
        (
            "oversized provider_config_json",
            json!({
                "provider_type": "openlist",
                "drive_name": "OL Huge",
                "provider_config_json": huge_cfg
            }),
        ),
    ] {
        let resp = app
            .clone()
            .oneshot(authed_request("POST", "/api/drives", Some(payload)))
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::BAD_REQUEST, "case={label}");
    }

    // Seed a drive to test update bounds and concurrency mode validation.
    state
        .coord
        .db
        .upsert_drive(&sample_gd_drive("gd-bounds", "acc-1"))
        .await
        .unwrap();

    for (label, payload) in [
        (
            "invalid pull_concurrency_mode",
            json!({ "pull_concurrency_mode": "turbo", "remark": "" }),
        ),
        (
            "overlong remark",
            json!({ "remark": "r".repeat(super::MAX_DRIVE_REMARK_CHARS + 1) }),
        ),
        (
            "control char in pool_id",
            json!({ "pool_id": "pool\0bad", "remark": "" }),
        ),
    ] {
        let resp = app
            .clone()
            .oneshot(authed_request(
                "PUT",
                "/api/drives/gd-bounds",
                Some(payload),
            ))
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::BAD_REQUEST, "case={label}");
    }

    // Valid manual mode clamps pull_concurrency and pull_stream_cap to MAX_PULL_CONCURRENCY.
    let resp = app
        .clone()
        .oneshot(authed_request(
            "PUT",
            "/api/drives/gd-bounds",
            Some(json!({
                "pull_concurrency_mode": "MANUAL",
                "pull_concurrency": 99999,
                "pull_stream_cap": 99999,
                "remark": "bounded"
            })),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let body = response_json(resp).await;
    assert_eq!(body["drive"]["pull_concurrency_mode"], "manual");
    assert_eq!(
        body["drive"]["pull_concurrency"],
        super::MAX_PULL_CONCURRENCY
    );
    assert_eq!(
        body["drive"]["pull_stream_cap"],
        super::MAX_PULL_CONCURRENCY
    );

    // Blank path IDs are rejected with 400 on delete and browse.
    for (method, uri) in [
        ("DELETE", "/api/drives/%20%20"),
        ("GET", "/api/drives/%20%20/browse"),
    ] {
        let resp = app
            .clone()
            .oneshot(authed_request(method, uri, None))
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::BAD_REQUEST, "{method} {uri}");
    }
}

#[tokio::test]
async fn test_browse_missing_drive_404_and_cross_drive_isolation() {
    let tmp = tempfile::tempdir().unwrap();
    let state = build_test_api_state(tmp.path(), &test_config());

    state
        .coord
        .db
        .upsert_drive(&sample_gd_drive("drv-a", "acc-1"))
        .await
        .unwrap();
    state
        .coord
        .db
        .upsert_drive(&sample_gd_drive("drv-b", "acc-1"))
        .await
        .unwrap();
    state
        .coord
        .db
        .upsert_nodes_batch(&[crate::models::CloudNode {
            id: "node-secret-b".into(),
            drive_id: "drv-b".into(),
            parent_id: "drv-b".into(),
            name: "PrivateFolderB".into(),
            is_dir: true,
            size: 0,
            md5_checksum: String::new(),
            mime_type: String::new(),
            modified_time: 0,
            trashed: false,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
        }])
        .await
        .unwrap();

    let app = build_router(state);

    // Browsing a missing drive returns 404 instead of an empty 200 payload.
    let missing = app
        .clone()
        .oneshot(authed_request("GET", "/api/drives/no-such/browse", None))
        .await
        .unwrap();
    assert_eq!(missing.status(), StatusCode::NOT_FOUND);

    // Whitespace parent_id falls back to the drive root.
    let ws = app
        .clone()
        .oneshot(authed_request(
            "GET",
            "/api/drives/drv-a/browse?parent_id=%20%20",
            None,
        ))
        .await
        .unwrap();
    assert_eq!(ws.status(), StatusCode::OK);
    let ws_body = response_json(ws).await;
    assert_eq!(ws_body["parent_id"], "drv-a");
    assert_eq!(ws_body["current_path"], "/Drive drv-a");

    // Passing a node ID belonging to drv-b while browsing drv-a must not leak drv-b's path.
    let cross = app
        .oneshot(authed_request(
            "GET",
            "/api/drives/drv-a/browse?parent_id=node-secret-b",
            None,
        ))
        .await
        .unwrap();
    assert_eq!(cross.status(), StatusCode::OK);
    let cross_body = response_json(cross).await;
    assert_eq!(cross_body["current_path"], "/");
    assert_eq!(cross_body["items"], json!([]));
}

#[tokio::test]
async fn test_dedupe_and_import_validation_boundaries() {
    let tmp = tempfile::tempdir().unwrap();
    let state = build_test_api_state(tmp.path(), &test_config());
    state
        .coord
        .db
        .upsert_drive(&sample_gd_drive("drv-val", "acc-1"))
        .await
        .unwrap();
    let app = build_router(state);

    for (label, payload) in [
        (
            "path_prefix traversal",
            json!({ "path_prefix": "/movies/../secret" }),
        ),
        (
            "path_prefix backslash",
            json!({ "path_prefix": r"movies\sub" }),
        ),
        (
            "path_prefix control char",
            json!({ "path_prefix": "movies\0bad" }),
        ),
        (
            "concurrency above limit",
            json!({ "concurrency": super::MAX_DEDUPE_CONCURRENCY + 1 }),
        ),
        (
            "invalid write_pool_id",
            json!({ "write_pool_id": "../pool" }),
        ),
    ] {
        for uri in [
            "/api/drives/drv-val/dedupe",
            "/api/drives/drv-val/dedupe/start",
        ] {
            let resp = app
                .clone()
                .oneshot(authed_request("POST", uri, Some(payload.clone())))
                .await
                .unwrap();
            assert_eq!(
                resp.status(),
                StatusCode::BAD_REQUEST,
                "case={label} uri={uri}"
            );
        }
    }

    for (label, payload) in [
        (
            "blank sqlite_path",
            json!({ "sqlite_path": "  ", "account_id": "acc-1" }),
        ),
        (
            "blank account_id",
            json!({ "sqlite_path": "snap.db", "account_id": "   " }),
        ),
        (
            "traversal account_id",
            json!({ "sqlite_path": "snap.db", "account_id": "../acc" }),
        ),
    ] {
        let resp = app
            .clone()
            .oneshot(authed_request(
                "POST",
                "/api/drives/import-bench-db",
                Some(payload),
            ))
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::BAD_REQUEST, "case={label}");
    }
}

#[tokio::test]
async fn test_webhook_header_and_payload_limits_and_log_sanitization() {
    assert_eq!(clamp_log_field("ch\r\nforged\t1", 32), "ch  forged 1");
    assert_eq!(clamp_log_field("a\0b\ncd", 4), "a b ...");

    let tmp = tempfile::tempdir().unwrap();
    let mut cfg = test_config();
    cfg.server.gd_webhook_secret = "valid-secret".into();
    let state = build_test_api_state(tmp.path(), &cfg);
    let app = build_router(state);

    // Oversized Content-Length is rejected with 413 Payload Too Large.
    let resp_too_large = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/gd-webhook")
                .header(
                    header::CONTENT_LENGTH,
                    (super::MAX_GD_WEBHOOK_BODY_BYTES + 1).to_string(),
                )
                .header("x-goog-channel-token", "valid-secret")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp_too_large.status(), StatusCode::PAYLOAD_TOO_LARGE);

    // Oversized x-goog-channel-id returns 400 Bad Request.
    let resp_long_ch = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/gd-webhook")
                .header("x-goog-channel-id", "c".repeat(300))
                .header("x-goog-channel-token", "valid-secret")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp_long_ch.status(), StatusCode::BAD_REQUEST);

    // Oversized x-goog-channel-token returns 403 Forbidden.
    let resp_long_tok = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/gd-webhook")
                .header("x-goog-channel-id", "ch-1")
                .header("x-goog-channel-token", "t".repeat(600))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp_long_tok.status(), StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn test_drives_watch_concurrency_shutdown_blank_rename_and_error_redaction() {
    let tmp = tempfile::tempdir().unwrap();
    let mut state = build_test_api_state(tmp.path(), &test_config());
    let (shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
    state.shutdown_rx = shutdown_rx;
    state
        .coord
        .db
        .upsert_drive(&sample_gd_drive("drv-conc", "acc-1"))
        .await
        .unwrap();
    let app = build_router(state);

    // Explicit blank drive_name on PUT /api/drives/:id returns 400.
    let blank_rename = app
        .clone()
        .oneshot(authed_request(
            "PUT",
            "/api/drives/drv-conc",
            Some(json!({ "drive_name": "   ", "remark": "" })),
        ))
        .await
        .unwrap();
    assert_eq!(blank_rename.status(), StatusCode::BAD_REQUEST);

    // Concurrent watch register/stop on the same drive returns 409 Conflict.
    let watch_guard = super::watch::try_acquire_watch_mutation_for_test("drv-conc")
        .expect("acquire watch mutation guard");
    for (method, uri) in [
        ("POST", "/api/drives/drv-conc/watch"),
        ("DELETE", "/api/drives/drv-conc/watch"),
    ] {
        let resp = app
            .clone()
            .oneshot(authed_request(method, uri, None))
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::CONFLICT, "{method} {uri}");
    }
    drop(watch_guard);

    // Error redaction strips sqlite/secret strings from drive_action_err.
    let (status, axum::Json(redacted)) =
        super::drive_action_err("sqlite error: table secret_tokens bearer xyz");
    assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
    let msg = redacted["error"].as_str().unwrap_or_default();
    assert!(!msg.contains("sqlite"));
    assert!(!msg.contains("secret_tokens"));
    assert!(!msg.contains("bearer"));

    // Shutdown returns 503 across mutating drive endpoints.
    shutdown_tx.send(true).unwrap();
    for (method, uri, body) in [
        (
            "POST",
            "/api/drives/test-source",
            Some(json!({ "provider_type": "google_drive" })),
        ),
        (
            "POST",
            "/api/drives/import-bench-db",
            Some(json!({ "sqlite_path": "snap.db", "account_id": "acc-1" })),
        ),
        ("POST", "/api/drives/drv-conc/pull-tree", None),
        ("POST", "/api/drives/drv-conc/recalibrate", None),
        ("POST", "/api/drives/drv-conc/incremental", None),
        ("POST", "/api/drives/drv-conc/watch", None),
        ("DELETE", "/api/drives/drv-conc/watch", None),
        ("POST", "/api/drives/drv-conc/dedupe", Some(json!({}))),
        ("POST", "/api/drives/drv-conc/dedupe/start", Some(json!({}))),
    ] {
        let resp = app
            .clone()
            .oneshot(authed_request(method, uri, body))
            .await
            .unwrap();
        assert_eq!(
            resp.status(),
            StatusCode::SERVICE_UNAVAILABLE,
            "{method} {uri}"
        );
    }
}
