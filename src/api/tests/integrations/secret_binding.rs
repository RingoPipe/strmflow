use super::super::*;
use crate::api::config::redact_config;
use crate::api::test_support::*;
use crate::api::*;
use axum::body::Body;
use axum::http::{header, Request, StatusCode};
use parking_lot::Mutex;
use serde_json::json;
use std::collections::HashMap;
use std::sync::Arc;

#[tokio::test]
async fn test_integration_test_handlers_bind_secrets_to_target_origin() {
    use axum::extract::Request as AxumRequest;
    use base64::Engine;
    use tower::ServiceExt;

    #[derive(Clone, Debug)]
    struct CapturedReq {
        uri: String,
        headers: Vec<(String, String)>,
    }

    async fn spawn_mock_target() -> (String, Arc<Mutex<Vec<CapturedReq>>>) {
        let captured: Arc<Mutex<Vec<CapturedReq>>> = Arc::new(Mutex::new(Vec::new()));
        let cap_clone = Arc::clone(&captured);
        let app = axum::Router::new().fallback(move |req: AxumRequest| {
            let cap = Arc::clone(&cap_clone);
            async move {
                let uri = req.uri().to_string();
                let headers: Vec<(String, String)> = req
                    .headers()
                    .iter()
                    .map(|(k, v)| {
                        (
                            k.as_str().to_ascii_lowercase(),
                            v.to_str().unwrap_or("").to_string(),
                        )
                    })
                    .collect();
                cap.lock().push(CapturedReq {
                    uri: uri.clone(),
                    headers,
                });
                if uri.starts_with("/System/Info") {
                    Json(json!({ "ServerName": "MockEmby", "Version": "4.8.0" }))
                } else if uri.starts_with("/Library/VirtualFolders") {
                    Json(json!([]))
                } else if uri.starts_with("/api/v1/system/env") {
                    Json(json!({
                        "success": true,
                        "data": {
                            "MOVIE_RENAME_FORMAT": "{{title}} ({{year}}){{fileExt}}",
                            "TV_RENAME_FORMAT": "{{title}}/Season {{season}}/{{title}} {{season_episode}}{{fileExt}}"
                        }
                    }))
                } else if uri.starts_with("/cgi-bin/gettoken") {
                    Json(json!({ "errcode": 0, "access_token": "mock-at", "expires_in": 7200 }))
                } else if uri.starts_with("/cgi-bin/message/send")
                    || uri.starts_with("/cgi-bin/webhook/send")
                {
                    Json(json!({ "errcode": 0, "errmsg": "ok" }))
                } else if uri.ends_with("/sendMessage") || uri.ends_with("/sendRichMessage") {
                    Json(json!({ "ok": true }))
                } else {
                    Json(json!({ "code": 200, "message": "ok", "data": { "username": "admin" } }))
                }
            }
        });
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        (format!("http://{}", addr), captured)
    }

    let (stored_origin, stored_reqs) = spawn_mock_target().await;
    let (other_origin, other_reqs) = spawn_mock_target().await;

    let tmp = tempfile::TempDir::new().unwrap();
    let mut cfg = AppConfig::default();
    cfg.auth.enabled = false;
    cfg.server.outbound_allowlist = vec!["127.0.0.1".to_string()];
    cfg.telegram.enabled = true;
    cfg.telegram.api_base_url = stored_origin.clone();
    cfg.telegram.bot_token = "INERT_TG_TOKEN_WIRE".into();
    cfg.telegram.chat_id = "-100123".into();
    cfg.telegram.tmdb_api_key = "INERT_TMDB_KEY_WIRE".into();
    cfg.wechat.mode = "webhook_bot".into();
    cfg.wechat.corpid = "corp-1".into();
    cfg.wechat.agentid = "1000001".into();
    cfg.wechat.proxy_url = stored_origin.clone();
    cfg.wechat.appsecret = "INERT_WECHAT_APPSECRET_WIRE".into();
    cfg.wechat.bot_webhook_key = "INERT_WECHAT_BOT_KEY_WIRE".into();
    cfg.custom_notify.url = format!("{}/notify", stored_origin);
    cfg.custom_notify.method = "POST".into();
    cfg.custom_notify.headers.insert(
        "Authorization".into(),
        "Bearer INERT_CUSTOM_AUTH_WIRE".into(),
    );
    cfg.moviepilot.enabled = true;
    cfg.moviepilot.host = stored_origin.clone();
    cfg.moviepilot.api_key = "INERT_MOVIEPILOT_KEY_WIRE".into();
    cfg.moviepilot.timeout_seconds = 5;
    cfg.emby_servers.push(EmbyServerConfig {
        id: "emby-wire".into(),
        name: "Emby Wire".into(),
        server_type: crate::models::MediaServerType::Emby,
        enabled: true,
        host: stored_origin.clone(),
        public_host: String::new(),
        api_key: "INERT_EMBY_KEY_WIRE".into(),
        time_delay: 1,
        refresh_on_strm: true,
        refresh_on_metadata: true,
        refresh_on_wash: true,
        sync_subtitles_via_strm_assistant: false,
        path_mappings: vec![],
    });
    cfg.rclone_targets.push(RcloneTarget {
        id: "rc-wire".into(),
        name: "Rclone Wire".into(),
        enabled: true,
        host: stored_origin.clone(),
        endpoint: "/vfs/refresh".into(),
        username: "rcuser".into(),
        password: "INERT_RCLONE_PASS_WIRE".into(),
        clear_password: false,
        timeout_seconds: 10,
        wait_sync: false,
        mappings: vec![],
        regex_mappings: vec![],
    });
    cfg.alist_targets.push(AlistTarget {
        id: "al-wire".into(),
        name: "Alist Wire".into(),
        enabled: true,
        host: stored_origin.clone(),
        token: "INERT_ALIST_TOKEN_WIRE".into(),
        timeout_seconds: 10,
        mappings: vec![],
        regex_mappings: vec![],
    });
    let mut wh_headers = HashMap::new();
    wh_headers.insert("X-Webhook-Token".into(), "INERT_WH_HDR_WIRE".into());
    cfg.outbound_webhooks.push(OutboundWebhookConfig {
        id: "wh-wire".into(),
        name: "Hook Wire".into(),
        enabled: true,
        url: format!("{}/hook", stored_origin),
        timeout_seconds: 10,
        secret: "INERT_WH_SECRET_WIRE".into(),
        clear_secret: false,
        format: WebhookFormat::NativeJson,
        notify_unmatched: true,
        expand_folder_delete: false,
        headers: wh_headers,
        custom_body_template: String::new(),
        path_mappings: vec![],
        regex_mappings: vec![],
    });

    let state = build_test_api_state(tmp.path(), &cfg);
    let app = build_router(state);

    let post = |uri: &str, payload: serde_json::Value| {
        let app = app.clone();
        let uri = uri.to_string();
        async move {
            let req = Request::builder()
                .method("POST")
                .uri(&uri)
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(serde_json::to_vec(&payload).unwrap()))
                .unwrap();
            app.oneshot(req).await.unwrap()
        }
    };

    let red = redact_config(cfg.clone());
    let expected_rclone_basic = format!(
        "Basic {}",
        base64::engine::general_purpose::STANDARD.encode("rcuser:INERT_RCLONE_PASS_WIRE")
    );

    // --- A. Matching origin: all five handlers preserve and transmit stored secrets ---
    let r = post(
        "/api/emby/test",
        serde_json::to_value(&red.emby_servers[0]).unwrap(),
    )
    .await;
    assert_eq!(r.status(), StatusCode::OK);

    let r = post(
        "/api/test/rclone",
        serde_json::to_value(&red.rclone_targets[0]).unwrap(),
    )
    .await;
    assert_eq!(r.status(), StatusCode::OK);

    let r = post(
        "/api/test/alist",
        serde_json::to_value(&red.alist_targets[0]).unwrap(),
    )
    .await;
    assert_eq!(r.status(), StatusCode::OK);

    let r = post(
        "/api/test/notify",
        json!({ "channel": "wechat", "config": red }),
    )
    .await;
    assert_eq!(r.status(), StatusCode::OK);

    let mut red_wechat_app = red.clone();
    red_wechat_app.wechat.mode = "app".into();
    let r = post(
        "/api/test/notify",
        json!({ "channel": "wechat", "config": red_wechat_app }),
    )
    .await;
    assert_eq!(r.status(), StatusCode::OK);

    let r = post(
        "/api/test/notify",
        json!({ "channel": "custom", "config": red }),
    )
    .await;
    assert_eq!(r.status(), StatusCode::OK);

    let r = post(
        "/api/test/outbound-webhook",
        json!({
            "hook": red.outbound_webhooks[0],
            "test_path": "/Movies/a.strm",
            "action": "create"
        }),
    )
    .await;
    assert_eq!(r.status(), StatusCode::OK);

    let mut same_origin_mp = red.moviepilot.clone();
    same_origin_mp.host = format!("{}/", stored_origin);
    for mp_uri in ["/api/moviepilot/test", "/api/moviepilot/sync-templates"] {
        let r = post(mp_uri, serde_json::to_value(&same_origin_mp).unwrap()).await;
        assert_eq!(r.status(), StatusCode::OK);
    }

    let r = post(
        "/api/telegram/template/test",
        json!({
            "event": "realtime_strm",
            "scenario": "single",
            "mode": "html",
            "telegram": red.telegram
        }),
    )
    .await;
    assert_eq!(r.status(), StatusCode::OK);

    let mut clear_tmdb_tg = red.telegram.clone();
    clear_tmdb_tg.clear_tmdb_api_key = true;
    clear_tmdb_tg.tmdb_api_key = "TEMP_TMDB_SHOULD_CLEAR".into();
    let r = post(
        "/api/telegram/template/test",
        json!({
            "event": "sync_task",
            "scenario": "single",
            "mode": "html",
            "telegram": clear_tmdb_tg
        }),
    )
    .await;
    assert_eq!(r.status(), StatusCode::OK);

    {
        let captured = stored_reqs.lock();
        assert!(
            captured
                .iter()
                .any(|c| c.uri.contains("INERT_TG_TOKEN_WIRE")),
            "same-origin Telegram Studio test must restore and send stored bot_token"
        );
        assert!(
            !captured
                .iter()
                .any(|c| c.uri.contains("INERT_TMDB_KEY_WIRE")
                    || c.uri.contains("TEMP_TMDB_SHOULD_CLEAR")),
            "Telegram Studio test must never leak tmdb_api_key in Telegram request URI"
        );
        assert!(
            captured
                .iter()
                .any(|c| c.uri.contains("INERT_EMBY_KEY_WIRE")),
            "same-origin Emby test must include stored api_key"
        );
        assert!(
            captured.iter().any(|c| c
                .headers
                .iter()
                .any(|(k, v)| k == "authorization" && v == &expected_rclone_basic)),
            "same-origin Rclone test must include stored basic_auth password"
        );
        assert!(
            captured
                .iter()
                .any(|c| c.uri.starts_with("/api/public/settings")),
            "same-origin Alist test must reach /api/public/settings"
        );
        assert!(
            captured
                .iter()
                .any(|c| c.uri.contains("INERT_WECHAT_BOT_KEY_WIRE")),
            "same-origin WeChat bot test must include stored bot_webhook_key"
        );
        assert!(
            captured
                .iter()
                .any(|c| c.uri.contains("INERT_WECHAT_APPSECRET_WIRE")),
            "same-origin WeChat app test must include stored appsecret"
        );
        assert!(
            captured.iter().any(|c| c
                .headers
                .iter()
                .any(|(k, v)| k == "authorization" && v == "Bearer INERT_CUSTOM_AUTH_WIRE")),
            "same-origin Custom notify test must include stored Authorization header"
        );
        assert!(
            captured.iter().any(|c| c
                .headers
                .iter()
                .any(|(k, v)| k == "x-webhook-token" && v == "INERT_WH_HDR_WIRE")
                && c.headers.iter().any(|(k, _)| k == "x-strmflow-signature")),
            "same-origin Outbound webhook test must include stored header and HMAC signature"
        );
        let mp_same_origin_reqs: Vec<&CapturedReq> = captured
            .iter()
            .filter(|c| c.uri.starts_with("/api/v1/system/env"))
            .collect();
        assert_eq!(
            mp_same_origin_reqs.len(),
            2,
            "both MoviePilot test and sync-templates must hit /api/v1/system/env"
        );
        for req in mp_same_origin_reqs {
            assert!(
                req.headers
                    .iter()
                    .any(|(k, v)| k == "x-api-key" && v == "INERT_MOVIEPILOT_KEY_WIRE"),
                "same-origin MoviePilot request must include stored X-API-KEY: {:?}",
                req
            );
        }
    }

    // Explicit clear_api_key must suppress X-API-KEY even on a matching origin
    let stored_count_before_clear = stored_reqs.lock().len();
    let mut cleared_mp = red.moviepilot.clone();
    cleared_mp.clear_api_key = true;
    for mp_uri in ["/api/moviepilot/test", "/api/moviepilot/sync-templates"] {
        let r = post(mp_uri, serde_json::to_value(&cleared_mp).unwrap()).await;
        assert_eq!(r.status(), StatusCode::OK);
    }
    {
        let captured = stored_reqs.lock();
        let clear_reqs = &captured[stored_count_before_clear..];
        assert_eq!(clear_reqs.len(), 2);
        for req in clear_reqs {
            assert!(req.uri.starts_with("/api/v1/system/env"));
            assert!(
                !req.headers.iter().any(|(k, _)| k == "x-api-key"),
                "clear_api_key=true must omit X-API-KEY on matching origin: {:?}",
                req
            );
        }
    }

    // --- B. Different origin: none of the five handlers may send stored secrets to other_origin ---
    let mut other_emby = red.emby_servers[0].clone();
    other_emby.host = other_origin.clone();
    let _ = post("/api/emby/test", serde_json::to_value(&other_emby).unwrap()).await;

    let mut other_rclone = red.rclone_targets[0].clone();
    other_rclone.host = other_origin.clone();
    let _ = post(
        "/api/test/rclone",
        serde_json::to_value(&other_rclone).unwrap(),
    )
    .await;

    let mut other_alist = red.alist_targets[0].clone();
    other_alist.host = other_origin.clone();
    let _ = post(
        "/api/test/alist",
        serde_json::to_value(&other_alist).unwrap(),
    )
    .await;

    let mut other_notify_cfg = red.clone();
    other_notify_cfg.wechat.proxy_url = other_origin.clone();
    other_notify_cfg.custom_notify.url = format!("{}/notify", other_origin);
    let _ = post(
        "/api/test/notify",
        json!({ "channel": "wechat", "config": other_notify_cfg }),
    )
    .await;

    let mut other_wechat_app = other_notify_cfg.clone();
    other_wechat_app.wechat.mode = "app".into();
    let _ = post(
        "/api/test/notify",
        json!({ "channel": "wechat", "config": other_wechat_app }),
    )
    .await;

    let _ = post(
        "/api/test/notify",
        json!({ "channel": "custom", "config": other_notify_cfg }),
    )
    .await;

    let mut other_hook = red.outbound_webhooks[0].clone();
    other_hook.url = format!("{}/hook", other_origin);
    let _ = post(
        "/api/test/outbound-webhook",
        json!({
            "hook": other_hook,
            "test_path": "/Movies/a.strm",
            "action": "create"
        }),
    )
    .await;

    let mut other_mp = red.moviepilot.clone();
    other_mp.host = other_origin.clone();
    for mp_uri in ["/api/moviepilot/test", "/api/moviepilot/sync-templates"] {
        let r = post(mp_uri, serde_json::to_value(&other_mp).unwrap()).await;
        assert_eq!(r.status(), StatusCode::OK);
    }

    let mut other_tg = red.telegram.clone();
    other_tg.api_base_url = other_origin.clone();
    let _ = post(
        "/api/telegram/template/test",
        json!({
            "event": "realtime_strm",
            "scenario": "single",
            "mode": "html",
            "telegram": other_tg
        }),
    )
    .await;

    let leaked = other_reqs.lock();
    assert_eq!(
        leaked
            .iter()
            .filter(|req| req.uri.starts_with("/api/v1/system/env"))
            .count(),
        2,
        "mismatched-origin MoviePilot requests must reach other_origin without stored key"
    );
    for req in leaked.iter() {
        for secret in [
            "INERT_EMBY_KEY_WIRE",
            "INERT_RCLONE_PASS_WIRE",
            expected_rclone_basic.as_str(),
            "INERT_ALIST_TOKEN_WIRE",
            "INERT_WECHAT_BOT_KEY_WIRE",
            "INERT_WECHAT_APPSECRET_WIRE",
            "INERT_CUSTOM_AUTH_WIRE",
            "INERT_WH_HDR_WIRE",
            "INERT_WH_SECRET_WIRE",
            "INERT_MOVIEPILOT_KEY_WIRE",
            "INERT_TG_TOKEN_WIRE",
            "INERT_TMDB_KEY_WIRE",
        ] {
            assert!(
                !req.uri.contains(secret),
                "mismatched-origin request URI leaked secret {}: {:?}",
                secret,
                req
            );
            assert!(
                !req.headers.iter().any(|(_, v)| v.contains(secret)),
                "mismatched-origin request header leaked secret {}: {:?}",
                secret,
                req
            );
        }
        assert!(
            !req.headers.iter().any(|(k, _)| k == "x-strmflow-signature"),
            "mismatched-origin webhook must not sign with stored secret: {:?}",
            req
        );
        if req.uri.starts_with("/api/v1/system/env") {
            assert!(
                !req.headers.iter().any(|(k, _)| k == "x-api-key"),
                "mismatched-origin MoviePilot request must omit X-API-KEY: {:?}",
                req
            );
        }
    }
}
