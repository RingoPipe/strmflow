use crate::api::config::{merge_preserved_headers, target_origin_matches};
use crate::api::{bad_request_err, err_resp, ApiResult, ApiState};
use crate::integrations::IntegrationDispatcher;
use crate::models::{DownstreamChangeEvent, OutboundWebhookConfig, PathRule, RegexMappingRule};
use axum::{extract::State, http::StatusCode, Json};
use serde::Deserialize;
use serde_json::json;

#[derive(Deserialize)]
pub(super) struct TestOutboundWebhookReq {
    pub hook: OutboundWebhookConfig,
    pub test_path: String,
    #[serde(default = "default_create_action")]
    pub action: String,
}

fn default_create_action() -> String {
    "create".to_string()
}

pub(super) async fn test_outbound_webhook(
    State(st): State<ApiState>,
    Json(req): Json<TestOutboundWebhookReq>,
) -> ApiResult<serde_json::Value> {
    st.coord
        .dispatcher
        .validate_outbound_url(req.hook.url.trim())
        .map_err(bad_request_err)?;
    let mut hook = req.hook;
    if hook.clear_secret {
        hook.secret.clear();
    }
    if let Ok(existing) = st.coord.db.load_config() {
        if let Some(prev) = existing.outbound_webhooks.iter().find(|e| e.id == hook.id) {
            if target_origin_matches(&hook.url, &prev.url) {
                if !hook.clear_secret && hook.secret.trim().is_empty() {
                    hook.secret = prev.secret.clone();
                }
                merge_preserved_headers(&mut hook.headers, &prev.headers);
            }
        }
    }
    hook.enabled = true;
    let ev = DownstreamChangeEvent {
        action: req.action,
        media_kind: "strm".into(),
        is_dir: false,
        cloud_rel_path: req.test_path.clone(),
        local_path: req.test_path,
        file_size: 1_073_741_824,
    };
    let logs = st
        .coord
        .dispatcher
        .test_outbound_webhooks(&[hook], "Manual-Test", "test_drive", &[ev], &[])
        .await;
    for l in &logs {
        st.coord.emit_log("INFO", "WebhookTest", l.clone());
    }
    Ok(Json(json!({ "results": logs })))
}

#[derive(Deserialize)]
pub(super) struct RegexPreviewReq {
    pub sample_path: String,
    #[serde(default)]
    pub shared_rules: Vec<RegexMappingRule>,
    #[serde(default)]
    pub rules: Vec<RegexMappingRule>,
    #[serde(default)]
    pub prefix_rules: Vec<PathRule>,
}

pub(super) async fn preview_regex_rules(
    Json(req): Json<RegexPreviewReq>,
) -> ApiResult<serde_json::Value> {
    for (idx, r) in req.shared_rules.iter().chain(req.rules.iter()).enumerate() {
        if !r.regex.trim().is_empty() {
            if let Err(e) = regex::Regex::new(r.regex.trim()) {
                return Err(err_resp(
                    StatusCode::BAD_REQUEST,
                    format!("第 {} 条正则表达式语法错误: {}", idx + 1, e),
                ));
            }
        }
    }
    let (out, matched) = IntegrationDispatcher::apply_combined_mappings(
        &req.sample_path,
        &req.shared_rules,
        &req.rules,
        &req.prefix_rules,
    );
    Ok(Json(json!({
        "output_path": out,
        "matched": matched
    })))
}
