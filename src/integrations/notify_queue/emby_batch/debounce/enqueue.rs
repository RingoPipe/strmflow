use super::state::{flush_emby_batch_during_shutdown, upsert_pending_emby_batch};
use super::timer::spawn_emby_debounce_timer;
use crate::integrations::notifications::EmbyMediaNotifyCard;
use crate::integrations::notify_queue::emby_batch::{
    flush_pending_emby_batches, flush_single_pending_emby_batch, DeferredEmbyEnrichment,
};
use crate::integrations::notify_queue::emby_merge::{
    apply_uploaded_image_fallback, emby_aggregate_key,
};
use crate::integrations::notify_queue::runtime::{DeferredEmbyBatchInput, QueuedNotifyJob};
use crate::integrations::notify_queue::worker::enqueue_notify_job;
use crate::integrations::{
    extract_emby_webhook_server_hints, resolve_emby_aggregate_server_key, IntegrationDispatcher,
};
use crate::models::AppConfig;
use reqwest::Client;

pub(crate) fn enqueue_emby_media_with_debounce(
    dispatcher: &IntegrationDispatcher,
    cfg: AppConfig,
    proxy_client: Client,
    card: EmbyMediaNotifyCard,
) {
    let server_key = card.public_link.trim().to_ascii_lowercase();
    enqueue_emby_batch_inner(dispatcher, cfg, proxy_client, card, server_key, None);
}

pub(crate) fn enqueue_deferred_emby_media_with_debounce(
    dispatcher: &IntegrationDispatcher,
    input: DeferredEmbyBatchInput,
) {
    let hints = extract_emby_webhook_server_hints(&input.payload, input.server_id_hint.as_deref());
    let server_key = resolve_emby_aggregate_server_key(&input.cfg.emby_servers, hints);
    let enrichment = DeferredEmbyEnrichment {
        payload: input.payload,
        uploaded_image: input.uploaded_image,
        db: input.db,
        blocking_fs_semaphore: input.blocking_fs_semaphore,
        local_cover_timeout: input.local_cover_timeout,
        server_id_hint: input.server_id_hint,
        extra_item_ids: Vec::new(),
    };
    enqueue_emby_batch_inner(
        dispatcher,
        input.cfg,
        input.proxy_client,
        input.card,
        server_key,
        Some(enrichment),
    );
}

fn enqueue_emby_batch_inner(
    dispatcher: &IntegrationDispatcher,
    cfg: AppConfig,
    proxy_client: Client,
    mut card: EmbyMediaNotifyCard,
    server_key: String,
    enrichment: Option<DeferredEmbyEnrichment>,
) {
    if dispatcher.notify_runtime.is_closed() {
        crate::metrics::record_notify_dropped("queue_closed");
        tracing::warn!("Notification dispatch queue is closed; dropping incoming message");
        return;
    }

    let window_secs = cfg.telegram.emby_aggregate_window_secs.min(30);
    let Some(key) = (window_secs > 0)
        .then(|| emby_aggregate_key(&card, server_key))
        .flatten()
    else {
        apply_uploaded_image_fallback(&mut card, enrichment.and_then(|e| e.uploaded_image));
        enqueue_notify_job(
            dispatcher,
            QueuedNotifyJob::EmbyMedia {
                cfg,
                proxy_client,
                card: Box::new(card),
            },
        );
        return;
    };

    // If shutdown is already in progress while the queue is still open, flush immediately
    // instead of spawning a new debounce timer.
    if dispatcher.notify_runtime.is_shutting_down() {
        flush_emby_batch_during_shutdown(dispatcher, cfg, proxy_client, card, &key, enrichment);
        return;
    }

    let outcome = upsert_pending_emby_batch(dispatcher, cfg, proxy_client, card, &key, enrichment);
    if let Some((evicted_key, evicted_batch)) = outcome.evicted {
        tracing::warn!(
            series = %evicted_key.series_key,
            season = ?evicted_key.season_number,
            "Pending Emby notification batch cap reached; flushing oldest batch early"
        );
        flush_single_pending_emby_batch(dispatcher, &evicted_key, evicted_batch);
    }
    if outcome.created {
        spawn_emby_debounce_timer(
            dispatcher,
            key,
            outcome.sleep_dur,
            outcome.first_seen,
            outcome.expected_gen,
        );
    } else if dispatcher.notify_runtime.is_shutting_down() {
        flush_pending_emby_batches(dispatcher);
    }
}
