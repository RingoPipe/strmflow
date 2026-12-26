use super::control::test_alist;
use super::dispatch::notify_alist_report_with_control;
use super::plan::{plan_alist_refreshes, MAX_ALIST_REFRESH_DIRS};
use super::response::check_alist_json_code;
use crate::integrations::IntegrationDispatcher;
use crate::job_control::JobControl;
use crate::models::{AlistTarget, PathRule, RegexMappingRule};
use axum::{
    http::{HeaderMap, StatusCode},
    routing::{get, post},
    Json, Router,
};
use parking_lot::Mutex;
use serde_json::json;
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Arc,
};

struct AbortOnDrop(tokio::task::JoinHandle<()>);

impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        self.0.abort();
    }
}

fn make_target(name: &str, host: &str, token: &str) -> AlistTarget {
    AlistTarget {
        id: format!("id-{}", name),
        name: name.to_string(),
        enabled: true,
        host: host.to_string(),
        token: token.to_string(),
        timeout_seconds: 5,
        regex_mappings: vec![],
        mappings: vec![],
    }
}

async fn spawn_router(app: Router) -> (String, AbortOnDrop) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let handle = AbortOnDrop(tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    }));
    (format!("http://{}", addr), handle)
}

#[test]
fn plan_alist_refreshes_handles_empty_root_and_relative_paths() {
    let target = make_target("a1", "http://127.0.0.1:5244", "");
    assert!(plan_alist_refreshes(&target, &[]).is_empty());

    let dirs = plan_alist_refreshes(
        &target,
        &[
            ("/".to_string(), true),
            ("/single.mkv".to_string(), false),
            ("Movies/Demo/ep1.mkv".to_string(), false),
            ("Shows/NewShow/".to_string(), true),
        ],
    );
    assert_eq!(
        dirs,
        vec![
            "/".to_string(),
            "/Movies/Demo".to_string(),
            "/Shows".to_string(),
            "/Shows/NewShow".to_string(),
        ]
    );
}

#[test]
fn plan_alist_refreshes_prioritizes_shallower_dirs_when_capped() {
    let target = make_target("cap", "http://127.0.0.1:5244", "");
    let mut paths = Vec::new();
    for i in 0..50 {
        paths.push((format!("/deep/a/b/c/dir_{:02}/file.mkv", i), false));
    }
    for i in 0..5 {
        paths.push((format!("/shallow_{:02}/file.mkv", i), false));
    }

    let dirs = plan_alist_refreshes(&target, &paths);
    assert_eq!(dirs.len(), MAX_ALIST_REFRESH_DIRS);
    for i in 0..5 {
        assert!(
            dirs.contains(&format!("/shallow_{:02}", i)),
            "expected shallow dir /shallow_{:02} to survive cap",
            i
        );
    }
    let mut sorted = dirs.clone();
    sorted.sort();
    assert_eq!(dirs, sorted);
}

#[test]
fn plan_alist_refreshes_skips_unmatched_when_mapping_rules_exist() {
    let mut target = make_target("mapped", "http://127.0.0.1:5244", "");
    target.mappings = vec![PathRule {
        from_prefix: "/cloud/media".to_string(),
        to_prefix: "/alist".to_string(),
    }];
    target.regex_mappings = vec![RegexMappingRule {
        regex: r"^/alt/(.*)$".to_string(),
        replacement: "/alist-alt/$1".to_string(),
    }];

    let dirs = plan_alist_refreshes(
        &target,
        &[
            ("/unrelated/file.mkv".to_string(), false),
            ("/cloud/media/Movies/A.mkv".to_string(), false),
            ("/alt/Shows/B".to_string(), true),
        ],
    );
    assert_eq!(
        dirs,
        vec![
            "/alist-alt/Shows".to_string(),
            "/alist-alt/Shows/B".to_string(),
            "/alist/Movies".to_string(),
        ]
    );
}

#[test]
fn check_alist_json_code_handles_non_int_missing_message_and_long_secret() {
    assert!(check_alist_json_code(&json!({"code": "500"}), "tok").is_ok());
    assert!(check_alist_json_code(&json!({"code": null}), "tok").is_ok());

    let (code, msg) = check_alist_json_code(&json!({"code": 403}), "tok").unwrap_err();
    assert_eq!(code, 403);
    assert_eq!(msg, "");

    let long_msg = format!("{} secret-tok {}", "x".repeat(60), "y".repeat(200));
    let (code, safe_msg) =
        check_alist_json_code(&json!({"code": 500, "message": long_msg}), "secret-tok")
            .unwrap_err();
    assert_eq!(code, 500);
    assert!(!safe_msg.contains("secret-tok"));
    assert!(safe_msg.contains("***"));
}

#[tokio::test]
async fn test_alist_handles_success_missing_version_malformed_and_http_errors() {
    let app = Router::new()
        .route(
            "/ok/api/public/settings",
            get(|| async { Json(json!({ "code": 200, "data": { "version": "v3.40.0" } })) }),
        )
        .route(
            "/nover/api/public/settings",
            get(|| async { Json(json!({ "code": 200, "data": {} })) }),
        )
        .route(
            "/badjson/api/public/settings",
            get(|| async { (StatusCode::OK, "not-json") }),
        )
        .route(
            "/http502/api/public/settings",
            get(|| async { (StatusCode::BAD_GATEWAY, "upstream secret-tok failed") }),
        );
    let (base, _srv) = spawn_router(app).await;
    let disp = IntegrationDispatcher::new().unwrap();

    let ok_msg = test_alist(&disp, &make_target("Ok", &format!("{}/ok", base), ""))
        .await
        .unwrap();
    assert!(ok_msg.contains("v3.40.0"), "unexpected msg: {}", ok_msg);

    let nover_msg = test_alist(&disp, &make_target("NoVer", &format!("{}/nover", base), ""))
        .await
        .unwrap();
    assert!(
        nover_msg.contains("unknown"),
        "unexpected msg: {}",
        nover_msg
    );

    let bad_err = test_alist(
        &disp,
        &make_target("BadJson", &format!("{}/badjson", base), ""),
    )
    .await
    .unwrap_err();
    assert!(bad_err.to_string().contains("响应解析失败"));

    let http_err = test_alist(
        &disp,
        &make_target("Err502", &format!("{}/http502", base), "secret-tok"),
    )
    .await
    .unwrap_err();
    let http_err_str = http_err.to_string();
    assert!(http_err_str.contains("HTTP 502"));
    assert!(!http_err_str.contains("secret-tok"));
}

#[tokio::test]
async fn test_alist_rejects_outbound_policy_blocked_url() {
    let disp = IntegrationDispatcher::new().unwrap();
    *disp.outbound_policy.write() = crate::outbound::OutboundPolicy::from_config_and_env(true, &[]);

    let err = test_alist(&disp, &make_target("Blocked", "http://127.0.0.1:5244", ""))
        .await
        .unwrap_err();
    assert!(
        format!("{:#}", err).contains("Outbound") || format!("{:#}", err).contains("出站"),
        "expected outbound policy error, got: {:#}",
        err
    );
}

#[tokio::test]
async fn notify_alist_skips_empty_disabled_blank_host_and_unmatched_targets() {
    let hits = Arc::new(AtomicUsize::new(0));
    let hits_srv = Arc::clone(&hits);
    let app = Router::new().route(
        "/api/fs/list",
        post(move || {
            let hits = Arc::clone(&hits_srv);
            async move {
                hits.fetch_add(1, Ordering::SeqCst);
                StatusCode::OK
            }
        }),
    );
    let (base, _srv) = spawn_router(app).await;
    let disp = IntegrationDispatcher::new().unwrap();

    let mut disabled = make_target("Disabled", &base, "");
    disabled.enabled = false;
    let blank_host = make_target("Blank", "   ", "");
    let mut unmatched = make_target("Unmatched", &base, "");
    unmatched.mappings = vec![PathRule {
        from_prefix: "/only-this".to_string(),
        to_prefix: "/alist".to_string(),
    }];

    let empty_paths =
        notify_alist_report_with_control(&disp, &[make_target("Ok", &base, "")], &[], None).await;
    assert!(empty_paths.is_empty());

    let skipped = notify_alist_report_with_control(
        &disp,
        &[disabled, blank_host, unmatched],
        &[("/other/movie.mkv".to_string(), false)],
        None,
    )
    .await;
    assert!(skipped.is_empty());
    assert_eq!(hits.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn notify_alist_handles_auth_header_empty_body_non_json_http_errors_and_cancel() {
    let seen_auth = Arc::new(Mutex::new(Vec::<Option<String>>::new()));
    let err403_hits = Arc::new(AtomicUsize::new(0));
    let err500_hits = Arc::new(AtomicUsize::new(0));
    let seen_auth_srv = Arc::clone(&seen_auth);
    let err403_srv = Arc::clone(&err403_hits);
    let err500_srv = Arc::clone(&err500_hits);

    let app = Router::new()
        .route(
            "/ok/api/fs/list",
            post(move |headers: HeaderMap| {
                let seen = Arc::clone(&seen_auth_srv);
                async move {
                    let auth = headers
                        .get("authorization")
                        .and_then(|v| v.to_str().ok())
                        .map(str::to_string);
                    seen.lock().push(auth);
                    (StatusCode::OK, "   ")
                }
            }),
        )
        .route(
            "/badjson/api/fs/list",
            post(|| async { (StatusCode::OK, "<html>proxy error secret-tok</html>") }),
        )
        .route(
            "/http403/api/fs/list",
            post(move || {
                let hits = Arc::clone(&err403_srv);
                async move {
                    hits.fetch_add(1, Ordering::SeqCst);
                    StatusCode::FORBIDDEN
                }
            }),
        )
        .route(
            "/http500/api/fs/list",
            post(move || {
                let hits = Arc::clone(&err500_srv);
                async move {
                    hits.fetch_add(1, Ordering::SeqCst);
                    StatusCode::INTERNAL_SERVER_ERROR
                }
            }),
        );
    let (base, _srv) = spawn_router(app).await;
    let disp = IntegrationDispatcher::new().unwrap();
    let paths = vec![("/Movies/Demo/a.mkv".to_string(), false)];

    let targets = vec![
        make_target("WithTok", &format!("{}/ok", base), "  my-tok  "),
        make_target("NoTok", &format!("{}/ok", base), "   "),
        make_target("BadJson", &format!("{}/badjson", base), "secret-tok"),
        make_target("Err403", &format!("{}/http403", base), ""),
        make_target("Err500", &format!("{}/http500", base), ""),
    ];
    let report = notify_alist_report_with_control(&disp, &targets, &paths, None).await;
    assert_eq!(report.succeeded, 2);
    assert_eq!(report.failed.len(), 3);
    assert!(report.logs[2].contains("响应解析失败"));
    assert!(!report.logs[2].contains("secret-tok"));
    assert!(report.logs[3].contains("403"));
    assert!(report.logs[4].contains("500"));
    assert_eq!(err403_hits.load(Ordering::SeqCst), 1);
    assert_eq!(err500_hits.load(Ordering::SeqCst), 3);

    let mut auth_headers = seen_auth.lock().clone();
    auth_headers.sort();
    assert_eq!(auth_headers, vec![None, Some("my-tok".to_string())]);

    let ctrl = JobControl::new();
    ctrl.cancel();
    let cancelled = notify_alist_report_with_control(
        &disp,
        &[make_target("Cancel", &format!("{}/ok", base), "")],
        &paths,
        Some(&ctrl),
    )
    .await;
    assert!(cancelled.has_failures());
    assert!(cancelled.logs[0].contains("刷新已取消"));

    let blocked_disp = IntegrationDispatcher::new().unwrap();
    *blocked_disp.outbound_policy.write() =
        crate::outbound::OutboundPolicy::from_config_and_env(true, &[]);
    let blocked = notify_alist_report_with_control(
        &blocked_disp,
        &[make_target("Blocked", &format!("{}/ok", base), "")],
        &paths,
        None,
    )
    .await;
    assert!(blocked.has_failures());
    assert!(blocked.logs[0].contains("URL 校验失败"));
}

#[tokio::test]
async fn notify_alist_cancels_stalled_success_body_read() {
    use axum::body::Body;
    use futures::stream;
    use std::time::Duration;
    use tokio::sync::Notify;

    let body_started = Arc::new(Notify::new());
    let body_started_srv = Arc::clone(&body_started);
    let app = Router::new().route(
        "/api/fs/list",
        post(move || {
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
    let (base, _srv) = spawn_router(app).await;
    let disp = IntegrationDispatcher::new().unwrap();
    let ctrl = Arc::new(JobControl::new());
    let ctrl_cancel = Arc::clone(&ctrl);
    let body_wait = Arc::clone(&body_started);
    let canceller = tokio::spawn(async move {
        body_wait.notified().await;
        ctrl_cancel.cancel();
    });

    let paths = vec![("/Movies/Demo/a.mkv".to_string(), false)];
    let report = tokio::time::timeout(
        Duration::from_millis(600),
        notify_alist_report_with_control(
            &disp,
            &[make_target("Stalled", &base, "")],
            &paths,
            Some(&ctrl),
        ),
    )
    .await
    .expect("stalled Alist body read should cancel promptly");
    assert!(report.has_failures());
    assert!(report.logs[0].contains("刷新已取消"));

    canceller.await.unwrap();
}

#[test]
fn check_alist_json_code_rejects_non_object_json_and_redacts_token() {
    for val in [
        json!([]),
        json!("error with secret-tok"),
        json!(123),
        json!(true),
        json!(null),
    ] {
        let (code, msg) = check_alist_json_code(&val, "secret-tok")
            .expect_err("non-object JSON must be rejected");
        assert_eq!(code, -1);
        assert!(msg.contains("unexpected non-object JSON"));
        assert!(!msg.contains("secret-tok"));
    }
}

#[tokio::test]
async fn test_alist_cancels_stalled_response_on_dispatcher_shutdown() {
    use axum::body::Body;
    use futures::stream;
    use std::time::Duration;
    use tokio::sync::{watch, Notify};

    let body_started = Arc::new(Notify::new());
    let body_started_srv = Arc::clone(&body_started);
    let app = Router::new().route(
        "/api/public/settings",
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
    let (base, _srv) = spawn_router(app).await;
    let (shutdown_tx, shutdown_rx) = watch::channel(false);
    let disp = IntegrationDispatcher::new()
        .unwrap()
        .with_shutdown_rx(shutdown_rx);

    let body_wait = Arc::clone(&body_started);
    let canceller = tokio::spawn(async move {
        body_wait.notified().await;
        shutdown_tx.send_replace(true);
    });

    let err = tokio::time::timeout(
        Duration::from_millis(600),
        test_alist(&disp, &make_target("StalledTest", &base, "")),
    )
    .await
    .expect("stalled test_alist response should cancel promptly")
    .unwrap_err();
    assert!(
        err.to_string().contains("已取消"),
        "expected cancellation error, got: {}",
        err
    );

    canceller.await.unwrap();
}
