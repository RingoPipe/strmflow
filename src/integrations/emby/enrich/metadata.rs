use crate::integrations::notifications::EmbyMediaNotifyCard;
use crate::models::{parse_media_specs_with_templates, ParsedMediaSpecs};
use std::time::Duration;

use super::super::client::EmbyClient;
use super::super::library::{resolve_emby_library_name, resolve_emby_library_name_via_ancestors};
use super::super::specs::{
    extract_all_media_specs_from_emby_item, extract_media_specs_from_emby_item, provider_id_ci,
    SpecsConsensus,
};
use super::{EnrichIds, EnrichSpecTemplates};

pub(super) async fn enrich_card_metadata_and_specs(
    client: &EmbyClient<'_>,
    card: &mut EmbyMediaNotifyCard,
    ids: &EnrichIds<'_>,
    templates: &EnrichSpecTemplates<'_>,
    cur_specs: &mut ParsedMediaSpecs,
    group_consensus: &mut Option<SpecsConsensus>,
) {
    let needs_specs = cur_specs.resolution.is_empty()
        || cur_specs.video_codec.is_empty()
        || cur_specs.audio_codec.is_empty()
        || cur_specs.release_group.is_empty();
    let needs_meta = (!ids.primary_id.is_empty() || !ids.item_id.is_empty())
        && (card.overview.is_empty()
            || card.rating.is_none()
            || card.tmdb_id.is_empty()
            || card.imdb_id.is_empty()
            || card.item_path.is_empty()
            || needs_specs
            || (card.media_kind == "episode" && !ids.series_id.is_empty()));

    if !needs_meta {
        return;
    }

    let mut query_ids: Vec<&str> = Vec::with_capacity(2);
    if !ids.primary_id.is_empty() {
        query_ids.push(ids.primary_id);
    }
    if !ids.item_id.is_empty() && ids.item_id != ids.primary_id {
        query_ids.push(ids.item_id);
    }
    let ids_param = query_ids.join(",");
    let Some(body) = client
        .get_json_opt::<serde_json::Value>(
            "/emby/Items",
            &[
                ("Ids", ids_param.as_str()),
                (
                    "Fields",
                    "Overview,ProviderIds,Path,CommunityRating,ProductionYear,MediaSources",
                ),
            ],
            Duration::from_secs(5),
        )
        .await
    else {
        return;
    };

    let Some(items) = body.get("Items").and_then(|v| v.as_array()) else {
        return;
    };

    let meta_item = items
        .iter()
        .find(|it| {
            it.get("Id")
                .and_then(|v| v.as_str())
                .is_some_and(|id| id == ids.primary_id)
        })
        .or_else(|| items.first());
    let media_item = if !ids.item_id.is_empty() && ids.item_id != ids.primary_id {
        items
            .iter()
            .find(|it| {
                it.get("Id")
                    .and_then(|v| v.as_str())
                    .is_some_and(|id| id == ids.item_id)
            })
            .or(meta_item)
    } else {
        meta_item
    };

    if let Some(it) = meta_item {
        apply_meta_item_to_card(it, card, ids.series_id);
    }

    if let Some(mit) = media_item {
        apply_media_item_specs(mit, card, templates, cur_specs, group_consensus);
    }
}

fn apply_meta_item_to_card(
    it: &serde_json::Value,
    card: &mut EmbyMediaNotifyCard,
    series_id: &str,
) {
    let fetched_overview = it
        .get("Overview")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .unwrap_or_default();
    if !fetched_overview.is_empty() && (card.overview.is_empty() || !series_id.is_empty()) {
        card.overview = fetched_overview.to_string();
    }
    if let Some(r) = it.get("CommunityRating").and_then(|v| v.as_f64()) {
        if card.rating.is_none() || !series_id.is_empty() {
            card.rating = Some(r);
        }
    }
    let fetched_tmdb = provider_id_ci(it, "Tmdb");
    if !fetched_tmdb.is_empty() && (card.tmdb_id.is_empty() || !series_id.is_empty()) {
        card.tmdb_id = fetched_tmdb;
    }
    let fetched_imdb = provider_id_ci(it, "Imdb");
    if !fetched_imdb.is_empty() && (card.imdb_id.is_empty() || !series_id.is_empty()) {
        card.imdb_id = fetched_imdb;
    }
    if card.year.is_none() {
        card.year = it
            .get("ProductionYear")
            .and_then(|v| v.as_u64())
            .and_then(|n| u32::try_from(n).ok());
    }
}

fn apply_media_item_specs(
    mit: &serde_json::Value,
    card: &mut EmbyMediaNotifyCard,
    templates: &EnrichSpecTemplates<'_>,
    cur_specs: &mut ParsedMediaSpecs,
    group_consensus: &mut Option<SpecsConsensus>,
) {
    if let Some(p) = mit.get("Path").and_then(|v| v.as_str()) {
        let trimmed_p = p.trim();
        if !trimmed_p.is_empty()
            && (card.item_path.is_empty()
                || (!card.item_path.contains('.') && trimmed_p.contains('.')))
        {
            card.item_path = trimmed_p.to_string();
        }
    }
    let fetched_variants = extract_all_media_specs_from_emby_item(
        mit,
        &card.media_kind,
        templates.movie,
        templates.tv,
    );
    if fetched_variants.len() > 1 {
        let mut consensus = SpecsConsensus::default();
        for variant in &fetched_variants {
            consensus.fold(variant);
        }
        *cur_specs = consensus.resolved_specs();
        *group_consensus = Some(consensus);
    } else {
        let mut fetched_specs = extract_media_specs_from_emby_item(mit);
        if !card.item_path.is_empty() {
            let tpl_res = parse_media_specs_with_templates(
                &card.item_path,
                &card.media_kind,
                templates.movie,
                templates.tv,
            );
            fetched_specs.merge_fallback(tpl_res.specs);
        }
        // Prefer real Emby MediaStreams for video/audio codecs while keeping parsed group/source.
        let prev_group = cur_specs.release_group.clone();
        let prev_source = cur_specs.source.clone();
        let prev_lang = cur_specs.language.clone();
        let mut merged = fetched_specs;
        if !prev_group.is_empty() && merged.release_group.is_empty() {
            merged.release_group = prev_group;
        }
        if !prev_source.is_empty() && merged.source.is_empty() {
            merged.source = prev_source;
        }
        if !prev_lang.is_empty() {
            merged.language = prev_lang;
        }
        merged.merge_fallback(std::mem::take(cur_specs));
        *cur_specs = merged;
    }
}

pub(super) async fn resolve_card_library_name(
    client: &EmbyClient<'_>,
    card: &mut EmbyMediaNotifyCard,
    ids: &EnrichIds<'_>,
) {
    if card.library_name.is_empty() && !card.item_path.is_empty() {
        card.library_name = resolve_emby_library_name(client, &card.item_path).await;
    }
    if card.library_name.is_empty() {
        for cand in [ids.item_id, ids.primary_id] {
            if !cand.is_empty() {
                let name = resolve_emby_library_name_via_ancestors(client, cand).await;
                if !name.is_empty() {
                    card.library_name = name;
                    break;
                }
            }
        }
    }
}
