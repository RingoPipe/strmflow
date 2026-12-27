use crate::integrations::media_meta::{
    TmdbEpisodeGroupBrief, TmdbEpisodeGroupDetail, TmdbEpisodeGroupSeason, TmdbTvSummary,
};
use crate::media_catalog::scanner::ScannedMediaEntry;
use std::collections::{BTreeMap, HashMap};

pub(in crate::media_catalog) const MAX_PROBED_EPISODE_GROUPS: usize = 6;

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

/// Returns true when TMDB episode groups should be probed in auto mode:
/// either default seasons do not fit local seasons, or an anime's default TMDB
/// season bundles significantly more episodes than local season files (e.g. S1=36/72).
pub(in crate::media_catalog) fn should_probe_tmdb_episode_groups(
    entry: &ScannedMediaEntry,
    tv: &TmdbTvSummary,
    local_season_max: &BTreeMap<u32, u32>,
) -> bool {
    if !tmdb_default_seasons_fit(local_season_max, tv) {
        return true;
    }
    if !is_likely_anime(entry, Some(tv)) {
        return false;
    }
    local_season_max.iter().any(|(&sn, &mx)| {
        sn > 0
            && mx > 0
            && tv
                .seasons
                .iter()
                .find(|s| s.season_number == sn)
                .is_some_and(|s| s.episode_count >= mx.saturating_add(6))
    })
}

fn is_specials_group_name(name: &str) -> bool {
    let lower = name.trim().to_ascii_lowercase();
    lower.contains("special")
        || lower.contains("ova")
        || lower.contains("oad")
        || lower.contains("extra")
        || lower.contains("bonus")
        || lower.contains("特别篇")
        || lower.contains("特典")
}

fn parse_explicit_group_season_number(name: &str) -> Option<u32> {
    if is_specials_group_name(name) {
        return Some(0);
    }
    let lower = name.trim().to_ascii_lowercase();
    for prefix in ["season ", "season.", "cour ", "part ", "第"] {
        if let Some(pos) = lower.find(prefix) {
            let rest = lower[pos + prefix.len()..].trim_start();
            let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
            if let Ok(n) = digits.parse::<u32>() {
                if (1..=50).contains(&n) {
                    return Some(n);
                }
            }
        }
    }
    let bytes = lower.as_bytes();
    if bytes.len() >= 2 && bytes[0] == b's' && bytes[1].is_ascii_digit() {
        let digits: String = lower[1..]
            .chars()
            .take_while(|c| c.is_ascii_digit())
            .collect();
        if let Ok(n) = digits.parse::<u32>() {
            if (1..=50).contains(&n) {
                return Some(n);
            }
        }
    }
    None
}

/// Resolves a local `season_number` against a TMDB Episode Group, handling both
/// standard `order == season_number` layouts and groups where `Specials`/`OVAs`
/// occupy an intermediate order (e.g. Crunchyroll `order=4 OVAs, order=6 Season 4`).
pub(in crate::media_catalog) fn resolve_episode_group_season(
    gd: &TmdbEpisodeGroupDetail,
    season_number: u32,
) -> Option<&TmdbEpisodeGroupSeason> {
    if season_number == 0 {
        return gd
            .groups
            .iter()
            .find(|g| g.order == 0)
            .or_else(|| gd.groups.iter().find(|g| is_specials_group_name(&g.name)));
    }

    if let Some(direct) = gd.groups.iter().find(|g| g.order == season_number) {
        if !is_specials_group_name(&direct.name) {
            return Some(direct);
        }
    }

    if let Some(by_name) = gd
        .groups
        .iter()
        .find(|g| parse_explicit_group_season_number(&g.name) == Some(season_number))
    {
        return Some(by_name);
    }

    let first_is_specials = gd
        .groups
        .iter()
        .any(|g| g.order == 1 && is_specials_group_name(&g.name));
    if first_is_specials {
        if let Some(shifted) = gd
            .groups
            .iter()
            .find(|g| g.order == season_number.saturating_add(1))
        {
            return Some(shifted);
        }
    }

    gd.groups.iter().find(|g| g.order == season_number)
}

fn episode_group_brief_priority(brief: &TmdbEpisodeGroupBrief, local_seasons: u32) -> i32 {
    let type_rank = match brief.group_type {
        6 => 100, // TV / Seasons
        1 => 70,  // Original air date
        2 => 60,  // Absolute (often named "TV" / "Season" on TMDB)
        7 => 50,  // Story arc / Cours
        5 => 35,  // Production / Parts
        4 => 25,  // Digital
        3 => 10,  // DVD / Blu-ray
        _ => 15,
    };
    let lower = brief.name.to_ascii_lowercase();
    let name_bonus = if lower.contains("season") || lower == "tv" || lower.contains("tv ") {
        20
    } else if lower.contains("blu-ray") || lower.contains("dvd") || lower.contains("volume") {
        -25
    } else {
        0
    };
    let count_bonus = if local_seasons > 0 && brief.group_count >= local_seasons {
        15
    } else {
        0
    };
    type_rank + name_bonus + count_bonus
}

pub(in crate::media_catalog) fn prioritize_episode_groups<'a>(
    groups: &'a [TmdbEpisodeGroupBrief],
    local_season_max: &BTreeMap<u32, u32>,
) -> Vec<&'a TmdbEpisodeGroupBrief> {
    let local_seasons =
        u32::try_from(local_season_max.keys().filter(|&&sn| sn > 0).count()).unwrap_or(u32::MAX);
    let mut ranked: Vec<(i32, usize, &TmdbEpisodeGroupBrief)> = groups
        .iter()
        .enumerate()
        .map(|(idx, g)| (episode_group_brief_priority(g, local_seasons), idx, g))
        .collect();
    ranked.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    ranked
        .into_iter()
        .take(MAX_PROBED_EPISODE_GROUPS)
        .map(|(_, _, g)| g)
        .collect()
}

fn is_season_style_episode_group(gd: &TmdbEpisodeGroupDetail) -> bool {
    let lower = gd.name.to_ascii_lowercase();
    if lower.contains("blu-ray")
        || lower.contains("dvd")
        || lower.contains("volume")
        || lower.contains("cour")
        || lower.contains("part")
    {
        return false;
    }
    gd.group_type == 6
        || ((gd.group_type == 1 || gd.group_type == 2)
            && (lower.contains("season") || lower == "tv" || lower.contains("tv ")))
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

    if non_zero_local.is_empty() || group_details.is_empty() {
        return SelectedGrouping::TmdbDefault;
    }

    let default_fits = non_zero_local.iter().all(|(sn, max_ep)| {
        default_map
            .get(sn)
            .is_some_and(|&cnt| cnt > 0 && *max_ep <= cnt)
    });

    let mut best_score: i64 = -1;
    let mut best_group: Option<(&str, &str)> = None;
    for gd in group_details {
        let mut matched_seasons = 0i64;
        let mut fit_seasons = 0i64;
        let mut exact_bundled_matches = 0i64;
        let mut total_excess = 0i64;

        for &(sn, max_ep) in &non_zero_local {
            if let Some(season) = resolve_episode_group_season(gd, sn) {
                let cnt = u32::try_from(season.episodes.len()).unwrap_or(u32::MAX);
                matched_seasons = matched_seasons.saturating_add(1);
                if cnt > 0 && max_ep <= cnt {
                    fit_seasons = fit_seasons.saturating_add(1);
                    total_excess = total_excess.saturating_add(i64::from(cnt - max_ep));
                    let def_cnt = default_map.get(&sn).copied().unwrap_or(0);
                    if max_ep > 0 && max_ep == cnt && def_cnt >= cnt.saturating_add(6) {
                        exact_bundled_matches = exact_bundled_matches.saturating_add(1);
                    }
                }
            }
        }
        if matched_seasons == 0 {
            continue;
        }
        if default_fits {
            // Only override a fitting TMDB default when a true TV/Seasons episode group
            // fits all local seasons and tightly matches a bundled default season (e.g. 12 vs 36).
            if !is_season_style_episode_group(gd)
                || fit_seasons != i64::try_from(non_zero_local.len()).unwrap_or(i64::MAX)
                || exact_bundled_matches == 0
            {
                continue;
            }
        }

        let type_bonus = match gd.group_type {
            6 => 120, // TV / Seasons
            1 => 80,  // Original air date
            2 => 60,  // Absolute / TV
            7 => 45,  // Story arc / Cours
            3 => 20,  // DVD / Blu-ray
            _ => 30,
        };
        let excess_penalty = total_excess.min(80);
        let score = fit_seasons
            .saturating_mul(1000)
            .saturating_add(matched_seasons.saturating_mul(100))
            .saturating_add(exact_bundled_matches.saturating_mul(50))
            .saturating_add(type_bonus)
            .saturating_sub(excess_penalty);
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
