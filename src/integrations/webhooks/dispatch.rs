use crate::integrations::events::optimize_downstream_events;
use crate::integrations::http::{validate_target_url, IntegrationTarget, RetryPolicy};
use crate::integrations::{DispatchReport, IntegrationDispatcher};
use crate::models::{DownstreamChangeEvent, OutboundWebhookConfig};
use futures::stream::{self, StreamExt};

use super::delivery::deliver_hook_job;
use super::payload::{filter_webhook_events, render_webhook_payloads};

const MAX_CONCURRENT_WEBHOOK_TARGETS: usize = 8;

pub(in crate::integrations) async fn notify_outbound_webhooks_with_policy(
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

pub(in crate::integrations) async fn notify_outbound_webhooks(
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

pub(in crate::integrations) async fn notify_outbound_webhooks_preoptimized(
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

pub(in crate::integrations) async fn notify_outbound_webhooks_preoptimized_report(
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

pub(in crate::integrations) async fn notify_outbound_webhooks_preoptimized_report_with_policy(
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
