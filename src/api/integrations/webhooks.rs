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

const MAX_WEBHOOK_TEST_PATH_BYTES: usize = 4096;
const MAX_WEBHOOK_ACTION_BYTES: usize = 64;
const MAX_WEBHOOK_URL_BYTES: usize = 2048;
const MAX_WEBHOOK_HEADERS: usize = 64;
const MAX_WEBHOOK_HEADER_BYTES: usize = 1024;
const MAX_WEBHOOK_BODY_TEMPLATE_BYTES: usize = 64 * 1024;
const MAX_REGEX_PREVIEW_SAMPLE_BYTES: usize = 4096;
const MAX_REGEX_PREVIEW_RULES: usize = 100;
const MAX_REGEX_PATTERN_BYTES: usize = 512;
const MAX_REGEX_REPLACEMENT_BYTES: usize = 512;
const MAX_PREFIX_RULE_BYTES: usize = 1024;
const REGEX_COMPILE_SIZE_LIMIT: usize = 1 << 20;

pub(super) async fn test_outbound_webhook(
    State(st): State<ApiState>,
    Json(req): Json<TestOutboundWebhookReq>,
) -> ApiResult<serde_json::Value> {
    if req.test_path.len() > MAX_WEBHOOK_TEST_PATH_BYTES || req.test_path.contains('\0') {
        return Err(bad_request_err("测试路径长度超限或包含非法字符"));
    }
    if req.action.len() > MAX_WEBHOOK_ACTION_BYTES || req.action.chars().any(char::is_control) {
        return Err(bad_request_err("测试动作参数无效"));
    }
    if req.hook.url.len() > MAX_WEBHOOK_URL_BYTES || req.hook.url.chars().any(char::is_control) {
        return Err(bad_request_err("Webhook 地址长度超限或包含非法字符"));
    }
    if req.hook.headers.len() > MAX_WEBHOOK_HEADERS {
        return Err(bad_request_err("自定义请求头数量超出限制"));
    }
    for (k, v) in &req.hook.headers {
        if k.trim().is_empty()
            || k.len() > MAX_WEBHOOK_HEADER_BYTES
            || k.chars().any(char::is_control)
            || v.len() > MAX_WEBHOOK_HEADER_BYTES
            || v.chars().any(char::is_control)
        {
            return Err(bad_request_err("自定义请求头长度超限或包含非法字符"));
        }
    }
    if req.hook.custom_body_template.len() > MAX_WEBHOOK_BODY_TEMPLATE_BYTES
        || req.hook.custom_body_template.contains('\0')
    {
        return Err(bad_request_err("自定义请求体模板长度超限或包含非法字符"));
    }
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
    if req.sample_path.len() > MAX_REGEX_PREVIEW_SAMPLE_BYTES || req.sample_path.contains('\0') {
        return Err(err_resp(
            StatusCode::BAD_REQUEST,
            "测试路径长度超限或包含非法字符",
        ));
    }
    if req.shared_rules.len().saturating_add(req.rules.len()) > MAX_REGEX_PREVIEW_RULES
        || req.prefix_rules.len() > MAX_REGEX_PREVIEW_RULES
    {
        return Err(err_resp(
            StatusCode::BAD_REQUEST,
            format!("单次预览最多支持 {} 条映射规则", MAX_REGEX_PREVIEW_RULES),
        ));
    }
    for (idx, r) in req.shared_rules.iter().chain(req.rules.iter()).enumerate() {
        let pat = r.regex.trim();
        if pat.len() > MAX_REGEX_PATTERN_BYTES {
            return Err(err_resp(
                StatusCode::BAD_REQUEST,
                format!(
                    "第 {} 条正则表达式长度不能超过 {} 字节",
                    idx + 1,
                    MAX_REGEX_PATTERN_BYTES
                ),
            ));
        }
        if r.replacement.len() > MAX_REGEX_REPLACEMENT_BYTES || r.replacement.contains('\0') {
            return Err(err_resp(
                StatusCode::BAD_REQUEST,
                format!("第 {} 条替换模板长度超限或包含非法字符", idx + 1),
            ));
        }
        if !pat.is_empty() {
            if let Err(e) = regex::RegexBuilder::new(pat)
                .size_limit(REGEX_COMPILE_SIZE_LIMIT)
                .dfa_size_limit(REGEX_COMPILE_SIZE_LIMIT)
                .build()
            {
                return Err(err_resp(
                    StatusCode::BAD_REQUEST,
                    format!("第 {} 条正则表达式语法错误或复杂度超限: {}", idx + 1, e),
                ));
            }
        }
    }
    for (idx, p) in req.prefix_rules.iter().enumerate() {
        if p.from_prefix.len() > MAX_PREFIX_RULE_BYTES
            || p.from_prefix.contains('\0')
            || p.to_prefix.len() > MAX_PREFIX_RULE_BYTES
            || p.to_prefix.contains('\0')
        {
            return Err(err_resp(
                StatusCode::BAD_REQUEST,
                format!("第 {} 条前缀映射规则长度超限或包含非法字符", idx + 1),
            ));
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

#[cfg(test)]
mod webhook_validation_tests {
    use super::*;

    #[tokio::test]
    async fn preview_regex_rules_rejects_oversized_sample_rules_and_complex_patterns() {
        let oversized_sample = preview_regex_rules(Json(RegexPreviewReq {
            sample_path: "a".repeat(MAX_REGEX_PREVIEW_SAMPLE_BYTES + 1),
            shared_rules: vec![],
            rules: vec![],
            prefix_rules: vec![],
        }))
        .await
        .expect_err("oversized sample must fail");
        assert_eq!(oversized_sample.0, StatusCode::BAD_REQUEST);

        let too_many = preview_regex_rules(Json(RegexPreviewReq {
            sample_path: "/media/a.mkv".into(),
            shared_rules: vec![],
            rules: (0..=MAX_REGEX_PREVIEW_RULES)
                .map(|_| RegexMappingRule {
                    regex: "^/media/".into(),
                    replacement: "/lib/".into(),
                })
                .collect(),
            prefix_rules: vec![],
        }))
        .await
        .expect_err("too many rules must fail");
        assert_eq!(too_many.0, StatusCode::BAD_REQUEST);

        let oversized_pattern = preview_regex_rules(Json(RegexPreviewReq {
            sample_path: "/media/a.mkv".into(),
            shared_rules: vec![],
            rules: vec![RegexMappingRule {
                regex: "a".repeat(MAX_REGEX_PATTERN_BYTES + 1),
                replacement: "b".into(),
            }],
            prefix_rules: vec![],
        }))
        .await
        .expect_err("oversized regex pattern must fail");
        assert_eq!(oversized_pattern.0, StatusCode::BAD_REQUEST);

        let huge_dfa = preview_regex_rules(Json(RegexPreviewReq {
            sample_path: "/media/a.mkv".into(),
            shared_rules: vec![],
            rules: vec![RegexMappingRule {
                regex: "a{100000}".into(),
                replacement: "b".into(),
            }],
            prefix_rules: vec![],
        }))
        .await
        .expect_err("overly complex regex must fail");
        assert_eq!(huge_dfa.0, StatusCode::BAD_REQUEST);
    }
}
