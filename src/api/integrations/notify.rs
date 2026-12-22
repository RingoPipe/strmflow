use crate::api::config::{
    merge_preserved_headers, target_origin_matches, telegram_origin_matches, wechat_origin_matches,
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

pub(super) async fn test_message_notify(
    State(st): State<ApiState>,
    Json(mut req): Json<TestNotifyReq>,
) -> ApiResult<serde_json::Value> {
    if let Ok(existing) = st.coord.db.load_config() {
        if telegram_origin_matches(
            &req.config.telegram.api_base_url,
            &existing.telegram.api_base_url,
        ) && req.config.telegram.bot_token.trim().is_empty()
        {
            req.config.telegram.bot_token = existing.telegram.bot_token;
        }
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
        _ => st
            .coord
            .dispatcher
            .send_custom_notify(&req.config.custom_notify, title, &content)
            .await
            .map_err(bad_request_err)?,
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
    if let Ok(existing) = st.coord.db.load_config() {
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
