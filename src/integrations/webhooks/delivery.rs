use crate::integrations::http::{
    attach_custom_headers, clamp_timeout_secs, drain_and_discard, send_measured_bounded_retry,
    CancelSignal, IntegrationOutcome, IntegrationTarget, RetryPolicy, RetrySendError,
    MAX_DRAIN_BYTES,
};
use crate::integrations::{DispatchReport, IntegrationDispatcher};
use crate::models::OutboundWebhookConfig;
use futures::stream::{self, StreamExt};
use std::time::Duration;

use super::payload::sign_webhook_payload;

pub(in crate::integrations) const MAX_CONCURRENT_WEBHOOK_BATCHES_PER_TARGET: usize = 4;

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
            tokio::select! {
                biased;
                _ = cancel.cancelled() => {}
                _ = drain_and_discard(r, MAX_DRAIN_BYTES) => {}
            }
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

pub(super) async fn deliver_hook_job(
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
