use super::emby::{apply_specs_to_card, specs_from_card, SpecsConsensus};
use super::notifications::{
    broadcast_emby_media_notification, broadcast_notification, broadcast_sync_notification,
    EmbyMediaNotifyCard,
};
use super::IntegrationDispatcher;
use crate::models::{AppConfig, DownstreamChangeEvent, SyncExecutionStats};
use parking_lot::{Mutex, RwLock};
use reqwest::Client;
use std::collections::{BTreeSet, HashMap};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::{mpsc, watch};

const NOTIFY_QUEUE_CAPACITY: usize = 512;
const AGGREGATOR_MAX_WAIT: Duration = Duration::from_secs(45);
const MAX_CONCURRENT_EMBY_BATCH_ENRICHMENTS: usize = 4;

pub struct DeferredEmbyBatchInput {
    pub cfg: AppConfig,
    pub proxy_client: Client,
    pub card: EmbyMediaNotifyCard,
    pub payload: serde_json::Value,
    pub uploaded_image: Option<(Vec<u8>, &'static str)>,
    pub db: Option<crate::db::Database>,
    pub blocking_fs_semaphore: Option<Arc<tokio::sync::Semaphore>>,
    pub local_cover_timeout: Option<Duration>,
    pub server_id_hint: Option<String>,
}

const MAX_EXTRA_ENRICHMENT_IDS: usize = 16;

struct DeferredEmbyEnrichment {
    payload: serde_json::Value,
    uploaded_image: Option<(Vec<u8>, &'static str)>,
    db: Option<crate::db::Database>,
    blocking_fs_semaphore: Option<Arc<tokio::sync::Semaphore>>,
    local_cover_timeout: Option<Duration>,
    server_id_hint: Option<String>,
    extra_item_ids: Vec<String>,
}

pub(crate) enum QueuedNotifyJob {
    Generic {
        cfg: AppConfig,
        proxy_client: Client,
        category: String,
        title: String,
        content: String,
    },
    Sync {
        cfg: AppConfig,
        proxy_client: Client,
        category: String,
        title: String,
        stats: Box<SyncExecutionStats>,
        events: Vec<DownstreamChangeEvent>,
    },
    EmbyMedia {
        cfg: AppConfig,
        proxy_client: Client,
        card: Box<EmbyMediaNotifyCard>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct EmbyAggregateKey {
    server_key: String,
    series_key: String,
    season_number: u32,
}

struct PendingEmbyBatch {
    cfg: AppConfig,
    proxy_client: Client,
    card: EmbyMediaNotifyCard,
    specs_consensus: SpecsConsensus,
    episodes: BTreeSet<u32>,
    first_seen: Instant,
    deadline: Instant,
    generation: u64,
    enrichment: Option<DeferredEmbyEnrichment>,
}

struct NotifyWorkerState {
    queue_tx: Option<mpsc::Sender<QueuedNotifyJob>>,
    worker_handle: Option<tokio::task::JoinHandle<()>>,
    closed: bool,
}

pub(crate) struct NotifyRuntime {
    worker: Mutex<NotifyWorkerState>,
    queue_depth: Arc<AtomicUsize>,
    queue_capacity: usize,
    next_batch_seq: AtomicU64,
    emby_batches: Arc<Mutex<HashMap<EmbyAggregateKey, PendingEmbyBatch>>>,
    debounce_tasks: Mutex<tokio::task::JoinSet<()>>,
    enrichment_semaphore: Arc<tokio::sync::Semaphore>,
    flush_tx: watch::Sender<bool>,
    shutdown_rx: RwLock<watch::Receiver<bool>>,
    _default_shutdown_tx: Mutex<Option<watch::Sender<bool>>>,
}

impl Default for NotifyRuntime {
    fn default() -> Self {
        Self::new()
    }
}

impl NotifyRuntime {
    pub(crate) fn new() -> Self {
        Self::with_capacity_and_state(NOTIFY_QUEUE_CAPACITY, false)
    }

    pub(crate) fn new_closed() -> Self {
        Self::with_capacity_and_state(NOTIFY_QUEUE_CAPACITY, true)
    }

    #[cfg(test)]
    pub(crate) fn with_capacity(queue_capacity: usize) -> Self {
        Self::with_capacity_and_state(queue_capacity.max(1), false)
    }

    fn with_capacity_and_state(queue_capacity: usize, closed: bool) -> Self {
        let (default_shutdown_tx, shutdown_rx) = watch::channel(false);
        let (flush_tx, _) = watch::channel(closed);
        Self {
            worker: Mutex::new(NotifyWorkerState {
                queue_tx: None,
                worker_handle: None,
                closed,
            }),
            queue_depth: Arc::new(AtomicUsize::new(0)),
            queue_capacity,
            next_batch_seq: AtomicU64::new(1),
            emby_batches: Arc::new(Mutex::new(HashMap::new())),
            debounce_tasks: Mutex::new(tokio::task::JoinSet::new()),
            enrichment_semaphore: Arc::new(tokio::sync::Semaphore::new(
                MAX_CONCURRENT_EMBY_BATCH_ENRICHMENTS,
            )),
            flush_tx,
            shutdown_rx: RwLock::new(shutdown_rx),
            _default_shutdown_tx: Mutex::new(Some(default_shutdown_tx)),
        }
    }

    pub(crate) fn set_shutdown_rx(&self, shutdown_rx: watch::Receiver<bool>) {
        *self.shutdown_rx.write() = shutdown_rx;
        *self._default_shutdown_tx.lock() = None;
    }

    pub(crate) fn shutdown_rx(&self) -> watch::Receiver<bool> {
        self.shutdown_rx.read().clone()
    }

    pub(crate) fn is_shutting_down(&self) -> bool {
        *self.shutdown_rx.read().borrow() || *self.flush_tx.borrow()
    }

    pub(crate) fn is_closed(&self) -> bool {
        self.worker.lock().closed
    }

    fn flush_pending_emby_batches(dispatcher: &IntegrationDispatcher) {
        let pending_batches: Vec<(EmbyAggregateKey, PendingEmbyBatch)> = {
            let mut map = dispatcher.notify_runtime.emby_batches.lock();
            map.drain().collect()
        };
        for (key, mut batch) in pending_batches {
            if batch.card.poster_bytes.is_none() {
                if let Some((bytes, ctype)) = batch.enrichment.and_then(|e| e.uploaded_image) {
                    if !bytes.is_empty() {
                        batch.card.poster_bytes = Some(bytes);
                        batch.card.poster_content_type = Some(ctype);
                    }
                }
            }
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

    pub(crate) async fn shutdown_drain(
        &self,
        dispatcher: &IntegrationDispatcher,
        timeout: Duration,
    ) -> bool {
        let deadline = tokio::time::Instant::now() + timeout;

        // Wake any sleeping debounce timers and flush buffered batches before closing queue_tx.
        self.flush_tx.send_replace(true);
        Self::flush_pending_emby_batches(dispatcher);

        let mut pending_timers = std::mem::take(&mut *self.debounce_tasks.lock());
        let timers_drained = crate::metrics::drain_join_set(
            &mut pending_timers,
            deadline.saturating_duration_since(tokio::time::Instant::now()),
            "notify_debounce",
            None,
        )
        .await;

        Self::flush_pending_emby_batches(dispatcher);

        // Close the queue and drop the sender so the worker drains remaining jobs and exits.
        let worker_handle = {
            let mut state = self.worker.lock();
            state.closed = true;
            drop(state.queue_tx.take());
            state.worker_handle.take()
        };

        let worker_drained = match worker_handle {
            None => true,
            Some(mut handle) => {
                let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
                match tokio::time::timeout(remaining, &mut handle).await {
                    Ok(res) => {
                        crate::metrics::record_join_result("notify_worker", res, None);
                        true
                    }
                    Err(_) => {
                        tracing::warn!(
                            "Timed out waiting for notification worker to drain; aborting worker"
                        );
                        handle.abort();
                        let res = handle.await;
                        crate::metrics::record_join_result("notify_worker", res, None);
                        self.queue_depth.store(0, Ordering::Release);
                        crate::metrics::set_notify_queue_depth(0);
                        false
                    }
                }
            }
        };

        timers_drained && worker_drained
    }
}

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

pub(crate) fn format_episode_set(season: u32, episodes: &BTreeSet<u32>) -> String {
    if episodes.is_empty() {
        return format!("S{:02}", season);
    }
    let ordered: Vec<u32> = episodes.iter().copied().collect();
    if ordered.len() == 1 {
        return format!("S{:02} E{:02}", season, ordered[0]);
    }
    let mut ranges: Vec<String> = Vec::new();
    let mut start = ordered[0];
    let mut prev = ordered[0];
    for &ep in ordered.iter().skip(1) {
        if ep == prev + 1 {
            prev = ep;
        } else {
            if start == prev {
                ranges.push(format!("E{:02}", start));
            } else {
                ranges.push(format!("E{:02}-E{:02}", start, prev));
            }
            start = ep;
            prev = ep;
        }
    }
    if start == prev {
        ranges.push(format!("E{:02}", start));
    } else {
        ranges.push(format!("E{:02}-E{:02}", start, prev));
    }
    format!("S{:02} {}", season, ranges.join(", "))
}

pub(crate) fn merge_emby_cards(base: &mut EmbyMediaNotifyCard, incoming: &EmbyMediaNotifyCard) {
    if base.overview.is_empty() && !incoming.overview.is_empty() {
        base.overview = incoming.overview.clone();
    }
    if base.rating.is_none() && incoming.rating.is_some() {
        base.rating = incoming.rating;
    }
    if base.library_name.is_empty() && !incoming.library_name.is_empty() {
        base.library_name = incoming.library_name.clone();
    }
    if base.tmdb_id.is_empty() && !incoming.tmdb_id.is_empty() {
        base.tmdb_id = incoming.tmdb_id.clone();
    }
    if base.imdb_id.is_empty() && !incoming.imdb_id.is_empty() {
        base.imdb_id = incoming.imdb_id.clone();
    }
    if base.poster_bytes.is_none() && incoming.poster_bytes.is_some() {
        base.poster_bytes = incoming.poster_bytes.clone();
        base.poster_content_type = incoming.poster_content_type;
    }
    if base.public_link.is_empty() && !incoming.public_link.is_empty() {
        base.public_link = incoming.public_link.clone();
    }
    if !base.suppress_path_spec_fallback {
        if base.resolution.is_empty() && !incoming.resolution.is_empty() {
            base.resolution = incoming.resolution.clone();
        }
        if base.media_source.is_empty() && !incoming.media_source.is_empty() {
            base.media_source = incoming.media_source.clone();
        }
        if base.video_codec.is_empty() && !incoming.video_codec.is_empty() {
            base.video_codec = incoming.video_codec.clone();
        }
        if base.hdr_range.is_empty() && !incoming.hdr_range.is_empty() {
            base.hdr_range = incoming.hdr_range.clone();
        }
        if base.bit_depth.is_empty() && !incoming.bit_depth.is_empty() {
            base.bit_depth = incoming.bit_depth.clone();
        }
        if base.audio_codec.is_empty() && !incoming.audio_codec.is_empty() {
            base.audio_codec = incoming.audio_codec.clone();
        }
        if base.release_group.is_empty() && !incoming.release_group.is_empty() {
            base.release_group = incoming.release_group.clone();
        }
        if base.language.is_empty() && !incoming.language.is_empty() {
            base.language = incoming.language.clone();
        }
    }
    if incoming.suppress_path_spec_fallback {
        base.suppress_path_spec_fallback = true;
    }
    if !incoming.timestamp.is_empty() {
        base.timestamp = incoming.timestamp.clone();
    }
}

fn clear_fields_empty_in(
    target: &mut crate::models::ParsedMediaSpecs,
    reference: &crate::models::ParsedMediaSpecs,
) {
    if reference.resolution.is_empty() {
        target.resolution.clear();
    }
    if reference.source.is_empty() {
        target.source.clear();
    }
    if reference.video_codec.is_empty() {
        target.video_codec.clear();
    }
    if reference.hdr_range.is_empty() {
        target.hdr_range.clear();
    }
    if reference.bit_depth.is_empty() {
        target.bit_depth.clear();
    }
    if reference.audio_codec.is_empty() {
        target.audio_codec.clear();
    }
    if reference.release_group.is_empty() {
        target.release_group.clear();
    }
    if reference.language.is_empty() {
        target.language.clear();
    }
}

fn payload_item_id(payload: &serde_json::Value) -> Option<&str> {
    payload
        .get("Item")
        .and_then(|v| v.get("Id"))
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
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

fn emby_aggregate_key(card: &EmbyMediaNotifyCard, server_key: String) -> Option<EmbyAggregateKey> {
    if card.media_kind != "episode" {
        return None;
    }
    let season = card.season_number?;
    if card.episode_numbers.is_empty() {
        return None;
    }
    let series_key = if !card.series_id.trim().is_empty() {
        format!("sid:{}", card.series_id.trim())
    } else if !card.tmdb_id.trim().is_empty() {
        format!("tmdb:{}", card.tmdb_id.trim())
    } else if !card.title.trim().is_empty() {
        format!("title:{}", card.title.trim().to_ascii_lowercase())
    } else {
        return None;
    };
    Some(EmbyAggregateKey {
        server_key,
        series_key,
        season_number: season,
    })
}

pub(crate) async fn resolve_emby_local_roots(
    db: Option<&crate::db::Database>,
    cfg: &AppConfig,
) -> Vec<String> {
    let mut local_roots: Vec<String> = match db {
        Some(db) => db
            .list_tasks()
            .await
            .unwrap_or_default()
            .into_iter()
            .map(|t| t.strm_output_dir.trim().to_string())
            .filter(|d| !d.is_empty())
            .collect(),
        None => Vec::new(),
    };
    let default_root = cfg.strm_defaults.default_strm_output_root.trim();
    if !default_root.is_empty() && !local_roots.iter().any(|r| r == default_root) {
        local_roots.push(default_root.to_string());
    }
    local_roots.sort();
    local_roots.dedup();
    local_roots
}

struct InFlightEmbyBatchGuard {
    series_key: String,
    season_number: u32,
    episode_count: usize,
    armed: bool,
}

impl InFlightEmbyBatchGuard {
    fn new(key: &EmbyAggregateKey, batch: &PendingEmbyBatch) -> Self {
        Self {
            series_key: key.series_key.clone(),
            season_number: key.season_number,
            episode_count: batch.episodes.len(),
            armed: true,
        }
    }

    fn disarm(&mut self) {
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

fn build_unenriched_emby_batch_card(
    mut card: EmbyMediaNotifyCard,
    specs_consensus: &SpecsConsensus,
    uploaded_image: Option<(Vec<u8>, &'static str)>,
) -> EmbyMediaNotifyCard {
    if card.poster_bytes.is_none() {
        if let Some((bytes, ctype)) = uploaded_image {
            if !bytes.is_empty() {
                card.poster_bytes = Some(bytes);
                card.poster_content_type = Some(ctype);
            }
        }
    }
    apply_specs_to_card(&mut card, specs_consensus.resolved_specs());
    if specs_consensus.has_any_conflict() {
        card.suppress_path_spec_fallback = true;
    }
    card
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

async fn finalize_flushed_emby_batch(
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
            let cover_opts = super::EmbyCoverFetchOptions {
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
                    specs = super::emby::fetch_emby_batch_item_specs(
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
    let hints =
        super::extract_emby_webhook_server_hints(&input.payload, input.server_id_hint.as_deref());
    let server_key = super::resolve_emby_aggregate_server_key(&input.cfg.emby_servers, hints);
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
        if card.poster_bytes.is_none() {
            if let Some((bytes, ctype)) = enrichment.and_then(|e| e.uploaded_image) {
                if !bytes.is_empty() {
                    card.poster_bytes = Some(bytes);
                    card.poster_content_type = Some(ctype);
                }
            }
        }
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
        let mut batch = {
            let mut map = dispatcher.notify_runtime.emby_batches.lock();
            map.remove(&key)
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
            if existing.card.poster_bytes.is_none() {
                if let Some((bytes, ctype)) = enrichment
                    .and_then(|e| e.uploaded_image)
                    .or_else(|| existing.enrichment.take().and_then(|e| e.uploaded_image))
                {
                    if !bytes.is_empty() {
                        existing.card.poster_bytes = Some(bytes);
                        existing.card.poster_content_type = Some(ctype);
                    }
                }
            }
            for &ep in &card.episode_numbers {
                existing.episodes.insert(ep);
            }
            if !existing.episodes.is_empty() {
                existing.card.episode_label =
                    format_episode_set(key.season_number, &existing.episodes);
                existing.card.episode_numbers = existing.episodes.iter().copied().collect();
            }
            existing.card.clone()
        } else {
            if card.poster_bytes.is_none() {
                if let Some((bytes, ctype)) = enrichment.and_then(|e| e.uploaded_image) {
                    if !bytes.is_empty() {
                        card.poster_bytes = Some(bytes);
                        card.poster_content_type = Some(ctype);
                    }
                }
            }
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
        return;
    }

    let now = Instant::now();
    let window = Duration::from_secs(window_secs);
    let (sleep_dur, expected_gen) = {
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
                Some(existing_enrichment) => {
                    if existing_enrichment.uploaded_image.is_none()
                        && incoming_enrichment.uploaded_image.is_some()
                    {
                        existing_enrichment.uploaded_image = incoming_enrichment.uploaded_image;
                    }
                    if existing_enrichment.db.is_none() && incoming_enrichment.db.is_some() {
                        existing_enrichment.db = incoming_enrichment.db;
                    }
                    if existing_enrichment.blocking_fs_semaphore.is_none()
                        && incoming_enrichment.blocking_fs_semaphore.is_some()
                    {
                        existing_enrichment.blocking_fs_semaphore =
                            incoming_enrichment.blocking_fs_semaphore;
                    }
                    if existing_enrichment.server_id_hint.is_none()
                        && incoming_enrichment.server_id_hint.is_some()
                    {
                        existing_enrichment.server_id_hint =
                            incoming_enrichment.server_id_hint.clone();
                    }
                    let incoming_needs_enrichment = card.item_path.trim().is_empty();
                    if incoming_needs_enrichment
                        && existing_enrichment.extra_item_ids.len() < MAX_EXTRA_ENRICHMENT_IDS
                    {
                        if let Some(id) = payload_item_id(&incoming_enrichment.payload) {
                            let already_queued = payload_item_id(&existing_enrichment.payload)
                                == Some(id)
                                || existing_enrichment
                                    .extra_item_ids
                                    .iter()
                                    .any(|existing_id| existing_id == id);
                            if !already_queued {
                                existing_enrichment.extra_item_ids.push(id.to_string());
                            }
                        }
                    }
                }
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
    };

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

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{http::StatusCode, routing::post, Router};
    use std::sync::atomic::AtomicUsize;
    use tracing_subscriber::layer::SubscriberExt;

    struct AbortOnDrop(tokio::task::JoinHandle<()>);

    impl Drop for AbortOnDrop {
        fn drop(&mut self) {
            self.0.abort();
        }
    }

    #[derive(Clone, Default)]
    struct CaptureWriter(Arc<Mutex<Vec<u8>>>);

    impl std::io::Write for CaptureWriter {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.0.lock().extend_from_slice(buf);
            Ok(buf.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    impl<'a> tracing_subscriber::fmt::MakeWriter<'a> for CaptureWriter {
        type Writer = CaptureWriter;
        fn make_writer(&'a self) -> Self::Writer {
            self.clone()
        }
    }

    fn parse_metric_value(snapshot: &str, metric_name: &str, labels: &[(&str, &str)]) -> f64 {
        for line in snapshot.lines() {
            if line.starts_with('#') || line.trim().is_empty() {
                continue;
            }
            let Some((head, val_str)) = line.rsplit_once(' ') else {
                continue;
            };
            if labels.is_empty() {
                if head == metric_name {
                    return val_str.parse::<f64>().unwrap_or(0.0);
                }
                continue;
            }
            let Some(rest) = head.strip_prefix(metric_name) else {
                continue;
            };
            if !rest.starts_with('{') || !rest.ends_with('}') {
                continue;
            }
            let inner = &rest[1..rest.len() - 1];
            if labels
                .iter()
                .all(|(k, v)| inner.contains(&format!(r#"{}="{}""#, k, v)))
            {
                return val_str.parse::<f64>().unwrap_or(0.0);
            }
        }
        0.0
    }

    fn custom_notify_config(url: String, window_secs: u64) -> AppConfig {
        let mut cfg = AppConfig::default();
        cfg.telegram.emby_aggregate_window_secs = window_secs;
        cfg.custom_notify.enabled = true;
        cfg.custom_notify.name = "MockNotify".to_string();
        cfg.custom_notify.url = url;
        cfg.custom_notify.method = "POST".to_string();
        cfg.custom_notify.body_template =
            r#"{"title":"{{title}}","content":"{{content}}"}"#.to_string();
        cfg
    }

    #[test]
    fn test_format_episode_set_collapses_contiguous_ranges() {
        let eps = BTreeSet::from([1, 2, 3, 5, 7, 8]);
        assert_eq!(format_episode_set(1, &eps), "S01 E01-E03, E05, E07-E08");

        let single = BTreeSet::from([9]);
        assert_eq!(format_episode_set(2, &single), "S02 E09");
    }

    #[tokio::test]
    async fn test_emby_debounce_batch_consensus_keeps_homogeneous_and_omits_conflicting_specs() {
        let mut cfg = AppConfig::default();
        cfg.telegram.enabled = true;
        cfg.telegram.notify_emby_event = true;
        cfg.telegram.emby_aggregate_window_secs = 2;

        let mk_card = |ep: u32, res: &str, src: &str, codec: &str, grp: &str| EmbyMediaNotifyCard {
            media_kind: "episode".into(),
            title: "冰剑的魔术师".into(),
            episode_label: format!("S02 E{:02}", ep),
            series_id: "series-consensus-1".into(),
            season_number: Some(2),
            episode_numbers: vec![ep],
            resolution: res.into(),
            media_source: src.into(),
            video_codec: codec.into(),
            release_group: grp.into(),
            ..Default::default()
        };

        let disp = IntegrationDispatcher::new().unwrap();
        let (_shutdown_tx, mut shutdown_rx) = watch::channel(false);
        let (_flush_tx, mut flush_rx) = watch::channel(false);
        let key = EmbyAggregateKey {
            server_key: String::new(),
            series_key: "sid:series-consensus-1".into(),
            season_number: 2,
        };

        // Homogeneous batch: 1080p WEB-DL LoliHouse across E01 + E02 -> preserved.
        let mut c1 = SpecsConsensus::default();
        let card_a = mk_card(1, "1080p", "WEB-DL", "HEVC", "LoliHouse");
        let card_b = mk_card(2, "1080p", "WEB-DL", "HEVC", "LoliHouse");
        c1.fold(&specs_from_card(&card_a));
        c1.fold(&specs_from_card(&card_b));
        let batch_same = PendingEmbyBatch {
            cfg: cfg.clone(),
            proxy_client: disp.lan_client.clone(),
            card: card_a,
            specs_consensus: c1,
            episodes: BTreeSet::from([1, 2]),
            first_seen: Instant::now(),
            deadline: Instant::now(),
            generation: 1,
            enrichment: None,
        };
        let (_, _, out_same) = finalize_flushed_emby_batch(
            &disp,
            &key,
            batch_same,
            false,
            &mut shutdown_rx,
            &mut flush_rx,
        )
        .await;
        assert_eq!(out_same.episode_label, "S02 E01-E02");
        assert_eq!(out_same.resolution, "1080p");
        assert_eq!(out_same.media_source, "WEB-DL");
        assert_eq!(out_same.video_codec, "HEVC");
        assert_eq!(out_same.release_group, "LoliHouse");
        assert!(!out_same.suppress_path_spec_fallback);

        // Mixed release groups, same resolution -> keeps 1080p WEB-DL, omits release_group.
        let mut c2 = SpecsConsensus::default();
        let card_c = mk_card(1, "1080p", "WEB-DL", "HEVC", "LoliHouse");
        let card_d = mk_card(2, "1080p", "WEB-DL", "HEVC", "NC-Raws");
        c2.fold(&specs_from_card(&card_c));
        c2.fold(&specs_from_card(&card_d));
        let batch_diff_grp = PendingEmbyBatch {
            cfg: cfg.clone(),
            proxy_client: disp.lan_client.clone(),
            card: card_c,
            specs_consensus: c2,
            episodes: BTreeSet::from([1, 2]),
            first_seen: Instant::now(),
            deadline: Instant::now(),
            generation: 1,
            enrichment: None,
        };
        let (_, _, out_diff_grp) = finalize_flushed_emby_batch(
            &disp,
            &key,
            batch_diff_grp,
            false,
            &mut shutdown_rx,
            &mut flush_rx,
        )
        .await;
        assert_eq!(out_diff_grp.resolution, "1080p");
        assert_eq!(out_diff_grp.media_source, "WEB-DL");
        assert_eq!(out_diff_grp.release_group, "");
        assert!(out_diff_grp.suppress_path_spec_fallback);

        // Mixed resolutions, same group -> clears all quality fields, preserves release_group.
        let mut c3 = SpecsConsensus::default();
        let card_e = mk_card(1, "1080p", "WEB-DL", "HEVC", "LoliHouse");
        let card_f = mk_card(2, "2160p", "WEB-DL", "HEVC", "LoliHouse");
        c3.fold(&specs_from_card(&card_e));
        c3.fold(&specs_from_card(&card_f));
        let batch_diff_res = PendingEmbyBatch {
            cfg,
            proxy_client: disp.lan_client.clone(),
            card: card_e,
            specs_consensus: c3,
            episodes: BTreeSet::from([1, 2]),
            first_seen: Instant::now(),
            deadline: Instant::now(),
            generation: 1,
            enrichment: None,
        };
        let (_, _, out_diff_res) = finalize_flushed_emby_batch(
            &disp,
            &key,
            batch_diff_res,
            false,
            &mut shutdown_rx,
            &mut flush_rx,
        )
        .await;
        assert_eq!(out_diff_res.resolution, "");
        assert_eq!(out_diff_res.media_source, "");
        assert_eq!(out_diff_res.video_codec, "");
        assert_eq!(out_diff_res.release_group, "LoliHouse");
        assert!(out_diff_res.suppress_path_spec_fallback);
    }

    static NOTIFY_QUEUE_TEST_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

    #[tokio::test]
    async fn test_closing_notify_runtime_drops_last_sender_and_worker_exits_cleanly() {
        let _test_guard = NOTIFY_QUEUE_TEST_LOCK.lock().await;
        let handle =
            crate::metrics::install_prometheus_recorder().expect("install prometheus recorder");
        let (first_entered_tx, mut first_entered_rx) = watch::channel(false);
        let (release_tx, release_rx) = watch::channel(false);
        let delivered = Arc::new(AtomicUsize::new(0));
        let delivered_srv = Arc::clone(&delivered);

        let app = Router::new().route(
            "/notify",
            post(move || {
                let entered_tx = first_entered_tx.clone();
                let mut rel_rx = release_rx.clone();
                let count = Arc::clone(&delivered_srv);
                async move {
                    let prev = count.fetch_add(1, Ordering::SeqCst);
                    if prev == 0 {
                        let _ = entered_tx.send(true);
                        let _ = rel_rx.wait_for(|&v| v).await;
                    }
                    StatusCode::OK
                }
            }),
        );

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let _server = AbortOnDrop(tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        }));

        let snap_before = handle.render();
        let delivery_before = parse_metric_value(
            &snap_before,
            "strmflow_notify_delivery_total",
            &[("job_kind", "generic"), ("outcome", "success")],
        );
        let closed_before = parse_metric_value(
            &snap_before,
            "strmflow_notify_dropped_total",
            &[("reason", "queue_closed")],
        );

        let dispatcher = IntegrationDispatcher::new().unwrap();
        let cfg = custom_notify_config(format!("http://{}/notify", addr), 0);

        dispatcher.enqueue_notification(
            cfg.clone(),
            dispatcher.lan_client.clone(),
            "sync_task".into(),
            "Job 1".into(),
            "Body 1".into(),
        );
        dispatcher.enqueue_notification(
            cfg.clone(),
            dispatcher.lan_client.clone(),
            "sync_task".into(),
            "Job 2".into(),
            "Body 2".into(),
        );

        tokio::time::timeout(
            Duration::from_secs(2),
            first_entered_rx.wait_for(|&entered| entered),
        )
        .await
        .expect("worker should start delivering first job")
        .unwrap();

        let disp_drain = dispatcher.clone();
        let drain_task =
            tokio::spawn(async move { disp_drain.shutdown_drain(Duration::from_secs(3)).await });

        // Wait until shutdown_drain has latched closed and dropped queue_tx while worker is in-flight.
        tokio::time::timeout(Duration::from_secs(2), async {
            loop {
                if dispatcher.is_notify_closed() {
                    break;
                }
                tokio::task::yield_now().await;
            }
        })
        .await
        .expect("shutdown_drain should close notify runtime");

        // Enqueueing after close must not spawn a new worker and must record queue_closed drop.
        dispatcher.enqueue_notification(
            cfg,
            dispatcher.lan_client.clone(),
            "sync_task".into(),
            "Job 3".into(),
            "Body 3".into(),
        );
        assert!(dispatcher
            .notify_runtime
            .worker
            .lock()
            .worker_handle
            .is_none());

        release_tx.send(true).unwrap();

        let drained = tokio::time::timeout(Duration::from_secs(3), drain_task)
            .await
            .expect("worker should exit cleanly without abort once sender is dropped")
            .unwrap();
        assert!(drained);
        assert_eq!(delivered.load(Ordering::SeqCst), 2);

        let snap_after = handle.render();
        let delivery_after = parse_metric_value(
            &snap_after,
            "strmflow_notify_delivery_total",
            &[("job_kind", "generic"), ("outcome", "success")],
        );
        let closed_after = parse_metric_value(
            &snap_after,
            "strmflow_notify_dropped_total",
            &[("reason", "queue_closed")],
        );
        assert!(delivery_after - delivery_before >= 2.0);
        assert!(closed_after - closed_before >= 1.0);
    }

    #[tokio::test]
    async fn test_emby_debounce_flushes_immediately_on_shutdown_signal() {
        let (delivered_tx, mut delivered_rx) = watch::channel(false);
        let received_bodies = Arc::new(Mutex::new(Vec::<String>::new()));
        let received_srv = Arc::clone(&received_bodies);

        let app = Router::new().route(
            "/notify",
            post(move |body: String| {
                let done_tx = delivered_tx.clone();
                let bodies = Arc::clone(&received_srv);
                async move {
                    bodies.lock().push(body);
                    let _ = done_tx.send(true);
                    StatusCode::OK
                }
            }),
        );

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let _server = AbortOnDrop(tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        }));

        let (shutdown_tx, shutdown_rx) = watch::channel(false);
        let dispatcher = IntegrationDispatcher::new()
            .unwrap()
            .with_shutdown_rx(shutdown_rx);
        let cfg = custom_notify_config(format!("http://{}/notify", addr), 30);

        for ep in [1u32, 2u32] {
            let card = EmbyMediaNotifyCard {
                media_kind: "episode".to_string(),
                title: "Test Series".to_string(),
                series_id: "series-42".to_string(),
                season_number: Some(1),
                episode_numbers: vec![ep],
                ..Default::default()
            };
            dispatcher.enqueue_emby_media_notification(
                cfg.clone(),
                dispatcher.lan_client.clone(),
                card,
            );
        }

        let started = Instant::now();
        shutdown_tx.send(true).unwrap();

        tokio::time::timeout(Duration::from_secs(2), delivered_rx.wait_for(|&done| done))
            .await
            .expect("debounced Emby batch should flush immediately on shutdown instead of sleeping")
            .unwrap();
        assert!(
            started.elapsed() < Duration::from_secs(2),
            "debounce flush took too long: {:?}",
            started.elapsed()
        );

        assert!(dispatcher.shutdown_drain(Duration::from_secs(2)).await);
        let bodies = received_bodies.lock().clone();
        assert_eq!(bodies.len(), 1);
        assert!(
            bodies[0].contains("S01 E01-E02"),
            "expected merged episode range in flushed payload, got: {}",
            bodies[0]
        );
    }

    #[tokio::test]
    async fn test_notify_queue_overflow_records_metrics_and_accurate_warning() {
        let _test_guard = NOTIFY_QUEUE_TEST_LOCK.lock().await;
        let handle =
            crate::metrics::install_prometheus_recorder().expect("install prometheus recorder");
        let (first_entered_tx, mut first_entered_rx) = watch::channel(false);
        let (release_tx, release_rx) = watch::channel(false);
        let delivered = Arc::new(AtomicUsize::new(0));
        let delivered_srv = Arc::clone(&delivered);

        let app = Router::new().route(
            "/notify",
            post(move || {
                let entered_tx = first_entered_tx.clone();
                let mut rel_rx = release_rx.clone();
                let count = Arc::clone(&delivered_srv);
                async move {
                    let prev = count.fetch_add(1, Ordering::SeqCst);
                    if prev == 0 {
                        let _ = entered_tx.send(true);
                        let _ = rel_rx.wait_for(|&v| v).await;
                    }
                    StatusCode::OK
                }
            }),
        );

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let _server = AbortOnDrop(tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        }));

        let snap_before = handle.render();
        let dropped_before = parse_metric_value(
            &snap_before,
            "strmflow_notify_dropped_total",
            &[("reason", "queue_full")],
        );

        let dispatcher = IntegrationDispatcher::new()
            .unwrap()
            .with_notify_queue_capacity(1);
        let cfg = custom_notify_config(format!("http://{}/notify", addr), 0);

        dispatcher.enqueue_notification(
            cfg.clone(),
            dispatcher.lan_client.clone(),
            "sync_task".into(),
            "InFlight".into(),
            "Body".into(),
        );
        tokio::time::timeout(
            Duration::from_secs(2),
            first_entered_rx.wait_for(|&entered| entered),
        )
        .await
        .expect("worker should pick up first job")
        .unwrap();

        // Fill the single-slot buffer, then trigger overflow on the incoming job.
        let buf = CaptureWriter::default();
        let subscriber = tracing_subscriber::registry()
            .with(tracing_subscriber::EnvFilter::new("warn"))
            .with(
                tracing_subscriber::fmt::layer()
                    .with_ansi(false)
                    .with_writer(buf.clone()),
            );
        let _log_guard = tracing::subscriber::set_default(subscriber);

        dispatcher.enqueue_notification(
            cfg.clone(),
            dispatcher.lan_client.clone(),
            "sync_task".into(),
            "Queued".into(),
            "Body".into(),
        );
        let depth_when_full =
            parse_metric_value(&handle.render(), "strmflow_notify_queue_depth", &[]);
        assert!(
            depth_when_full >= 1.0,
            "expected strmflow_notify_queue_depth >= 1 when queue is full, got {}",
            depth_when_full
        );

        dispatcher.enqueue_notification(
            cfg,
            dispatcher.lan_client.clone(),
            "sync_task".into(),
            "Overflow".into(),
            "Body".into(),
        );

        let snap_after_overflow = handle.render();
        let dropped_after = parse_metric_value(
            &snap_after_overflow,
            "strmflow_notify_dropped_total",
            &[("reason", "queue_full")],
        );
        assert!(
            dropped_after - dropped_before >= 1.0,
            "expected strmflow_notify_dropped_total{{reason=\"queue_full\"}} to increment"
        );

        let logs = String::from_utf8(buf.0.lock().clone()).unwrap();
        assert!(
            logs.contains("Notification dispatch queue is full; dropping incoming message"),
            "expected accurate overflow warning log, got: {}",
            logs
        );
        assert!(
            !logs.contains("oldest"),
            "overflow warning must not claim oldest message was dropped: {}",
            logs
        );

        release_tx.send(true).unwrap();
        assert!(dispatcher.shutdown_drain(Duration::from_secs(2)).await);
        assert_eq!(delivered.load(Ordering::SeqCst), 2);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn test_notify_queue_depth_never_underflows_under_concurrent_send_and_recv() {
        let _test_guard = NOTIFY_QUEUE_TEST_LOCK.lock().await;
        let dispatcher = IntegrationDispatcher::new()
            .unwrap()
            .with_notify_queue_capacity(64);
        let cfg = AppConfig::default();

        let mut producers = tokio::task::JoinSet::new();
        for producer_id in 0..4usize {
            let disp = dispatcher.clone();
            let cfg = cfg.clone();
            producers.spawn(async move {
                for i in 0..100usize {
                    disp.enqueue_notification(
                        cfg.clone(),
                        disp.lan_client.clone(),
                        "sync_task".into(),
                        format!("P{}-{}", producer_id, i),
                        "Body".into(),
                    );
                    let observed = disp.notify_runtime.queue_depth.load(Ordering::Acquire);
                    assert!(
                        observed <= disp.notify_runtime.queue_capacity + 4,
                        "queue_depth underflowed or corrupted: {}",
                        observed
                    );
                    tokio::task::yield_now().await;
                }
            });
        }

        while let Some(res) = producers.join_next().await {
            res.unwrap();
        }

        assert!(dispatcher.shutdown_drain(Duration::from_secs(5)).await);
        assert_eq!(
            dispatcher
                .notify_runtime
                .queue_depth
                .load(Ordering::Acquire),
            0
        );
    }

    #[tokio::test]
    async fn test_debounced_emby_batches_are_isolated_by_source_server() {
        let _test_guard = NOTIFY_QUEUE_TEST_LOCK.lock().await;
        let received_bodies = Arc::new(Mutex::new(Vec::<String>::new()));
        let received_srv = Arc::clone(&received_bodies);
        let (count_tx, mut count_rx) = watch::channel(0usize);

        let app = Router::new().route(
            "/notify",
            post(move |body: String| {
                let bodies = Arc::clone(&received_srv);
                let tx = count_tx.clone();
                async move {
                    let len = {
                        let mut guard = bodies.lock();
                        guard.push(body);
                        guard.len()
                    };
                    let _ = tx.send(len);
                    StatusCode::OK
                }
            }),
        );

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let _server = AbortOnDrop(tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        }));

        let (shutdown_tx, shutdown_rx) = watch::channel(false);
        let dispatcher = IntegrationDispatcher::new()
            .unwrap()
            .with_shutdown_rx(shutdown_rx);
        let mut cfg = custom_notify_config(format!("http://{}/notify", addr), 30);
        cfg.emby_servers = vec![
            crate::models::EmbyServerConfig {
                id: "emby-1".into(),
                name: "Primary".into(),
                enabled: true,
                host: "http://127.0.0.1:8096".into(),
                public_host: "https://primary.example.com".into(),
                api_key: "key-1".into(),
                time_delay: 1,
                refresh_on_strm: true,
                refresh_on_metadata: true,
                refresh_on_wash: true,
                sync_subtitles_via_strm_assistant: false,
                path_mappings: vec![],
            },
            crate::models::EmbyServerConfig {
                id: "emby-2".into(),
                name: "Secondary".into(),
                enabled: true,
                host: "http://127.0.0.1:8097".into(),
                public_host: "https://secondary.example.com".into(),
                api_key: "key-2".into(),
                time_delay: 1,
                refresh_on_strm: true,
                refresh_on_metadata: true,
                refresh_on_wash: true,
                sync_subtitles_via_strm_assistant: false,
                path_mappings: vec![],
            },
        ];

        for (server_id, public_link, ep) in [
            ("emby-1", "https://primary.example.com", 1u32),
            ("emby-2", "https://secondary.example.com", 2u32),
        ] {
            let card = EmbyMediaNotifyCard {
                media_kind: "episode".to_string(),
                title: "Shared Show".to_string(),
                series_id: "series-99".to_string(),
                season_number: Some(1),
                episode_numbers: vec![ep],
                public_link: public_link.to_string(),
                ..Default::default()
            };
            dispatcher.enqueue_deferred_emby_media_notification(DeferredEmbyBatchInput {
                cfg: cfg.clone(),
                proxy_client: dispatcher.lan_client.clone(),
                card,
                payload: serde_json::json!({
                    "Event": "library.new",
                    "Item": {
                        "Id": format!("ep-{}", ep),
                        "SeriesId": "series-99",
                        "Type": "Episode",
                        "Name": format!("Episode {}", ep),
                        "SeriesName": "Shared Show",
                        "ParentIndexNumber": 1,
                        "IndexNumber": ep
                    }
                }),
                uploaded_image: None,
                db: None,
                blocking_fs_semaphore: None,
                local_cover_timeout: None,
                server_id_hint: Some(server_id.to_string()),
            });
        }

        shutdown_tx.send(true).unwrap();

        tokio::time::timeout(Duration::from_secs(2), count_rx.wait_for(|&c| c >= 2))
            .await
            .expect("both server-scoped debounce batches must flush separately")
            .unwrap();

        assert!(dispatcher.shutdown_drain(Duration::from_secs(2)).await);
        let bodies = received_bodies.lock().clone();
        assert_eq!(
            bodies.len(),
            2,
            "simultaneous episodes from two Emby servers must not merge into one batch"
        );
        assert!(
            bodies
                .iter()
                .any(|b| b.contains("S01 E01") && b.contains("https://primary.example.com")),
            "expected primary server batch with S01 E01 and primary public_host, got: {:?}",
            bodies
        );
        assert!(
            bodies
                .iter()
                .any(|b| b.contains("S01 E02") && b.contains("https://secondary.example.com")),
            "expected secondary server batch with S01 E02 and secondary public_host, got: {:?}",
            bodies
        );
    }

    #[tokio::test]
    async fn test_emby_debounce_uses_monotonic_sequence_tokens_across_recreated_batches() {
        let _test_guard = NOTIFY_QUEUE_TEST_LOCK.lock().await;
        let dispatcher = IntegrationDispatcher::new().unwrap();
        let mut cfg = AppConfig::default();
        cfg.telegram.emby_aggregate_window_secs = 30;

        let card1 = EmbyMediaNotifyCard {
            media_kind: "episode".to_string(),
            title: "Seq Series".to_string(),
            series_id: "seq-series-1".to_string(),
            season_number: Some(1),
            episode_numbers: vec![1],
            ..Default::default()
        };
        let key = emby_aggregate_key(&card1, String::new()).expect("aggregate key");

        dispatcher.enqueue_emby_media_notification(
            cfg.clone(),
            dispatcher.lan_client.clone(),
            card1.clone(),
        );
        let first_seq = dispatcher
            .notify_runtime
            .emby_batches
            .lock()
            .get(&key)
            .expect("first batch")
            .generation;

        // Simulate the first batch being flushed before a new batch arrives for the same key.
        dispatcher.notify_runtime.emby_batches.lock().remove(&key);

        let card2 = EmbyMediaNotifyCard {
            episode_numbers: vec![2],
            ..card1
        };
        dispatcher.enqueue_emby_media_notification(cfg, dispatcher.lan_client.clone(), card2);
        let second_seq = dispatcher
            .notify_runtime
            .emby_batches
            .lock()
            .get(&key)
            .expect("second batch")
            .generation;

        assert!(
            second_seq > first_seq,
            "re-created batch sequence ({}) must be strictly greater than previous ({})",
            second_seq,
            first_seq
        );
        assert!(dispatcher.shutdown_drain(Duration::from_secs(2)).await);
    }

    #[tokio::test]
    async fn test_worker_logs_warning_on_failed_and_partial_deliveries() {
        let _test_guard = NOTIFY_QUEUE_TEST_LOCK.lock().await;
        let handle =
            crate::metrics::install_prometheus_recorder().expect("install prometheus recorder");

        let app = Router::new()
            .route("/ok", post(|| async { StatusCode::OK }))
            .route(
                "/fail",
                post(|| async { StatusCode::INTERNAL_SERVER_ERROR }),
            )
            .route(
                "/cgi-bin/webhook/send",
                post(|| async {
                    (
                        StatusCode::OK,
                        r#"{"errcode":40001,"errmsg":"invalid credential"}"#,
                    )
                }),
            );

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let _server = AbortOnDrop(tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        }));

        let snap_before = handle.render();
        let error_before = parse_metric_value(
            &snap_before,
            "strmflow_notify_delivery_total",
            &[("job_kind", "generic"), ("outcome", "error")],
        );
        let partial_before = parse_metric_value(
            &snap_before,
            "strmflow_notify_delivery_total",
            &[("job_kind", "generic"), ("outcome", "partial")],
        );

        let buf = CaptureWriter::default();
        let subscriber = tracing_subscriber::registry()
            .with(tracing_subscriber::EnvFilter::new("warn"))
            .with(
                tracing_subscriber::fmt::layer()
                    .with_ansi(false)
                    .with_writer(buf.clone()),
            );
        let _log_guard = tracing::subscriber::set_default(subscriber);

        let dispatcher = IntegrationDispatcher::new().unwrap();

        let err_cfg = custom_notify_config(format!("http://{}/fail", addr), 0);
        dispatcher.enqueue_notification(
            err_cfg,
            dispatcher.lan_client.clone(),
            "sync_task".into(),
            "ErrorTitle".into(),
            "ErrorBody".into(),
        );

        let mut partial_cfg = custom_notify_config(format!("http://{}/ok", addr), 0);
        partial_cfg.wechat.enabled = true;
        partial_cfg.wechat.mode = "webhook_bot".to_string();
        partial_cfg.wechat.proxy_url = format!("http://{}", addr);
        partial_cfg.wechat.bot_webhook_key = "secret-webhook-key-xyz".to_string();
        dispatcher.enqueue_notification(
            partial_cfg,
            dispatcher.lan_client.clone(),
            "sync_task".into(),
            "PartialTitle".into(),
            "PartialBody".into(),
        );

        assert!(dispatcher.shutdown_drain(Duration::from_secs(5)).await);

        let snap_after = handle.render();
        let error_after = parse_metric_value(
            &snap_after,
            "strmflow_notify_delivery_total",
            &[("job_kind", "generic"), ("outcome", "error")],
        );
        let partial_after = parse_metric_value(
            &snap_after,
            "strmflow_notify_delivery_total",
            &[("job_kind", "generic"), ("outcome", "partial")],
        );
        assert!(error_after - error_before >= 1.0);
        assert!(partial_after - partial_before >= 1.0);

        let logs = String::from_utf8(buf.0.lock().clone()).unwrap();
        assert!(
            logs.contains("Queued notification delivery completed with errors")
                && (logs.contains("outcome=\"error\"") || logs.contains("outcome=error")),
            "expected error outcome warning log, got: {}",
            logs
        );
        assert!(
            logs.contains("outcome=\"partial\"") || logs.contains("outcome=partial"),
            "expected partial outcome warning log, got: {}",
            logs
        );
        assert!(
            logs.contains("WeChat webhook_bot returned API error"),
            "expected structured WeChat API error warning log, got: {}",
            logs
        );
        assert!(
            !logs.contains("secret-webhook-key-xyz"),
            "webhook key must not appear in logs: {}",
            logs
        );
    }

    #[tokio::test]
    async fn test_respawn_reaps_panicked_worker_handle_into_panic_metric() {
        let _test_guard = NOTIFY_QUEUE_TEST_LOCK.lock().await;
        let handle =
            crate::metrics::install_prometheus_recorder().expect("install prometheus recorder");

        let snap_before = handle.render();
        let panics_before = parse_metric_value(
            &snap_before,
            "strmflow_background_task_panics_total",
            &[("pool", "notify_worker")],
        );

        let dispatcher = IntegrationDispatcher::new().unwrap();
        let (closed_tx, closed_rx) = mpsc::channel::<QueuedNotifyJob>(1);
        drop(closed_rx);
        let panicked_handle = tokio::spawn(async {
            panic!("simulated notify worker crash");
        });
        tokio::time::timeout(Duration::from_secs(2), async {
            while !panicked_handle.is_finished() {
                tokio::task::yield_now().await;
            }
        })
        .await
        .expect("simulated panicked worker should finish");

        {
            let mut state = dispatcher.notify_runtime.worker.lock();
            state.queue_tx = Some(closed_tx);
            state.worker_handle = Some(panicked_handle);
        }

        dispatcher.enqueue_notification(
            AppConfig::default(),
            dispatcher.lan_client.clone(),
            "sync_task".into(),
            "Respawn".into(),
            "Body".into(),
        );

        tokio::time::timeout(Duration::from_secs(2), async {
            loop {
                let panics_now = parse_metric_value(
                    &handle.render(),
                    "strmflow_background_task_panics_total",
                    &[("pool", "notify_worker")],
                );
                if panics_now - panics_before >= 1.0 {
                    break;
                }
                tokio::task::yield_now().await;
            }
        })
        .await
        .expect("respawning worker should reap crashed worker handle into panic metric");

        assert!(dispatcher.shutdown_drain(Duration::from_secs(2)).await);
    }

    #[tokio::test]
    async fn test_finalize_flushed_emby_batch_falls_back_on_shutdown_during_enrichment() {
        let (hit_tx, mut hit_rx) = watch::channel(false);
        let app = Router::new().route(
            "/emby/Items",
            axum::routing::get(move || {
                let hit_tx = hit_tx.clone();
                async move {
                    let _ = hit_tx.send(true);
                    std::future::pending::<StatusCode>().await
                }
            }),
        );

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let _server = AbortOnDrop(tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        }));

        let disp = IntegrationDispatcher::new().unwrap();
        let (shutdown_tx, mut shutdown_rx) = watch::channel(false);
        let (_flush_tx, mut flush_rx) = watch::channel(false);

        let mut cfg = AppConfig::default();
        cfg.emby_servers.push(crate::models::EmbyServerConfig {
            id: "emby-test".to_string(),
            name: "TestEmby".to_string(),
            enabled: true,
            host: format!("http://{}", addr),
            public_host: String::new(),
            api_key: "test-key".to_string(),
            time_delay: 1,
            refresh_on_strm: true,
            refresh_on_metadata: true,
            refresh_on_wash: true,
            sync_subtitles_via_strm_assistant: false,
            path_mappings: Vec::new(),
        });

        let card = EmbyMediaNotifyCard {
            media_kind: "episode".to_string(),
            title: "Stalling Series".to_string(),
            series_id: "series-stall-1".to_string(),
            season_number: Some(1),
            episode_numbers: vec![1],
            resolution: "1080p".to_string(),
            media_source: "WEB-DL".to_string(),
            video_codec: "HEVC".to_string(),
            release_group: "LoliHouse".to_string(),
            ..Default::default()
        };
        let mut consensus = SpecsConsensus::default();
        consensus.fold(&specs_from_card(&card));
        let key = EmbyAggregateKey {
            server_key: String::new(),
            series_key: "sid:series-stall-1".to_string(),
            season_number: 1,
        };
        let uploaded_bytes = vec![0xFFu8, 0xD8, 0xFF, 0xE0];
        let batch = PendingEmbyBatch {
            cfg,
            proxy_client: disp.lan_client.clone(),
            card,
            specs_consensus: consensus,
            episodes: BTreeSet::from([1, 2]),
            first_seen: Instant::now(),
            deadline: Instant::now(),
            generation: 1,
            enrichment: Some(DeferredEmbyEnrichment {
                payload: serde_json::json!({
                    "Event": "library.new",
                    "Item": {
                        "Id": "ep-101",
                        "Type": "Episode",
                        "SeriesId": "series-stall-1",
                        "SeriesName": "Stalling Series",
                        "ParentIndexNumber": 1,
                        "IndexNumber": 1
                    }
                }),
                uploaded_image: Some((uploaded_bytes.clone(), "image/jpeg")),
                db: None,
                blocking_fs_semaphore: None,
                local_cover_timeout: Some(Duration::from_secs(5)),
                server_id_hint: None,
                extra_item_ids: Vec::new(),
            }),
        };

        let disp_clone = disp.clone();
        let key_clone = key.clone();
        let task = tokio::spawn(async move {
            finalize_flushed_emby_batch(
                &disp_clone,
                &key_clone,
                batch,
                false,
                &mut shutdown_rx,
                &mut flush_rx,
            )
            .await
        });

        tokio::time::timeout(Duration::from_secs(2), hit_rx.wait_for(|&hit| hit))
            .await
            .expect("enrichment should reach stalling Emby endpoint")
            .unwrap();

        let started = Instant::now();
        shutdown_tx.send(true).unwrap();

        let (_, _, fallback_card) = tokio::time::timeout(Duration::from_secs(2), task)
            .await
            .expect("enrichment should cancel promptly on shutdown")
            .unwrap();
        assert!(started.elapsed() < Duration::from_secs(2));
        assert_eq!(
            fallback_card.poster_bytes.as_deref(),
            Some(uploaded_bytes.as_slice())
        );
        assert_eq!(fallback_card.poster_content_type, Some("image/jpeg"));
        assert_eq!(fallback_card.resolution, "1080p");
        assert_eq!(fallback_card.episode_label, "S01 E01-E02");
        assert_eq!(fallback_card.episode_numbers, vec![1, 2]);
    }

    #[tokio::test]
    async fn test_inflight_emby_batch_drop_guard_records_shutdown_timeout_metric_and_log() {
        let _test_guard = NOTIFY_QUEUE_TEST_LOCK.lock().await;
        let handle =
            crate::metrics::install_prometheus_recorder().expect("install prometheus recorder");

        let snap_before = handle.render();
        let dropped_before = parse_metric_value(
            &snap_before,
            "strmflow_notify_dropped_total",
            &[("reason", "shutdown_timeout")],
        );

        let buf = CaptureWriter::default();
        let subscriber = tracing_subscriber::registry()
            .with(tracing_subscriber::EnvFilter::new("warn"))
            .with(
                tracing_subscriber::fmt::layer()
                    .with_ansi(false)
                    .with_writer(buf.clone()),
            );
        let _log_guard = tracing::subscriber::set_default(subscriber);

        let disp = IntegrationDispatcher::new().unwrap();
        let key = EmbyAggregateKey {
            server_key: String::new(),
            series_key: "sid:abort-guard-1".to_string(),
            season_number: 3,
        };
        let mk_batch = || PendingEmbyBatch {
            cfg: AppConfig::default(),
            proxy_client: disp.lan_client.clone(),
            card: EmbyMediaNotifyCard::default(),
            specs_consensus: SpecsConsensus::default(),
            episodes: BTreeSet::from([1, 2]),
            first_seen: Instant::now(),
            deadline: Instant::now(),
            generation: 1,
            enrichment: None,
        };

        // Disarmed guard must not record a drop.
        {
            let batch = mk_batch();
            let mut disarmed_guard = InFlightEmbyBatchGuard::new(&key, &batch);
            disarmed_guard.disarm();
        }
        let dropped_after_disarmed = parse_metric_value(
            &handle.render(),
            "strmflow_notify_dropped_total",
            &[("reason", "shutdown_timeout")],
        );
        assert_eq!(dropped_after_disarmed, dropped_before);

        // Armed guard dropped by task abort must record shutdown_timeout drop and warn.
        let (entered_tx, mut entered_rx) = watch::channel(false);
        let aborted_task = tokio::spawn({
            let key = key.clone();
            let batch = mk_batch();
            async move {
                let _guard = InFlightEmbyBatchGuard::new(&key, &batch);
                let _ = entered_tx.send(true);
                std::future::pending::<()>().await;
            }
        });
        tokio::time::timeout(Duration::from_secs(2), entered_rx.wait_for(|&v| v))
            .await
            .expect("task should arm drop guard")
            .unwrap();
        aborted_task.abort();
        let _ = aborted_task.await;

        let dropped_after_abort = parse_metric_value(
            &handle.render(),
            "strmflow_notify_dropped_total",
            &[("reason", "shutdown_timeout")],
        );
        assert!(
            dropped_after_abort - dropped_before >= 1.0,
            "expected shutdown_timeout drop metric to increment"
        );

        let logs = String::from_utf8(buf.0.lock().clone()).unwrap();
        assert!(
            logs.contains("Aborted in-flight Emby notification batch before enqueueing"),
            "expected abort warning log, got: {}",
            logs
        );
    }

    #[tokio::test]
    async fn test_finalize_flushed_emby_batch_preserves_multiversion_suppression_and_extra_pathless_payloads(
    ) {
        use axum::{
            extract::{Path, Query},
            routing::get,
            Json,
        };
        use std::collections::HashMap;

        // Verify merge_emby_cards never copies incoming specs into cleared suppressed fields.
        let mut suppressed_base = EmbyMediaNotifyCard {
            resolution: "1080p".into(),
            release_group: String::new(),
            suppress_path_spec_fallback: true,
            ..Default::default()
        };
        let raw_incoming = EmbyMediaNotifyCard {
            resolution: "1080p".into(),
            release_group: "LoliHouse".into(),
            overview: "Synced overview".into(),
            ..Default::default()
        };
        merge_emby_cards(&mut suppressed_base, &raw_incoming);
        assert_eq!(suppressed_base.overview, "Synced overview");
        assert_eq!(suppressed_base.release_group, "");
        assert!(suppressed_base.suppress_path_spec_fallback);

        let items_calls = Arc::new(AtomicUsize::new(0));
        let batch_ids_seen = Arc::new(Mutex::new(Vec::<String>::new()));
        let ancestors_ids_seen = Arc::new(Mutex::new(Vec::<String>::new()));
        let virtual_folders_calls = Arc::new(AtomicUsize::new(0));
        let mp_recognize_calls = Arc::new(AtomicUsize::new(0));
        let items_calls_srv = Arc::clone(&items_calls);
        let batch_ids_srv = Arc::clone(&batch_ids_seen);
        let ancestors_ids_srv = Arc::clone(&ancestors_ids_seen);
        let virtual_folders_srv = Arc::clone(&virtual_folders_calls);
        let mp_recognize_srv = Arc::clone(&mp_recognize_calls);

        let app = Router::new()
            .route(
                "/emby/Items",
                get(move |Query(q): Query<HashMap<String, String>>| {
                    let items_calls = Arc::clone(&items_calls_srv);
                    let batch_ids_seen = Arc::clone(&batch_ids_srv);
                    async move {
                        items_calls.fetch_add(1, Ordering::SeqCst);
                        let ids = q.get("Ids").cloned().unwrap_or_default();
                        batch_ids_seen.lock().push(ids.clone());
                        let mut items = Vec::new();
                        if ids.contains("ep-mv-flush") {
                            items.push(serde_json::json!({
                                "Id": "ep-mv-flush",
                                "Type": "Episode",
                                "MediaSources": [
                                    { "Path": "/mnt/anime/Show S01E01 1080p.WEB-DL.HEVC.LoliHouse.strm" },
                                    { "Path": "/mnt/anime/Show S01E01 1080p.WEB-DL.HEVC.NC-Raws.strm" }
                                ]
                            }));
                        }
                        if ids.contains("ep-pathless-1") {
                            items.push(serde_json::json!({
                                "Id": "ep-pathless-1",
                                "Type": "Episode",
                                "Path": "/mnt/anime/Show/Season 1/Show S01E01 1080p.WEB-DL.HEVC.LoliHouse.strm"
                            }));
                        }
                        if ids.contains("ep-pathless-2") {
                            items.push(serde_json::json!({
                                "Id": "ep-pathless-2",
                                "Type": "Episode",
                                "Path": "/mnt/anime/Show/Season 1/Show S01E02 1080p.WEB-DL.HEVC.LoliHouse.strm"
                            }));
                        }
                        if ids.contains("ep-pathless-3") {
                            items.push(serde_json::json!({
                                "Id": "ep-pathless-3",
                                "Type": "Episode",
                                "Path": "/mnt/anime/Show/Season 1/Show S01E03 1080p.WEB-DL.HEVC.NC-Raws.strm"
                            }));
                        }
                        Json(serde_json::json!({ "Items": items }))
                    }
                }),
            )
            .route(
                "/emby/Items/:id/Ancestors",
                get(move |Path(id): Path<String>| {
                    let ancestors_ids_seen = Arc::clone(&ancestors_ids_srv);
                    async move {
                        ancestors_ids_seen.lock().push(id);
                        Json(serde_json::json!([{
                            "Type": "CollectionFolder",
                            "Name": "Anime"
                        }]))
                    }
                }),
            )
            .route(
                "/emby/Library/VirtualFolders",
                get(move || {
                    let virtual_folders_calls = Arc::clone(&virtual_folders_srv);
                    async move {
                        virtual_folders_calls.fetch_add(1, Ordering::SeqCst);
                        Json(serde_json::json!([]))
                    }
                }),
            )
            .route(
                "/api/v1/media/recognize",
                get(move || {
                    let mp_recognize_calls = Arc::clone(&mp_recognize_srv);
                    async move {
                        mp_recognize_calls.fetch_add(1, Ordering::SeqCst);
                        Json(serde_json::json!({
                            "meta_info": {},
                            "media_info": {}
                        }))
                    }
                }),
            );

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let _server = AbortOnDrop(tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        }));

        let disp = IntegrationDispatcher::new().unwrap();
        let mut cfg = AppConfig::default();
        cfg.telegram.emby_aggregate_window_secs = 2;
        cfg.telegram.emby_poster_style = "none".into();
        cfg.moviepilot = crate::models::MoviePilotConfig {
            enabled: true,
            host: format!("http://{}", addr),
            api_key: "mp-key".into(),
            enable_recognize_fallback: true,
            timeout_seconds: 5,
            ..Default::default()
        };
        cfg.emby_servers = vec![crate::models::EmbyServerConfig {
            id: "srv-flush-test".into(),
            name: "MockEmby".into(),
            enabled: true,
            host: format!("http://{}", addr),
            public_host: String::new(),
            api_key: "secret".into(),
            time_delay: 1,
            refresh_on_strm: true,
            refresh_on_metadata: true,
            refresh_on_wash: true,
            sync_subtitles_via_strm_assistant: false,
            path_mappings: vec![],
        }];

        // Multi-version conflict detected during flush enrichment must not be overwritten by raw
        // webhook specs that were folded into batch.card / batch.specs_consensus on enqueue.
        let mv_payload = serde_json::json!({
            "Event": "library.new",
            "Item": {
                "Id": "ep-mv-flush",
                "SeriesId": "series-mv-flush",
                "Type": "Episode",
                "SeriesName": "Fate strange Fake",
                "ParentIndexNumber": 1,
                "IndexNumber": 1,
                "Path": "/mnt/anime/Show S01E01 1080p.WEB-DL.HEVC.LoliHouse.strm"
            }
        });
        let raw_card = EmbyMediaNotifyCard {
            media_kind: "episode".into(),
            title: "Fate strange Fake".into(),
            episode_label: "S01 E01".into(),
            series_id: "series-mv-flush".into(),
            item_id: "ep-mv-flush".into(),
            season_number: Some(1),
            episode_numbers: vec![1],
            item_path: "/mnt/anime/Show S01E01 1080p.WEB-DL.HEVC.LoliHouse.strm".into(),
            resolution: "1080p".into(),
            media_source: "WEB-DL".into(),
            video_codec: "HEVC".into(),
            release_group: "LoliHouse".into(),
            ..Default::default()
        };
        let mut mv_consensus = SpecsConsensus::default();
        mv_consensus.fold(&specs_from_card(&raw_card));
        let mv_batch = PendingEmbyBatch {
            cfg: cfg.clone(),
            proxy_client: disp.lan_client.clone(),
            card: raw_card,
            specs_consensus: mv_consensus,
            episodes: BTreeSet::from([1]),
            first_seen: Instant::now(),
            deadline: Instant::now(),
            generation: 1,
            enrichment: Some(DeferredEmbyEnrichment {
                payload: mv_payload,
                uploaded_image: None,
                db: None,
                blocking_fs_semaphore: None,
                local_cover_timeout: None,
                server_id_hint: Some("srv-flush-test".into()),
                extra_item_ids: Vec::new(),
            }),
        };
        let mv_key = EmbyAggregateKey {
            server_key: "srv-flush-test".into(),
            series_key: "sid:series-mv-flush".into(),
            season_number: 1,
        };
        let (_shutdown_tx, mut shutdown_rx) = watch::channel(false);
        let (_flush_tx, mut flush_rx) = watch::channel(false);
        let (_, _, out_mv) = finalize_flushed_emby_batch(
            &disp,
            &mv_key,
            mv_batch,
            false,
            &mut shutdown_rx,
            &mut flush_rx,
        )
        .await;
        assert_eq!(out_mv.resolution, "1080p");
        assert_eq!(out_mv.release_group, "");
        assert!(out_mv.suppress_path_spec_fallback);

        // Multiple pathless episodes enqueued in the same debounce window must have their extra
        // item IDs batch-queried in a single `/emby/Items?Ids=...` call on flush so conflicting
        // groups across E01-E03 are cleared without N+1 enrichment fanout.
        let mk_pathless_input = |ep: u32, ep_id: &str| {
            let payload = serde_json::json!({
                "Event": "library.new",
                "Item": {
                    "Id": ep_id,
                    "SeriesId": "series-pathless",
                    "Type": "Episode",
                    "SeriesName": "葬送的芙莉莲",
                    "ParentIndexNumber": 1,
                    "IndexNumber": ep
                }
            });
            let card = EmbyMediaNotifyCard {
                media_kind: "episode".into(),
                title: "葬送的芙莉莲".into(),
                episode_label: format!("S01 E{:02}", ep),
                series_id: "series-pathless".into(),
                item_id: ep_id.into(),
                season_number: Some(1),
                episode_numbers: vec![ep],
                ..Default::default()
            };
            DeferredEmbyBatchInput {
                cfg: cfg.clone(),
                proxy_client: disp.lan_client.clone(),
                card,
                payload,
                uploaded_image: None,
                db: None,
                blocking_fs_semaphore: None,
                local_cover_timeout: None,
                server_id_hint: Some("srv-flush-test".into()),
            }
        };
        items_calls.store(0, Ordering::SeqCst);
        batch_ids_seen.lock().clear();
        ancestors_ids_seen.lock().clear();
        virtual_folders_calls.store(0, Ordering::SeqCst);
        mp_recognize_calls.store(0, Ordering::SeqCst);
        enqueue_deferred_emby_media_with_debounce(&disp, mk_pathless_input(1, "ep-pathless-1"));
        enqueue_deferred_emby_media_with_debounce(&disp, mk_pathless_input(2, "ep-pathless-2"));
        enqueue_deferred_emby_media_with_debounce(&disp, mk_pathless_input(3, "ep-pathless-3"));

        let (pathless_key, pathless_batch) = {
            let mut map = disp.notify_runtime.emby_batches.lock();
            let entry = map.drain().next().expect("expected pending pathless batch");
            entry
        };
        assert_eq!(
            pathless_batch
                .enrichment
                .as_ref()
                .map(|e| e.extra_item_ids.clone()),
            Some(vec![
                "ep-pathless-2".to_string(),
                "ep-pathless-3".to_string()
            ]),
            "extra pathless episode IDs must be retained"
        );
        let (_, _, out_pathless) = finalize_flushed_emby_batch(
            &disp,
            &pathless_key,
            pathless_batch,
            false,
            &mut shutdown_rx,
            &mut flush_rx,
        )
        .await;
        assert_eq!(
            items_calls.load(Ordering::SeqCst),
            2,
            "expected 1 primary enrichment call + 1 batched /emby/Items call for all extra IDs"
        );
        assert!(
            batch_ids_seen
                .lock()
                .iter()
                .any(|ids| ids == "ep-pathless-2,ep-pathless-3"),
            "expected extra IDs to be queried in a single batched Ids parameter, got: {:?}",
            batch_ids_seen.lock()
        );
        let ancestor_ids = ancestors_ids_seen.lock().clone();
        assert!(
            ancestor_ids.len() <= 1
                && !ancestor_ids
                    .iter()
                    .any(|id| id == "ep-pathless-2" || id == "ep-pathless-3"),
            "extra pathless episodes must not trigger /emby/Items/:id/Ancestors fanout, got: {:?}",
            ancestor_ids
        );
        assert!(
            virtual_folders_calls.load(Ordering::SeqCst) <= 1,
            "extra pathless episodes must not trigger /emby/Library/VirtualFolders fanout"
        );
        assert!(
            mp_recognize_calls.load(Ordering::SeqCst) <= 1,
            "extra pathless episodes must not trigger MoviePilot recognize fanout, got: {}",
            mp_recognize_calls.load(Ordering::SeqCst)
        );
        assert_eq!(out_pathless.episode_label, "S01 E01-E03");
        assert_eq!(out_pathless.resolution, "1080p");
        assert_eq!(out_pathless.media_source, "WEB-DL");
        assert_eq!(out_pathless.release_group, "");
        assert!(out_pathless.suppress_path_spec_fallback);
    }
}
