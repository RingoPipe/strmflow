use super::super::super::emby::{
    apply_specs_to_card, fetch_emby_batch_item_specs, specs_from_card,
};
use super::super::super::notifications::EmbyMediaNotifyCard;
use super::super::super::{EmbyCoverFetchOptions, IntegrationDispatcher};
use super::super::emby_merge::{
    apply_uploaded_image_fallback, build_unenriched_emby_batch_card, clear_fields_empty_in,
    format_episode_set, merge_emby_cards, resolve_emby_local_roots,
};
use super::super::runtime::QueuedNotifyJob;
use super::super::worker::enqueue_notify_job;
use super::{EmbyAggregateKey, PendingEmbyBatch};
use crate::models::AppConfig;
use reqwest::Client;
use tokio::sync::watch;

pub(in super::super) fn flush_single_pending_emby_batch(
    dispatcher: &IntegrationDispatcher,
    key: &EmbyAggregateKey,
    mut batch: PendingEmbyBatch,
) {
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

pub(in super::super) fn flush_pending_emby_batches(dispatcher: &IntegrationDispatcher) {
    let pending_batches: Vec<(EmbyAggregateKey, PendingEmbyBatch)> = {
        let mut map = dispatcher.notify_runtime.emby_batches.lock();
        map.drain().collect()
    };
    for (key, batch) in pending_batches {
        flush_single_pending_emby_batch(dispatcher, &key, batch);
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

pub(in super::super) async fn finalize_flushed_emby_batch(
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
            let cover_opts = EmbyCoverFetchOptions {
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
                    specs = fetch_emby_batch_item_specs(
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
