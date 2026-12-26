use super::super::IntegrationDispatcher;
use super::control::{
    full_refresh_rclone_targets, full_refresh_rclone_targets_report, test_or_full_refresh_rclone,
};
use super::dispatch::{build_rclone_refresh_url, notify_rclone, notify_rclone_report_with_control};
use super::plan::{plan_rclone_refreshes, RcloneRefreshHint, MAX_RCLONE_REFRESH_DIRS};
use super::response::{inspect_rclone_json_body, redact_rclone_secret};
use crate::job_control::JobControl;
use crate::models::{PathRule, RcloneTarget, RegexMappingRule};
use serde_json::{json, Value};
use std::sync::Arc;

fn make_target(name: &str, host: &str) -> RcloneTarget {
    RcloneTarget {
        id: name.into(),
        name: name.into(),
        enabled: true,
        host: host.into(),
        endpoint: String::new(),
        username: String::new(),
        password: String::new(),
        clear_password: false,
        timeout_seconds: 10,
        wait_sync: false,
        mappings: vec![],
        regex_mappings: vec![],
    }
}

#[test]
fn test_redact_rclone_secret_handles_empty_whitespace_and_multiple_matches() {
    assert_eq!(redact_rclone_secret("plain text", ""), "plain text");
    assert_eq!(redact_rclone_secret("plain text", "   "), "plain text");
    assert_eq!(
        redact_rclone_secret("auth=s3cr3t&backup=s3cr3t", "  s3cr3t  "),
        "auth=***&backup=***"
    );
    assert_eq!(
        redact_rclone_secret("no match here", "other"),
        "no match here"
    );
}

#[test]
fn test_inspect_rclone_json_body_handles_ok_errors_and_malformed_payloads() {
    assert!(inspect_rclone_json_body("", "pw").is_ok());
    assert!(inspect_rclone_json_body("   \n\t  ", "pw").is_ok());
    assert!(inspect_rclone_json_body(r#"{"jobid":42}"#, "pw").is_ok());
    assert!(inspect_rclone_json_body(r#"{"result":{"":"OK","Movies":"OK"}}"#, "pw").is_ok());
    assert!(inspect_rclone_json_body(r#"{"error":"   "}"#, "pw").is_ok());
    assert!(inspect_rclone_json_body(r#"{"error":null}"#, "pw").is_ok());

    let bad_json = inspect_rclone_json_body("not-json secret123", "secret123").unwrap_err();
    assert!(bad_json.contains("invalid JSON:"));
    assert!(bad_json.contains("***"));
    assert!(!bad_json.contains("secret123"));

    let top_err =
        inspect_rclone_json_body(r#"{"error":"failed with secret123"}"#, "secret123").unwrap_err();
    assert!(top_err.contains("failed with ***"));
    assert!(!top_err.contains("secret123"));

    let partial_err = inspect_rclone_json_body(
        r#"{"result":{"z_dir":"secret123 failed","a_dir":500,"ok_dir":"OK"}}"#,
        "secret123",
    )
    .unwrap_err();
    assert_eq!(partial_err, "a_dir=500, z_dir=*** failed");
}

#[test]
fn test_build_rclone_refresh_url_query_and_sync_variants() {
    assert_eq!(
        build_rclone_refresh_url("http://127.0.0.1:5572/", "", false),
        "http://127.0.0.1:5572/vfs/refresh?_async=true"
    );
    assert_eq!(
        build_rclone_refresh_url("http://127.0.0.1:5572", "  /vfs/refresh  ", true),
        "http://127.0.0.1:5572/vfs/refresh"
    );
    assert_eq!(
        build_rclone_refresh_url("http://127.0.0.1:5572", "/vfs/refresh?fs=remote:", false),
        "http://127.0.0.1:5572/vfs/refresh?fs=remote:&_async=true"
    );
    assert_eq!(
        build_rclone_refresh_url("http://127.0.0.1:5572", "/vfs/refresh?_async=false", false),
        "http://127.0.0.1:5572/vfs/refresh?_async=false"
    );
}

#[test]
fn test_plan_rclone_refreshes_depth_deletion_and_ancestor_pruning() {
    let target = make_target("rc", "http://127.0.0.1:5572");
    assert!(plan_rclone_refreshes(&[], &target, &[]).is_empty());

    let hints = vec![
        RcloneRefreshHint {
            path: "/Anime".into(),
            is_dir: true,
            is_deleted: false,
        },
        RcloneRefreshHint {
            path: "/Anime/Frieren".into(),
            is_dir: true,
            is_deleted: false,
        },
        RcloneRefreshHint {
            path: "/Anime/Frieren/Season 1".into(),
            is_dir: true,
            is_deleted: false,
        },
        RcloneRefreshHint {
            path: "/Anime/Frieren/Season 1/E01.mkv".into(),
            is_dir: false,
            is_deleted: false,
        },
        RcloneRefreshHint {
            path: "/Movies/RemovedDir".into(),
            is_dir: true,
            is_deleted: true,
        },
    ];
    let planned = plan_rclone_refreshes(&[], &target, &hints);
    assert_eq!(
        planned,
        vec![
            ("".to_string(), false),
            ("Anime".to_string(), false),
            ("Anime/Frieren".to_string(), true),
            ("Movies".to_string(), false),
        ]
    );
}

#[test]
fn test_plan_rclone_refreshes_enforces_multi_drive_mapping_safety() {
    let mut target = make_target("rc-mapped", "http://127.0.0.1:5572");
    target.mappings = vec![PathRule {
        from_prefix: "/mnt/drive_a".into(),
        to_prefix: "/media".into(),
    }];
    let shared = vec![RegexMappingRule {
        regex: "^/mnt/shared/(.*)$".into(),
        replacement: "/shared/$1".into(),
    }];

    let hints = vec![
        RcloneRefreshHint {
            path: "/mnt/drive_a/Shows/A/E01.mkv".into(),
            is_dir: false,
            is_deleted: false,
        },
        RcloneRefreshHint {
            path: "/mnt/drive_b/Other/E01.mkv".into(),
            is_dir: false,
            is_deleted: false,
        },
        RcloneRefreshHint {
            path: "/mnt/shared/Film/M.mkv".into(),
            is_dir: false,
            is_deleted: false,
        },
    ];

    let planned = plan_rclone_refreshes(&shared, &target, &hints);
    assert_eq!(
        planned,
        vec![
            ("media/Shows/A".to_string(), false),
            ("shared/Film".to_string(), false),
        ]
    );
}

#[test]
fn test_plan_rclone_refreshes_folds_siblings_and_enforces_hard_cap() {
    let target = make_target("rc-storm", "http://127.0.0.1:5572");

    // 45 sibling dirs under Library/Sub plus 2 under Keep/Sub triggers sibling folding.
    let mut fold_hints = Vec::new();
    for i in 0..45 {
        fold_hints.push(RcloneRefreshHint {
            path: format!("/Library/Sub/Item{:02}/file.mkv", i),
            is_dir: false,
            is_deleted: false,
        });
    }
    for i in 0..2 {
        fold_hints.push(RcloneRefreshHint {
            path: format!("/Keep/Sub/Small{:02}/file.mkv", i),
            is_dir: false,
            is_deleted: false,
        });
    }
    let folded = plan_rclone_refreshes(&[], &target, &fold_hints);
    assert!(folded.contains(&("Library/Sub".to_string(), false)));
    assert!(folded.contains(&("Keep/Sub/Small00".to_string(), false)));
    assert!(folded.contains(&("Keep/Sub/Small01".to_string(), false)));
    assert_eq!(folded.len(), 3);

    // Unfoldable distinct root-level dirs + recursive dirs must cap at MAX_RCLONE_REFRESH_DIRS
    // and prioritize recursive entries over non-recursive ones.
    let mut cap_hints = Vec::new();
    for i in 0..5 {
        cap_hints.push(RcloneRefreshHint {
            path: format!("/RecRoot{:02}/Sub", i),
            is_dir: true,
            is_deleted: false,
        });
    }
    for i in 0..50 {
        cap_hints.push(RcloneRefreshHint {
            path: format!("/FlatDir{:02}/file.mkv", i),
            is_dir: false,
            is_deleted: false,
        });
    }
    let capped = plan_rclone_refreshes(&[], &target, &cap_hints);
    assert_eq!(capped.len(), MAX_RCLONE_REFRESH_DIRS);
    let rec_count = capped.iter().filter(|(_, rec)| *rec).count();
    assert_eq!(rec_count, 5);
    let sorted_check: Vec<_> = capped.iter().map(|(d, _)| d.clone()).collect();
    let mut expected_sorted = sorted_check.clone();
    expected_sorted.sort();
    assert_eq!(sorted_check, expected_sorted);
}

#[tokio::test]
async fn test_rclone_control_noop_full_refresh_auth_errors_and_cancellation() {
    use axum::http::{header::AUTHORIZATION, HeaderMap, StatusCode};
    use axum::response::IntoResponse;
    use axum::{routing::post, Json, Router};

    let last_auth = Arc::new(parking_lot::Mutex::new(Option::<String>::None));
    let last_body = Arc::new(parking_lot::Mutex::new(Value::Null));

    let app = Router::new()
        .route(
            "/rc/noop",
            post({
                let last_auth = Arc::clone(&last_auth);
                let last_body = Arc::clone(&last_body);
                move |headers: HeaderMap, Json(body): Json<Value>| async move {
                    *last_auth.lock() = headers
                        .get(AUTHORIZATION)
                        .and_then(|v| v.to_str().ok())
                        .map(str::to_string);
                    *last_body.lock() = body;
                    (StatusCode::OK, Json(json!({ "ping": "strmflow" }))).into_response()
                }
            }),
        )
        .route(
            "/vfs/refresh",
            post({
                let last_body = Arc::clone(&last_body);
                move |Json(body): Json<Value>| async move {
                    *last_body.lock() = body;
                    (StatusCode::OK, Json(json!({ "result": { "": "OK" } }))).into_response()
                }
            }),
        )
        .route(
            "/custom/app-err",
            post(|| async { (StatusCode::OK, Json(json!({ "error": "vfs not found" }))) }),
        )
        .route(
            "/custom/bad-json",
            post(|| async { (StatusCode::OK, "not-json") }),
        )
        .route(
            "/custom/status-err",
            post(|| async { (StatusCode::UNAUTHORIZED, "denied") }),
        );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let dispatcher = IntegrationDispatcher::new().unwrap();
    let mut target = make_target("rc-main", &format!("http://{}", addr));
    target.username = "admin".into();
    target.password = "pass123".into();

    let ping_msg = test_or_full_refresh_rclone(&dispatcher, &target, false)
        .await
        .unwrap();
    assert!(ping_msg.contains("RC 连通正常"));
    assert_eq!(*last_body.lock(), json!({ "ping": "strmflow" }));
    assert!(last_auth
        .lock()
        .as_deref()
        .is_some_and(|v| v.starts_with("Basic ")));

    let full_msg = test_or_full_refresh_rclone(&dispatcher, &target, true)
        .await
        .unwrap();
    assert!(full_msg.contains("已触发全盘强制刷新"));
    assert_eq!(
        *last_body.lock(),
        json!({ "dir": "", "recursive": "true", "_async": true })
    );

    let mut app_err_target = target.clone();
    app_err_target.endpoint = "/custom/app-err".into();
    let err = test_or_full_refresh_rclone(&dispatcher, &app_err_target, true)
        .await
        .unwrap_err();
    assert!(err.to_string().contains("应用层错误"));

    let mut bad_json_target = target.clone();
    bad_json_target.endpoint = "/custom/bad-json".into();
    assert!(
        test_or_full_refresh_rclone(&dispatcher, &bad_json_target, true)
            .await
            .unwrap_err()
            .to_string()
            .contains("应用层错误")
    );

    let mut status_err_target = target.clone();
    status_err_target.endpoint = "/custom/status-err".into();
    assert!(
        test_or_full_refresh_rclone(&dispatcher, &status_err_target, true)
            .await
            .unwrap_err()
            .to_string()
            .contains("HTTP 401")
    );

    let mut disabled = target.clone();
    disabled.enabled = false;
    assert!(
        full_refresh_rclone_targets_report(&dispatcher, &[disabled.clone()])
            .await
            .is_empty()
    );

    let logs = full_refresh_rclone_targets(&dispatcher, &[target.clone(), status_err_target]).await;
    assert_eq!(logs.len(), 2);
    assert!(logs[0].contains("已触发全盘强制刷新"));
    assert!(logs[1].contains("失败:"));

    dispatcher.update_outbound_policy(true, &[]);
    assert!(test_or_full_refresh_rclone(&dispatcher, &target, false)
        .await
        .is_err());

    dispatcher.update_outbound_policy(false, &[]);
    let (shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(true);
    let _keep_tx = shutdown_tx;
    dispatcher.set_shutdown_rx(shutdown_rx);
    assert!(test_or_full_refresh_rclone(&dispatcher, &target, false)
        .await
        .unwrap_err()
        .to_string()
        .contains("已取消"));
    let cancelled_report = full_refresh_rclone_targets_report(&dispatcher, &[target]).await;
    assert!(cancelled_report.has_failures());

    server.abort();
}

#[tokio::test]
async fn test_notify_rclone_batch_app_error_cancel_and_ordering() {
    use axum::extract::Query;
    use axum::http::StatusCode;
    use axum::response::IntoResponse;
    use axum::{routing::post, Json, Router};
    use std::collections::HashMap;

    let app = Router::new()
        .route(
            "/ok/vfs/refresh",
            post(
                |Query(q): Query<HashMap<String, String>>, Json(body): Json<Value>| async move {
                    let dir = body["dir"].as_str().unwrap_or_default().to_string();
                    if dir == "BadApp" {
                        (
                            StatusCode::OK,
                            Json(json!({ "result": { "BadApp": "dir missing" } })),
                        )
                            .into_response()
                    } else if dir == "SyncDir" && q.contains_key("_async") {
                        (StatusCode::BAD_REQUEST, "unexpected _async in sync mode").into_response()
                    } else {
                        (StatusCode::OK, Json(json!({ "result": { "": "OK" } }))).into_response()
                    }
                },
            ),
        )
        .route(
            "/err404/vfs/refresh",
            post(|| async { (StatusCode::NOT_FOUND, "missing") }),
        );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let dispatcher = IntegrationDispatcher::new().unwrap();
    let ok_target = make_target("rc-ok", &format!("http://{}/ok", addr));
    let err_target = make_target("rc-err", &format!("http://{}/err404", addr));
    let mut blank_host = make_target("rc-blank", "   ");
    blank_host.enabled = true;

    assert!(notify_rclone(
        &dispatcher,
        &[],
        std::slice::from_ref(&ok_target),
        &[],
        false
    )
    .await
    .is_empty());

    let hints = vec![
        RcloneRefreshHint {
            path: "/SyncDir/a.mkv".into(),
            is_dir: false,
            is_deleted: false,
        },
        RcloneRefreshHint {
            path: "/BadApp/b.mkv".into(),
            is_dir: false,
            is_deleted: false,
        },
    ];

    let report = notify_rclone_report_with_control(
        &dispatcher,
        &[],
        &[blank_host, ok_target.clone(), err_target],
        &hints,
        true,
        None,
    )
    .await;
    assert_eq!(report.succeeded, 1);
    assert_eq!(report.failed.len(), 3);
    let logs = report.into_logs();
    assert!(logs[0].contains("rc-ok"));
    assert!(logs.iter().any(|l| l.contains("应用层错误")));
    assert!(logs.iter().any(|l| l.contains("HTTP 404")));

    // Pre-cancelled JobControl must skip all planned directories immediately.
    let ctrl = JobControl::new();
    ctrl.cancel();
    let cancelled = notify_rclone_report_with_control(
        &dispatcher,
        &[],
        std::slice::from_ref(&ok_target),
        &hints,
        false,
        Some(&ctrl),
    )
    .await;
    assert_eq!(cancelled.succeeded, 0);
    assert_eq!(cancelled.failed.len(), 1);
    assert!(cancelled.into_logs()[0].contains("已取消"));

    // Outbound policy block must record URL validation failure.
    dispatcher.update_outbound_policy(true, &[]);
    let blocked =
        notify_rclone_report_with_control(&dispatcher, &[], &[ok_target], &hints, false, None)
            .await;
    assert_eq!(blocked.failed.len(), 1);
    assert!(blocked.into_logs()[0].contains("URL 校验失败"));

    server.abort();
}

#[tokio::test]
async fn test_rclone_control_cancels_stalled_response_body_read() {
    use axum::{body::Body, http::StatusCode, routing::post, Router};
    use futures::stream;
    use std::time::Duration;
    use tokio::sync::Notify;

    let body_started = Arc::new(Notify::new());
    let body_started_srv = Arc::clone(&body_started);
    let app = Router::new().route(
        "/rc/noop",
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

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let dispatcher = IntegrationDispatcher::new().unwrap();
    let (shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
    dispatcher.set_shutdown_rx(shutdown_rx);

    let body_wait = Arc::clone(&body_started);
    let canceller = tokio::spawn(async move {
        body_wait.notified().await;
        shutdown_tx.send_replace(true);
    });

    let target = make_target("rc-stall", &format!("http://{}", addr));
    let err = tokio::time::timeout(
        Duration::from_millis(600),
        test_or_full_refresh_rclone(&dispatcher, &target, false),
    )
    .await
    .expect("stalled rclone control body read should cancel promptly")
    .unwrap_err();
    assert!(err.to_string().contains("已取消"));

    canceller.await.unwrap();
    server.abort();
}

#[test]
fn test_inspect_rclone_json_body_rejects_non_object_json_and_redacts_password() {
    for raw in ["[]", r#""failed with secret-pass""#, "42", "true", "null"] {
        let err = inspect_rclone_json_body(raw, "secret-pass")
            .expect_err("non-object JSON must be rejected");
        assert!(
            err.contains("unexpected non-object JSON"),
            "unexpected error for {}: {}",
            raw,
            err
        );
        assert!(
            !err.contains("secret-pass"),
            "password leaked in error for {}: {}",
            raw,
            err
        );
    }
}
