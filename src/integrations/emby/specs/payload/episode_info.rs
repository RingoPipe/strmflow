use super::super::episodes::{extract_grouped_episode_count, extract_grouped_episode_info};
use super::fields::u32_field;

pub(super) struct ResolvedEpisodeInfo {
    pub(super) episode_label: String,
    pub(super) season_number: Option<u32>,
    pub(super) episode_numbers: Vec<u32>,
}

pub(super) fn resolve_episode_info(
    payload: &serde_json::Value,
    item: &serde_json::Value,
    item_type: &str,
    media_kind: &str,
) -> ResolvedEpisodeInfo {
    let parent_idx = u32_field(item, "ParentIndexNumber");
    let ep_idx = u32_field(item, "IndexNumber");
    let ep_end = u32_field(item, "IndexNumberEnd");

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

    ResolvedEpisodeInfo {
        episode_label,
        season_number,
        episode_numbers,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn resolve_episode_info_formats_multi_episode_range() {
        let payload = json!({});
        let item = json!({
            "ParentIndexNumber": 2,
            "IndexNumber": 4,
            "IndexNumberEnd": 6
        });
        let info = resolve_episode_info(&payload, &item, "Episode", "episode");
        assert_eq!(info.episode_label, "S02 E04-E06");
        assert_eq!(info.season_number, Some(2));
        assert_eq!(info.episode_numbers, vec![4, 5, 6]);
    }

    #[test]
    fn resolve_episode_info_uses_grouped_description_for_season() {
        let payload = json!({
            "Title": "Show - 3 new episodes",
            "Description": "Added S01E01 and S01E03"
        });
        let item = json!({
            "IndexNumber": 1
        });
        let info = resolve_episode_info(&payload, &item, "Season", "series");
        assert_eq!(info.season_number, Some(1));
        assert_eq!(info.episode_numbers, vec![1, 2, 3]);
        assert_eq!(info.episode_label, "S01 E01-E03");
    }

    #[test]
    fn resolve_episode_info_returns_empty_for_movies() {
        let payload = json!({ "Title": "Movie" });
        let item = json!({});
        let info = resolve_episode_info(&payload, &item, "Movie", "movie");
        assert!(info.episode_label.is_empty());
        assert_eq!(info.season_number, None);
        assert!(info.episode_numbers.is_empty());
    }
}
