use crate::integrations::notifications::EmbyMediaNotifyCard;
use crate::integrations::IntegrationDispatcher;
use crate::models::{MoviePilotConfig, ParsedMediaSpecs};

use super::super::specs::SpecsConsensus;

pub(super) async fn apply_moviepilot_recognize_fallback(
    dispatcher: &IntegrationDispatcher,
    mp: &MoviePilotConfig,
    card: &mut EmbyMediaNotifyCard,
    cur_specs: &mut ParsedMediaSpecs,
    group_consensus: Option<&SpecsConsensus>,
    prefer_backdrop: bool,
) -> String {
    let missing_group = cur_specs.release_group.is_empty()
        && !group_consensus.is_some_and(SpecsConsensus::has_release_group_conflict);
    let missing_res = cur_specs.resolution.is_empty()
        && !group_consensus.is_some_and(SpecsConsensus::has_resolution_conflict);
    let missing_any = card.rating.is_none()
        || missing_group
        || missing_res
        || card.tmdb_id.is_empty()
        || card.overview.is_empty();
    if !(mp.enabled && mp.enable_recognize_fallback && missing_any) {
        return String::new();
    }

    let query_name = if !card.item_path.trim().is_empty() {
        card.item_path
            .rsplit(['/', '\\'])
            .next()
            .unwrap_or(&card.item_path)
            .trim()
    } else {
        card.title.trim()
    };

    let Some(rec) =
        crate::integrations::moviepilot::recognize_media_fallback(dispatcher, mp, query_name).await
    else {
        return String::new();
    };

    cur_specs.merge_fallback(rec.specs);
    if let Some(consensus) = group_consensus {
        consensus.apply_conflicts_to(cur_specs);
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

    if prefer_backdrop {
        if !rec.backdrop_url.is_empty() {
            rec.backdrop_url
        } else {
            rec.poster_url
        }
    } else if !rec.poster_url.is_empty() {
        rec.poster_url
    } else {
        rec.backdrop_url
    }
}
