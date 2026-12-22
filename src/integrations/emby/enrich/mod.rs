mod covers;
mod drilldown;
mod metadata;
mod moviepilot;

use crate::integrations::notifications::EmbyMediaNotifyCard;
use crate::integrations::IntegrationDispatcher;
use crate::models::{
    parse_media_specs_with_templates, EmbyServerConfig, MoviePilotConfig, ParsedMediaSpecs,
};
use std::time::Duration;

use super::client::EmbyClient;
use super::cover::{resolve_emby_enrichment_target, EmbyCoverFetchOptions};
use super::specs::{
    apply_specs_to_card, extract_all_media_specs_from_emby_item,
    parse_emby_media_card_from_payload_with_mp, specs_from_card, SpecsConsensus,
};
use covers::{resolve_card_cover, CoverFallbackInputs};
use drilldown::drill_down_episode_specs;
use metadata::{enrich_card_metadata_and_specs, resolve_card_library_name};
use moviepilot::apply_moviepilot_recognize_fallback;

pub(super) struct EnrichIds<'a> {
    pub(super) item_id: &'a str,
    pub(super) series_id: &'a str,
    pub(super) primary_id: &'a str,
}

pub(super) struct EnrichSpecTemplates<'a> {
    pub(super) movie: &'a str,
    pub(super) tv: &'a str,
}

pub(in crate::integrations) async fn enrich_emby_media_card(
    dispatcher: &IntegrationDispatcher,
    servers: &[EmbyServerConfig],
    payload: &serde_json::Value,
    uploaded_image: Option<(Vec<u8>, &'static str)>,
) -> EmbyMediaNotifyCard {
    enrich_emby_media_card_with_options(
        dispatcher,
        servers,
        payload,
        uploaded_image,
        None,
        None,
        None,
    )
    .await
}

pub(in crate::integrations) async fn fetch_emby_batch_item_specs(
    dispatcher: &IntegrationDispatcher,
    servers: &[EmbyServerConfig],
    primary_payload: &serde_json::Value,
    server_id_hint: Option<&str>,
    item_ids: &[String],
    moviepilot: Option<&MoviePilotConfig>,
) -> Vec<ParsedMediaSpecs> {
    if item_ids.is_empty() {
        return Vec::new();
    }
    let (Some(srv), _) = resolve_emby_enrichment_target(servers, primary_payload, server_id_hint)
    else {
        return Vec::new();
    };
    let ids_param = item_ids
        .iter()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(",");
    if ids_param.is_empty() {
        return Vec::new();
    }
    let client = EmbyClient::from_server(dispatcher, srv);
    let Some(body) = client
        .get_json_opt::<serde_json::Value>(
            "/emby/Items",
            &[("Ids", ids_param.as_str()), ("Fields", "Path,MediaSources")],
            Duration::from_secs(5),
        )
        .await
    else {
        return Vec::new();
    };
    let mp_movie_tpl = moviepilot
        .map(|m| m.movie_rename_format.as_str())
        .unwrap_or_default();
    let mp_tv_tpl = moviepilot
        .map(|m| m.tv_rename_format.as_str())
        .unwrap_or_default();
    let mut specs = Vec::new();
    if let Some(items) = body.get("Items").and_then(|v| v.as_array()) {
        for item in items {
            specs.extend(extract_all_media_specs_from_emby_item(
                item,
                "episode",
                mp_movie_tpl,
                mp_tv_tpl,
            ));
        }
    }
    specs
}

pub(in crate::integrations) async fn enrich_emby_media_card_with_options(
    dispatcher: &IntegrationDispatcher,
    servers: &[EmbyServerConfig],
    payload: &serde_json::Value,
    uploaded_image: Option<(Vec<u8>, &'static str)>,
    http_client: Option<&reqwest::Client>,
    cover_opts: Option<&EmbyCoverFetchOptions<'_>>,
    server_id_hint: Option<&str>,
) -> EmbyMediaNotifyCard {
    let prefer_backdrop = cover_opts
        .map(|o| !o.poster_style.trim().eq_ignore_ascii_case("poster"))
        .unwrap_or(true);
    let (srv_opt, public_link) = resolve_emby_enrichment_target(servers, payload, server_id_hint);

    let mp_cfg = cover_opts.and_then(|o| o.moviepilot);
    let (mut card, item_id, series_id) =
        parse_emby_media_card_from_payload_with_mp(payload, public_link, None, mp_cfg);

    let primary_id = if !series_id.is_empty() {
        series_id.as_str()
    } else {
        item_id.as_str()
    };
    let ids = EnrichIds {
        item_id: item_id.as_str(),
        series_id: series_id.as_str(),
        primary_id,
    };
    let templates = EnrichSpecTemplates {
        movie: mp_cfg
            .map(|m| m.movie_rename_format.as_str())
            .unwrap_or_default(),
        tv: mp_cfg
            .map(|m| m.tv_rename_format.as_str())
            .unwrap_or_default(),
    };

    let mut cur_specs = specs_from_card(&card);
    if !card.item_path.trim().is_empty() {
        let tpl_parsed = parse_media_specs_with_templates(
            &card.item_path,
            &card.media_kind,
            templates.movie,
            templates.tv,
        );
        cur_specs.merge_fallback(tpl_parsed.specs);
    }

    let mut group_consensus: Option<SpecsConsensus> = None;

    if let Some(srv) = srv_opt {
        let client = EmbyClient::from_server(dispatcher, srv);
        enrich_card_metadata_and_specs(
            &client,
            &mut card,
            &ids,
            &templates,
            &mut cur_specs,
            &mut group_consensus,
        )
        .await;
        drill_down_episode_specs(
            &client,
            payload,
            &card,
            &ids,
            &templates,
            &mut cur_specs,
            &mut group_consensus,
        )
        .await;
        resolve_card_library_name(&client, &mut card, &ids).await;
    }

    let mp_cover_url = if let Some(mp) = mp_cfg {
        apply_moviepilot_recognize_fallback(
            dispatcher,
            mp,
            &mut card,
            &mut cur_specs,
            group_consensus.as_ref(),
            prefer_backdrop,
        )
        .await
    } else {
        String::new()
    };

    apply_specs_to_card(&mut card, cur_specs);
    if group_consensus
        .as_ref()
        .is_some_and(SpecsConsensus::has_any_conflict)
    {
        card.suppress_path_spec_fallback = true;
    }

    resolve_card_cover(
        dispatcher,
        &mut card,
        &ids,
        srv_opt,
        http_client,
        cover_opts,
        CoverFallbackInputs {
            mp_cover_url: mp_cover_url.as_str(),
            uploaded_image,
            prefer_backdrop,
        },
    )
    .await;

    card
}
