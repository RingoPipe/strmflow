use crate::integrations::notifications::EmbyMediaNotifyCard;
use crate::models::ParsedMediaSpecs;
use std::time::Duration;

use super::super::client::EmbyClient;
use super::super::library::is_valid_emby_item_id;
use super::super::specs::{
    episode_matches_target, extract_all_media_specs_from_emby_item, SpecsConsensus,
};
use super::{EnrichIds, EnrichSpecTemplates};

pub(super) async fn drill_down_episode_specs(
    client: &EmbyClient<'_>,
    payload: &serde_json::Value,
    card: &EmbyMediaNotifyCard,
    ids: &EnrichIds<'_>,
    templates: &EnrichSpecTemplates<'_>,
    cur_specs: &mut ParsedMediaSpecs,
    group_consensus: &mut Option<SpecsConsensus>,
) {
    // Emby grouped Series/Season webhooks only carry the folder path and no MediaSources.
    // Drill down to matching child Episodes and apply homogeneous-only consensus:
    // show specs when all matched episodes agree; omit conflicting quality or release_group.
    let item_type = payload
        .get("Item")
        .and_then(|v| v.get("Type"))
        .and_then(|v| v.as_str())
        .unwrap_or_default();
    let container_parent_id = if !ids.item_id.is_empty() {
        ids.item_id
    } else {
        ids.series_id
    };
    // Never pass a Season item_id to `/emby/Shows/{id}/Episodes`, which expects a Series ID.
    let series_lookup_id = if !ids.series_id.is_empty() {
        ids.series_id
    } else if item_type == "Series" {
        ids.item_id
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
    if !should_drill_down {
        return;
    }

    let mut consensus = SpecsConsensus::default();
    let mut matched_samples = 0usize;
    let fold_episodes = |body: &serde_json::Value, consensus: &mut SpecsConsensus| -> usize {
        let mut count = 0usize;
        if let Some(episodes) = body.get("Items").and_then(|v| v.as_array()) {
            for ep in episodes {
                if !episode_matches_target(ep, card.season_number, &card.episode_numbers) {
                    continue;
                }
                for variant in extract_all_media_specs_from_emby_item(
                    ep,
                    "episode",
                    templates.movie,
                    templates.tv,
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
                .get_json_opt::<serde_json::Value>(&shows_path, &query, Duration::from_secs(5))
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
        *cur_specs = consensus.resolved_specs();
        *group_consensus = Some(consensus);
    } else {
        tracing::debug!(
            media_kind = %card.media_kind,
            item_id = %ids.item_id,
            series_id = %ids.series_id,
            season = ?card.season_number,
            episodes = ?card.episode_numbers,
            "Emby grouped/pathless episode drill-down found no matching episode specs"
        );
    }
}
