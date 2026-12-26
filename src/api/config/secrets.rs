use super::redaction::{is_sensitive_header_name, redact_proxy_url};
use crate::api::ApiState;
use crate::models::{OAuthAppDraft, WorkflowDefinition};
use std::collections::HashMap;

pub(in crate::api) fn merge_preserved_headers(
    incoming: &mut HashMap<String, String>,
    existing: &HashMap<String, String>,
) {
    for (k, v) in incoming.iter_mut() {
        if is_sensitive_header_name(k) && v.trim().is_empty() {
            let trimmed_k = k.trim();
            if let Some(prev) = existing.get(k).or_else(|| {
                existing
                    .iter()
                    .find(|(ek, _)| ek.trim().eq_ignore_ascii_case(trimmed_k))
                    .map(|(_, ev)| ev)
            }) {
                *v = prev.clone();
            }
        }
    }
}

pub(in crate::api) fn merge_preserved_proxy_url(incoming: &str, existing: &str) -> String {
    let inc_trimmed = incoming.trim();
    if inc_trimmed.is_empty() {
        return String::new();
    }
    if !existing.trim().is_empty() && inc_trimmed == redact_proxy_url(existing).trim() {
        return existing.to_string();
    }
    incoming.to_string()
}

const DEFAULT_WECHAT_PROXY_URL: &str = "https://qyapi.weixin.qq.com";

pub(in crate::api) fn target_origin_matches(incoming: &str, existing: &str) -> bool {
    crate::outbound::http_origin_matches(incoming, existing)
}

fn effective_wechat_proxy_url(raw: &str) -> &str {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        DEFAULT_WECHAT_PROXY_URL
    } else {
        trimmed
    }
}

pub(in crate::api) fn wechat_origin_matches(
    incoming_proxy_url: &str,
    existing_proxy_url: &str,
) -> bool {
    target_origin_matches(
        effective_wechat_proxy_url(incoming_proxy_url),
        effective_wechat_proxy_url(existing_proxy_url),
    )
}

fn effective_telegram_api_base(raw: &str) -> &str {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        "https://api.telegram.org"
    } else {
        trimmed
    }
}

pub(in crate::api) fn telegram_origin_matches(
    incoming_api_base: &str,
    existing_api_base: &str,
) -> bool {
    target_origin_matches(
        effective_telegram_api_base(incoming_api_base),
        effective_telegram_api_base(existing_api_base),
    )
}

fn workflow_node_same_origin(
    incoming_cfg: &serde_json::Value,
    existing_cfg: &serde_json::Value,
) -> bool {
    let Some(inc_url) = incoming_cfg.get("url").and_then(|v| v.as_str()) else {
        return false;
    };
    let Some(prev_url) = existing_cfg.get("url").and_then(|v| v.as_str()) else {
        return false;
    };
    target_origin_matches(inc_url, prev_url)
}

pub(in crate::api) fn merge_preserved_workflow_node_headers(
    incoming: &mut WorkflowDefinition,
    existing: &WorkflowDefinition,
) {
    for node in &mut incoming.nodes {
        let Some(prev) = existing.nodes.iter().find(|n| n.id == node.id) else {
            continue;
        };
        if !workflow_node_same_origin(&node.config, &prev.config) {
            continue;
        }
        let Some(prev_headers) = prev.config.get("headers").and_then(|v| v.as_object()) else {
            continue;
        };
        let Some(inc_headers) = node
            .config
            .get_mut("headers")
            .and_then(|v| v.as_object_mut())
        else {
            continue;
        };
        for (k, v) in inc_headers.iter_mut() {
            if is_sensitive_header_name(k) && v.as_str().is_some_and(|s| s.trim().is_empty()) {
                let trimmed_k = k.trim();
                if let Some(prev_val) =
                    prev_headers.get(k).and_then(|ev| ev.as_str()).or_else(|| {
                        prev_headers
                            .iter()
                            .find(|(ek, _)| ek.trim().eq_ignore_ascii_case(trimmed_k))
                            .and_then(|(_, ev)| ev.as_str())
                    })
                {
                    *v = serde_json::Value::String(prev_val.to_string());
                }
            }
        }
    }
}

pub(in crate::api) fn merge_oauth_draft_secrets(
    mut draft: OAuthAppDraft,
    existing: &OAuthAppDraft,
) -> OAuthAppDraft {
    if draft.client_id.trim().is_empty() {
        draft.client_id = existing.client_id.clone();
    }
    if draft.client_secret.trim().is_empty() {
        draft.client_secret = existing.client_secret.clone();
    }
    draft
}

pub(in crate::api) async fn resolve_oauth_draft_secrets(
    st: &ApiState,
    mut draft: OAuthAppDraft,
    existing: &OAuthAppDraft,
) -> OAuthAppDraft {
    let target_id = draft.target_account_id.trim().to_string();
    let source_id = if !target_id.is_empty() {
        target_id.clone()
    } else {
        draft.reuse_account_id.trim().to_string()
    };
    if !source_id.is_empty() {
        match st.coord.db.get_account(&source_id).await {
            Ok(Some(src)) => {
                if !src.is_service_account() {
                    if draft.client_id.trim().is_empty() && !src.client_id.trim().is_empty() {
                        draft.client_id = src.client_id;
                    }
                    if draft.client_secret.trim().is_empty() && !src.client_secret.trim().is_empty()
                    {
                        draft.client_secret = src.client_secret;
                    }
                    if !target_id.is_empty()
                        && draft.login_hint.trim().is_empty()
                        && !src.email.trim().is_empty()
                    {
                        draft.login_hint = src.email;
                    }
                }
            }
            Ok(None) => {}
            Err(err) => {
                tracing::warn!(
                    account_id = %source_id,
                    error = %err,
                    "Failed to load OAuth draft source account; falling back to existing draft secrets"
                );
            }
        }
    }
    merge_oauth_draft_secrets(draft, existing)
}
