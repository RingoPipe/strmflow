use super::super::notifications::{
    broadcast_emby_media_notification, broadcast_notification, broadcast_sync_notification,
};
use super::super::IntegrationDispatcher;
use super::runtime::QueuedNotifyJob;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use tokio::sync::mpsc;

fn classify_delivery_outcome(results: &[String]) -> &'static str {
    if results.is_empty() {
        return "skipped";
    }
    let failed = results.iter().filter(|r| r.contains("发送失败")).count();
    if failed == 0 {
        "success"
    } else if failed == results.len() {
        "error"
    } else {
        "partial"
    }
}

fn ensure_queue_sender(
    dispatcher: &IntegrationDispatcher,
) -> Option<mpsc::Sender<QueuedNotifyJob>> {
    let mut state = dispatcher.notify_runtime.worker.lock();
    if state.closed {
        return None;
    }
    if let Some(tx) = state.queue_tx.as_ref() {
        if !tx.is_closed() {
            return Some(tx.clone());
        }
    }
    let prev_handle = state.worker_handle.take();
    let (tx, mut rx) = mpsc::channel::<QueuedNotifyJob>(dispatcher.notify_runtime.queue_capacity);
    let disp = dispatcher.detached_for_delivery();
    let queue_depth = Arc::clone(&dispatcher.notify_runtime.queue_depth);
    let handle = tokio::spawn(async move {
        while let Some(job) = rx.recv().await {
            let prev = queue_depth.fetch_sub(1, Ordering::AcqRel);
            crate::metrics::set_notify_queue_depth(prev.saturating_sub(1));
            let (job_kind, results) = match job {
                QueuedNotifyJob::Generic {
                    cfg,
                    proxy_client,
                    category,
                    title,
                    content,
                } => (
                    "generic",
                    broadcast_notification(&disp, &cfg, &proxy_client, &category, &title, &content)
                        .await,
                ),
                QueuedNotifyJob::Sync {
                    cfg,
                    proxy_client,
                    category,
                    title,
                    stats,
                    events,
                } => (
                    "sync",
                    broadcast_sync_notification(
                        &disp,
                        &cfg,
                        &proxy_client,
                        &category,
                        &title,
                        &stats,
                        &events,
                    )
                    .await,
                ),
                QueuedNotifyJob::EmbyMedia {
                    cfg,
                    proxy_client,
                    card,
                } => (
                    "emby_media",
                    broadcast_emby_media_notification(&disp, &cfg, &proxy_client, &card).await,
                ),
            };
            let outcome = classify_delivery_outcome(&results);
            crate::metrics::record_notify_delivery(job_kind, outcome);
            if matches!(outcome, "error" | "partial") {
                tracing::warn!(
                    job_kind,
                    outcome,
                    results = %results.join(" | "),
                    "Queued notification delivery completed with errors"
                );
            }
        }
    });
    state.queue_tx = Some(tx.clone());
    state.worker_handle = Some(handle);
    drop(state);
    if let Some(prev_handle) = prev_handle {
        tokio::spawn(async move {
            let res = prev_handle.await;
            crate::metrics::record_join_result("notify_worker", res, None);
        });
    }
    Some(tx)
}

pub(crate) fn enqueue_notify_job(dispatcher: &IntegrationDispatcher, job: QueuedNotifyJob) {
    let Some(tx) = ensure_queue_sender(dispatcher) else {
        crate::metrics::record_notify_dropped("queue_closed");
        tracing::warn!("Notification dispatch queue is closed; dropping incoming message");
        return;
    };
    match tx.try_reserve() {
        Ok(permit) => {
            // Increment depth before publishing the job so the worker's fetch_sub(1)
            // cannot observe the job first and underflow 0 -> usize::MAX.
            let depth = dispatcher
                .notify_runtime
                .queue_depth
                .fetch_add(1, Ordering::AcqRel)
                + 1;
            crate::metrics::set_notify_queue_depth(depth);
            permit.send(job);
        }
        Err(mpsc::error::TrySendError::Full(())) => {
            crate::metrics::record_notify_dropped("queue_full");
            tracing::warn!(
                capacity = dispatcher.notify_runtime.queue_capacity,
                "Notification dispatch queue is full; dropping incoming message"
            );
        }
        Err(mpsc::error::TrySendError::Closed(())) => {
            crate::metrics::record_notify_dropped("queue_closed");
            tracing::warn!("Notification dispatch queue is closed; dropping incoming message");
        }
    };
}

#[cfg(test)]
mod tests {
    use super::classify_delivery_outcome;

    #[test]
    fn classify_delivery_outcome_handles_skipped_success_partial_and_error() {
        assert_eq!(classify_delivery_outcome(&[]), "skipped");
        assert_eq!(
            classify_delivery_outcome(&["Telegram 发送成功".to_string()]),
            "success"
        );
        assert_eq!(
            classify_delivery_outcome(&[
                "Telegram 发送成功".to_string(),
                "企业微信发送失败: timeout".to_string(),
            ]),
            "partial"
        );
        assert_eq!(
            classify_delivery_outcome(&[
                "Telegram 发送失败: 500".to_string(),
                "自定义通知发送失败: err".to_string(),
            ]),
            "error"
        );
    }
}
