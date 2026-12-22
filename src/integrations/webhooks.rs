use crate::models::{DownstreamChangeEvent, OutboundWebhookConfig, WebhookFormat};
use futures::stream::{self, StreamExt};
use hmac::{Hmac, Mac};
use serde_json::json;
use sha2::Sha256;
use std::time::Duration;

use super::events::optimize_downstream_events;
use super::http::{
    attach_custom_headers, clamp_timeout_secs, drain_and_discard, send_measured_bounded_retry,
    validate_target_url, CancelSignal, IntegrationOutcome, IntegrationTarget, RetryPolicy,
    RetrySendError, MAX_DRAIN_BYTES,
};
use super::mapping::CompiledPathMappings;
use super::{DispatchReport, IntegrationDispatcher};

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
                .map(|e| render_custom_template(tpl, e, task_name))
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
    dispatcher: &IntegrationDispatcher,
    hook: &OutboundWebhookConfig,
    timeout: Duration,
    policy: RetryPolicy,
    batch_idx: usize,
    total_batches: usize,
    body_bytes: Vec<u8>,
) -> (usize, bool, String) {
    let url = hook.url.trim();
    let sig = sign_webhook_payload(&hook.secret, &body_bytes);

    let batch_suffix = if total_batches > 1 {
        format!(" (批次 {}/{})", batch_idx + 1, total_batches)
    } else {
        String::new()
    };

    let mut cancel = CancelSignal::from_dispatcher(dispatcher, None);
    let send_res =
        send_measured_bounded_retry(IntegrationTarget::Webhook, policy, &mut cancel, || {
            let req = dispatcher
                .lan_client
                .post(url)
                .timeout(timeout)
                .header("Content-Type", "application/json")
                .header("User-Agent", "clouddrive2/0.9.8 StrmFlow/0.2.0");
            let mut req = attach_custom_headers(req, &hook.headers);
            if let Some(ref s) = sig {
                req = req.header("X-StrmFlow-Signature", s);
            }
            req.body(body_bytes.clone())
        })
        .await;

    let (succeeded, msg) = match send_res {
        Ok((r, pending)) => {
            let status = r.status();
            drain_and_discard(r, MAX_DRAIN_BYTES).await;
            if status.is_success() {
                if let Some(m) = pending {
                    m.record(IntegrationOutcome::Success);
                }
                (
                    true,
                    format!("下游管道 [{}] 投递成功{}", hook.name, batch_suffix),
                )
            } else {
                (
                    false,
                    format!("下游管道 [{}] HTTP {}{}", hook.name, status, batch_suffix),
                )
            }
        }
        Err(RetrySendError::Transport(e)) => (
            false,
            format!(
                "下游管道 [{}] 异常{}: {}",
                hook.name,
                batch_suffix,
                e.without_url()
            ),
        ),
        Err(RetrySendError::Cancelled) => (
            false,
            format!("下游管道 [{}] 已取消{}", hook.name, batch_suffix),
        ),
        Err(RetrySendError::CircuitOpen { .. }) => (
            false,
            format!("下游管道 [{}] 暂时熔断{}", hook.name, batch_suffix),
        ),
    };
    (batch_idx, succeeded, msg)
}

async fn deliver_hook_job(
    dispatcher: &IntegrationDispatcher,
    hook_idx: usize,
    hook: OutboundWebhookConfig,
    payloads: Vec<Vec<u8>>,
    policy: RetryPolicy,
) -> (usize, DispatchReport) {
    let timeout = clamp_timeout_secs(hook.timeout_seconds, 5, 300);
    let total_batches = payloads.len();
    let hook_ref = &hook;
    let mut batch_outcomes: Vec<(usize, bool, String)> =
        stream::iter(payloads.into_iter().enumerate())
            .map(|(batch_idx, body_bytes)| {
                deliver_webhook_batch(
                    dispatcher,
                    hook_ref,
                    timeout,
                    policy,
                    batch_idx,
                    total_batches,
                    body_bytes,
                )
            })
            .buffer_unordered(MAX_CONCURRENT_WEBHOOK_BATCHES_PER_TARGET)
            .collect()
            .await;
    batch_outcomes.sort_by_key(|(idx, _, _)| *idx);
    let mut report = DispatchReport::default();
    for (_, ok, msg) in batch_outcomes {
        if ok {
            report.record_success(msg);
        } else {
            report.record_failure(msg);
        }
    }
    (hook_idx, report)
}

pub(super) async fn notify_outbound_webhooks_with_policy(
    dispatcher: &IntegrationDispatcher,
    hooks: &[OutboundWebhookConfig],
    task_name: &str,
    drive_id: &str,
    events: &[DownstreamChangeEvent],
    protected_roots: &[String],
    policy: RetryPolicy,
) -> Vec<String> {
    if events.is_empty() {
        return Vec::new();
    }
    let optimized = optimize_downstream_events(events, protected_roots);
    notify_outbound_webhooks_preoptimized_report_with_policy(
        dispatcher, hooks, task_name, drive_id, &optimized, policy,
    )
    .await
    .into_logs()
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
    dispatcher
        .notify_outbound_webhooks_preoptimized(hooks, task_name, drive_id, &optimized)
        .await
}

pub(super) async fn notify_outbound_webhooks_preoptimized(
    dispatcher: &IntegrationDispatcher,
    hooks: &[OutboundWebhookConfig],
    task_name: &str,
    drive_id: &str,
    optimized: &[DownstreamChangeEvent],
) -> Vec<String> {
    notify_outbound_webhooks_preoptimized_report(dispatcher, hooks, task_name, drive_id, optimized)
        .await
        .into_logs()
}

pub(super) async fn notify_outbound_webhooks_preoptimized_report(
    dispatcher: &IntegrationDispatcher,
    hooks: &[OutboundWebhookConfig],
    task_name: &str,
    drive_id: &str,
    optimized: &[DownstreamChangeEvent],
) -> DispatchReport {
    notify_outbound_webhooks_preoptimized_report_with_policy(
        dispatcher,
        hooks,
        task_name,
        drive_id,
        optimized,
        RetryPolicy::outbound_default(),
    )
    .await
}

pub(super) async fn notify_outbound_webhooks_preoptimized_report_with_policy(
    dispatcher: &IntegrationDispatcher,
    hooks: &[OutboundWebhookConfig],
    task_name: &str,
    drive_id: &str,
    optimized: &[DownstreamChangeEvent],
    policy: RetryPolicy,
) -> DispatchReport {
    let mut report = DispatchReport::default();
    if optimized.is_empty() {
        return report;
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
            report.record_failure(format!("下游管道 [{}] URL 校验失败: {}", hook.name, e));
            continue;
        }
        hook_jobs.push((hook.clone(), payloads));
    }

    let mut per_hook_reports: Vec<(usize, DispatchReport)> =
        stream::iter(hook_jobs.into_iter().enumerate())
            .map(|(hook_idx, (hook, payloads))| {
                deliver_hook_job(dispatcher, hook_idx, hook, payloads, policy)
            })
            .buffer_unordered(MAX_CONCURRENT_WEBHOOK_TARGETS)
            .collect()
            .await;

    per_hook_reports.sort_by_key(|(idx, _)| *idx);
    for (_, hook_report) in per_hook_reports {
        report.merge(hook_report);
    }
    report
}

impl IntegrationDispatcher {
    pub(crate) async fn notify_outbound_webhooks_preoptimized_report(
        &self,
        hooks: &[OutboundWebhookConfig],
        task_name: &str,
        drive_id: &str,
        optimized: &[DownstreamChangeEvent],
    ) -> DispatchReport {
        notify_outbound_webhooks_preoptimized_report(self, hooks, task_name, drive_id, optimized)
            .await
    }

    pub async fn test_outbound_webhooks(
        &self,
        hooks: &[OutboundWebhookConfig],
        task_name: &str,
        drive_id: &str,
        events: &[DownstreamChangeEvent],
        protected_roots: &[String],
    ) -> Vec<String> {
        notify_outbound_webhooks_with_policy(
            self,
            hooks,
            task_name,
            drive_id,
            events,
            protected_roots,
            RetryPolicy::no_retry(),
        )
        .await
    }
}
