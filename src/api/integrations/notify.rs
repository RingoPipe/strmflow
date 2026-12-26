use crate::api::config::{
    merge_preserved_headers, merge_preserved_proxy_url, target_origin_matches,
    telegram_origin_matches, wechat_origin_matches,
};
use crate::api::{bad_request_err, ApiResult, ApiState};
use crate::integrations::{
    transpile_standard_to_rich_html, validate_telegram_template_draft,
    TelegramTemplateValidationResult,
};
use crate::models::{AppConfig, TelegramChannelConfig};
use axum::{extract::State, Json};
use chrono::Local;
use serde::Deserialize;
use serde_json::json;

#[derive(Deserialize)]
pub(super) struct TestNotifyReq {
    pub channel: String, // "telegram" | "wechat" | "custom"
    pub config: AppConfig,
}

const MAX_TEMPLATE_META_BYTES: usize = 64;
const MAX_TEMPLATE_BODY_BYTES: usize = 64 * 1024;
const MAX_NOTIFY_URL_BYTES: usize = 2048;
const MAX_NOTIFY_HEADERS: usize = 64;
const MAX_NOTIFY_HEADER_BYTES: usize = 1024;

fn validate_optional_notify_url(
    url: &str,
    field: &str,
) -> Result<(), (axum::http::StatusCode, Json<serde_json::Value>)> {
    if url.chars().any(char::is_control) || url.trim().len() > MAX_NOTIFY_URL_BYTES {
        return Err(bad_request_err(format!("{} 长度超限或包含非法字符", field)));
    }
    Ok(())
}

fn validate_notify_headers(
    headers: &std::collections::HashMap<String, String>,
) -> Result<(), (axum::http::StatusCode, Json<serde_json::Value>)> {
    if headers.len() > MAX_NOTIFY_HEADERS {
        return Err(bad_request_err("自定义通知请求头数量超出限制"));
    }
    for (k, v) in headers {
        if k.trim().is_empty()
            || k.len() > MAX_NOTIFY_HEADER_BYTES
            || k.chars().any(char::is_control)
            || v.len() > MAX_NOTIFY_HEADER_BYTES
            || v.chars().any(char::is_control)
        {
            return Err(bad_request_err("自定义通知请求头长度超限或包含非法字符"));
        }
    }
    Ok(())
}

fn validate_template_meta(
    value: &str,
    field: &str,
) -> Result<(), (axum::http::StatusCode, Json<serde_json::Value>)> {
    if value.len() > MAX_TEMPLATE_META_BYTES || value.chars().any(char::is_control) {
        return Err(bad_request_err(format!("{} 长度超限或包含非法字符", field)));
    }
    Ok(())
}

pub(super) async fn test_message_notify(
    State(st): State<ApiState>,
    Json(mut req): Json<TestNotifyReq>,
) -> ApiResult<serde_json::Value> {
    match req.channel.as_str() {
        "telegram" => {
            validate_optional_notify_url(&req.config.telegram.api_base_url, "Telegram API 地址")?;
        }
        "wechat" => {
            validate_optional_notify_url(&req.config.wechat.proxy_url, "企业微信代理地址")?;
        }
        "custom" => {
            validate_optional_notify_url(&req.config.custom_notify.url, "自定义通知地址")?;
            validate_notify_headers(&req.config.custom_notify.headers)?;
        }
        _ => return Err(bad_request_err("不支持的通知渠道类型")),
    }
    if let Ok(existing) = st.coord.db.load_config() {
        req.config.telegram.api_base_url = merge_preserved_proxy_url(
            &req.config.telegram.api_base_url,
            &existing.telegram.api_base_url,
        );
        if telegram_origin_matches(
            &req.config.telegram.api_base_url,
            &existing.telegram.api_base_url,
        ) && req.config.telegram.bot_token.trim().is_empty()
        {
            req.config.telegram.bot_token = existing.telegram.bot_token;
        }
        req.config.wechat.proxy_url =
            merge_preserved_proxy_url(&req.config.wechat.proxy_url, &existing.wechat.proxy_url);
        if wechat_origin_matches(&req.config.wechat.proxy_url, &existing.wechat.proxy_url) {
            if req.config.wechat.appsecret.trim().is_empty() {
                req.config.wechat.appsecret = existing.wechat.appsecret;
            }
            if req.config.wechat.bot_webhook_key.trim().is_empty() {
                req.config.wechat.bot_webhook_key = existing.wechat.bot_webhook_key;
            }
        }
        if target_origin_matches(&req.config.custom_notify.url, &existing.custom_notify.url) {
            merge_preserved_headers(
                &mut req.config.custom_notify.headers,
                &existing.custom_notify.headers,
            );
        }
    }
    let title = "StrmFlow 通知管道连通性测试";
    let content = format!(
        "这是一条来自 StrmFlow 控制台的测试通知。\n时间：{}",
        Local::now().format("%Y-%m-%d %H:%M:%S")
    );
    let msg = match req.channel.as_str() {
        "telegram" => {
            let cli = if req.config.telegram.use_google_proxy {
                st.coord.gdrive.get_client()
            } else {
                st.coord.dispatcher.lan_client.clone()
            };
            st.coord
                .dispatcher
                .send_telegram_test(&cli, &req.config.telegram, title, &content)
                .await
                .map_err(bad_request_err)?
        }
        "wechat" => st
            .coord
            .dispatcher
            .send_wechat_test(&req.config.wechat, title, &content)
            .await
            .map_err(bad_request_err)?,
        "custom" => st
            .coord
            .dispatcher
            .send_custom_notify(&req.config.custom_notify, title, &content)
            .await
            .map_err(bad_request_err)?,
        _ => return Err(bad_request_err("不支持的通知渠道类型")),
    };
    st.coord.emit_log("SUCCESS", "NotifyTest", msg.clone());
    Ok(Json(json!({ "message": msg })))
}

#[derive(Deserialize)]
pub(super) struct ValidateTelegramTemplateReq {
    pub event: String,
    #[serde(default)]
    pub preset: String,
    #[serde(default)]
    pub standard_template: String,
    #[serde(default)]
    pub rich_html: String,
}

pub(super) async fn validate_telegram_template(
    Json(req): Json<ValidateTelegramTemplateReq>,
) -> ApiResult<TelegramTemplateValidationResult> {
    validate_template_meta(&req.event, "模板事件")?;
    validate_template_meta(&req.preset, "模板预设")?;
    if req.standard_template.len() > MAX_TEMPLATE_BODY_BYTES
        || req.rich_html.len() > MAX_TEMPLATE_BODY_BYTES
    {
        return Err(bad_request_err("模板内容体积超出限制"));
    }
    let res = validate_telegram_template_draft(
        &req.event,
        &req.preset,
        &req.standard_template,
        &req.rich_html,
    );
    Ok(Json(res))
}

#[derive(Deserialize)]
pub(super) struct TranspileTelegramTemplateReq {
    pub event: String,
    #[serde(default)]
    pub standard_template: String,
}

pub(super) async fn transpile_telegram_template(
    Json(req): Json<TranspileTelegramTemplateReq>,
) -> ApiResult<serde_json::Value> {
    validate_template_meta(&req.event, "模板事件")?;
    if req.standard_template.len() > MAX_TEMPLATE_BODY_BYTES {
        return Err(bad_request_err("模板参数或内容体积超出限制"));
    }
    let rich_html = transpile_standard_to_rich_html(&req.event, &req.standard_template);
    Ok(Json(json!({ "rich_html": rich_html })))
}

#[derive(Deserialize)]
pub(super) struct TestTelegramTemplateReq {
    pub event: String,
    #[serde(default)]
    pub scenario: String,
    #[serde(default)]
    pub mode: Option<String>,
    pub telegram: TelegramChannelConfig,
}

pub(super) async fn test_telegram_template(
    State(st): State<ApiState>,
    Json(mut req): Json<TestTelegramTemplateReq>,
) -> ApiResult<serde_json::Value> {
    validate_template_meta(&req.event, "模板事件")?;
    validate_template_meta(&req.scenario, "模板场景")?;
    if let Some(ref mode) = req.mode {
        validate_template_meta(mode, "模板模式")?;
    }
    validate_optional_notify_url(&req.telegram.api_base_url, "Telegram API 地址")?;
    if let Ok(existing) = st.coord.db.load_config() {
        req.telegram.api_base_url =
            merge_preserved_proxy_url(&req.telegram.api_base_url, &existing.telegram.api_base_url);
        if telegram_origin_matches(&req.telegram.api_base_url, &existing.telegram.api_base_url)
            && req.telegram.bot_token.trim().is_empty()
        {
            req.telegram.bot_token = existing.telegram.bot_token;
        }
        if req.telegram.clear_tmdb_api_key {
            req.telegram.tmdb_api_key.clear();
        } else if req.telegram.tmdb_api_key.trim().is_empty() {
            req.telegram.tmdb_api_key = existing.telegram.tmdb_api_key;
        }
    }
    let cli = if req.telegram.use_google_proxy {
        st.coord.gdrive.get_client()
    } else {
        st.coord.dispatcher.lan_client.clone()
    };
    let msg = st
        .coord
        .dispatcher
        .send_telegram_studio_test(
            &cli,
            &req.telegram,
            &req.event,
            &req.scenario,
            req.mode.as_deref(),
        )
        .await
        .map_err(bad_request_err)?;
    st.coord
        .emit_log("SUCCESS", "TelegramStudioTest", msg.clone());
    Ok(Json(json!({ "message": msg })))
}

#[cfg(test)]
mod notify_validation_tests {
    use super::*;
    use crate::api::test_support::build_test_api_state;
    use axum::http::StatusCode;

    #[test]
    fn notify_url_headers_and_meta_validators_reject_control_chars_and_oversized_values() {
        assert_eq!(
            validate_optional_notify_url("https://api.telegram.org\r\n", "URL")
                .unwrap_err()
                .0,
            StatusCode::BAD_REQUEST
        );
        let mut headers = std::collections::HashMap::new();
        headers.insert("X-Bad\r\nHeader".into(), "val".into());
        assert_eq!(
            validate_notify_headers(&headers).unwrap_err().0,
            StatusCode::BAD_REQUEST
        );
        assert_eq!(
            validate_template_meta("bad\nevent", "事件").unwrap_err().0,
            StatusCode::BAD_REQUEST
        );
    }

    #[tokio::test]
    async fn notify_and_template_handlers_reject_invalid_channel_and_oversized_templates() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let state = build_test_api_state(tmp.path(), &AppConfig::default());

        let bad_channel = test_message_notify(
            State(state.clone()),
            Json(TestNotifyReq {
                channel: "unknown_channel".into(),
                config: AppConfig::default(),
            }),
        )
        .await
        .expect_err("unknown channel must fail");
        assert_eq!(bad_channel.0, StatusCode::BAD_REQUEST);

        let oversized_validate = validate_telegram_template(Json(ValidateTelegramTemplateReq {
            event: "realtime_strm".into(),
            preset: "compact".into(),
            standard_template: "x".repeat(MAX_TEMPLATE_BODY_BYTES + 1),
            rich_html: String::new(),
        }))
        .await
        .expect_err("oversized template must fail");
        assert_eq!(oversized_validate.0, StatusCode::BAD_REQUEST);

        let oversized_transpile = transpile_telegram_template(Json(TranspileTelegramTemplateReq {
            event: "e".repeat(MAX_TEMPLATE_META_BYTES + 1),
            standard_template: String::new(),
        }))
        .await
        .expect_err("oversized event must fail");
        assert_eq!(oversized_transpile.0, StatusCode::BAD_REQUEST);

        state.coord.shutdown_log_writer().await;
    }

    #[tokio::test]
    async fn notify_and_template_tests_restore_redacted_proxy_url_credentials() {
        use axum::routing::{get as axum_get, post as axum_post};
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::Arc;

        let hits = Arc::new(AtomicUsize::new(0));
        let tg_hits = Arc::clone(&hits);
        let wc_token_hits = Arc::clone(&hits);
        let wc_send_hits = Arc::clone(&hits);
        let mock_app = axum::Router::new()
            .route(
                "/botTG_SECRET_TOK/sendMessage",
                axum_post(move || {
                    let h = Arc::clone(&tg_hits);
                    async move {
                        h.fetch_add(1, Ordering::SeqCst);
                        Json(json!({ "ok": true }))
                    }
                }),
            )
            .route(
                "/cgi-bin/gettoken",
                axum_get(move || {
                    let h = Arc::clone(&wc_token_hits);
                    async move {
                        h.fetch_add(1, Ordering::SeqCst);
                        Json(json!({ "errcode": 0, "access_token": "wc-tok" }))
                    }
                }),
            )
            .route(
                "/cgi-bin/message/send",
                axum_post(move || {
                    let h = Arc::clone(&wc_send_hits);
                    async move {
                        h.fetch_add(1, Ordering::SeqCst);
                        Json(json!({ "errcode": 0, "errmsg": "ok" }))
                    }
                }),
            );

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind loopback");
        let addr = listener.local_addr().expect("local addr");
        let srv = tokio::spawn(async move {
            let _ = axum::serve(listener, mock_app).await;
        });

        let tmp = tempfile::tempdir().expect("tempdir");
        let mut stored = AppConfig::default();
        stored.server.block_private_outbound = false;
        stored.telegram.enabled = true;
        stored.telegram.api_base_url = format!("http://tguser:tgpass@{addr}");
        stored.telegram.bot_token = "TG_SECRET_TOK".into();
        stored.telegram.chat_id = "-100123".into();
        stored.wechat.enabled = true;
        stored.wechat.mode = "app".into();
        stored.wechat.corpid = "corp-1".into();
        stored.wechat.agentid = "10001".into();
        stored.wechat.appsecret = "wc-secret".into();
        stored.wechat.proxy_url = format!("http://wcuser:wcpass@{addr}");
        let state = build_test_api_state(tmp.path(), &stored);

        let mut redacted_cfg = AppConfig {
            telegram: stored.telegram.clone(),
            wechat: stored.wechat.clone(),
            ..Default::default()
        };
        redacted_cfg.telegram.api_base_url = format!("http://{addr}");
        redacted_cfg.telegram.bot_token.clear();
        redacted_cfg.wechat.proxy_url = format!("http://{addr}");
        redacted_cfg.wechat.appsecret.clear();

        // Restoring the stored embedded credentials triggers outbound URL userinfo rejection
        // instead of silently dispatching an unauthenticated request to the redacted URL.
        let tg_err = test_message_notify(
            State(state.clone()),
            Json(TestNotifyReq {
                channel: "telegram".into(),
                config: redacted_cfg.clone(),
            }),
        )
        .await
        .expect_err("restored telegram credentials must reach outbound validation");
        assert_eq!(tg_err.0, StatusCode::BAD_REQUEST);
        assert!(tg_err.1["error"]
            .as_str()
            .unwrap_or_default()
            .contains("内嵌凭据"));

        let wc_err = test_message_notify(
            State(state.clone()),
            Json(TestNotifyReq {
                channel: "wechat".into(),
                config: redacted_cfg.clone(),
            }),
        )
        .await
        .expect_err("restored wechat credentials must reach outbound validation");
        assert_eq!(wc_err.0, StatusCode::BAD_REQUEST);
        assert!(wc_err.1["error"]
            .as_str()
            .unwrap_or_default()
            .contains("内嵌凭据"));

        let tmpl_err = test_telegram_template(
            State(state.clone()),
            Json(TestTelegramTemplateReq {
                event: "realtime_strm".into(),
                scenario: "default".into(),
                mode: None,
                telegram: redacted_cfg.telegram.clone(),
            }),
        )
        .await
        .expect_err("restored telegram template credentials must reach outbound validation");
        assert_eq!(tmpl_err.0, StatusCode::BAD_REQUEST);
        assert!(tmpl_err.1["error"]
            .as_str()
            .unwrap_or_default()
            .contains("内嵌凭据"));

        assert_eq!(hits.load(Ordering::SeqCst), 0);

        srv.abort();
        state.coord.shutdown_log_writer().await;
    }
}
