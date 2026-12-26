use super::super::*;
use hmac::{Hmac, Mac};
use parking_lot::Mutex;
use sha2::Sha256;
use std::collections::HashMap;
use std::sync::Arc;

type HmacSha256 = Hmac<Sha256>;

#[tokio::test]
async fn test_notify_outbound_webhooks_all_formats_chunking_headers_and_hmac() {
    use axum::{body::Bytes, http::HeaderMap, routing::post, Router};

    #[derive(Clone)]
    struct CapturedReq {
        headers: HashMap<String, String>,
        body: Vec<u8>,
    }

    let captured = Arc::new(Mutex::new(Vec::<CapturedReq>::new()));
    let app = Router::new().route(
        "/hook",
        post({
            let cap = captured.clone();
            move |headers: HeaderMap, body: Bytes| async move {
                let mut hmap = HashMap::new();
                for (k, v) in &headers {
                    if let Ok(s) = v.to_str() {
                        hmap.insert(k.as_str().to_ascii_lowercase(), s.to_string());
                    }
                }
                cap.lock().push(CapturedReq {
                    headers: hmap,
                    body: body.to_vec(),
                });
                axum::http::StatusCode::OK
            }
        }),
    );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let handle = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let dispatcher = IntegrationDispatcher::new().unwrap();
    let secret = "webhook-hmac-secret";
    let mut custom_headers = HashMap::new();
    custom_headers.insert("X-Custom-Token".into(), "tok-999".into());

    // NativeJson format + custom header + User-Agent + HMAC-SHA256
    let native_hook = OutboundWebhookConfig {
        id: "h-native".into(),
        name: "NativeHook".into(),
        enabled: true,
        url: format!("http://{}/hook", addr),
        format: WebhookFormat::NativeJson,
        custom_body_template: String::new(),
        secret: secret.into(),
        clear_secret: false,
        headers: custom_headers.clone(),
        path_mappings: vec![],
        regex_mappings: vec![],
        notify_unmatched: true,
        expand_folder_delete: false,
        timeout_seconds: 10,
    };
    let single_ev = vec![DownstreamChangeEvent {
        action: "create".into(),
        media_kind: "strm".into(),
        is_dir: false,
        cloud_rel_path: "/Movies/Demo/demo.mkv".into(),
        local_path: "/strm/Movies/Demo/demo.strm".into(),
        file_size: 4096,
    }];
    let logs = dispatcher
        .notify_outbound_webhooks(&[native_hook], "MyTask", "drv-1", &single_ev, &[])
        .await;
    assert_eq!(logs, vec!["下游管道 [NativeHook] 投递成功"]);
    {
        let reqs = captured.lock();
        assert_eq!(reqs.len(), 1);
        assert_eq!(
            reqs[0].headers.get("user-agent").map(String::as_str),
            Some("clouddrive2/0.9.8 StrmFlow/0.2.0")
        );
        assert_eq!(
            reqs[0].headers.get("x-custom-token").map(String::as_str),
            Some("tok-999")
        );
        let mut mac = HmacSha256::new_from_slice(secret.as_bytes()).unwrap();
        mac.update(&reqs[0].body);
        let expected_sig = format!(
            "sha256={}",
            mac.finalize()
                .into_bytes()
                .iter()
                .map(|b| format!("{:02x}", b))
                .collect::<String>()
        );
        assert_eq!(
            reqs[0]
                .headers
                .get("x-strmflow-signature")
                .map(String::as_str),
            Some(expected_sig.as_str())
        );
        let parsed: serde_json::Value = serde_json::from_slice(&reqs[0].body).unwrap();
        assert_eq!(parsed["event"], "strmflow.file_changes");
        assert_eq!(parsed["task_name"], "MyTask");
        assert_eq!(parsed["drive_id"], "drv-1");
        assert_eq!(parsed["changes"][0]["cloud_path"], "/Movies/Demo/demo.mkv");
        assert_eq!(parsed["changes"][0]["file_size"], 4096);
    }

    // Clouddrive2Compat chunking: 25 events -> 2 chunks (20 + 5)
    captured.lock().clear();
    let cd2_hook = OutboundWebhookConfig {
        id: "h-cd2".into(),
        name: "CD2Hook".into(),
        enabled: true,
        url: format!("http://{}/hook", addr),
        format: WebhookFormat::Clouddrive2Compat,
        custom_body_template: String::new(),
        secret: String::new(),
        clear_secret: false,
        headers: HashMap::new(),
        path_mappings: vec![],
        regex_mappings: vec![],
        notify_unmatched: true,
        expand_folder_delete: false,
        timeout_seconds: 10,
    };
    let chunk_events: Vec<DownstreamChangeEvent> = (1..=25)
        .map(|i| DownstreamChangeEvent {
            action: "create".into(),
            media_kind: "strm".into(),
            is_dir: false,
            cloud_rel_path: format!("/Movies/Show{}/ep.mkv", i),
            local_path: format!("/strm/Movies/Show{}/ep.strm", i),
            file_size: 100,
        })
        .collect();
    let cd2_logs = dispatcher
        .notify_outbound_webhooks(&[cd2_hook], "MyTask", "drv-1", &chunk_events, &[])
        .await;
    assert_eq!(cd2_logs.len(), 2);
    assert!(cd2_logs[0].contains("(批次 1/2)"));
    assert!(cd2_logs[1].contains("(批次 2/2)"));
    {
        let reqs = captured.lock();
        assert_eq!(reqs.len(), 2);
        let mut sizes: Vec<usize> = reqs
            .iter()
            .map(|r| {
                let v: serde_json::Value = serde_json::from_slice(&r.body).unwrap();
                v["data"].as_array().unwrap().len()
            })
            .collect();
        sizes.sort();
        assert_eq!(sizes, vec![5, 20]);
    }

    // CustomTemplate placeholders & notify_unmatched=false filtering
    captured.lock().clear();
    let tpl_hook = OutboundWebhookConfig {
        id: "h-tpl".into(),
        name: "TplHook".into(),
        enabled: true,
        url: format!("http://{}/hook", addr),
        format: WebhookFormat::CustomTemplate,
        custom_body_template:
            r#"{"act":"{{ACTION}}","cp":"{{FILE_PATH}}","lp":"{{LOCAL_PATH}}","dir":{{IS_DIR}},"sz":{{FILE_SIZE}},"t":"{{TASK_NAME}}"}"#
                .into(),
        secret: String::new(),
        clear_secret: false,
        headers: HashMap::new(),
        path_mappings: vec![PathRule {
            from_prefix: "/Movies".into(),
            to_prefix: "/MountedMovies".into(),
        }],
        regex_mappings: vec![],
        notify_unmatched: false,
        expand_folder_delete: false,
        timeout_seconds: 10,
    };
    let mixed_events = vec![
        DownstreamChangeEvent {
            action: "create".into(),
            media_kind: "strm".into(),
            is_dir: false,
            cloud_rel_path: "/Movies/Demo/demo.mkv".into(),
            local_path: "/strm/Movies/Demo/demo.strm".into(),
            file_size: 4096,
        },
        DownstreamChangeEvent {
            action: "create".into(),
            media_kind: "strm".into(),
            is_dir: false,
            cloud_rel_path: "/Other/Skip/skip.mkv".into(),
            local_path: "/strm/Other/Skip/skip.strm".into(),
            file_size: 512,
        },
    ];
    let tpl_logs = dispatcher
        .notify_outbound_webhooks(&[tpl_hook], "TplTask", "drv-1", &mixed_events, &[])
        .await;
    assert_eq!(tpl_logs, vec!["下游管道 [TplHook] 投递成功"]);
    {
        let reqs = captured.lock();
        assert_eq!(reqs.len(), 1);
        let parsed: serde_json::Value = serde_json::from_slice(&reqs[0].body).unwrap();
        assert_eq!(parsed["act"], "create");
        assert_eq!(parsed["cp"], "/MountedMovies/Demo/demo.mkv");
        assert_eq!(parsed["lp"], "/strm/Movies/Demo/demo.strm");
        assert_eq!(parsed["dir"], false);
        assert_eq!(parsed["sz"], 4096);
        assert_eq!(parsed["t"], "TplTask");
    }

    handle.abort();
}

#[tokio::test]
async fn test_custom_template_json_escapes_special_characters_and_keeps_scalars_unquoted() {
    use axum::{body::Bytes, routing::post, Router};

    let captured = Arc::new(Mutex::new(Vec::<Vec<u8>>::new()));
    let app = Router::new().route(
        "/hook",
        post({
            let cap = captured.clone();
            move |body: Bytes| async move {
                cap.lock().push(body.to_vec());
                axum::http::StatusCode::OK
            }
        }),
    );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let handle = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let dispatcher = IntegrationDispatcher::new().unwrap();
    let custom_hook = OutboundWebhookConfig {
        id: "h-tpl-esc".into(),
        name: "TplEscapeHook".into(),
        enabled: true,
        url: format!("http://{}/hook", addr),
        format: WebhookFormat::CustomTemplate,
        custom_body_template: r#"{"a":"{{ACTION}}","a2":"{{action}}","fp":"{{FILE_PATH}}","p":"{{path}}","lp":"{{LOCAL_PATH}}","dir":{{IS_DIR}},"sz":{{FILE_SIZE}},"task":"{{TASK_NAME}}"}"#.into(),
        secret: String::new(),
        clear_secret: false,
        headers: HashMap::new(),
        path_mappings: vec![],
        regex_mappings: vec![],
        notify_unmatched: true,
        expand_folder_delete: false,
        timeout_seconds: 10,
    };
    let default_tpl_hook = OutboundWebhookConfig {
        id: "h-tpl-default-esc".into(),
        name: "TplDefaultEscapeHook".into(),
        custom_body_template: String::new(),
        ..custom_hook.clone()
    };

    let tricky_event = vec![DownstreamChangeEvent {
        action: "create".into(),
        media_kind: "strm".into(),
        is_dir: true,
        cloud_rel_path: "/Movies/\"Quote\"\\Backslash\tTab\nLine/{{TASK_NAME}}.mkv".into(),
        local_path: "C:\\Media\\Show \"1\"\\ep\n1.strm".into(),
        file_size: 987654321,
    }];
    let tricky_task = "Task \"Alpha\"\\Beta\t\n";

    let report = dispatcher
        .notify_outbound_webhooks_preoptimized_report(
            &[custom_hook, default_tpl_hook],
            tricky_task,
            "drv-esc",
            &tricky_event,
        )
        .await;
    assert_eq!(report.succeeded, 2);
    assert!(report.failed.is_empty());

    let reqs = captured.lock().clone();
    assert_eq!(reqs.len(), 2);

    let parsed_custom: serde_json::Value = serde_json::from_slice(&reqs[0])
        .expect("custom template with special characters must produce valid JSON");
    assert_eq!(parsed_custom["a"], "create");
    assert_eq!(parsed_custom["a2"], "create");
    assert_eq!(
        parsed_custom["fp"],
        "/Movies/\"Quote\"/Backslash\tTab\nLine/{{TASK_NAME}}.mkv"
    );
    assert_eq!(
        parsed_custom["p"],
        "/Movies/\"Quote\"/Backslash\tTab\nLine/{{TASK_NAME}}.mkv"
    );
    assert_eq!(parsed_custom["lp"], "C:\\Media\\Show \"1\"\\ep\n1.strm");
    assert_eq!(parsed_custom["dir"], serde_json::Value::Bool(true));
    assert_eq!(parsed_custom["sz"], serde_json::json!(987654321));
    assert_eq!(parsed_custom["task"], tricky_task);

    let parsed_default: serde_json::Value = serde_json::from_slice(&reqs[1])
        .expect("default custom template with special characters must produce valid JSON");
    assert_eq!(parsed_default["action"], "create");
    assert_eq!(
        parsed_default["path"],
        "/Movies/\"Quote\"/Backslash\tTab\nLine/{{TASK_NAME}}.mkv"
    );
    assert_eq!(parsed_default["is_dir"], serde_json::Value::Bool(true));
    assert_eq!(parsed_default["task"], tricky_task);

    handle.abort();
}

#[tokio::test]
async fn test_cd2_compat_exact_chunk_boundaries_19_20_21() {
    use axum::{body::Bytes, routing::post, Router};

    let captured_sizes = Arc::new(Mutex::new(Vec::<usize>::new()));
    let app = Router::new().route(
        "/hook",
        post({
            let sizes = Arc::clone(&captured_sizes);
            move |body: Bytes| async move {
                let v: serde_json::Value = serde_json::from_slice(&body).unwrap();
                sizes.lock().push(v["data"].as_array().unwrap().len());
                axum::http::StatusCode::OK
            }
        }),
    );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let _server = super::AbortOnDrop(tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    }));

    let hook = OutboundWebhookConfig {
        id: "h-cd2-bounds".into(),
        name: "CD2Bounds".into(),
        enabled: true,
        url: format!("http://{}/hook", addr),
        format: WebhookFormat::Clouddrive2Compat,
        custom_body_template: String::new(),
        secret: String::new(),
        clear_secret: false,
        headers: HashMap::new(),
        path_mappings: vec![],
        regex_mappings: vec![],
        notify_unmatched: true,
        expand_folder_delete: false,
        timeout_seconds: 10,
    };

    let make_events = |count: usize| -> Vec<DownstreamChangeEvent> {
        (1..=count)
            .map(|i| DownstreamChangeEvent {
                action: "create".into(),
                media_kind: "strm".into(),
                is_dir: false,
                cloud_rel_path: format!("/Movies/Boundary{}/ep.mkv", i),
                local_path: format!("/strm/Movies/Boundary{}/ep.strm", i),
                file_size: 100,
            })
            .collect()
    };

    let dispatcher = IntegrationDispatcher::new().unwrap();

    for (count, expected_sorted) in [(19usize, vec![19usize]), (20, vec![20]), (21, vec![1, 20])] {
        captured_sizes.lock().clear();
        let events = make_events(count);
        let logs = dispatcher
            .notify_outbound_webhooks(
                std::slice::from_ref(&hook),
                "BoundsTask",
                "drv-1",
                &events,
                &[],
            )
            .await;
        assert_eq!(logs.len(), expected_sorted.len());
        let mut actual = captured_sizes.lock().clone();
        actual.sort();
        assert_eq!(
            actual, expected_sorted,
            "chunk mismatch for {} events",
            count
        );
    }
}
