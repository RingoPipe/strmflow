use crate::integrations::media_meta::{TmdbEpisodeGroupDetail, TmdbTvSummary};
use crate::media_catalog::scanner::ScannedMediaEntry;
use std::collections::{BTreeMap, HashMap};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum SelectedGrouping {
    LocalOnly,
    TmdbDefault,
    TmdbEpisodeGroup { id: String, name: String },
    Bangumi { id: i64, name: String },
}

impl SelectedGrouping {
    pub(in crate::media_catalog) fn mode_label_and_group_id(&self) -> (String, String, String) {
        match self {
            Self::LocalOnly => ("local".to_string(), "本地解析".to_string(), String::new()),
            Self::TmdbDefault => (
                "tmdb_default".to_string(),
                "TMDB 默认季".to_string(),
                String::new(),
            ),
            Self::TmdbEpisodeGroup { id, name } => (
                "tmdb_episode_group".to_string(),
                format!("剧集组: {}", name),
                id.clone(),
            ),
            Self::Bangumi { .. } => (
                "bangumi".to_string(),
                "Bangumi 番剧".to_string(),
                String::new(),
            ),
        }
    }
}

fn is_japanese_kana(ch: char) -> bool {
    matches!(ch, '\u{3040}'..='\u{309F}' | '\u{30A0}'..='\u{30FF}')
}

fn has_anime_genre_tag(genres: &[String]) -> bool {
    genres.iter().any(|g| {
        let lower = g.trim().to_ascii_lowercase();
        lower == "animation"
            || lower == "anime"
            || lower.contains("动画")
            || lower.contains("动漫")
            || lower.contains("番剧")
    })
}

pub(in crate::media_catalog) fn is_likely_anime(
    entry: &ScannedMediaEntry,
    tv: Option<&TmdbTvSummary>,
) -> bool {
    if let Some(t) = tv {
        if t.genre_ids.contains(&16)
            && (t.origin_countries.iter().any(|c| c == "JP" || c == "CN")
                || t.origin_countries.is_empty())
        {
            return true;
        }
    }
    if entry.original_title.chars().any(is_japanese_kana) {
        return true;
    }
    if has_anime_genre_tag(&entry.nfo_genres) {
        return true;
    }
    let lower = entry.cloud_path.to_ascii_lowercase();
    lower.contains("anime")
        || lower.contains("aniup")
        || lower.contains("bangumi")
        || lower.contains("donghua")
        || entry.cloud_path.contains("动漫")
        || entry.cloud_path.contains("动画")
        || entry.cloud_path.contains("番剧")
        || entry.cloud_path.contains("新番")
        || entry.cloud_path.contains("追新")
        || entry.cloud_path.contains("追番")
        || entry.cloud_path.contains("国漫")
        || entry.cloud_path.contains("日漫")
}

pub(super) fn local_season_max_episodes(entry: &ScannedMediaEntry) -> BTreeMap<u32, u32> {
    entry
        .seasons
        .iter()
        .map(|(&sn, b)| {
            let mx = b
                .versions
                .values()
                .flat_map(|v| v.episodes.keys().copied())
                .max()
                .unwrap_or(0);
            (sn, mx)
        })
        .collect()
}

pub(in crate::media_catalog) fn tmdb_default_seasons_fit(
    local_season_max: &BTreeMap<u32, u32>,
    tv: &TmdbTvSummary,
) -> bool {
    local_season_max.iter().all(|(&sn, &mx)| {
        sn == 0
            || tv
                .seasons
                .iter()
                .find(|s| s.season_number == sn)
                .is_some_and(|s| s.episode_count > 0 && mx <= s.episode_count)
    })
}

pub(crate) fn select_best_tmdb_grouping(
    local_season_max_ep: &BTreeMap<u32, u32>,
    tv: &TmdbTvSummary,
    group_details: &[TmdbEpisodeGroupDetail],
) -> SelectedGrouping {
    let default_map: HashMap<u32, u32> = tv
        .seasons
        .iter()
        .map(|s| (s.season_number, s.episode_count))
        .collect();

    let non_zero_local: Vec<(u32, u32)> = local_season_max_ep
        .iter()
        .filter(|(&sn, _)| sn > 0)
        .map(|(&sn, &max_ep)| (sn, max_ep))
        .collect();

    let default_fits = !non_zero_local.is_empty()
        && non_zero_local.iter().all(|(sn, max_ep)| {
            default_map
                .get(sn)
                .is_some_and(|&cnt| cnt > 0 && *max_ep <= cnt)
        });
    if default_fits || group_details.is_empty() {
        return SelectedGrouping::TmdbDefault;
    }

    let mut best_score: i64 = -1;
    let mut best_group: Option<(&str, &str)> = None;
    for gd in group_details {
        let gmap: HashMap<u32, u32> = gd
            .groups
            .iter()
            .map(|g| (g.order, u32::try_from(g.episodes.len()).unwrap_or(u32::MAX)))
            .collect();
        let mut matched_seasons = 0i64;
        let mut fit_seasons = 0i64;
        for (sn, max_ep) in &non_zero_local {
            if let Some(&cnt) = gmap.get(sn) {
                matched_seasons = matched_seasons.saturating_add(1);
                if cnt > 0 && *max_ep <= cnt {
                    fit_seasons = fit_seasons.saturating_add(1);
                }
            }
        }
        if matched_seasons == 0 {
            continue;
        }
        let type_bonus = match gd.group_type {
            6 => 30, // TV / Seasons
            1 => 20, // Original air date
            3 => 15, // DVD
            2 => 10, // Absolute
            _ => 5,
        };
        let score = fit_seasons
            .saturating_mul(100)
            .saturating_add(matched_seasons.saturating_mul(25))
            .saturating_add(type_bonus);
        if score > best_score {
            best_score = score;
            best_group = Some((&gd.id, &gd.name));
        }
    }
    if let Some((gid, gname)) = best_group {
        SelectedGrouping::TmdbEpisodeGroup {
            id: gid.to_string(),
            name: gname.to_string(),
        }
    } else {
        SelectedGrouping::TmdbDefault
    }
}
