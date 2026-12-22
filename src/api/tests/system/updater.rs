use super::super::*;
use crate::api::test_support::*;
use crate::api::*;
use axum::body::Body;
use axum::http::{header, Request, StatusCode};
use parking_lot::Mutex;
use serde_json::json;
use std::sync::Arc;

async fn spawn_mock_update_github_server(fail_stable: bool) -> String {
    use axum::routing::get;

    let app = Router::new()
        .route(
            "/repos/RingoPipe/strmflow/releases/latest",
            get(move || async move {
                if fail_stable {
                    (
                        StatusCode::INTERNAL_SERVER_ERROR,
                        Json(json!({ "message": "upstream failure" })),
                    )
                } else {
                    (
                        StatusCode::OK,
                        Json(json!({
                            "tag_name": "v99.0.0",
                            "html_url": "https://github.com/RingoPipe/strmflow/releases/tag/v99.0.0",
                            "body": "release notes",
                            "assets": []
                        })),
                    )
                }
            }),
        )
        .route(
            "/repos/RingoPipe/strmflow/commits/dev",
            get(|| async {
                Json(json!({
                    "sha": "9999999abcdef1234567890abcdef1234567890",
                    "html_url": "https://github.com/RingoPipe/strmflow/commit/9999999",
                    "commit": {
                        "message": "feat: dev commit",
                        "committer": { "date": "2026-04-01T00:00:00Z" }
                    }
                }))
            }),
        );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    format!("http://{}", addr)
}

fn build_update_req(
    method: &str,
    uri: &str,
    auth: Option<&str>,
    json_body: Option<&str>,
) -> Request<Body> {
    let mut builder = Request::builder().method(method).uri(uri);
    if let Some(auth_val) = auth {
        builder = builder.header(header::AUTHORIZATION, auth_val);
    }
    if let Some(body) = json_body {
        builder
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(body.to_string()))
            .unwrap()
    } else {
        builder.body(Body::empty()).unwrap()
    }
}

#[tokio::test]
async fn test_system_update_status_and_check_routes() {
    let tmp = tempfile::TempDir::new().unwrap();
    let gh_ok = spawn_mock_update_github_server(false).await;
    let gh_err = spawn_mock_update_github_server(true).await;

    let mut cfg = AppConfig::default();
    cfg.auth.enabled = true;
    cfg.auth.api_token = "update-status-token".into();
    cfg.server.block_private_outbound = false;
    cfg.update.channel = "stable".into();

    let mut state = build_test_api_state(tmp.path(), &cfg);
    state.coord.updater = Arc::new(
        crate::updater::UpdateManager::new()
            .with_github_api_base(gh_ok)
            .with_docker_runtime_override(None)
            .with_in_docker_override(false),
    );
    let auth = Some("Bearer update-status-token");

    // Unauthenticated status and check requests must return 401.
    let (st, _, _) = call_router(
        state.clone(),
        build_update_req("GET", "/api/system/update/status", None, None),
    )
    .await;
    assert_eq!(st, StatusCode::UNAUTHORIZED);

    let (st, _, _) = call_router(
        state.clone(),
        build_update_req("POST", "/api/system/update/check", None, None),
    )
    .await;
    assert_eq!(st, StatusCode::UNAUTHORIZED);

    // Default status snapshot and ?channel= query trimming.
    let (st, _, body) = call_router(
        state.clone(),
        build_update_req("GET", "/api/system/update/status", auth, None),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    let snap_default: crate::updater::UpdateStatusSnapshot = serde_json::from_str(&body).unwrap();
    assert_eq!(snap_default.effective_channel, "stable");
    assert_eq!(
        snap_default.capability,
        crate::updater::UpdateCapability::NativeBinary
    );
    assert!(snap_default.latest.is_none());

    let (st, _, body) = call_router(
        state.clone(),
        build_update_req(
            "GET",
            "/api/system/update/status?channel=%20dev%20",
            auth,
            None,
        ),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    let snap_trimmed: crate::updater::UpdateStatusSnapshot = serde_json::from_str(&body).unwrap();
    assert_eq!(snap_trimmed.effective_channel, "dev");

    // POST /check with empty body populates cache and emits SystemUpdate INFO log.
    let (st, _, body) = call_router(
        state.clone(),
        build_update_req("POST", "/api/system/update/check", auth, None),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    let snap_checked: crate::updater::UpdateStatusSnapshot = serde_json::from_str(&body).unwrap();
    assert_eq!(snap_checked.effective_channel, "stable");
    assert_eq!(
        snap_checked
            .latest
            .as_ref()
            .map(|l| l.latest_version.as_str()),
        Some("v99.0.0")
    );
    assert!(state.coord.log_ring.lock().iter().any(|ev| {
        ev.level == "INFO" && ev.scope == "SystemUpdate" && ev.message.contains("v99.0.0")
    }));

    let (st, _, body) = call_router(
        state.clone(),
        build_update_req("GET", "/api/system/update/status", auth, None),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    let snap_cached: crate::updater::UpdateStatusSnapshot = serde_json::from_str(&body).unwrap();
    assert_eq!(
        snap_cached
            .latest
            .as_ref()
            .map(|l| l.latest_version.as_str()),
        Some("v99.0.0")
    );

    // POST /check with JSON channel override trims whitespace.
    let (st, _, body) = call_router(
        state.clone(),
        build_update_req(
            "POST",
            "/api/system/update/check",
            auth,
            Some(r#"{"channel":"  dev  "}"#),
        ),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    let snap_dev: crate::updater::UpdateStatusSnapshot = serde_json::from_str(&body).unwrap();
    assert_eq!(snap_dev.effective_channel, "dev");
    assert_eq!(
        snap_dev.latest.as_ref().map(|l| l.latest_version.as_str()),
        Some("dev-9999999")
    );

    // Upstream 500 returns HTTP 500 and records last_error in status snapshot.
    state.coord.updater = Arc::new(
        crate::updater::UpdateManager::new()
            .with_github_api_base(gh_err)
            .with_docker_runtime_override(None)
            .with_in_docker_override(false),
    );
    let (st, _, _) = call_router(
        state.clone(),
        build_update_req("POST", "/api/system/update/check", auth, None),
    )
    .await;
    assert_eq!(st, StatusCode::INTERNAL_SERVER_ERROR);

    let (st, _, body) = call_router(
        state.clone(),
        build_update_req("GET", "/api/system/update/status", auth, None),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    let snap_err: crate::updater::UpdateStatusSnapshot = serde_json::from_str(&body).unwrap();
    assert!(snap_err
        .last_error
        .as_deref()
        .is_some_and(|e| e.contains("HTTP 500")));

    state.coord.shutdown_log_writer().await;
}

#[tokio::test]
async fn test_system_update_apply_route_guards_forwarding_and_errors() {
    use axum::routing::post;

    let tmp = tempfile::TempDir::new().unwrap();
    let gh_base = spawn_mock_update_github_server(false).await;

    let wt_status = Arc::new(Mutex::new(StatusCode::OK));
    let wt_status_srv = wt_status.clone();
    let wt_app = Router::new().route(
        "/v1/update",
        post(move || {
            let st = *wt_status_srv.lock();
            async move { st }
        }),
    );
    let wt_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let wt_addr = wt_listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(wt_listener, wt_app).await;
    });

    let mut cfg = AppConfig::default();
    cfg.auth.enabled = true;
    cfg.auth.api_token = "update-apply-token".into();
    cfg.server.block_private_outbound = false;
    cfg.update.channel = "stable".into();
    cfg.update.watchtower_url = format!("http://{}/v1/update", wt_addr);
    cfg.update.watchtower_token = "wt-api-token".into();

    let mut state = build_test_api_state(tmp.path(), &cfg);
    state.coord.updater = Arc::new(
        crate::updater::UpdateManager::new()
            .with_github_api_base(gh_base.clone())
            .with_docker_runtime_override(None)
            .with_in_docker_override(true),
    );
    let auth = Some("Bearer update-apply-token");

    // Unauthenticated apply request must return 401.
    let (st, _, _) = call_router(
        state.clone(),
        build_update_req("POST", "/api/system/update/apply", None, None),
    )
    .await;
    assert_eq!(st, StatusCode::UNAUTHORIZED);

    // Active job blocks apply when force_while_busy is false, but succeeds when true.
    let job = state
        .coord
        .begin_job("task_sync", "t-upd", "Update Busy", "sync", "running");
    let (st_busy, _, _) = call_router(
        state.clone(),
        build_update_req(
            "POST",
            "/api/system/update/apply",
            auth,
            Some(r#"{"force_while_busy":false}"#),
        ),
    )
    .await;
    assert_eq!(st_busy, StatusCode::BAD_REQUEST);

    let (st_forced, _, body_forced) = call_router(
        state.clone(),
        build_update_req(
            "POST",
            "/api/system/update/apply",
            auth,
            Some(r#"{"force_while_busy":true,"channel":" stable "}"#),
        ),
    )
    .await;
    drop(job);
    assert_eq!(st_forced, StatusCode::OK);
    let apply_res: crate::updater::UpdateApplyResult = serde_json::from_str(&body_forced).unwrap();
    assert!(apply_res.started);
    assert!(apply_res.will_restart);
    assert_eq!(
        apply_res.capability,
        crate::updater::UpdateCapability::WatchtowerApi
    );
    assert_eq!(apply_res.target_version, "v99.0.0");
    assert!(state.coord.log_ring.lock().iter().any(|ev| {
        ev.level == "SUCCESS" && ev.scope == "SystemUpdate" && ev.message.contains("v99.0.0")
    }));

    // Upstream Watchtower error maps to HTTP 400.
    *wt_status.lock() = StatusCode::BAD_GATEWAY;
    state.coord.updater = Arc::new(
        crate::updater::UpdateManager::new()
            .with_github_api_base(gh_base.clone())
            .with_docker_runtime_override(None)
            .with_in_docker_override(true),
    );
    let (st_wt_err, _, body_wt_err) = call_router(
        state.clone(),
        build_update_req("POST", "/api/system/update/apply", auth, None),
    )
    .await;
    assert_eq!(st_wt_err, StatusCode::BAD_REQUEST);
    assert!(body_wt_err.contains("HTTP 502"));

    // Channel drift returns HTTP 400 when allow_channel_switch is false and forwards when true.
    let runtime = crate::updater::docker::DockerRuntimeInfo {
        container_id: "cid-route-001".into(),
        container_name: "strmflow".into(),
        current_image: "ghcr.io/ringopipe/strmflow:latest".into(),
        current_image_id: "sha256:route0001".into(),
        host_socket_path: "/var/run/docker.sock".into(),
        compose_project: Some("strmflow".into()),
    };
    state.coord.updater = Arc::new(
        crate::updater::UpdateManager::new()
            .with_github_api_base(gh_base)
            .with_docker_runtime_override(Some(runtime))
            .with_docker_socket_path(tmp.path().join("nonexistent-docker.sock").to_string_lossy()),
    );
    let (st_drift, _, body_drift) = call_router(
        state.clone(),
        build_update_req(
            "POST",
            "/api/system/update/apply",
            auth,
            Some(r#"{"channel":"dev","allow_channel_switch":false}"#),
        ),
    )
    .await;
    assert_eq!(st_drift, StatusCode::BAD_REQUEST);
    assert!(body_drift.contains("跨通道更新"));

    let (st_switch, _, body_switch) = call_router(
        state.clone(),
        build_update_req(
            "POST",
            "/api/system/update/apply",
            auth,
            Some(r#"{"channel":"dev","allow_channel_switch":true}"#),
        ),
    )
    .await;
    assert_eq!(
        st_switch,
        StatusCode::BAD_REQUEST,
        "nonexistent docker socket must fail locally without hitting host socket, body={}",
        body_switch
    );
    assert!(
        !body_switch.contains("跨通道更新"),
        "allow_channel_switch=true must bypass drift guard, status={}, body={}",
        st_switch,
        body_switch
    );

    state.coord.shutdown_log_writer().await;
}
