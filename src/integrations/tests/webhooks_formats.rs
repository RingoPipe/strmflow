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

    // 1. NativeJson format + custom header + User-Agent + HMAC-SHA256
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

    // 2. Clouddrive2Compat chunking: 25 events -> 2 chunks (20 + 5)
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

    // 3. CustomTemplate placeholders & notify_unmatched=false filtering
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
