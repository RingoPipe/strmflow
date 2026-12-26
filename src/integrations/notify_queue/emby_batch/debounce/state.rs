use crate::integrations::emby::{apply_specs_to_card, specs_from_card, SpecsConsensus};
use crate::integrations::notifications::EmbyMediaNotifyCard;
use crate::integrations::notify_queue::emby_batch::{
    DeferredEmbyEnrichment, EmbyAggregateKey, PendingEmbyBatch,
};
use crate::integrations::notify_queue::emby_merge::{
    apply_uploaded_image_fallback, format_episode_set, merge_emby_cards, payload_item_id,
};
use crate::integrations::notify_queue::runtime::{
    QueuedNotifyJob, AGGREGATOR_MAX_WAIT, MAX_EXTRA_ENRICHMENT_IDS,
};
use crate::integrations::notify_queue::worker::enqueue_notify_job;
use crate::integrations::IntegrationDispatcher;
use crate::models::AppConfig;
use reqwest::Client;
use std::collections::hash_map::Entry;
use std::collections::BTreeSet;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

pub(super) fn flush_emby_batch_during_shutdown(
    dispatcher: &IntegrationDispatcher,
    cfg: AppConfig,
    proxy_client: Client,
    mut card: EmbyMediaNotifyCard,
    key: &EmbyAggregateKey,
    enrichment: Option<DeferredEmbyEnrichment>,
) {
    let batch = {
        let mut map = dispatcher.notify_runtime.emby_batches.lock();
        map.remove(key)
    };
    let card_to_send = if let Some(mut existing) = batch {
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
        existing.card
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
        existing.server_id_hint = incoming.server_id_hint;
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

pub(super) struct UpsertBatchOutcome {
    pub(super) created: bool,
    pub(super) sleep_dur: Duration,
    pub(super) first_seen: Instant,
    pub(super) expected_gen: u64,
    pub(super) evicted: Option<(EmbyAggregateKey, PendingEmbyBatch)>,
}

pub(super) fn upsert_pending_emby_batch(
    dispatcher: &IntegrationDispatcher,
    cfg: AppConfig,
    proxy_client: Client,
    card: EmbyMediaNotifyCard,
    key: &EmbyAggregateKey,
    enrichment: Option<DeferredEmbyEnrichment>,
) -> UpsertBatchOutcome {
    let now = Instant::now();
    let window = Duration::from_secs(cfg.telegram.emby_aggregate_window_secs.min(30));
    let mut map = dispatcher.notify_runtime.emby_batches.lock();
    let incoming_needs_enrichment = card.item_path.trim().is_empty();
    let mut evicted = None;
    let is_new_key = !map.contains_key(key);
    if is_new_key {
        let max_batches = dispatcher
            .notify_runtime
            .max_pending_emby_batches
            .load(Ordering::Acquire)
            .max(1);
        if map.len() >= max_batches {
            if let Some(evict_key) = map
                .iter()
                .min_by_key(|(_, b)| (b.deadline, b.first_seen, b.generation))
                .map(|(k, _)| k.clone())
            {
                if let Some(evicted_batch) = map.remove(&evict_key) {
                    evicted = Some((evict_key, evicted_batch));
                }
            }
        }
    }
    let (entry, created) = match map.entry(key.clone()) {
        Entry::Occupied(o) => {
            let entry = o.into_mut();
            entry.cfg = cfg;
            entry.proxy_client = proxy_client;
            merge_emby_cards(&mut entry.card, &card);
            entry.specs_consensus.fold(&specs_from_card(&card));
            for &ep in &card.episode_numbers {
                entry.episodes.insert(ep);
            }
            (entry, false)
        }
        Entry::Vacant(v) => {
            let mut specs_consensus = SpecsConsensus::default();
            specs_consensus.fold(&specs_from_card(&card));
            let episodes: BTreeSet<u32> = card.episode_numbers.iter().copied().collect();
            (
                v.insert(PendingEmbyBatch {
                    cfg,
                    proxy_client,
                    card,
                    specs_consensus,
                    episodes,
                    first_seen: now,
                    deadline: now + window,
                    generation: 0,
                    enrichment: None,
                }),
                true,
            )
        }
    };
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
                incoming_needs_enrichment,
            ),
        }
    }
    entry.generation = dispatcher
        .notify_runtime
        .next_batch_seq
        .fetch_add(1, Ordering::Relaxed);
    let max_deadline = entry.first_seen + AGGREGATOR_MAX_WAIT;
    entry.deadline = (now + window).min(max_deadline);
    let wait = entry.deadline.saturating_duration_since(now);
    UpsertBatchOutcome {
        created,
        sleep_dur: wait,
        first_seen: entry.first_seen,
        expected_gen: entry.generation,
        evicted,
    }
}
