use super::super::emby::{apply_specs_to_card, specs_from_card, SpecsConsensus};
use super::super::notifications::EmbyMediaNotifyCard;
use super::super::IntegrationDispatcher;
use super::emby_merge::{
    apply_uploaded_image_fallback, build_unenriched_emby_batch_card, clear_fields_empty_in,
    emby_aggregate_key, format_episode_set, merge_emby_cards, payload_item_id,
    resolve_emby_local_roots,
};
use super::runtime::{
    DeferredEmbyBatchInput, QueuedNotifyJob, AGGREGATOR_MAX_WAIT, MAX_EXTRA_ENRICHMENT_IDS,
};
use super::worker::enqueue_notify_job;
use crate::models::AppConfig;
use reqwest::Client;
use std::collections::BTreeSet;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::watch;

pub(super) struct DeferredEmbyEnrichment {
    pub(super) payload: serde_json::Value,
    pub(super) uploaded_image: Option<(Vec<u8>, &'static str)>,
    pub(super) db: Option<crate::db::Database>,
    pub(super) blocking_fs_semaphore: Option<Arc<tokio::sync::Semaphore>>,
    pub(super) local_cover_timeout: Option<Duration>,
    pub(super) server_id_hint: Option<String>,
    pub(super) extra_item_ids: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(super) struct EmbyAggregateKey {
    pub(super) server_key: String,
    pub(super) series_key: String,
    pub(super) season_number: u32,
}

pub(super) struct PendingEmbyBatch {
    pub(super) cfg: AppConfig,
    pub(super) proxy_client: Client,
    pub(super) card: EmbyMediaNotifyCard,
    pub(super) specs_consensus: SpecsConsensus,
    pub(super) episodes: BTreeSet<u32>,
    pub(super) first_seen: Instant,
    pub(super) deadline: Instant,
    pub(super) generation: u64,
    pub(super) enrichment: Option<DeferredEmbyEnrichment>,
}

pub(super) struct InFlightEmbyBatchGuard {
    series_key: String,
    season_number: u32,
    episode_count: usize,
    armed: bool,
}

impl InFlightEmbyBatchGuard {
    pub(super) fn new(key: &EmbyAggregateKey, batch: &PendingEmbyBatch) -> Self {
        Self {
            series_key: key.series_key.clone(),
            season_number: key.season_number,
            episode_count: batch.episodes.len(),
            armed: true,
        }
    }

    pub(super) fn disarm(&mut self) {
        self.armed = false;
    }
}

impl Drop for InFlightEmbyBatchGuard {
    fn drop(&mut self) {
        if self.armed {
            crate::metrics::record_notify_dropped("shutdown_timeout");
            tracing::warn!(
                series_key = %self.series_key,
                season_number = self.season_number,
                episode_count = self.episode_count,
                "Aborted in-flight Emby notification batch before enqueueing"
            );
        }
    }
}

pub(super) fn flush_pending_emby_batches(dispatcher: &IntegrationDispatcher) {
    let pending_batches: Vec<(EmbyAggregateKey, PendingEmbyBatch)> = {
        let mut map = dispatcher.notify_runtime.emby_batches.lock();
        map.drain().collect()
    };
    for (key, mut batch) in pending_batches {
        apply_uploaded_image_fallback(
            &mut batch.card,
            batch.enrichment.and_then(|e| e.uploaded_image),
        );
        if !batch.episodes.is_empty() {
            batch.card.episode_label = format_episode_set(key.season_number, &batch.episodes);
            batch.card.episode_numbers = batch.episodes.into_iter().collect();
        }
        apply_specs_to_card(&mut batch.card, batch.specs_consensus.resolved_specs());
        if batch.specs_consensus.has_any_conflict() {
            batch.card.suppress_path_spec_fallback = true;
        }
        enqueue_notify_job(
            dispatcher,
            QueuedNotifyJob::EmbyMedia {
                cfg: batch.cfg,
                proxy_client: batch.proxy_client,
                card: Box::new(batch.card),
            },
        );
    }
}

async fn wait_for_any_shutdown(
    shutdown_rx: &mut watch::Receiver<bool>,
    flush_rx: &mut watch::Receiver<bool>,
) {
    tokio::select! {
        _ = crate::job_control::wait_for_shutdown(shutdown_rx) => {}
        _ = crate::job_control::wait_for_shutdown(flush_rx) => {}
    }
}

pub(super) async fn finalize_flushed_emby_batch(
    disp: &IntegrationDispatcher,
    key: &EmbyAggregateKey,
    mut batch: PendingEmbyBatch,
    shutdown_triggered: bool,
    shutdown_rx: &mut watch::Receiver<bool>,
    flush_rx: &mut watch::Receiver<bool>,
) -> (AppConfig, Client, EmbyMediaNotifyCard) {
    let mut final_card = if let Some(ctx) = batch.enrichment.take() {
        'enrich: {
            if shutdown_triggered
                || disp.notify_runtime.is_shutting_down()
                || *shutdown_rx.borrow()
                || *flush_rx.borrow()
            {
                break 'enrich build_unenriched_emby_batch_card(
                    batch.card,
                    &batch.specs_consensus,
                    ctx.uploaded_image,
                );
            }
            let permit = tokio::select! {
                biased;
                _ = wait_for_any_shutdown(shutdown_rx, flush_rx) => None,
                res = disp.notify_runtime.enrichment_semaphore.acquire() => Some(res.ok()),
            };
            let Some(_permit) = permit else {
                break 'enrich build_unenriched_emby_batch_card(
                    batch.card,
                    &batch.specs_consensus,
                    ctx.uploaded_image,
                );
            };
            let local_roots = tokio::select! {
                biased;
                _ = wait_for_any_shutdown(shutdown_rx, flush_rx) => None,
                roots = resolve_emby_local_roots(ctx.db.as_ref(), &batch.cfg) => Some(roots),
            };
            let Some(local_roots) = local_roots else {
                break 'enrich build_unenriched_emby_batch_card(
                    batch.card,
                    &batch.specs_consensus,
                    ctx.uploaded_image,
                );
            };
            let cover_opts = super::super::EmbyCoverFetchOptions {
                poster_style: &batch.cfg.telegram.emby_poster_style,
                tmdb_api_key: &batch.cfg.telegram.tmdb_api_key,
                local_roots: &local_roots,
                moviepilot: Some(&batch.cfg.moviepilot),
                blocking_fs_semaphore: ctx.blocking_fs_semaphore,
                local_cover_timeout: ctx.local_cover_timeout,
            };
            let http_cli = if batch.cfg.telegram.use_google_proxy {
                batch.proxy_client.clone()
            } else {
                disp.lan_client.clone()
            };
            let fallback_image = ctx.uploaded_image.clone();
            let enriched = tokio::select! {
                biased;
                _ = wait_for_any_shutdown(shutdown_rx, flush_rx) => None,
                card = disp.enrich_emby_media_card_with_options(
                    &batch.cfg.emby_servers,
                    &ctx.payload,
                    ctx.uploaded_image,
                    Some(&http_cli),
                    Some(&cover_opts),
                    ctx.server_id_hint.as_deref(),
                ) => Some(card),
            };
            let Some(mut enriched) = enriched else {
                break 'enrich build_unenriched_emby_batch_card(
                    batch.card,
                    &batch.specs_consensus,
                    fallback_image,
                );
            };
            let mut suppressed_spec_refs: Vec<crate::models::ParsedMediaSpecs> = Vec::new();
            let primary_specs = specs_from_card(&enriched);
            if enriched.suppress_path_spec_fallback {
                suppressed_spec_refs.push(primary_specs.clone());
            }
            batch.specs_consensus.fold(&primary_specs);

            if !ctx.extra_item_ids.is_empty() {
                let extra_specs = tokio::select! {
                    biased;
                    _ = wait_for_any_shutdown(shutdown_rx, flush_rx) => None,
                    specs = super::super::emby::fetch_emby_batch_item_specs(
                        disp,
                        &batch.cfg.emby_servers,
                        &ctx.payload,
                        ctx.server_id_hint.as_deref(),
                        &ctx.extra_item_ids,
                        Some(&batch.cfg.moviepilot),
                    ) => Some(specs),
                };
                if let Some(extra_specs) = extra_specs {
                    for specs in &extra_specs {
                        batch.specs_consensus.fold(specs);
                    }
                }
            }

            let had_enriched_suppression = !suppressed_spec_refs.is_empty();
            merge_emby_cards(&mut enriched, &batch.card);
            let mut resolved = batch.specs_consensus.resolved_specs();
            for suppressed_ref in &suppressed_spec_refs {
                clear_fields_empty_in(&mut resolved, suppressed_ref);
            }
            apply_specs_to_card(&mut enriched, resolved);
            if batch.specs_consensus.has_any_conflict()
                || had_enriched_suppression
                || batch.card.suppress_path_spec_fallback
            {
                enriched.suppress_path_spec_fallback = true;
            }
            if enriched.year.is_none() && batch.card.year.is_some() {
                enriched.year = batch.card.year;
            }
            enriched
        }
    } else {
        build_unenriched_emby_batch_card(batch.card, &batch.specs_consensus, None)
    };

    if !batch.episodes.is_empty() {
        final_card.episode_label = format_episode_set(key.season_number, &batch.episodes);
        final_card.episode_numbers = batch.episodes.into_iter().collect();
    }
    (batch.cfg, batch.proxy_client, final_card)
}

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
    let hints = super::super::extract_emby_webhook_server_hints(
        &input.payload,
        input.server_id_hint.as_deref(),
    );
    let server_key =
        super::super::resolve_emby_aggregate_server_key(&input.cfg.emby_servers, hints);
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
