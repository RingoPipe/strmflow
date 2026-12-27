use super::selection::{resolve_episode_group_season, SelectedGrouping};
use crate::integrations::media_meta::{
    BangumiSubjectDetail, TmdbEpisodeGroupDetail, TmdbEpisodeInfo,
};
use crate::media_catalog::scanner::ScannedSeasonBucket;
use crate::media_catalog::types::{
    EpisodeCellState, SeasonCatalogDetail, VersionEpisodeCell, VersionProgressRow,
};
use crate::media_catalog::version_merge::detect_mergeable_clusters;
use chrono::Utc;
use std::collections::BTreeMap;

const MAX_SEASON_EPISODE_CELLS: u32 = 5_000;

pub(crate) fn today_ymd() -> String {
    Utc::now().format("%Y-%m-%d").to_string()
}

fn is_valid_ymd_prefix(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() >= 10
        && b[0].is_ascii_digit()
        && b[1].is_ascii_digit()
        && b[2].is_ascii_digit()
        && b[3].is_ascii_digit()
        && b[4] == b'-'
        && b[5].is_ascii_digit()
        && b[6].is_ascii_digit()
        && b[7] == b'-'
        && b[8].is_ascii_digit()
        && b[9].is_ascii_digit()
}

fn is_aired_on_or_before(air_date: &str, today: &str) -> bool {
    let trimmed = air_date.trim();
    if !is_valid_ymd_prefix(trimmed) {
        return false;
    }
    &trimmed[..10] <= today
}

pub(in crate::media_catalog) fn resolve_non_default_season_episodes(
    selected_grouping: &SelectedGrouping,
    selected_group_detail: Option<&TmdbEpisodeGroupDetail>,
    bangumi_detail: Option<&BangumiSubjectDetail>,
    season_number: u32,
) -> (Option<Vec<TmdbEpisodeInfo>>, u32) {
    match selected_grouping {
        SelectedGrouping::TmdbEpisodeGroup { .. } => {
            if let Some(gd) = selected_group_detail {
                let matched = resolve_episode_group_season(gd, season_number);
                (
                    matched.map(|g| g.episodes.clone()),
                    matched.map(|g| g.episodes.len() as u32).unwrap_or(0),
                )
            } else {
                (None, 0)
            }
        }
        SelectedGrouping::Bangumi { .. } => {
            if let Some(bd) = bangumi_detail {
                let eps = bd
                    .episodes
                    .iter()
                    .map(|e| TmdbEpisodeInfo {
                        episode_number: e.ep,
                        name: e.name.clone(),
                        air_date: e.airdate.clone(),
                    })
                    .collect::<Vec<_>>();
                (Some(eps), bd.total_episodes)
            } else {
                (None, 0)
            }
        }
        SelectedGrouping::TmdbDefault | SelectedGrouping::LocalOnly => (None, 0),
    }
}

pub(in crate::media_catalog) fn resolve_bangumi_season_episodes(
    bangumi_seasons: &BTreeMap<u32, BangumiSubjectDetail>,
    season_number: u32,
) -> (Option<Vec<TmdbEpisodeInfo>>, u32) {
    if season_number == 0 {
        return (None, 0);
    }
    if let Some(bd) = bangumi_seasons.get(&season_number) {
        let eps = bd
            .episodes
            .iter()
            .map(|e| TmdbEpisodeInfo {
                episode_number: e.ep,
                name: e.name.clone(),
                air_date: e.airdate.clone(),
            })
            .collect::<Vec<_>>();
        (Some(eps), bd.total_episodes)
    } else {
        (None, 0)
    }
}

fn compute_season_airing_summary(
    ep_info_map: &BTreeMap<u32, TmdbEpisodeInfo>,
    official_count: u32,
    expected_episodes: u32,
    local_max_ep: u32,
    series_ended: bool,
    today: &str,
) -> (u32, String, bool) {
    let mut aired_episodes = 0u32;
    let mut latest_air_date = String::new();
    let mut has_unaired_official = false;
    if !ep_info_map.is_empty() {
        for ep_num in 1..=expected_episodes {
            if let Some(info) = ep_info_map.get(&ep_num) {
                if !info.air_date.trim().is_empty() {
                    if info.air_date > latest_air_date {
                        latest_air_date = info.air_date.clone();
                    }
                    if is_aired_on_or_before(&info.air_date, today) {
                        aired_episodes += 1;
                    } else {
                        has_unaired_official = true;
                    }
                } else if series_ended {
                    aired_episodes += 1;
                } else {
                    has_unaired_official = true;
                }
            } else if ep_num <= official_count {
                // Official total exceeds currently published episode entries; treat missing tail as unaired unless ended.
                if series_ended {
                    aired_episodes += 1;
                } else {
                    has_unaired_official = true;
                }
            }
        }
    } else if official_count > 0 {
        aired_episodes = if series_ended {
            official_count
        } else {
            local_max_ep.min(official_count)
        };
    } else {
        aired_episodes = local_max_ep;
    }

    let season_ended = if official_count > 0 {
        if !ep_info_map.is_empty() {
            !has_unaired_official && aired_episodes >= official_count
        } else {
            series_ended
        }
    } else {
        series_ended && local_max_ep > 0
    };
    (aired_episodes, latest_air_date, season_ended)
}

pub(crate) fn build_season_detail(
    bucket: &ScannedSeasonBucket,
    official_episodes: Option<&[TmdbEpisodeInfo]>,
    fallback_expected_count: u32,
    series_ended: bool,
    today: &str,
) -> SeasonCatalogDetail {
    let local_max_ep = bucket
        .versions
        .values()
        .flat_map(|v| v.episodes.keys().copied())
        .max()
        .unwrap_or(0);

    let mut ep_info_map: BTreeMap<u32, TmdbEpisodeInfo> = BTreeMap::new();
    if let Some(eps) = official_episodes {
        for e in eps {
            if e.episode_number > 0 {
                ep_info_map.insert(e.episode_number, e.clone());
            }
        }
    }

    let ep_map_max = ep_info_map.keys().copied().max().unwrap_or(0);
    let official_count = ep_map_max
        .max(fallback_expected_count)
        .min(MAX_SEASON_EPISODE_CELLS);
    let expected_episodes = official_count
        .max(local_max_ep)
        .min(MAX_SEASON_EPISODE_CELLS);

    let (aired_episodes, latest_air_date, season_ended) = compute_season_airing_summary(
        &ep_info_map,
        official_count,
        expected_episodes,
        local_max_ep,
        series_ended,
        today,
    );

    let mut versions = Vec::with_capacity(bucket.versions.len());
    for (vkey, vb) in &bucket.versions {
        let mut cells = Vec::with_capacity(expected_episodes as usize);
        let mut present_count = 0usize;
        for ep_num in 1..=expected_episodes {
            let info = ep_info_map.get(&ep_num);
            if let Some(local_ep) = vb.episodes.get(&ep_num) {
                present_count += 1;
                cells.push(VersionEpisodeCell {
                    episode: ep_num,
                    state: EpisodeCellState::Present,
                    file_id: local_ep.file_id.clone(),
                    file_name: local_ep.file_name.clone(),
                    file_size: local_ep.file_size,
                    air_date: info.map(|i| i.air_date.clone()).unwrap_or_default(),
                    ep_title: info.map(|i| i.name.clone()).unwrap_or_default(),
                });
            } else {
                let is_aired = if let Some(i) = info {
                    if i.air_date.trim().is_empty() {
                        series_ended
                    } else {
                        is_aired_on_or_before(&i.air_date, today)
                    }
                } else {
                    ep_num <= aired_episodes
                };
                cells.push(VersionEpisodeCell {
                    episode: ep_num,
                    state: if is_aired {
                        EpisodeCellState::AiredMissing
                    } else {
                        EpisodeCellState::Unaired
                    },
                    file_id: String::new(),
                    file_name: String::new(),
                    file_size: 0,
                    air_date: info.map(|i| i.air_date.clone()).unwrap_or_default(),
                    ep_title: info.map(|i| i.name.clone()).unwrap_or_default(),
                });
            }
        }
        let target_count = if official_count > 0 {
            official_count as usize
        } else {
            expected_episodes as usize
        };
        let complete = target_count > 0 && present_count >= target_count;
        let file_ids: Vec<String> = vb
            .episodes
            .values()
            .filter(|e| !e.file_id.is_empty())
            .map(|e| e.file_id.clone())
            .collect();
        versions.push(VersionProgressRow {
            version_key: vkey.clone(),
            release_group: vb.release_group.clone(),
            quality: vb.quality.clone(),
            language: vb.language.clone(),
            present_count,
            expected_count: expected_episodes as usize,
            aired_count: aired_episodes as usize,
            complete,
            latest_modified_at: vb.latest_modified_at,
            file_ids,
            cells,
        });
    }
    versions.sort_by(|a, b| {
        b.present_count
            .cmp(&a.present_count)
            .then_with(|| a.version_key.cmp(&b.version_key))
    });
    let mergeable_clusters = detect_mergeable_clusters(bucket.season_number, &versions);

    SeasonCatalogDetail {
        season_number: bucket.season_number,
        season_name: if bucket.season_number == 0 {
            "特别篇".to_string()
        } else {
            format!("Season {}", bucket.season_number)
        },
        folder_id: bucket.folder_id.clone(),
        folder_name: bucket.folder_name.clone(),
        expected_episodes,
        aired_episodes,
        season_ended,
        latest_air_date,
        versions,
        mergeable_clusters,
    }
}
