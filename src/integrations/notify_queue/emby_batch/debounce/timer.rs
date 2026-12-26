use crate::integrations::notify_queue::emby_batch::{
    finalize_flushed_emby_batch, flush_pending_emby_batches, EmbyAggregateKey,
    InFlightEmbyBatchGuard,
};
use crate::integrations::notify_queue::runtime::QueuedNotifyJob;
use crate::integrations::notify_queue::worker::enqueue_notify_job;
use crate::integrations::IntegrationDispatcher;
use std::time::{Duration, Instant};

pub(super) fn spawn_emby_debounce_timer(
    dispatcher: &IntegrationDispatcher,
    key: EmbyAggregateKey,
    initial_sleep: Duration,
    expected_first_seen: Instant,
    expected_gen: u64,
) {
    let disp = dispatcher.clone();
    let mut tasks = dispatcher.notify_runtime.debounce_tasks.lock();
    crate::metrics::reap_join_set_finished(&mut tasks, "notify_debounce", None);
    if dispatcher.notify_runtime.is_closed() {
        drop(tasks);
        let mut map = dispatcher.notify_runtime.emby_batches.lock();
        if map.get(&key).is_some_and(|b| b.generation == expected_gen) {
            map.remove(&key);
        }
        drop(map);
        crate::metrics::record_notify_dropped("queue_closed");
        tracing::warn!("Notification dispatch queue is closed; dropping incoming message");
        return;
    }
    if dispatcher.notify_runtime.is_shutting_down() {
        drop(tasks);
        flush_pending_emby_batches(dispatcher);
        return;
    }
    tasks.spawn(async move {
        let mut shutdown_rx = disp.notify_runtime.shutdown_rx();
        let mut flush_rx = disp.notify_runtime.flush_tx.subscribe();
        let mut sleep_dur = initial_sleep;
        let mut shutdown_triggered;
        let ready = loop {
            shutdown_triggered = if !sleep_dur.is_zero() {
                tokio::select! {
                    _ = tokio::time::sleep(sleep_dur) => false,
                    _ = crate::job_control::wait_for_shutdown(&mut shutdown_rx) => true,
                    _ = crate::job_control::wait_for_shutdown(&mut flush_rx) => true,
                }
            } else {
                *shutdown_rx.borrow() || *flush_rx.borrow()
            };
            let mut map = disp.notify_runtime.emby_batches.lock();
            let Some(batch_ref) = map.get(&key) else {
                break None;
            };
            if !shutdown_triggered && batch_ref.first_seen != expected_first_seen {
                break None;
            }
            let now = Instant::now();
            if shutdown_triggered || now >= batch_ref.deadline {
                break map.remove(&key);
            }
            sleep_dur = batch_ref.deadline.saturating_duration_since(now);
        };
        if let Some(batch) = ready {
            let mut batch_guard = InFlightEmbyBatchGuard::new(&key, &batch);
            let (cfg, proxy_client, card) = finalize_flushed_emby_batch(
                &disp,
                &key,
                batch,
                shutdown_triggered,
                &mut shutdown_rx,
                &mut flush_rx,
            )
            .await;
            batch_guard.disarm();
            enqueue_notify_job(
                &disp,
                QueuedNotifyJob::EmbyMedia {
                    cfg,
                    proxy_client,
                    card: Box::new(card),
                },
            );
        }
    });
}
