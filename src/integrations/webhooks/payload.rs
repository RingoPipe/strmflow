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
    serialized
        .strip_prefix('"')
        .and_then(|s| s.strip_suffix('"'))
        .unwrap_or_default()
        .to_string()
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

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_event(action: &str, is_dir: bool, cloud: &str, local: &str) -> DownstreamChangeEvent {
        DownstreamChangeEvent {
            action: action.to_string(),
            media_kind: if is_dir { "folder" } else { "strm" }.to_string(),
            is_dir,
            cloud_rel_path: cloud.to_string(),
            local_path: local.to_string(),
            file_size: 4096,
        }
    }

    #[test]
    fn sign_webhook_payload_handles_blank_secret_and_known_hmac_vector() {
        assert_eq!(sign_webhook_payload("", b"payload"), None);
        assert_eq!(sign_webhook_payload("   ", b"payload"), None);

        // RFC 4231 Test Case 2: key = "Jefe", data = "what do ya want for nothing?"
        let sig = sign_webhook_payload("Jefe", b"what do ya want for nothing?").unwrap();
        assert_eq!(
            sig,
            "sha256=5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843"
        );
    }

    #[test]
    fn build_clouddrive2_compat_payload_filters_only_create_and_delete() {
        let non_matching = vec![sample_event("upgrade", false, "a.strm", "/a.strm")];
        assert!(build_clouddrive2_compat_payload(&non_matching).is_none());

        let mixed = vec![
            sample_event("upgrade", false, "skip.strm", "/skip.strm"),
            sample_event("create", false, "Movies/A.strm", "/local/A.strm"),
            sample_event("delete", true, "Movies/Old", "/local/Old"),
        ];
        let payload = build_clouddrive2_compat_payload(&mixed).unwrap();
        let data = payload["data"].as_array().unwrap();
        assert_eq!(data.len(), 2);
        assert_eq!(data[0]["action"], "create");
        assert_eq!(data[0]["source_file"], "Movies/A.strm");
        assert_eq!(data[1]["action"], "delete");
        assert_eq!(data[1]["is_dir"], true);
    }

    #[test]
    fn render_custom_template_preserves_unknown_placeholders_and_escapes_json() {
        let ev = sample_event("create", true, "Show/\"Quote\"\nLine", r"C:\Local\Show");
        let tpl = r#"{"a":"{{action}}","p":"{{path}}","l":"{{LOCAL_PATH}}","d":{{IS_DIR}},"s":{{FILE_SIZE}},"t":"{{TASK_NAME}}","u":"{{UNKNOWN}}","tail":"{{"}"#;
        let rendered = render_custom_template(tpl, &ev, "Task \"1\"");
        let parsed: serde_json::Value = serde_json::from_slice(&rendered).unwrap();
        assert_eq!(parsed["a"], "create");
        assert_eq!(parsed["p"], "Show/\"Quote\"\nLine");
        assert_eq!(parsed["l"], r"C:\Local\Show");
        assert_eq!(parsed["d"], true);
        assert_eq!(parsed["s"], 4096);
        assert_eq!(parsed["t"], "Task \"1\"");
        assert_eq!(parsed["u"], "{{UNKNOWN}}");
        assert_eq!(parsed["tail"], "{{");
    }

    #[test]
    fn render_webhook_payloads_covers_native_chunk_boundary_and_empty_template_fallback() {
        let mut hook = OutboundWebhookConfig {
            id: "hook-1".to_string(),
            name: "Hook1".to_string(),
            enabled: true,
            url: "https://example.com/hook".to_string(),
            timeout_seconds: 30,
            secret: String::new(),
            clear_secret: false,
            format: WebhookFormat::CustomTemplate,
            notify_unmatched: true,
            expand_folder_delete: false,
            headers: std::collections::HashMap::new(),
            custom_body_template: "   ".to_string(),
            path_mappings: Vec::new(),
            regex_mappings: Vec::new(),
        };
        let events: Vec<DownstreamChangeEvent> = (0..=CLOUDDRIVE2_WEBHOOK_CHUNK_SIZE)
            .map(|i| {
                sample_event(
                    "create",
                    false,
                    &format!("ep{i}.strm"),
                    &format!("/ep{i}.strm"),
                )
            })
            .collect();

        let custom_payloads = render_webhook_payloads(&hook, "T1", "D1", &events[..1]);
        assert_eq!(custom_payloads.len(), 1);
        let parsed_custom: serde_json::Value = serde_json::from_slice(&custom_payloads[0]).unwrap();
        assert_eq!(parsed_custom["action"], "create");
        assert_eq!(parsed_custom["path"], "ep0.strm");
        assert_eq!(parsed_custom["task"], "T1");

        hook.format = WebhookFormat::Clouddrive2Compat;
        let cd2_payloads = render_webhook_payloads(&hook, "T1", "D1", &events);
        assert_eq!(cd2_payloads.len(), 2);
        let first_batch: serde_json::Value = serde_json::from_slice(&cd2_payloads[0]).unwrap();
        let second_batch: serde_json::Value = serde_json::from_slice(&cd2_payloads[1]).unwrap();
        assert_eq!(
            first_batch["data"].as_array().unwrap().len(),
            CLOUDDRIVE2_WEBHOOK_CHUNK_SIZE
        );
        assert_eq!(second_batch["data"].as_array().unwrap().len(), 1);

        hook.format = WebhookFormat::NativeJson;
        let native_payloads = render_webhook_payloads(&hook, "T1", "D1", &events[..2]);
        assert_eq!(native_payloads.len(), 1);
        let native: serde_json::Value = serde_json::from_slice(&native_payloads[0]).unwrap();
        assert_eq!(native["event"], "strmflow.file_changes");
        assert_eq!(native["task_name"], "T1");
        assert_eq!(native["drive_id"], "D1");
        assert_eq!(native["changes"].as_array().unwrap().len(), 2);
    }
}
