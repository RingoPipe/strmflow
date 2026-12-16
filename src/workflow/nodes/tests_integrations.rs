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
    use std::time::{Duration, Instant};

    let (tmp_dir, coord) = make_test_coord("rclone_parallel");
    let mut app_cfg = coord.db.load_config().unwrap();
    let mut handles = Vec::new();
    let delays_ms = [180u64, 30, 180];

    for (idx, delay) in delays_ms.iter().copied().enumerate() {
        let app = Router::new().route(
            "/vfs/refresh",
            post(move || async move {
                tokio::time::sleep(Duration::from_millis(delay)).await;
                StatusCode::OK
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

    let t0 = Instant::now();
    let out = execute_single_node(
        coord.clone(),
        "WF".into(),
        "Manual".into(),
        make_test_node("rc_par", "rclone_refresh", json!({})),
        UpstreamContext::default(),
        Arc::new(JobControl::new()),
    )
    .await;
    let elapsed = t0.elapsed();

    for h in handles {
        h.abort();
    }

    assert_eq!(out.run.status, "success", "error: {:?}", out.run.error);
    assert!(
        elapsed < Duration::from_millis(320),
        "rclone_refresh workflow node must run targets concurrently (<320ms vs serial >=390ms), took {:?}",
        elapsed
    );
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
