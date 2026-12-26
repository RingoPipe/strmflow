use crate::models::{mask_email, AppConfig, GoogleAccount, WorkflowDefinition};
use std::collections::HashMap;

pub(in crate::api) fn redact_account(mut acc: GoogleAccount) -> GoogleAccount {
    acc.email = mask_email(&acc.email);
    acc.client_id.clear();
    acc.client_secret.clear();
    acc.refresh_token.clear();
    acc.sa_private_key.clear();
    acc
}

pub(super) fn is_sensitive_header_name(name: &str) -> bool {
    let lower = name.trim().to_ascii_lowercase();
    matches!(
        lower.as_str(),
        "authorization" | "proxy-authorization" | "cookie" | "set-cookie"
    ) || lower.contains("token")
        || lower.contains("secret")
        || lower.contains("key")
        || lower.contains("auth")
        || lower.contains("password")
        || lower.contains("passwd")
        || lower.contains("credential")
        || lower.contains("bearer")
        || lower.contains("signature")
}

fn redact_sensitive_headers(headers: &mut HashMap<String, String>) {
    for (k, v) in headers.iter_mut() {
        if is_sensitive_header_name(k) {
            v.clear();
        }
    }
}

pub(super) fn redact_proxy_url(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    match url::Url::parse(trimmed) {
        Ok(mut parsed) => {
            if parsed.cannot_be_a_base() {
                return if trimmed.contains('@') {
                    String::new()
                } else {
                    trimmed.to_string()
                };
            }
            if parsed.password().is_none() && parsed.username().is_empty() {
                return trimmed.to_string();
            }
            if parsed.set_password(None).is_err() || parsed.set_username("").is_err() {
                return String::new();
            }
            let mut out = parsed.to_string();
            if !trimmed.ends_with('/')
                && parsed.path() == "/"
                && parsed.query().is_none()
                && parsed.fragment().is_none()
                && out.ends_with('/')
            {
                out.pop();
            }
            out
        }
        Err(_) => {
            if trimmed.contains('@') {
                String::new()
            } else {
                trimmed.to_string()
            }
        }
    }
}

pub(in crate::api) fn redact_workflow_node_headers(wf: &mut WorkflowDefinition) {
    for node in &mut wf.nodes {
        if let Some(headers) = node
            .config
            .get_mut("headers")
            .and_then(|v| v.as_object_mut())
        {
            for (k, v) in headers.iter_mut() {
                if is_sensitive_header_name(k) {
                    *v = serde_json::Value::String(String::new());
                }
            }
        }
    }
}

pub(in crate::api) fn redact_workflow(mut wf: WorkflowDefinition) -> WorkflowDefinition {
    wf.webhook_token.clear();
    redact_workflow_node_headers(&mut wf);
    wf
}

pub(in crate::api) fn redact_config(mut cfg: AppConfig) -> AppConfig {
    cfg.auth.password.clear();
    cfg.auth.api_token.clear();
    cfg.oauth_draft.client_id.clear();
    cfg.oauth_draft.client_secret.clear();
    cfg.server.metrics_token.clear();
    cfg.server.gd_webhook_secret.clear();
    cfg.google.proxy_url = redact_proxy_url(&cfg.google.proxy_url);
    cfg.emby_webhook.callback_secret.clear();
    cfg.moviepilot.api_key.clear();
    cfg.moviepilot.clear_api_key = false;
    cfg.telegram.bot_token.clear();
    cfg.telegram.api_base_url = redact_proxy_url(&cfg.telegram.api_base_url);
    cfg.telegram.tmdb_api_key.clear();
    cfg.telegram.clear_tmdb_api_key = false;
    cfg.strm_defaults.tmdb_api_key.clear();
    cfg.strm_defaults.clear_tmdb_api_key = false;
    cfg.wechat.appsecret.clear();
    cfg.wechat.proxy_url = redact_proxy_url(&cfg.wechat.proxy_url);
    cfg.wechat.bot_webhook_key.clear();
    redact_sensitive_headers(&mut cfg.custom_notify.headers);
    for srv in &mut cfg.emby_servers {
        srv.api_key.clear();
    }
    for rc in &mut cfg.rclone_targets {
        rc.password.clear();
        rc.clear_password = false;
    }
    for al in &mut cfg.alist_targets {
        al.token.clear();
    }
    for wh in &mut cfg.outbound_webhooks {
        wh.secret.clear();
        wh.clear_secret = false;
        redact_sensitive_headers(&mut wh.headers);
    }
    cfg.update.watchtower_token.clear();
    cfg.update.clear_watchtower_token = false;
    cfg
}
