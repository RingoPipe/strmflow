use crate::models::{
    parse_media_specs_with_templates, EmbyServerConfig, MoviePilotConfig, ParsedMediaSpecs,
};
use std::time::Duration;

use super::super::emby_dashboard::{fetch_cached_image_url, proxy_emby_image_variant};
use super::super::http::IntegrationTarget;
use super::super::notifications::EmbyMediaNotifyCard;
use super::super::IntegrationDispatcher;
use super::client::EmbyClient;
use super::cover::{
    fetch_tmdb_cover_bytes, is_safe_tmdb_image_path, read_local_cover_with_guard,
    resolve_emby_enrichment_target, EmbyCoverFetchOptions, DEFAULT_LOCAL_COVER_TIMEOUT,
};
use super::library::{
    is_valid_emby_item_id, resolve_emby_library_name, resolve_emby_library_name_via_ancestors,
};
use super::specs::{
    episode_matches_target, extract_all_media_specs_from_emby_item,
    extract_media_specs_from_emby_item, parse_emby_media_card_from_payload_with_mp, provider_id_ci,
    SpecsConsensus,
};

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
    let mp_movie_tpl = mp_cfg
        .map(|m| m.movie_rename_format.as_str())
        .unwrap_or_default();
    let mp_tv_tpl = mp_cfg
        .map(|m| m.tv_rename_format.as_str())
        .unwrap_or_default();

    let mut cur_specs = ParsedMediaSpecs {
        resolution: card.resolution.clone(),
        source: card.media_source.clone(),
        video_codec: card.video_codec.clone(),
        hdr_range: card.hdr_range.clone(),
        bit_depth: card.bit_depth.clone(),
        audio_codec: card.audio_codec.clone(),
        release_group: card.release_group.clone(),
        language: card.language.clone(),
    };
    if !card.item_path.trim().is_empty() {
        let tpl_parsed = parse_media_specs_with_templates(
            &card.item_path,
            &card.media_kind,
            mp_movie_tpl,
            mp_tv_tpl,
        );
        cur_specs.merge_fallback(tpl_parsed.specs);
    }

    let mut group_consensus: Option<SpecsConsensus> = None;

    if let Some(srv) = srv_opt {
        let client = EmbyClient::from_server(dispatcher, srv);

        let needs_specs = cur_specs.resolution.is_empty()
            || cur_specs.video_codec.is_empty()
            || cur_specs.audio_codec.is_empty()
            || cur_specs.release_group.is_empty();
        let needs_meta = (!primary_id.is_empty() || !item_id.is_empty())
            && (card.overview.is_empty()
                || card.rating.is_none()
                || card.tmdb_id.is_empty()
                || card.imdb_id.is_empty()
                || card.item_path.is_empty()
                || needs_specs
                || (card.media_kind == "episode" && !series_id.is_empty()));

        if needs_meta {
            let mut query_ids: Vec<&str> = Vec::with_capacity(2);
            if !primary_id.is_empty() {
                query_ids.push(primary_id);
            }
            if !item_id.is_empty() && item_id.as_str() != primary_id {
                query_ids.push(item_id.as_str());
            }
            let ids_param = query_ids.join(",");
            if let Some(body) = client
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
            {
                if let Some(items) = body.get("Items").and_then(|v| v.as_array()) {
                    let meta_item = items
                        .iter()
                        .find(|it| {
                            it.get("Id")
                                .and_then(|v| v.as_str())
                                .is_some_and(|id| id == primary_id)
                        })
                        .or_else(|| items.first());
                    let media_item = if !item_id.is_empty() && item_id.as_str() != primary_id {
                        items
                            .iter()
                            .find(|it| {
                                it.get("Id")
                                    .and_then(|v| v.as_str())
                                    .is_some_and(|id| id == item_id)
                            })
                            .or(meta_item)
                    } else {
                        meta_item
                    };

                    if let Some(it) = meta_item {
                        let fetched_overview = it
                            .get("Overview")
                            .and_then(|v| v.as_str())
                            .map(str::trim)
                            .unwrap_or_default();
                        if !fetched_overview.is_empty()
                            && (card.overview.is_empty() || !series_id.is_empty())
                        {
                            card.overview = fetched_overview.to_string();
                        }
                        if let Some(r) = it.get("CommunityRating").and_then(|v| v.as_f64()) {
                            if card.rating.is_none() || !series_id.is_empty() {
                                card.rating = Some(r);
                            }
                        }
                        let fetched_tmdb = provider_id_ci(it, "Tmdb");
                        if !fetched_tmdb.is_empty()
                            && (card.tmdb_id.is_empty() || !series_id.is_empty())
                        {
                            card.tmdb_id = fetched_tmdb;
                        }
                        let fetched_imdb = provider_id_ci(it, "Imdb");
                        if !fetched_imdb.is_empty()
                            && (card.imdb_id.is_empty() || !series_id.is_empty())
                        {
                            card.imdb_id = fetched_imdb;
                        }
                        if card.year.is_none() {
                            card.year = it
                                .get("ProductionYear")
                                .and_then(|v| v.as_u64())
                                .and_then(|n| u32::try_from(n).ok());
                        }
                    }

                    if let Some(mit) = media_item {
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
                            mp_movie_tpl,
                            mp_tv_tpl,
                        );
                        if fetched_variants.len() > 1 {
                            let mut consensus = SpecsConsensus::default();
                            for variant in &fetched_variants {
                                consensus.fold(variant);
                            }
                            cur_specs = consensus.resolved_specs();
                            group_consensus = Some(consensus);
                        } else {
                            let mut fetched_specs = extract_media_specs_from_emby_item(mit);
                            if !card.item_path.is_empty() {
                                let tpl_res = parse_media_specs_with_templates(
                                    &card.item_path,
                                    &card.media_kind,
                                    mp_movie_tpl,
                                    mp_tv_tpl,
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
                            merged.merge_fallback(cur_specs);
                            cur_specs = merged;
                        }
                    }
                }
            }
        }

        // Emby grouped Series/Season webhooks only carry the folder path and no MediaSources.
        // Drill down to matching child Episodes and apply homogeneous-only consensus:
        // show specs when all matched episodes agree; omit conflicting quality or release_group.
        let item_type = payload
            .get("Item")
            .and_then(|v| v.get("Type"))
            .and_then(|v| v.as_str())
            .unwrap_or_default();
        let container_parent_id = if !item_id.is_empty() {
            item_id.as_str()
        } else {
            series_id.as_str()
        };
        // Never pass a Season item_id to `/emby/Shows/{id}/Episodes`, which expects a Series ID.
        let series_lookup_id = if !series_id.is_empty() {
            series_id.as_str()
        } else if item_type == "Series" {
            item_id.as_str()
        } else {
            ""
        };
        // Always allow drill-down for Series/Season containers even if the folder name contains
        // a resolution token such as `1080p` or `4K`.
        let should_drill_down = group_consensus.is_none()
            && (!container_parent_id.is_empty() || !series_lookup_id.is_empty())
            && (card.media_kind == "series"
                || (card.item_path.is_empty()
                    && cur_specs.resolution.is_empty()
                    && cur_specs.release_group.is_empty()));
        if should_drill_down {
            let mut consensus = SpecsConsensus::default();
            let mut matched_samples = 0usize;
            let fold_episodes = |body: &serde_json::Value,
                                 consensus: &mut SpecsConsensus|
             -> usize {
                let mut count = 0usize;
                if let Some(episodes) = body.get("Items").and_then(|v| v.as_array()) {
                    for ep in episodes {
                        if !episode_matches_target(ep, card.season_number, &card.episode_numbers) {
                            continue;
                        }
                        for variant in extract_all_media_specs_from_emby_item(
                            ep,
                            "episode",
                            mp_movie_tpl,
                            mp_tv_tpl,
                        ) {
                            consensus.fold(&variant);
                            count += 1;
                        }
                    }
                }
                count
            };

            if !container_parent_id.is_empty() && card.media_kind == "series" {
                if let Some(body) = client
                    .get_json_opt::<serde_json::Value>(
                        "/emby/Items",
                        &[
                            ("ParentId", container_parent_id),
                            ("IncludeItemTypes", "Episode"),
                            ("Recursive", "true"),
                            ("SortBy", "DateCreated"),
                            ("SortOrder", "Descending"),
                            ("Limit", "200"),
                            ("Fields", "Path,MediaSources"),
                        ],
                        Duration::from_secs(5),
                    )
                    .await
                {
                    matched_samples += fold_episodes(&body, &mut consensus);
                }
            }

            if matched_samples == 0 && !series_lookup_id.is_empty() {
                let trimmed_series_id = series_lookup_id.trim();
                if is_valid_emby_item_id(trimmed_series_id) {
                    let shows_path = format!("/emby/Shows/{}/Episodes", trimmed_series_id);
                    let season_str = card.season_number.map(|s| s.to_string());
                    let mut query: Vec<(&str, &str)> = vec![("Fields", "Path,MediaSources")];
                    if let Some(ref s) = season_str {
                        query.push(("Season", s.as_str()));
                    }
                    if let Some(body) = client
                        .get_json_opt::<serde_json::Value>(
                            &shows_path,
                            &query,
                            Duration::from_secs(5),
                        )
                        .await
                    {
                        matched_samples += fold_episodes(&body, &mut consensus);
                    }
                } else {
                    tracing::debug!(
                        series_lookup_id = %series_lookup_id,
                        "Skipping Emby episode lookup for invalid series ID"
                    );
                }
            }

            if matched_samples > 0 {
                cur_specs = consensus.resolved_specs();
                group_consensus = Some(consensus);
            } else {
                tracing::debug!(
                    media_kind = %card.media_kind,
                    item_id = %item_id,
                    series_id = %series_id,
                    season = ?card.season_number,
                    episodes = ?card.episode_numbers,
                    "Emby grouped/pathless episode drill-down found no matching episode specs"
                );
            }
        }

        if card.library_name.is_empty() && !card.item_path.is_empty() {
            card.library_name = resolve_emby_library_name(&client, &card.item_path).await;
        }
        if card.library_name.is_empty() {
            for cand in [item_id.as_str(), primary_id] {
                if !cand.is_empty() {
                    let name = resolve_emby_library_name_via_ancestors(&client, cand).await;
                    if !name.is_empty() {
                        card.library_name = name;
                        break;
                    }
                }
            }
        }
    }

    let mut mp_cover_url = String::new();
    if let Some(mp) = mp_cfg {
        let missing_group = cur_specs.release_group.is_empty()
            && !group_consensus
                .as_ref()
                .is_some_and(SpecsConsensus::has_release_group_conflict);
        let missing_res = cur_specs.resolution.is_empty()
            && !group_consensus
                .as_ref()
                .is_some_and(SpecsConsensus::has_resolution_conflict);
        let missing_any = card.rating.is_none()
            || missing_group
            || missing_res
            || card.tmdb_id.is_empty()
            || card.overview.is_empty();
        if mp.enabled && mp.enable_recognize_fallback && missing_any {
            let query_name = if !card.item_path.trim().is_empty() {
                card.item_path
                    .rsplit(['/', '\\'])
                    .next()
                    .unwrap_or(&card.item_path)
                    .trim()
            } else {
                card.title.trim()
            };
            if let Some(rec) =
                super::super::moviepilot::recognize_media_fallback(dispatcher, mp, query_name).await
            {
                cur_specs.merge_fallback(rec.specs);
                if let Some(ref consensus) = group_consensus {
                    consensus.apply_conflicts_to(&mut cur_specs);
                }
                if card.rating.is_none() {
                    card.rating = rec.rating;
                }
                if card.tmdb_id.is_empty() && !rec.tmdb_id.is_empty() {
                    card.tmdb_id = rec.tmdb_id;
                }
                if card.imdb_id.is_empty() && !rec.imdb_id.is_empty() {
                    card.imdb_id = rec.imdb_id;
                }
                if card.overview.is_empty() && !rec.overview.is_empty() {
                    card.overview = rec.overview;
                }
                if card.year.is_none() {
                    card.year = rec.year;
                }
                mp_cover_url = if prefer_backdrop {
                    if !rec.backdrop_url.is_empty() {
                        rec.backdrop_url
                    } else {
                        rec.poster_url
                    }
                } else if !rec.poster_url.is_empty() {
                    rec.poster_url
                } else {
                    rec.backdrop_url
                };
            }
        }
    }

    card.resolution = cur_specs.resolution;
    card.media_source = cur_specs.source;
    card.video_codec = cur_specs.video_codec;
    card.hdr_range = cur_specs.hdr_range;
    card.bit_depth = cur_specs.bit_depth;
    card.audio_codec = cur_specs.audio_codec;
    card.release_group = cur_specs.release_group;
    card.language = cur_specs.language;
    if group_consensus
        .as_ref()
        .is_some_and(SpecsConsensus::has_any_conflict)
    {
        card.suppress_path_spec_fallback = true;
    }

    let local_roots_owned: Vec<String> = cover_opts
        .map(|o| o.local_roots.to_vec())
        .unwrap_or_default();
    if !local_roots_owned.is_empty() && !card.item_path.trim().is_empty() {
        let sem = cover_opts.and_then(|o| o.blocking_fs_semaphore.clone());
        let timeout = cover_opts
            .and_then(|o| o.local_cover_timeout)
            .unwrap_or(DEFAULT_LOCAL_COVER_TIMEOUT);
        if let Some((bytes, ctype)) = read_local_cover_with_guard(
            card.item_path.clone(),
            local_roots_owned,
            prefer_backdrop,
            sem,
            timeout,
        )
        .await
        {
            card.poster_bytes = Some(bytes);
            card.poster_content_type = Some(ctype);
        }
    }

    if card.poster_bytes.is_none() {
        if let (Some(opts), Some(cli)) = (cover_opts, http_client) {
            if let Some((bytes, ctype)) = fetch_tmdb_cover_bytes(
                dispatcher,
                cli,
                opts.tmdb_api_key,
                &card.media_kind,
                &card.tmdb_id,
                prefer_backdrop,
            )
            .await
            {
                card.poster_bytes = Some(bytes);
                card.poster_content_type = Some(ctype);
            }
        }
    }

    if card.poster_bytes.is_none() && !mp_cover_url.is_empty() {
        if let Some(cli) = http_client {
            let (resolved_url, image_target) = if mp_cover_url.starts_with('/')
                && is_safe_tmdb_image_path(&mp_cover_url)
            {
                let size = if prefer_backdrop { "w1280" } else { "w780" };
                (
                    format!("https://image.tmdb.org/t/p/{}{}", size, mp_cover_url),
                    IntegrationTarget::Tmdb,
                )
            } else if mp_cover_url.starts_with("http://") || mp_cover_url.starts_with("https://") {
                let target = if url::Url::parse(&mp_cover_url)
                    .ok()
                    .and_then(|u| u.host_str().map(str::to_ascii_lowercase))
                    .is_some_and(|h| h == "image.tmdb.org" || h.ends_with(".tmdb.org"))
                {
                    IntegrationTarget::Tmdb
                } else {
                    IntegrationTarget::MoviePilot
                };
                (mp_cover_url.clone(), target)
            } else {
                (String::new(), IntegrationTarget::MoviePilot)
            };
            if !resolved_url.is_empty() {
                let cache_key = format!("mp_cover:{}", resolved_url);
                if let Ok((bytes, ctype)) =
                    fetch_cached_image_url(dispatcher, cli, image_target, &cache_key, &resolved_url)
                        .await
                {
                    if !bytes.is_empty() {
                        card.poster_bytes = Some(bytes);
                        card.poster_content_type = Some(ctype);
                    }
                }
            }
        }
    }

    if !prefer_backdrop && card.poster_bytes.is_none() {
        if let Some((bytes, ctype)) = uploaded_image.as_ref() {
            if !bytes.is_empty() {
                card.poster_bytes = Some(bytes.clone());
                card.poster_content_type = Some(*ctype);
            }
        }
    }

    if card.poster_bytes.is_none() {
        if let Some(srv) = srv_opt {
            let variants: &[(&str, u32)] = if prefer_backdrop {
                &[("Backdrop/0", 1280), ("Thumb", 1280), ("Primary", 780)]
            } else {
                &[("Primary", 780), ("Backdrop/0", 1280), ("Thumb", 1280)]
            };
            let mut candidate_ids: Vec<&str> = Vec::with_capacity(2);
            let trimmed_primary = primary_id.trim();
            if is_valid_emby_item_id(trimmed_primary) {
                candidate_ids.push(trimmed_primary);
            }
            let trimmed_item = item_id.trim();
            if is_valid_emby_item_id(trimmed_item) && trimmed_item != trimmed_primary {
                candidate_ids.push(trimmed_item);
            }
            'outer: for &(variant, max_w) in variants {
                for &candidate_id in &candidate_ids {
                    if let Ok((bytes, ctype)) =
                        proxy_emby_image_variant(dispatcher, srv, candidate_id, variant, max_w, 88)
                            .await
                    {
                        if !bytes.is_empty() {
                            card.poster_bytes = Some(bytes);
                            card.poster_content_type = Some(ctype);
                            break 'outer;
                        }
                    }
                }
            }
        }
    }

    if card.poster_bytes.is_none() {
        if let Some((bytes, ctype)) = uploaded_image {
            if !bytes.is_empty() {
                card.poster_bytes = Some(bytes);
                card.poster_content_type = Some(ctype);
            }
        }
    }

    card
}
