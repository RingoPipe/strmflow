use crate::models::{DownstreamChangeEvent, OutboundWebhookConfig, WebhookFormat};
use futures::stream::{self, StreamExt};
use hmac::{Hmac, Mac};
use reqwest::Client;
use serde_json::json;
use sha2::Sha256;
use std::time::Duration;

use super::events::optimize_downstream_events;
use super::http::{
    attach_custom_headers, clamp_timeout_secs, send_measured, validate_target_url,
    IntegrationTarget,
};
use super::mapping::CompiledPathMappings;
use super::IntegrationDispatcher;

type HmacSha256 = Hmac<Sha256>;

pub const CLOUDDRIVE2_WEBHOOK_CHUNK_SIZE: usize = 20;
const MAX_CONCURRENT_WEBHOOK_TARGETS: usize = 8;
pub(super) const MAX_CONCURRENT_WEBHOOK_BATCHES_PER_TARGET: usize = 4;

pub(super) fn build_clouddrive2_compat_payload(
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

pub(super) fn filter_webhook_events(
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

fn render_webhook_payloads(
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
                .map(|e| {
                    tpl.replace("{{ACTION}}", &e.action)
                        .replace("{{action}}", &e.action)
                        .replace("{{FILE_PATH}}", &e.cloud_rel_path)
                        .replace("{{path}}", &e.cloud_rel_path)
                        .replace("{{LOCAL_PATH}}", &e.local_path)
                        .replace("{{IS_DIR}}", if e.is_dir { "true" } else { "false" })
                        .replace("{{FILE_SIZE}}", &e.file_size.to_string())
                        .replace("{{TASK_NAME}}", task_name)
                        .into_bytes()
                })
                .collect()
        }
    }
}

fn sign_webhook_payload(secret: &str, body_bytes: &[u8]) -> Option<String> {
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

async fn deliver_webhook_batch(
    client: &Client,
    hook: &OutboundWebhookConfig,
    timeout: Duration,
    batch_idx: usize,
    total_batches: usize,
    body_bytes: Vec<u8>,
) -> (usize, String) {
    let req = client
        .post(hook.url.trim())
        .timeout(timeout)
        .header("Content-Type", "application/json")
        .header("User-Agent", "clouddrive2/0.9.8 StrmFlow/0.2.0");
    let mut req = attach_custom_headers(req, &hook.headers);
    if let Some(sig) = sign_webhook_payload(&hook.secret, &body_bytes) {
        req = req.header("X-StrmFlow-Signature", sig);
    }

    let batch_suffix = if total_batches > 1 {
        format!(" (批次 {}/{})", batch_idx + 1, total_batches)
    } else {
        String::new()
    };
    let msg = match send_measured(IntegrationTarget::Webhook, req.body(body_bytes)).await {
        Ok(r) if r.status().is_success() => {
            format!("下游管道 [{}] 投递成功{}", hook.name, batch_suffix)
        }
        Ok(r) => format!(
            "下游管道 [{}] HTTP {}{}",
            hook.name,
            r.status(),
            batch_suffix
        ),
        Err(e) => format!(
            "下游管道 [{}] 异常{}: {}",
            hook.name,
            batch_suffix,
            e.without_url()
        ),
    };
    (batch_idx, msg)
}

async fn deliver_hook_job(
    client: &Client,
    hook_idx: usize,
    hook: OutboundWebhookConfig,
    payloads: Vec<Vec<u8>>,
) -> (usize, Vec<String>) {
    let timeout = clamp_timeout_secs(hook.timeout_seconds, 5, 300);
    let total_batches = payloads.len();
    let hook_ref = &hook;
    let mut batch_logs: Vec<(usize, String)> = stream::iter(payloads.into_iter().enumerate())
        .map(|(batch_idx, body_bytes)| {
            deliver_webhook_batch(
                client,
                hook_ref,
                timeout,
                batch_idx,
                total_batches,
                body_bytes,
            )
        })
        .buffer_unordered(MAX_CONCURRENT_WEBHOOK_BATCHES_PER_TARGET)
        .collect()
        .await;
    batch_logs.sort_by_key(|(idx, _)| *idx);
    (
        hook_idx,
        batch_logs.into_iter().map(|(_, msg)| msg).collect(),
    )
}

pub(super) async fn notify_outbound_webhooks(
    dispatcher: &IntegrationDispatcher,
    hooks: &[OutboundWebhookConfig],
    task_name: &str,
    drive_id: &str,
    events: &[DownstreamChangeEvent],
    protected_roots: &[String],
) -> Vec<String> {
    if events.is_empty() {
        return Vec::new();
    }
    let optimized = optimize_downstream_events(events, protected_roots);
    notify_outbound_webhooks_preoptimized(dispatcher, hooks, task_name, drive_id, &optimized).await
}

pub(super) async fn notify_outbound_webhooks_preoptimized(
    dispatcher: &IntegrationDispatcher,
    hooks: &[OutboundWebhookConfig],
    task_name: &str,
    drive_id: &str,
    optimized: &[DownstreamChangeEvent],
) -> Vec<String> {
    let mut logs = Vec::new();
    if optimized.is_empty() {
        return logs;
    }

    let mut hook_jobs = Vec::new();
    for hook in hooks
        .iter()
        .filter(|h| h.enabled && !h.url.trim().is_empty())
    {
        let filtered = filter_webhook_events(hook, optimized);
        if filtered.is_empty() {
            continue;
        }
        let payloads = render_webhook_payloads(hook, task_name, drive_id, &filtered);
        if payloads.is_empty() {
            continue;
        }
        if let Err(e) = validate_target_url(dispatcher, IntegrationTarget::Webhook, hook.url.trim())
        {
            logs.push(format!("下游管道 [{}] URL 校验失败: {}", hook.name, e));
            continue;
        }
        hook_jobs.push((hook.clone(), payloads));
    }

    let mut per_hook_logs: Vec<(usize, Vec<String>)> =
        stream::iter(hook_jobs.into_iter().enumerate())
            .map(|(hook_idx, (hook, payloads))| {
                deliver_hook_job(&dispatcher.lan_client, hook_idx, hook, payloads)
            })
            .buffer_unordered(MAX_CONCURRENT_WEBHOOK_TARGETS)
            .collect()
            .await;

    per_hook_logs.sort_by_key(|(idx, _)| *idx);
    for (_, hook_logs) in per_hook_logs {
        logs.extend(hook_logs);
    }
    logs
}
