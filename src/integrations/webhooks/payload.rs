use crate::integrations::mapping::CompiledPathMappings;
use crate::models::{DownstreamChangeEvent, OutboundWebhookConfig, WebhookFormat};
use hmac::{Hmac, Mac};
use serde_json::json;
use sha2::Sha256;

type HmacSha256 = Hmac<Sha256>;

pub const CLOUDDRIVE2_WEBHOOK_CHUNK_SIZE: usize = 20;

pub(in crate::integrations) fn build_clouddrive2_compat_payload(
    events: &[DownstreamChangeEvent],
) -> Option<serde_json::Value> {
    let data: Vec<_> = events
        .iter()
        .filter(|e| e.action == "create" || e.action == "delete")
        .map(|e| {
            json!({
                "action": e.action,
                "is_dir": e.is_dir,
                "source_file": e.cloud_rel_path,
                "destination_file": "",
            })
        })
        .collect();
    if data.is_empty() {
        return None;
    }
    let ts = chrono::Utc::now().timestamp().to_string();
    Some(json!({
        "device_name": "StrmFlow",
        "user_name": "admin",
        "version": "0.9.8",
        "event_category": "file",
        "event_name": "notify",
        "event_time": ts,
        "send_time": ts,
        "type": "notify",
        "data": data,
    }))
}

pub(in crate::integrations) fn filter_webhook_events(
    hook: &OutboundWebhookConfig,
    optimized: &[DownstreamChangeEvent],
) -> Vec<DownstreamChangeEvent> {
    let has_rules = !hook.regex_mappings.is_empty() || !hook.path_mappings.is_empty();
    let compiled = CompiledPathMappings::compile(&hook.regex_mappings, &hook.path_mappings);
    let mut filtered = Vec::new();
    for ev in optimized {
        let (mapped_cp, matched) = compiled.apply(&ev.cloud_rel_path, &[]);
        if has_rules && !matched && !hook.notify_unmatched {
            continue;
        }
        let mut cloned = ev.clone();
        cloned.cloud_rel_path = mapped_cp;
        filtered.push(cloned);
    }
    filtered
}

fn escape_json_template_str(raw: &str) -> String {
    let serialized = serde_json::to_string(raw).unwrap_or_else(|_| "\"\"".to_string());
    serialized[1..serialized.len() - 1].to_string()
}

fn render_custom_template(tpl: &str, event: &DownstreamChangeEvent, task_name: &str) -> Vec<u8> {
    let action_escaped = escape_json_template_str(&event.action);
    let file_path_escaped = escape_json_template_str(&event.cloud_rel_path);
    let local_path_escaped = escape_json_template_str(&event.local_path);
    let task_name_escaped = escape_json_template_str(task_name);
    let is_dir_literal = if event.is_dir { "true" } else { "false" };
    let file_size_literal = event.file_size.to_string();

    let mut out = String::with_capacity(tpl.len() + 64);
    let mut rest = tpl;
    while let Some(pos) = rest.find("{{") {
        out.push_str(&rest[..pos]);
        let candidate = &rest[pos..];
        let matched = if let Some(after) = candidate.strip_prefix("{{ACTION}}") {
            out.push_str(&action_escaped);
            Some(after)
        } else if let Some(after) = candidate.strip_prefix("{{action}}") {
            out.push_str(&action_escaped);
            Some(after)
        } else if let Some(after) = candidate.strip_prefix("{{FILE_PATH}}") {
            out.push_str(&file_path_escaped);
            Some(after)
        } else if let Some(after) = candidate.strip_prefix("{{path}}") {
            out.push_str(&file_path_escaped);
            Some(after)
        } else if let Some(after) = candidate.strip_prefix("{{LOCAL_PATH}}") {
            out.push_str(&local_path_escaped);
            Some(after)
        } else if let Some(after) = candidate.strip_prefix("{{IS_DIR}}") {
            out.push_str(is_dir_literal);
            Some(after)
        } else if let Some(after) = candidate.strip_prefix("{{FILE_SIZE}}") {
            out.push_str(&file_size_literal);
            Some(after)
        } else if let Some(after) = candidate.strip_prefix("{{TASK_NAME}}") {
            out.push_str(&task_name_escaped);
            Some(after)
        } else {
            None
        };
        if let Some(after) = matched {
            rest = after;
        } else {
            out.push_str("{{");
            rest = &candidate[2..];
        }
    }
    out.push_str(rest);
    out.into_bytes()
}

pub(super) fn render_webhook_payloads(
    hook: &OutboundWebhookConfig,
    task_name: &str,
    drive_id: &str,
    filtered_events: &[DownstreamChangeEvent],
) -> Vec<Vec<u8>> {
    match hook.format {
        WebhookFormat::NativeJson => {
            let changes_json: Vec<_> = filtered_events
                .iter()
                .map(|e| {
                    json!({
                        "action": e.action,
                        "media_kind": e.media_kind,
                        "is_dir": e.is_dir,
                        "cloud_path": e.cloud_rel_path,
                        "local_path": e.local_path,
                        "file_size": e.file_size,
                    })
                })
                .collect();
            vec![serde_json::to_vec(&json!({
                "event": "strmflow.file_changes",
                "timestamp": chrono::Utc::now().to_rfc3339(),
                "task_name": task_name,
                "drive_id": drive_id,
                "changes": changes_json,
            }))
            .unwrap_or_default()]
        }
        WebhookFormat::Clouddrive2Compat => filtered_events
            .chunks(CLOUDDRIVE2_WEBHOOK_CHUNK_SIZE)
            .filter_map(build_clouddrive2_compat_payload)
            .map(|val| serde_json::to_vec(&val).unwrap_or_default())
            .collect(),
        WebhookFormat::CustomTemplate => {
            let tpl = if hook.custom_body_template.trim().is_empty() {
                r#"{"action":"{{ACTION}}","path":"{{FILE_PATH}}","is_dir":{{IS_DIR}},"task":"{{TASK_NAME}}"}"#
            } else {
                hook.custom_body_template.as_str()
            };
            filtered_events
                .iter()
                .map(|e| render_custom_template(tpl, e, task_name))
                .collect()
        }
    }
}

pub(super) fn sign_webhook_payload(secret: &str, body_bytes: &[u8]) -> Option<String> {
    if secret.trim().is_empty() {
        return None;
    }
    let mut mac = HmacSha256::new_from_slice(secret.as_bytes()).ok()?;
    mac.update(body_bytes);
    let sig: String = mac
        .finalize()
        .into_bytes()
        .iter()
        .map(|b| format!("{:02x}", b))
        .collect();
    Some(format!("sha256={}", sig))
}
