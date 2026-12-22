use super::super::super::emby::{apply_specs_to_card, specs_from_card, SpecsConsensus};
use super::super::super::notifications::EmbyMediaNotifyCard;
use super::super::super::{
    extract_emby_webhook_server_hints, resolve_emby_aggregate_server_key, IntegrationDispatcher,
};
use super::super::emby_merge::{
    apply_uploaded_image_fallback, emby_aggregate_key, format_episode_set, merge_emby_cards,
    payload_item_id,
};
use super::super::runtime::{
    DeferredEmbyBatchInput, QueuedNotifyJob, AGGREGATOR_MAX_WAIT, MAX_EXTRA_ENRICHMENT_IDS,
};
use super::super::worker::enqueue_notify_job;
use super::{
    finalize_flushed_emby_batch, DeferredEmbyEnrichment, EmbyAggregateKey, InFlightEmbyBatchGuard,
    PendingEmbyBatch,
};
use crate::models::AppConfig;
use reqwest::Client;
use std::collections::BTreeSet;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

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

fn flush_emby_batch_during_shutdown(
    dispatcher: &IntegrationDispatcher,
    cfg: AppConfig,
    proxy_client: Client,
    mut card: EmbyMediaNotifyCard,
    key: &EmbyAggregateKey,
    enrichment: Option<DeferredEmbyEnrichment>,
) {
    let mut batch = {
        let mut map = dispatcher.notify_runtime.emby_batches.lock();
        map.remove(key)
    };
    let card_to_send = if let Some(ref mut existing) = batch {
        merge_emby_cards(&mut existing.card, &card);
        existing.specs_consensus.fold(&specs_from_card(&card));
        apply_specs_to_card(
            &mut existing.card,
            existing.specs_consensus.resolved_specs(),
        );
        if existing.specs_consensus.has_any_conflict() {
            existing.card.suppress_path_spec_fallback = true;
        }
        let fallback_image = enrichment
            .and_then(|e| e.uploaded_image)
            .or_else(|| existing.enrichment.take().and_then(|e| e.uploaded_image));
        apply_uploaded_image_fallback(&mut existing.card, fallback_image);
        for &ep in &card.episode_numbers {
            existing.episodes.insert(ep);
        }
        if !existing.episodes.is_empty() {
            existing.card.episode_label = format_episode_set(key.season_number, &existing.episodes);
            existing.card.episode_numbers = existing.episodes.iter().copied().collect();
        }
        existing.card.clone()
    } else {
        apply_uploaded_image_fallback(&mut card, enrichment.and_then(|e| e.uploaded_image));
        card
    };
    enqueue_notify_job(
        dispatcher,
        QueuedNotifyJob::EmbyMedia {
            cfg,
            proxy_client,
            card: Box::new(card_to_send),
        },
    );
}

fn merge_deferred_enrichment(
    existing: &mut DeferredEmbyEnrichment,
    incoming: DeferredEmbyEnrichment,
    incoming_needs_enrichment: bool,
) {
    if existing.uploaded_image.is_none() && incoming.uploaded_image.is_some() {
        existing.uploaded_image = incoming.uploaded_image;
    }
    if existing.db.is_none() && incoming.db.is_some() {
        existing.db = incoming.db;
    }
    if existing.blocking_fs_semaphore.is_none() && incoming.blocking_fs_semaphore.is_some() {
        existing.blocking_fs_semaphore = incoming.blocking_fs_semaphore;
    }
    if existing.server_id_hint.is_none() && incoming.server_id_hint.is_some() {
        existing.server_id_hint = incoming.server_id_hint.clone();
    }
    if incoming_needs_enrichment && existing.extra_item_ids.len() < MAX_EXTRA_ENRICHMENT_IDS {
        if let Some(id) = payload_item_id(&incoming.payload) {
            let already_queued = payload_item_id(&existing.payload) == Some(id)
                || existing
                    .extra_item_ids
                    .iter()
                    .any(|existing_id| existing_id == id);
            if !already_queued {
                existing.extra_item_ids.push(id.to_string());
            }
        }
    }
}

fn upsert_pending_emby_batch(
    dispatcher: &IntegrationDispatcher,
    cfg: AppConfig,
    proxy_client: Client,
    card: EmbyMediaNotifyCard,
    key: &EmbyAggregateKey,
    enrichment: Option<DeferredEmbyEnrichment>,
) -> (Duration, u64) {
    let now = Instant::now();
    let window = Duration::from_secs(cfg.telegram.emby_aggregate_window_secs.min(30));
    let mut map = dispatcher.notify_runtime.emby_batches.lock();
    let entry = map.entry(key.clone()).or_insert_with(|| PendingEmbyBatch {
        cfg: cfg.clone(),
        proxy_client: proxy_client.clone(),
        card: card.clone(),
        specs_consensus: SpecsConsensus::default(),
        episodes: BTreeSet::new(),
        first_seen: now,
        deadline: now + window,
        generation: 0,
        enrichment: None,
    });
    entry.cfg = cfg;
    entry.proxy_client = proxy_client;
    merge_emby_cards(&mut entry.card, &card);
    entry.specs_consensus.fold(&specs_from_card(&card));
    apply_specs_to_card(&mut entry.card, entry.specs_consensus.resolved_specs());
    if entry.specs_consensus.has_any_conflict() {
        entry.card.suppress_path_spec_fallback = true;
    }
    if let Some(incoming_enrichment) = enrichment {
        match entry.enrichment.as_mut() {
            None => entry.enrichment = Some(incoming_enrichment),
            Some(existing_enrichment) => merge_deferred_enrichment(
                existing_enrichment,
                incoming_enrichment,
                card.item_path.trim().is_empty(),
            ),
        }
    }
    for &ep in &card.episode_numbers {
        entry.episodes.insert(ep);
    }
    entry.generation = dispatcher
        .notify_runtime
        .next_batch_seq
        .fetch_add(1, Ordering::Relaxed);
    let max_deadline = entry.first_seen + AGGREGATOR_MAX_WAIT;
    entry.deadline = (now + window).min(max_deadline);
    let wait = entry.deadline.saturating_duration_since(now);
    (wait, entry.generation)
}

fn spawn_emby_debounce_timer(
    dispatcher: &IntegrationDispatcher,
    key: EmbyAggregateKey,
    sleep_dur: Duration,
    expected_gen: u64,
) {
    let disp = dispatcher.clone();
    let mut tasks = dispatcher.notify_runtime.debounce_tasks.lock();
    crate::metrics::reap_join_set_finished(&mut tasks, "notify_debounce", None);
    if dispatcher.notify_runtime.is_closed() {
        drop(tasks);
        crate::metrics::record_notify_dropped("queue_closed");
        tracing::warn!("Notification dispatch queue is closed; dropping incoming message");
        return;
    }
    tasks.spawn(async move {
        let mut shutdown_rx = disp.notify_runtime.shutdown_rx();
        let mut flush_rx = disp.notify_runtime.flush_tx.subscribe();
        let shutdown_triggered = if !sleep_dur.is_zero() {
            tokio::select! {
                _ = tokio::time::sleep(sleep_dur) => false,
                _ = crate::job_control::wait_for_shutdown(&mut shutdown_rx) => true,
                _ = crate::job_control::wait_for_shutdown(&mut flush_rx) => true,
            }
        } else {
            *shutdown_rx.borrow() || *flush_rx.borrow()
        };
        let ready = {
            let mut map = disp.notify_runtime.emby_batches.lock();
            let should_flush = map.get(&key).is_some_and(|b| {
                shutdown_triggered || b.generation == expected_gen || Instant::now() >= b.deadline
            });
            if should_flush {
                map.remove(&key)
            } else {
                None
            }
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

    let (sleep_dur, expected_gen) =
        upsert_pending_emby_batch(dispatcher, cfg, proxy_client, card, &key, enrichment);
    spawn_emby_debounce_timer(dispatcher, key, sleep_dur, expected_gen);
}
