use super::super::emby::{apply_specs_to_card, SpecsConsensus};
use super::super::notifications::EmbyMediaNotifyCard;
use super::emby_batch::EmbyAggregateKey;
use crate::models::{AppConfig, ParsedMediaSpecs};
use std::collections::BTreeSet;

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
        if prev.checked_add(1) == Some(ep) {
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

pub(super) fn clear_fields_empty_in(target: &mut ParsedMediaSpecs, reference: &ParsedMediaSpecs) {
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

pub(super) fn payload_item_id(payload: &serde_json::Value) -> Option<&str> {
    payload
        .get("Item")
        .and_then(|v| v.get("Id"))
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

pub(super) fn emby_aggregate_key(
    card: &EmbyMediaNotifyCard,
    server_key: String,
) -> Option<EmbyAggregateKey> {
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

pub(super) fn apply_uploaded_image_fallback(
    card: &mut EmbyMediaNotifyCard,
    uploaded_image: Option<(Vec<u8>, &'static str)>,
) {
    if card.poster_bytes.is_none() {
        if let Some((bytes, ctype)) = uploaded_image {
            if !bytes.is_empty() {
                card.poster_bytes = Some(bytes);
                card.poster_content_type = Some(ctype);
            }
        }
    }
}

pub(super) fn build_unenriched_emby_batch_card(
    mut card: EmbyMediaNotifyCard,
    specs_consensus: &SpecsConsensus,
    uploaded_image: Option<(Vec<u8>, &'static str)>,
) -> EmbyMediaNotifyCard {
    apply_uploaded_image_fallback(&mut card, uploaded_image);
    apply_specs_to_card(&mut card, specs_consensus.resolved_specs());
    if specs_consensus.has_any_conflict() {
        card.suppress_path_spec_fallback = true;
    }
    card
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_episode_set_handles_empty_and_mixed_ranges() {
        assert_eq!(format_episode_set(3, &BTreeSet::new()), "S03");
        assert_eq!(
            format_episode_set(1, &BTreeSet::from([1, 2, 4, 6, 7, 9])),
            "S01 E01-E02, E04, E06-E07, E09"
        );
    }

    #[test]
    fn emby_aggregate_key_prioritizes_series_id_then_tmdb_then_title() {
        let mut card = EmbyMediaNotifyCard {
            media_kind: "movie".to_string(),
            season_number: Some(1),
            episode_numbers: vec![1],
            series_id: "s1".to_string(),
            ..Default::default()
        };
        assert_eq!(emby_aggregate_key(&card, "srv:a".to_string()), None);

        card.media_kind = "episode".to_string();
        assert_eq!(
            emby_aggregate_key(&card, "srv:a".to_string())
                .unwrap()
                .series_key,
            "sid:s1"
        );

        card.series_id.clear();
        card.tmdb_id = " 42 ".to_string();
        assert_eq!(
            emby_aggregate_key(&card, "srv:a".to_string())
                .unwrap()
                .series_key,
            "tmdb:42"
        );

        card.tmdb_id.clear();
        card.title = "  My Show  ".to_string();
        assert_eq!(
            emby_aggregate_key(&card, "srv:a".to_string())
                .unwrap()
                .series_key,
            "title:my show"
        );

        card.title = "   ".to_string();
        assert_eq!(emby_aggregate_key(&card, "srv:a".to_string()), None);

        card.title = "Show".to_string();
        card.episode_numbers.clear();
        assert_eq!(emby_aggregate_key(&card, "srv:a".to_string()), None);
    }

    #[test]
    fn merge_emby_cards_and_helpers_preserve_suppression_and_non_empty_fields() {
        let mut base = EmbyMediaNotifyCard {
            overview: "existing".to_string(),
            suppress_path_spec_fallback: true,
            ..Default::default()
        };
        let incoming = EmbyMediaNotifyCard {
            overview: "new".to_string(),
            rating: Some(9.1),
            resolution: "4K".to_string(),
            timestamp: "2026-05-01 10:00:00".to_string(),
            ..Default::default()
        };
        merge_emby_cards(&mut base, &incoming);
        assert_eq!(base.overview, "existing");
        assert_eq!(base.rating, Some(9.1));
        assert!(base.resolution.is_empty());
        assert_eq!(base.timestamp, "2026-05-01 10:00:00");

        apply_uploaded_image_fallback(&mut base, Some((Vec::new(), "image/jpeg")));
        assert!(base.poster_bytes.is_none());
        apply_uploaded_image_fallback(&mut base, Some((vec![1, 2, 3], "image/jpeg")));
        assert_eq!(base.poster_bytes.as_deref(), Some(&[1, 2, 3][..]));
        assert_eq!(base.poster_content_type, Some("image/jpeg"));

        let mut target = ParsedMediaSpecs {
            resolution: "4K".to_string(),
            video_codec: "HEVC".to_string(),
            ..Default::default()
        };
        let reference = ParsedMediaSpecs {
            resolution: "1080p".to_string(),
            ..Default::default()
        };
        clear_fields_empty_in(&mut target, &reference);
        assert_eq!(target.resolution, "4K");
        assert!(target.video_codec.is_empty());

        let payload = serde_json::json!({ "Item": { "Id": "  item-9  " } });
        assert_eq!(payload_item_id(&payload), Some("item-9"));
        assert_eq!(
            payload_item_id(&serde_json::json!({ "Item": { "Id": " " } })),
            None
        );
    }
}
