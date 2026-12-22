use crate::integrations::notifications::EmbyMediaNotifyCard;
use crate::models::{parse_media_specs, parse_media_specs_with_templates, MoviePilotConfig};
use chrono::Local;

use super::episodes::{extract_grouped_episode_count, extract_grouped_episode_info};
use super::streams::extract_media_specs_from_emby_item;

pub(in super::super) fn provider_id_ci(item: &serde_json::Value, wanted: &str) -> String {
    item.get("ProviderIds")
        .and_then(|v| v.as_object())
        .and_then(|map| {
            map.iter()
                .find(|(k, _)| k.eq_ignore_ascii_case(wanted))
                .and_then(|(_, v)| v.as_str())
        })
        .map(str::trim)
        .unwrap_or_default()
        .to_string()
}

#[cfg(test)]
pub(crate) fn parse_emby_media_card_from_payload(
    payload: &serde_json::Value,
    public_link: &str,
    uploaded_image: Option<(Vec<u8>, &'static str)>,
) -> (EmbyMediaNotifyCard, String, String) {
    parse_emby_media_card_from_payload_with_mp(payload, public_link, uploaded_image, None)
}

pub(crate) fn parse_emby_media_card_from_payload_with_mp(
    payload: &serde_json::Value,
    public_link: &str,
    uploaded_image: Option<(Vec<u8>, &'static str)>,
    mp: Option<&MoviePilotConfig>,
) -> (EmbyMediaNotifyCard, String, String) {
    let item = payload.get("Item").unwrap_or(&serde_json::Value::Null);
    let item_type = item
        .get("Type")
        .and_then(|v| v.as_str())
        .unwrap_or_default();
    let media_kind = match item_type {
        "Movie" => "movie",
        "Episode" => "episode",
        "Series" | "Season" => "series",
        _ => "other",
    }
    .to_string();

    let item_name = item
        .get("Name")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .unwrap_or_default();
    let series_name = item
        .get("SeriesName")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .unwrap_or_default();
    let title = if (media_kind == "episode" || media_kind == "series") && !series_name.is_empty() {
        series_name.to_string()
    } else if !item_name.is_empty() {
        item_name.to_string()
    } else {
        payload
            .get("Title")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("未知媒体")
            .to_string()
    };

    let parent_idx = item
        .get("ParentIndexNumber")
        .and_then(|v| v.as_u64())
        .and_then(|n| u32::try_from(n).ok());
    let ep_idx = item
        .get("IndexNumber")
        .and_then(|v| v.as_u64())
        .and_then(|n| u32::try_from(n).ok());
    let ep_end = item
        .get("IndexNumberEnd")
        .and_then(|v| v.as_u64())
        .and_then(|n| u32::try_from(n).ok());

    let mut episode_label = if media_kind == "episode" {
        match (parent_idx, ep_idx, ep_end) {
            (Some(s), Some(lo), Some(hi)) if hi > lo => format!("S{:02} E{:02}-E{:02}", s, lo, hi),
            (Some(s), Some(ep), _) => format!("S{:02} E{:02}", s, ep),
            (None, Some(ep), _) => format!("E{:02}", ep),
            _ => String::new(),
        }
    } else if item_type == "Season" {
        ep_idx.map(|s| format!("S{:02}", s)).unwrap_or_default()
    } else {
        String::new()
    };

    let mut season_number = if item_type == "Season" {
        ep_idx.or(parent_idx)
    } else {
        parent_idx
    };
    let mut episode_numbers = Vec::new();
    if media_kind == "episode" {
        if let Some(lo) = ep_idx {
            let hi = ep_end.filter(|&e| e > lo).unwrap_or(lo);
            for ep in lo..=hi.min(lo.saturating_add(100)) {
                episode_numbers.push(ep);
            }
        }
    }

    if (episode_label.is_empty() || (item_type == "Season" && episode_numbers.is_empty()))
        && (media_kind == "episode" || media_kind == "series")
    {
        let desc = payload
            .get("Description")
            .and_then(|v| v.as_str())
            .unwrap_or_default();
        let webhook_title = payload
            .get("Title")
            .and_then(|v| v.as_str())
            .unwrap_or_default();
        let expected_count = extract_grouped_episode_count(webhook_title);
        if let Some(info) = extract_grouped_episode_info(desc, expected_count)
            .or_else(|| extract_grouped_episode_info(webhook_title, expected_count))
        {
            episode_label = info.label;
            if season_number.is_none() {
                season_number = Some(info.season);
            }
            if episode_numbers.is_empty() {
                episode_numbers = info.episodes;
            }
        }
    }

    let year = item
        .get("ProductionYear")
        .and_then(|v| v.as_u64())
        .and_then(|n| u32::try_from(n).ok());
    let rating = item.get("CommunityRating").and_then(|v| v.as_f64());
    let tmdb_id = provider_id_ci(item, "Tmdb");
    let imdb_id = provider_id_ci(item, "Imdb");
    let overview = item
        .get("Overview")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .unwrap_or_default()
        .to_string();
    let item_path = item
        .get("Path")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .unwrap_or_default()
        .to_string();

    let item_id = item
        .get("Id")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .unwrap_or_default()
        .to_string();
    let series_id = item
        .get("SeriesId")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .unwrap_or_default()
        .to_string();

    let (poster_bytes, poster_content_type) = match uploaded_image {
        Some((bytes, ctype)) if !bytes.is_empty() => (Some(bytes), Some(ctype)),
        _ => (None, None),
    };

    let raw_lib_name = payload
        .get("LibraryName")
        .or_else(|| item.get("LibraryName"))
        .and_then(|v| v.as_str())
        .map(str::trim)
        .unwrap_or_default()
        .to_string();

    let mut specs = extract_media_specs_from_emby_item(item);
    let (mp_movie_tpl, mp_tv_tpl) = mp
        .map(|m| (m.movie_rename_format.as_str(), m.tv_rename_format.as_str()))
        .unwrap_or(("", ""));
    if !mp_movie_tpl.trim().is_empty() || !mp_tv_tpl.trim().is_empty() {
        specs.merge_fallback(
            parse_media_specs_with_templates(&item_path, &media_kind, mp_movie_tpl, mp_tv_tpl)
                .specs,
        );
        if specs.release_group.is_empty() {
            specs.merge_fallback(
                parse_media_specs_with_templates(item_name, &media_kind, mp_movie_tpl, mp_tv_tpl)
                    .specs,
            );
        }
    } else {
        specs.merge_fallback(parse_media_specs(&item_path));
        if specs.release_group.is_empty() {
            specs.merge_fallback(parse_media_specs(item_name));
        }
    }

    let card = EmbyMediaNotifyCard {
        media_kind,
        title,
        episode_label,
        year,
        rating,
        library_name: raw_lib_name,
        tmdb_id,
        imdb_id,
        overview,
        item_path,
        public_link: public_link.trim().to_string(),
        timestamp: Local::now().format("%Y-%m-%d %H:%M:%S").to_string(),
        item_id: item_id.clone(),
        series_id: series_id.clone(),
        season_number,
        episode_numbers,
        resolution: specs.resolution,
        media_source: specs.source,
        video_codec: specs.video_codec,
        hdr_range: specs.hdr_range,
        bit_depth: specs.bit_depth,
        audio_codec: specs.audio_codec,
        release_group: specs.release_group,
        language: specs.language,
        suppress_path_spec_fallback: false,
        poster_bytes,
        poster_content_type,
    };
    (card, item_id, series_id)
}
