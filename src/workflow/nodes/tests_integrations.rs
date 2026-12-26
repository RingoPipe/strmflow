use super::super::template::UpstreamContext;
use super::execute_single_node;
use crate::db::Database;
use crate::engine::{JobControl, SyncCoordinator};
use crate::gdrive::GoogleDriveHub;
use crate::integrations::IntegrationDispatcher;
use crate::models::{RcloneTarget, WorkflowErrorPolicy, WorkflowNode};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use uuid::Uuid;

fn make_test_coord(prefix: &str) -> (PathBuf, SyncCoordinator) {
    let tmp_dir = std::env::temp_dir().join(format!(
        "strmflow_wf_{}_{}",
        prefix,
        Uuid::new_v4().simple()
    ));
    std::fs::create_dir_all(&tmp_dir).unwrap();
    let db = Database::open(&tmp_dir.join("test.db")).unwrap();
    let gdrive = GoogleDriveHub::new("", 10.0).unwrap();
    let dispatcher = IntegrationDispatcher::new().unwrap();
    let coord = SyncCoordinator::new(db, gdrive, dispatcher);
    (tmp_dir, coord)
}

fn make_test_node(id: &str, kind: &str, config: Value) -> WorkflowNode {
    WorkflowNode {
        id: id.into(),
        kind: kind.into(),
        label: id.into(),
        x: 0.0,
        y: 0.0,
        config,
        on_error: WorkflowErrorPolicy::Stop,
    }
}

async fn spawn_http_stub(
    captured: Arc<Mutex<Vec<String>>>,
) -> (std::net::SocketAddr, tokio::task::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let handle = tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else {
                break;
            };
            let mut buf = [0u8; 4096];
            let n = sock.read(&mut buf).await.unwrap_or(0);
            let req_text = String::from_utf8_lossy(&buf[..n]).to_string();
            let is_fail = req_text.starts_with("DELETE /fail");
            captured.lock().unwrap().push(req_text);
            let resp = if is_fail {
                "HTTP/1.1 500 Internal Server Error\r\nContent-Length: 4\r\n\r\nfail"
            } else {
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 21\r\n\r\n{\"result\":{\"/\":\"OK\"}}"
            };
            let _ = sock.write_all(resp.as_bytes()).await;
        }
    });
    (addr, handle)
}

#[tokio::test]
async fn test_action_rclone_emby_and_notify_nodes() {
    let (tmp_dir, coord) = make_test_coord("integrations");
    let ctx = UpstreamContext {
        ok: true,
        strm_created: 7,
        summaries: vec!["同步完成".into()],
        ..Default::default()
    };

    let r_empty = execute_single_node(
        coord.clone(),
        "WF".into(),
        "Manual".into(),
        make_test_node("rc0", "rclone_refresh", json!({})),
        ctx.clone(),
        Arc::new(JobControl::new()),
    )
    .await;
    assert_eq!(r_empty.run.status, "success");
    assert_eq!(r_empty.run.summary, "未配置已启用的 Rclone 目标");

    let captured = Arc::new(Mutex::new(Vec::new()));
    let (addr, server) = spawn_http_stub(captured).await;
    let mut app_cfg = coord.db.load_config().unwrap();
    app_cfg.rclone_targets.push(RcloneTarget {
        id: "rc1".into(),
        name: "LocalRC".into(),
        enabled: true,
        host: format!("http://127.0.0.1:{}", addr.port()),
        endpoint: "/vfs/refresh".into(),
        username: String::new(),
        password: String::new(),
        clear_password: false,
        timeout_seconds: 10,
        wait_sync: true,
        mappings: vec![],
        regex_mappings: vec![],
    });
    coord.db.save_config(&app_cfg).await.unwrap();

    let r_ok = execute_single_node(
        coord.clone(),
        "WF".into(),
        "Manual".into(),
        make_test_node("rc1", "rclone_refresh", json!({})),
        ctx.clone(),
        Arc::new(JobControl::new()),
    )
    .await;
    assert_eq!(r_ok.run.status, "success");
    assert!(r_ok.run.summary.contains("LocalRC"));
    server.abort();

    let e1 = execute_single_node(
        coord.clone(),
        "WF".into(),
        "Manual".into(),
        make_test_node("em1", "emby_refresh", json!({})),
        ctx.clone(),
        Arc::new(JobControl::new()),
    )
    .await;
    assert_eq!(e1.run.status, "failed");
    assert!(e1
        .run
        .error
        .as_deref()
        .unwrap_or("")
        .contains("未配置 Emby 刷新目标路径"));

    let e2 = execute_single_node(
        coord.clone(),
        "WF".into(),
        "Manual".into(),
        make_test_node(
            "em2",
            "emby_refresh",
            json!({"target_path": "/media/movies"}),
        ),
        ctx.clone(),
        Arc::new(JobControl::new()),
    )
    .await;
    assert_eq!(e2.run.status, "failed");
    assert!(e2.run.error.as_deref().unwrap_or("").contains("Emby"));

    let n1 = execute_single_node(
        coord.clone(),
        "DailyFlow".into(),
        "Cron".into(),
        make_test_node(
            "nt1",
            "notify_message",
            json!({
                "title": "[{{workflow_name}}] +{{strm_created}}",
                "body": "{{summary}}"
            }),
        ),
        ctx,
        Arc::new(JobControl::new()),
    )
    .await;
    assert_eq!(n1.run.status, "success");
    assert_eq!(
        n1.run.summary,
        "已发送通知（无启用推送渠道）：[DailyFlow] +7"
    );

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[tokio::test]
async fn test_action_http_request_methods_headers_templates_and_errors() {
    let (tmp_dir, coord) = make_test_coord("http_req");
    let captured: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let (addr, server) = spawn_http_stub(captured.clone()).await;

    let ctx = UpstreamContext {
        ok: true,
        strm_created: 3,
        summaries: vec!["sync ok".into()],
        trigger_payload: json!({"id": 9}),
        ..Default::default()
    };

    let r_empty = execute_single_node(
        coord.clone(),
        "WF".into(),
        "Manual".into(),
        make_test_node("h0", "http_request", json!({})),
        ctx.clone(),
        Arc::new(JobControl::new()),
    )
    .await;
    assert_eq!(r_empty.run.status, "failed");
    assert!(r_empty
        .run
        .error
        .as_deref()
        .unwrap_or("")
        .contains("未配置 HTTP 请求 URL"));

    let post_url = format!("http://127.0.0.1:{}/hook", addr.port());
    let r_post = execute_single_node(
        coord.clone(),
        "MyFlow".into(),
        "Webhook".into(),
        make_test_node(
            "h1",
            "http_request",
            json!({
                "url": post_url,
                "method": "post",
                "headers": {"X-Custom-Token": "abc123"},
                "body": "{\"wf\":\"{{workflow_name}}\",\"created\":{{strm_created}}}"
            }),
        ),
        ctx.clone(),
        Arc::new(JobControl::new()),
    )
    .await;
    assert_eq!(
        r_post.run.status, "success",
        "error: {:?}",
        r_post.run.error
    );
    assert!(r_post.run.summary.contains("HTTP POST"));
    assert!(r_post.run.summary.contains("-> 200"));

    let fail_url = format!("http://127.0.0.1:{}/fail", addr.port());
    let r_fail = execute_single_node(
        coord.clone(),
        "MyFlow".into(),
        "Webhook".into(),
        make_test_node(
            "h2",
            "http_request",
            json!({"url": fail_url, "method": "DELETE"}),
        ),
        ctx,
        Arc::new(JobControl::new()),
    )
    .await;
    assert_eq!(r_fail.run.status, "failed");
    assert!(r_fail.run.error.as_deref().unwrap_or("").contains("500"));

    let reqs = captured.lock().unwrap();
    assert_eq!(reqs.len(), 2);
    assert!(reqs[0].starts_with("POST /hook"));
    assert!(reqs[0].to_lowercase().contains("x-custom-token: abc123"));
    assert!(reqs[0]
        .to_lowercase()
        .contains("content-type: application/json"));
    assert!(reqs[0].contains("{\"wf\":\"MyFlow\",\"created\":3}"));
    assert!(reqs[1].starts_with("DELETE /fail"));

    server.abort();
    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[tokio::test]
async fn test_workflow_rclone_refresh_node_runs_targets_in_parallel_when_one_delays() {
    use axum::{http::StatusCode, routing::post, Router};
    use std::time::Duration;

    let (tmp_dir, coord) = make_test_coord("rclone_parallel");
    let mut app_cfg = coord.db.load_config().unwrap();
    let mut handles = Vec::new();
    let barrier = Arc::new(tokio::sync::Barrier::new(3));

    for idx in 0..3 {
        let barrier_c = barrier.clone();
        let app = Router::new().route(
            "/vfs/refresh",
            post(move || {
                let b = barrier_c.clone();
                async move {
                    b.wait().await;
                    StatusCode::OK
                }
            }),
        );
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        handles.push(tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        }));
        app_cfg.rclone_targets.push(RcloneTarget {
            id: format!("wf-rc-{}", idx),
            name: format!("WfRC-{}", idx),
            enabled: true,
            host: format!("http://{}", addr),
            endpoint: "/vfs/refresh".into(),
            username: String::new(),
            password: String::new(),
            clear_password: false,
            timeout_seconds: 15,
            wait_sync: true,
            mappings: vec![],
            regex_mappings: vec![],
        });
    }
    coord.db.save_config(&app_cfg).await.unwrap();

    let out = tokio::time::timeout(
        Duration::from_secs(5),
        execute_single_node(
            coord.clone(),
            "WF".into(),
            "Manual".into(),
            make_test_node("rc_par", "rclone_refresh", json!({})),
            UpstreamContext::default(),
            Arc::new(JobControl::new()),
        ),
    )
    .await
    .expect("rclone_refresh workflow node must run all 3 targets concurrently");

    for h in handles {
        h.abort();
    }

    assert_eq!(out.run.status, "success", "error: {:?}", out.run.error);
    let pos0 = out.run.summary.find("WfRC-0").expect("missing WfRC-0");
    let pos1 = out.run.summary.find("WfRC-1").expect("missing WfRC-1");
    let pos2 = out.run.summary.find("WfRC-2").expect("missing WfRC-2");
    assert!(
        pos0 < pos1 && pos1 < pos2,
        "summary must preserve target order: {}",
        out.run.summary
    );

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[tokio::test]
async fn test_action_notify_message_delivers_title_and_body_to_telegram() {
    use axum::{routing::post, Json, Router};

    let last_msg = Arc::new(Mutex::new(Value::Null));
    let last_rich = Arc::new(Mutex::new(Value::Null));

    let app = Router::new()
        .route(
            "/botWF_TG_TOK/sendMessage",
            post({
                let out = last_msg.clone();
                move |Json(body): Json<Value>| async move {
                    *out.lock().unwrap() = body;
                    Json(json!({ "ok": true }))
                }
            }),
        )
        .route(
            "/botWF_TG_TOK/sendRichMessage",
            post({
                let out = last_rich.clone();
                move |Json(body): Json<Value>| async move {
                    *out.lock().unwrap() = body;
                    Json(json!({ "ok": true }))
                }
            }),
        );

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let srv_handle = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let tmp_dir =
        std::env::temp_dir().join(format!("strmflow_wf_notify_tg_{}", Uuid::new_v4().simple()));
    std::fs::create_dir_all(&tmp_dir).unwrap();
    let db = Database::open(&tmp_dir.join("test.db")).unwrap();
    let gdrive = GoogleDriveHub::new("", 10.0).unwrap();
    let dispatcher = IntegrationDispatcher::new()
        .unwrap()
        .with_telegram_api_base(format!("http://{}", addr));
    let coord = SyncCoordinator::new(db, gdrive, dispatcher);

    let ctx = UpstreamContext {
        ok: true,
        strm_created: 7,
        summaries: vec!["同步完成".into()],
        ..Default::default()
    };
    let node = make_test_node(
        "nt_tg",
        "notify_message",
        json!({
            "title": "[{{workflow_name}}] +{{strm_created}}",
            "body": "{{summary}}"
        }),
    );

    let mut app_cfg = coord.db.load_config().unwrap();
    app_cfg.telegram.enabled = true;
    app_cfg.telegram.bot_token = "WF_TG_TOK".into();
    app_cfg.telegram.chat_id = "-100777".into();
    app_cfg.telegram.use_google_proxy = false;
    app_cfg.telegram.notify_sync_task = true;
    app_cfg
        .telegram
        .custom_templates
        .insert("sync_task".into(), "<b>SYNC {{task_name}}</b>".into());
    app_cfg.telegram.custom_rich_templates.insert(
        "sync_task".into(),
        "<p><b>RICH SYNC {{task_name}}</b></p>".into(),
    );

    for (parse_mode, is_rich, rich_field) in [
        ("html", false, ""),
        ("rich_html", true, "html"),
        ("markdown", false, ""),
        ("rich_markdown", true, "markdown"),
        ("plain", false, ""),
    ] {
        app_cfg.telegram.parse_mode = parse_mode.into();
        coord.db.save_config(&app_cfg).await.unwrap();

        let out = execute_single_node(
            coord.clone(),
            "DailyFlow".into(),
            "Cron".into(),
            node.clone(),
            ctx.clone(),
            Arc::new(JobControl::new()),
        )
        .await;
        assert_eq!(
            out.run.status, "success",
            "mode {} failed: {:?}",
            parse_mode, out.run.error
        );

        let rendered = if is_rich {
            last_rich.lock().unwrap()["rich_message"][rich_field]
                .as_str()
                .unwrap_or_default()
                .to_string()
        } else {
            last_msg.lock().unwrap()["text"]
                .as_str()
                .unwrap_or_default()
                .to_string()
        };

        assert!(
            rendered.contains("DailyFlow") && rendered.contains("7"),
            "mode {} missing rendered title: {}",
            parse_mode,
            rendered
        );
        assert!(
            rendered.contains("同步完成"),
            "mode {} missing rendered body: {}",
            parse_mode,
            rendered
        );
    }

    srv_handle.abort();
    let _ = std::fs::remove_dir_all(&tmp_dir);
}

fn make_rclone_target(id: &str, name: &str, host: String, endpoint: &str) -> RcloneTarget {
    RcloneTarget {
        id: id.into(),
        name: name.into(),
        enabled: true,
        host,
        endpoint: endpoint.into(),
        username: String::new(),
        password: String::new(),
        clear_password: false,
        timeout_seconds: 10,
        wait_sync: true,
        mappings: vec![],
        regex_mappings: vec![],
    }
}

#[tokio::test]
async fn test_action_rclone_refresh_propagates_http_500_transport_and_app_errors() {
    use axum::{http::StatusCode, routing::post, Json, Router};

    let app = Router::new()
        .route(
            "/vfs/fail500",
            post(|| async { (StatusCode::INTERNAL_SERVER_ERROR, "boom") }),
        )
        .route(
            "/vfs/apperr",
            post(|| async { Json(json!({ "error": "dir missing" })) }),
        );
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let dead_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let dead_addr = dead_listener.local_addr().unwrap();
    drop(dead_listener);

    let (tmp_dir, coord) = make_test_coord("rclone_errors");
    let ctx = UpstreamContext::default();

    let mut app_cfg = coord.db.load_config().unwrap();
    app_cfg.rclone_targets = vec![make_rclone_target(
        "rc_500",
        "Fail500",
        format!("http://{}", addr),
        "/vfs/fail500",
    )];
    coord.db.save_config(&app_cfg).await.unwrap();

    let full_500 = execute_single_node(
        coord.clone(),
        "WF".into(),
        "Manual".into(),
        make_test_node("rc_full_500", "rclone_refresh", json!({})),
        ctx.clone(),
        Arc::new(JobControl::new()),
    )
    .await;
    assert_eq!(full_500.run.status, "failed");
    let full_err = full_500.run.error.as_deref().unwrap_or("");
    assert!(
        full_err.contains("Fail500") && full_err.contains("500"),
        "{full_err}"
    );

    let path_500 = execute_single_node(
        coord.clone(),
        "WF".into(),
        "Manual".into(),
        make_test_node(
            "rc_path_500",
            "rclone_refresh",
            json!({"path": "/media/movies"}),
        ),
        ctx.clone(),
        Arc::new(JobControl::new()),
    )
    .await;
    assert_eq!(path_500.run.status, "failed");
    let path_err = path_500.run.error.as_deref().unwrap_or("");
    assert!(
        path_err.contains("Fail500") && path_err.contains("500"),
        "{path_err}"
    );

    app_cfg.rclone_targets = vec![make_rclone_target(
        "rc_app",
        "AppErrRC",
        format!("http://{}", addr),
        "/vfs/apperr",
    )];
    coord.db.save_config(&app_cfg).await.unwrap();

    let path_app_err = execute_single_node(
        coord.clone(),
        "WF".into(),
        "Manual".into(),
        make_test_node(
            "rc_path_app",
            "rclone_refresh",
            json!({"path": "/media/movies"}),
        ),
        ctx.clone(),
        Arc::new(JobControl::new()),
    )
    .await;
    assert_eq!(path_app_err.run.status, "failed");
    assert!(path_app_err
        .run
        .error
        .as_deref()
        .unwrap_or("")
        .contains("应用层错误"));

    app_cfg.rclone_targets = vec![make_rclone_target(
        "rc_dead",
        "ConnRefused",
        format!("http://{}", dead_addr),
        "/vfs/refresh",
    )];
    coord.db.save_config(&app_cfg).await.unwrap();

    let full_refused = execute_single_node(
        coord.clone(),
        "WF".into(),
        "Manual".into(),
        make_test_node("rc_full_dead", "rclone_refresh", json!({})),
        ctx.clone(),
        Arc::new(JobControl::new()),
    )
    .await;
    assert_eq!(full_refused.run.status, "failed");
    assert!(full_refused
        .run
        .error
        .as_deref()
        .unwrap_or("")
        .contains("ConnRefused"));

    let path_refused = execute_single_node(
        coord.clone(),
        "WF".into(),
        "Manual".into(),
        make_test_node(
            "rc_path_dead",
            "rclone_refresh",
            json!({"path": "/media/movies"}),
        ),
        ctx,
        Arc::new(JobControl::new()),
    )
    .await;
    assert_eq!(path_refused.run.status, "failed");
    assert!(path_refused
        .run
        .error
        .as_deref()
        .unwrap_or("")
        .contains("ConnRefused"));

    server.abort();
    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[tokio::test]
async fn test_action_rclone_refresh_partial_multi_target_failure_returns_err() {
    use axum::{http::StatusCode, routing::post, Json, Router};

    let app = Router::new()
        .route(
            "/vfs/ok",
            post(|| async { Json(json!({ "result": { "/": "OK" } })) }),
        )
        .route(
            "/vfs/fail",
            post(|| async { (StatusCode::INTERNAL_SERVER_ERROR, "fail") }),
        );
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let (tmp_dir, coord) = make_test_coord("rclone_partial");
    let mut app_cfg = coord.db.load_config().unwrap();
    app_cfg.rclone_targets = vec![
        make_rclone_target("rc_ok", "GoodRC", format!("http://{}", addr), "/vfs/ok"),
        make_rclone_target("rc_bad", "BadRC", format!("http://{}", addr), "/vfs/fail"),
    ];
    coord.db.save_config(&app_cfg).await.unwrap();

    let full_report = coord
        .dispatcher
        .full_refresh_rclone_targets_report(&app_cfg.rclone_targets)
        .await;
    assert_eq!(full_report.succeeded, 1);
    assert_eq!(full_report.failed.len(), 1);
    assert!(full_report.has_failures());
    assert_eq!(full_report.logs.len(), 2);
    assert!(full_report.failed[0].contains("BadRC"));

    let full_node = execute_single_node(
        coord.clone(),
        "WF".into(),
        "Manual".into(),
        make_test_node("rc_partial_full", "rclone_refresh", json!({})),
        UpstreamContext::default(),
        Arc::new(JobControl::new()),
    )
    .await;
    assert_eq!(full_node.run.status, "failed");
    let err = full_node.run.error.as_deref().unwrap_or("");
    assert!(err.contains("BadRC"), "{err}");
    assert!(!err.contains("GoodRC"), "{err}");

    let path_node = execute_single_node(
        coord.clone(),
        "WF".into(),
        "Manual".into(),
        make_test_node(
            "rc_partial_path",
            "rclone_refresh",
            json!({"path": "/media/tv"}),
        ),
        UpstreamContext::default(),
        Arc::new(JobControl::new()),
    )
    .await;
    assert_eq!(path_node.run.status, "failed");
    let path_err = path_node.run.error.as_deref().unwrap_or("");
    assert!(path_err.contains("BadRC"), "{path_err}");
    assert!(!path_err.contains("GoodRC"), "{path_err}");

    server.abort();
    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[tokio::test]
async fn test_action_notify_message_propagates_channel_failures_and_partial_broadcast() {
    use axum::{http::StatusCode, routing::post, Json, Router};

    let app = Router::new()
        .route(
            "/botTG_OK/sendMessage",
            post(|| async { Json(json!({ "ok": true })) }),
        )
        .route(
            "/botTG_429/sendMessage",
            post(|| async {
                (
                    StatusCode::TOO_MANY_REQUESTS,
                    Json(json!({ "ok": false, "description": "Too Many Requests" })),
                )
            }),
        )
        .route(
            "/botTG_RICH/sendRichMessage",
            post(|| async {
                (
                    StatusCode::TOO_MANY_REQUESTS,
                    Json(json!({ "ok": false, "description": "Too Many Requests" })),
                )
            }),
        )
        .route(
            "/cgi-bin/webhook/send",
            post(|| async { (StatusCode::INTERNAL_SERVER_ERROR, "wechat down") }),
        )
        .route(
            "/custom-fail",
            post(|| async { (StatusCode::INTERNAL_SERVER_ERROR, "custom down") }),
        );
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let tmp_dir = std::env::temp_dir().join(format!(
        "strmflow_wf_notify_fail_{}",
        Uuid::new_v4().simple()
    ));
    std::fs::create_dir_all(&tmp_dir).unwrap();
    let db = Database::open(&tmp_dir.join("test.db")).unwrap();
    let gdrive = GoogleDriveHub::new("", 10.0).unwrap();
    let dispatcher = IntegrationDispatcher::new()
        .unwrap()
        .with_telegram_api_base(format!("http://{}", addr));
    let coord = SyncCoordinator::new(db, gdrive, dispatcher);

    let mut app_cfg = coord.db.load_config().unwrap();
    app_cfg.telegram.enabled = true;
    app_cfg.telegram.bot_token = "TG_429".into();
    app_cfg.telegram.chat_id = "-1001".into();
    app_cfg.telegram.notify_sync_task = true;
    app_cfg.telegram.parse_mode = "plain".into();
    coord.db.save_config(&app_cfg).await.unwrap();

    let tg_fail = execute_single_node(
        coord.clone(),
        "WF".into(),
        "Manual".into(),
        make_test_node(
            "nt_tg_429",
            "notify_message",
            json!({"title": "Alert", "body": "Body"}),
        ),
        UpstreamContext::default(),
        Arc::new(JobControl::new()),
    )
    .await;
    assert_eq!(tg_fail.run.status, "failed");
    assert!(tg_fail
        .run
        .error
        .as_deref()
        .unwrap_or("")
        .contains("Telegram 发送失败"));

    app_cfg.telegram.bot_token = "TG_RICH".into();
    app_cfg.telegram.parse_mode = "rich_html".into();
    coord.db.save_config(&app_cfg).await.unwrap();

    let tg_rich_429 = execute_single_node(
        coord.clone(),
        "WF".into(),
        "Manual".into(),
        make_test_node(
            "nt_tg_rich_429",
            "notify_message",
            json!({"title": "Alert", "body": "Body"}),
        ),
        UpstreamContext::default(),
        Arc::new(JobControl::new()),
    )
    .await;
    assert_eq!(tg_rich_429.run.status, "failed");
    assert!(tg_rich_429
        .run
        .error
        .as_deref()
        .unwrap_or("")
        .contains("Telegram 发送失败"));

    app_cfg.telegram.bot_token = "TG_OK".into();
    app_cfg.telegram.parse_mode = "plain".into();
    app_cfg.wechat.enabled = true;
    app_cfg.wechat.notify_sync_task = true;
    app_cfg.wechat.mode = "webhook_bot".into();
    app_cfg.wechat.bot_webhook_key = "test-key".into();
    app_cfg.wechat.proxy_url = format!("http://{}", addr);
    app_cfg.custom_notify.enabled = true;
    app_cfg.custom_notify.url = format!("http://{}/custom-fail", addr);
    coord.db.save_config(&app_cfg).await.unwrap();

    let report = coord
        .dispatcher
        .broadcast_notification_report(
            &app_cfg,
            &coord.gdrive.get_client(),
            "sync_task",
            "Alert",
            "Body",
        )
        .await;
    assert_eq!(report.succeeded, 1);
    assert_eq!(report.failed.len(), 2);
    assert_eq!(report.logs.len(), 3);
    assert!(report.has_failures());

    let multi_fail = execute_single_node(
        coord.clone(),
        "WF".into(),
        "Manual".into(),
        make_test_node(
            "nt_multi",
            "notify_message",
            json!({"title": "Alert", "body": "Body"}),
        ),
        UpstreamContext::default(),
        Arc::new(JobControl::new()),
    )
    .await;
    assert_eq!(multi_fail.run.status, "failed");
    let err = multi_fail.run.error.as_deref().unwrap_or("");
    assert!(err.contains("企业微信发送失败"), "{err}");
    assert!(err.contains("自定义通知发送失败"), "{err}");
    assert!(!err.contains("Telegram 发送失败"), "{err}");

    server.abort();
    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[tokio::test]
async fn test_action_http_request_trims_method_and_defaults_blank_to_post() {
    let (tmp_dir, coord) = make_test_coord("http_method_trim");
    let captured: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let (addr, server) = spawn_http_stub(captured.clone()).await;

    let url = format!("http://127.0.0.1:{}/probe", addr.port());
    let blank_method = execute_single_node(
        coord.clone(),
        "WF".into(),
        "Manual".into(),
        make_test_node(
            "h_blank",
            "http_request",
            json!({"url": url, "method": "   "}),
        ),
        UpstreamContext::default(),
        Arc::new(JobControl::new()),
    )
    .await;
    assert_eq!(
        blank_method.run.status, "success",
        "error: {:?}",
        blank_method.run.error
    );
    assert!(blank_method.run.summary.contains("HTTP POST"));

    let padded_get = execute_single_node(
        coord.clone(),
        "WF".into(),
        "Manual".into(),
        make_test_node(
            "h_padded",
            "http_request",
            json!({"url": url, "method": "  get  "}),
        ),
        UpstreamContext::default(),
        Arc::new(JobControl::new()),
    )
    .await;
    assert_eq!(
        padded_get.run.status, "success",
        "error: {:?}",
        padded_get.run.error
    );
    assert!(padded_get.run.summary.contains("HTTP GET"));

    {
        let reqs = captured.lock().unwrap();
        assert_eq!(reqs.len(), 2);
        assert!(reqs[0].starts_with("POST /probe"));
        assert!(reqs[1].starts_with("GET /probe"));
    }

    server.abort();
    coord.shutdown_log_writer().await;
    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[test]
fn test_sanitize_url_for_log_redacts_credentials_and_query_values() {
    use super::integrations::sanitize_url_for_log;

    let with_creds = sanitize_url_for_log(
        "https://alice:top-secret-pw@api.example.com:8443/hook?token=tok123&api_key=k999#frag",
    );
    assert!(!with_creds.contains("alice"));
    assert!(!with_creds.contains("top-secret-pw"));
    assert!(!with_creds.contains("tok123"));
    assert!(!with_creds.contains("k999"));
    assert!(!with_creds.contains("#frag"));
    assert!(with_creds.contains("api.example.com:8443/hook"));
    assert!(with_creds.contains("token=%2A%2A%2A") || with_creds.contains("token=***"));

    let plain = sanitize_url_for_log("http://127.0.0.1:8080/plain");
    assert_eq!(plain, "http://127.0.0.1:8080/plain");

    assert_eq!(
        sanitize_url_for_log("not a url with secret:pass"),
        "<invalid-url>"
    );
}

#[tokio::test]
async fn test_action_http_request_redacts_url_secrets_and_validates_method_and_headers() {
    let (tmp_dir, coord) = make_test_coord("http_hardening");
    let captured: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let (addr, server) = spawn_http_stub(captured.clone()).await;
    let ctx = UpstreamContext::default();

    // Success summary must redact query-string tokens.
    let ok_url = format!(
        "http://127.0.0.1:{}/hook?token=secret-tok&mode=fast",
        addr.port()
    );
    let ok_res = execute_single_node(
        coord.clone(),
        "WF".into(),
        "Manual".into(),
        make_test_node(
            "h_ok_redact",
            "http_request",
            json!({"url": ok_url, "method": "POST"}),
        ),
        ctx.clone(),
        Arc::new(JobControl::new()),
    )
    .await;
    assert_eq!(ok_res.run.status, "success", "err: {:?}", ok_res.run.error);
    assert!(!ok_res.run.summary.contains("secret-tok"));
    assert!(!ok_res.run.summary.contains("mode=fast"));

    // Non-2xx failure message must also redact query-string secrets.
    let fail_url = format!("http://127.0.0.1:{}/fail?api_key=fail-key", addr.port());
    let fail_res = execute_single_node(
        coord.clone(),
        "WF".into(),
        "Manual".into(),
        make_test_node(
            "h_fail_redact",
            "http_request",
            json!({"url": fail_url, "method": "DELETE"}),
        ),
        ctx.clone(),
        Arc::new(JobControl::new()),
    )
    .await;
    assert_eq!(fail_res.run.status, "failed");
    let fail_err = fail_res.run.error.as_deref().unwrap_or("");
    assert!(fail_err.contains("500"));
    assert!(!fail_err.contains("fail-key"));

    // Unsupported HTTP methods (including ones not dispatched by send_workflow_http_request) are rejected cleanly.
    for method in ["TRACE", "PATCH", "HEAD", "OPTIONS"] {
        let bad_method = execute_single_node(
            coord.clone(),
            "WF".into(),
            "Manual".into(),
            make_test_node(
                &format!("h_bad_method_{}", method.to_ascii_lowercase()),
                "http_request",
                json!({"url": format!("http://127.0.0.1:{}/hook", addr.port()), "method": method}),
            ),
            ctx.clone(),
            Arc::new(JobControl::new()),
        )
        .await;
        assert_eq!(bad_method.run.status, "failed", "method={method}");
        assert!(
            bad_method
                .run
                .error
                .as_deref()
                .unwrap_or("")
                .contains("不支持的 HTTP 请求方法"),
            "method={method}, err={:?}",
            bad_method.run.error
        );
    }

    {
        let reqs = captured.lock().unwrap();
        assert_eq!(reqs.len(), 2);
        assert!(reqs[0].starts_with("POST /hook"));
        assert!(reqs[1].starts_with("DELETE /fail"));
    }

    // Non-object headers and CRLF header values are rejected cleanly.
    let bad_headers_type = execute_single_node(
        coord.clone(),
        "WF".into(),
        "Manual".into(),
        make_test_node(
            "h_bad_hdr_type",
            "http_request",
            json!({
                "url": format!("http://127.0.0.1:{}/hook", addr.port()),
                "headers": ["not-an-object"]
            }),
        ),
        ctx.clone(),
        Arc::new(JobControl::new()),
    )
    .await;
    assert_eq!(bad_headers_type.run.status, "failed");
    assert!(bad_headers_type
        .run
        .error
        .as_deref()
        .unwrap_or("")
        .contains("JSON 对象"));

    let crlf_header = execute_single_node(
        coord.clone(),
        "WF".into(),
        "Manual".into(),
        make_test_node(
            "h_crlf",
            "http_request",
            json!({
                "url": format!("http://127.0.0.1:{}/hook", addr.port()),
                "headers": {"X-Test": "ok\r\nX-Injected: bad"}
            }),
        ),
        ctx,
        Arc::new(JobControl::new()),
    )
    .await;
    assert_eq!(crlf_header.run.status, "failed");
    assert!(crlf_header
        .run
        .error
        .as_deref()
        .unwrap_or("")
        .contains("非法换行或空字符"));

    server.abort();
    coord.shutdown_log_writer().await;
    let _ = std::fs::remove_dir_all(&tmp_dir);
}
