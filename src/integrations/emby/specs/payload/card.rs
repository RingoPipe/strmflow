use crate::integrations::notifications::EmbyMediaNotifyCard;
use crate::models::MoviePilotConfig;
use chrono::Local;

use super::episode_info::resolve_episode_info;
use super::fields::{
    extract_poster, map_media_kind, provider_id_ci, resolve_card_title, resolve_library_name,
    trimmed_str, u32_field,
};
use super::media_specs::resolve_media_specs;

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
    let media_kind = map_media_kind(item_type).to_string();

    let item_name = trimmed_str(item, "Name");
    let series_name = trimmed_str(item, "SeriesName");
    let title = resolve_card_title(payload, &media_kind, item_name, series_name);
    let episode_info = resolve_episode_info(payload, item, item_type, &media_kind);

    let year = u32_field(item, "ProductionYear");
    let rating = item.get("CommunityRating").and_then(|v| v.as_f64());
    let tmdb_id = provider_id_ci(item, "Tmdb");
    let imdb_id = provider_id_ci(item, "Imdb");
    let overview = trimmed_str(item, "Overview").to_string();
    let item_path = trimmed_str(item, "Path").to_string();
    let item_id = trimmed_str(item, "Id").to_string();
    let series_id = trimmed_str(item, "SeriesId").to_string();
    let (poster_bytes, poster_content_type) = extract_poster(uploaded_image);
    let raw_lib_name = resolve_library_name(payload, item);
    let specs = resolve_media_specs(item, &item_path, item_name, &media_kind, mp);

    let card = EmbyMediaNotifyCard {
        media_kind,
        title,
        episode_label: episode_info.episode_label,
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
        season_number: episode_info.season_number,
        episode_numbers: episode_info.episode_numbers,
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
