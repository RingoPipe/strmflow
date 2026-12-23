use super::parser::build_version_key;
use super::scanner::{ScannedMediaEntry, ScannedSeasonBucket};
use super::types::{
    EpisodeCellState, MediaCatalogCard, MediaCatalogEntryDetail, SeasonBriefSummary,
    SeasonCatalogDetail, VersionEpisodeCell, VersionProgressRow,
};
use crate::engine::SyncCoordinator;
use crate::integrations::media_meta::{
    fetch_episode_group_detail_cached, fetch_movie_details_cached,
    fetch_subject_and_episodes_cached, fetch_tv_details_cached, fetch_tv_episode_groups_cached,
    fetch_tv_season_cached, is_tmdb_series_ended, search_anime_cached, search_movie_cached,
    search_tv_cached, BangumiSubjectDetail, TmdbEpisodeGroupBrief, TmdbEpisodeGroupDetail,
    TmdbEpisodeInfo, TmdbMovieSummary, TmdbTvSummary,
};
use crate::models::{
    resolve_effective_tmdb_api_key, AppConfig, MediaMetaCacheRecord, MediaSeriesOverrideRecord,
};
use chrono::Utc;
use serde::de::DeserializeOwned;
use std::collections::{BTreeMap, HashMap};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum SelectedGrouping {
    LocalOnly,
    TmdbDefault,
    TmdbEpisodeGroup { id: String, name: String },
    Bangumi { id: i64, name: String },
}

pub(super) fn today_ymd() -> String {
    Utc::now().format("%Y-%m-%d").to_string()
}

pub(super) fn is_aired_on_or_before(air_date: &str, today: &str) -> bool {
    let trimmed = air_date.trim();
    if trimmed.len() < 10 {
        return false;
    }
    &trimmed[..10] <= today
}

fn is_likely_anime(entry: &ScannedMediaEntry, tv: Option<&TmdbTvSummary>) -> bool {
    if let Some(t) = tv {
        if t.genre_ids.contains(&16)
            && (t.origin_countries.iter().any(|c| c == "JP" || c == "CN")
                || t.origin_countries.is_empty())
        {
            return true;
        }
    }
    let lower = entry.cloud_path.to_ascii_lowercase();
    lower.contains("anime")
        || lower.contains("bangumi")
        || entry.cloud_path.contains("动漫")
        || entry.cloud_path.contains("番剧")
        || entry.cloud_path.contains("新番")
}

pub(super) fn select_best_tmdb_grouping(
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
            .map(|g| (g.order, g.episodes.len() as u32))
            .collect();
        let mut matched_seasons = 0i64;
        let mut fit_seasons = 0i64;
        for (sn, max_ep) in &non_zero_local {
            if let Some(&cnt) = gmap.get(sn) {
                matched_seasons += 1;
                if cnt > 0 && *max_ep <= cnt {
                    fit_seasons += 1;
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
        let score = fit_seasons * 100 + matched_seasons * 25 + type_bonus;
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

pub(super) fn build_season_detail(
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

    let official_count = if !ep_info_map.is_empty() {
        ep_info_map.keys().copied().max().unwrap_or(0)
    } else {
        fallback_expected_count
    };
    let expected_episodes = official_count.max(local_max_ep);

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
    let mergeable_clusters =
        super::version_merge::detect_mergeable_clusters(bucket.season_number, &versions);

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

#[allow(clippy::too_many_lines)]
pub(super) async fn enrich_scanned_entry(
    coord: &SyncCoordinator,
    cfg: &AppConfig,
    entry: &ScannedMediaEntry,
    override_rec: Option<&MediaSeriesOverrideRecord>,
    fetch_episode_details: bool,
    force_refresh: bool,
) -> MediaCatalogEntryDetail {
    let api_key = resolve_effective_tmdb_api_key(cfg);
    let has_tmdb_key = !api_key.is_empty();
    let bangumi_enabled = cfg.strm_defaults.enable_bangumi_fallback;
    let http = if cfg.strm_defaults.tmdb_use_google_proxy {
        coord.gdrive.get_client()
    } else {
        coord.dispatcher.lan_client.clone()
    };

    let mut tmdb_id = override_rec.and_then(|o| o.tmdb_id).or(entry.tmdb_id);
    if tmdb_id.is_none() && has_tmdb_key {
        tmdb_id = if entry.is_movie {
            search_movie_cached(
                &coord.db,
                &http,
                api_key,
                &entry.title,
                entry.year,
                force_refresh,
            )
            .await
            .ok()
            .flatten()
        } else {
            search_tv_cached(
                &coord.db,
                &http,
                api_key,
                &entry.title,
                entry.year,
                force_refresh,
            )
            .await
            .ok()
            .flatten()
        };
    }

    let movie_summary = if let (Some(tid), true) = (tmdb_id, has_tmdb_key && entry.is_movie) {
        fetch_movie_details_cached(&coord.db, &http, api_key, tid, force_refresh)
            .await
            .ok()
            .flatten()
    } else {
        None
    };

    let tv_summary = if let (Some(tid), true) = (tmdb_id, has_tmdb_key && !entry.is_movie) {
        fetch_tv_details_cached(&coord.db, &http, api_key, tid, force_refresh)
            .await
            .ok()
            .flatten()
    } else {
        None
    };

    let mut available_groups: Vec<TmdbEpisodeGroupBrief> = Vec::new();
    let mut selected_group_detail: Option<TmdbEpisodeGroupDetail> = None;
    let mut selected_grouping = if tv_summary.is_some() {
        SelectedGrouping::TmdbDefault
    } else {
        SelectedGrouping::LocalOnly
    };

    let local_season_max: BTreeMap<u32, u32> = entry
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
        .collect();

    let series_ended = tv_summary
        .as_ref()
        .map(|t| is_tmdb_series_ended(&t.status))
        .unwrap_or_else(|| is_tmdb_series_ended(&entry.nfo_status));

    let override_mode = override_rec
        .map(|o| o.grouping_mode.as_str())
        .unwrap_or("auto");

    if let (Some(tid), Some(tv)) = (tmdb_id, tv_summary.as_ref()) {
        let needs_groups = fetch_episode_details
            || override_mode == "tmdb_episode_group"
            || !local_season_max.iter().all(|(&sn, &mx)| {
                sn == 0
                    || tv
                        .seasons
                        .iter()
                        .find(|s| s.season_number == sn)
                        .is_some_and(|s| s.episode_count > 0 && mx <= s.episode_count)
            });

        if needs_groups {
            available_groups =
                fetch_tv_episode_groups_cached(&coord.db, &http, api_key, tid, force_refresh)
                    .await
                    .unwrap_or_default();
        }

        if override_mode == "tmdb_episode_group" {
            let gid = override_rec
                .map(|o| o.episode_group_id.as_str())
                .unwrap_or("");
            if !gid.is_empty() {
                if let Ok(Some(det)) = fetch_episode_group_detail_cached(
                    &coord.db,
                    &http,
                    api_key,
                    gid,
                    series_ended,
                    force_refresh,
                )
                .await
                {
                    selected_grouping = SelectedGrouping::TmdbEpisodeGroup {
                        id: det.id.clone(),
                        name: det.name.clone(),
                    };
                    selected_group_detail = Some(det);
                }
            }
        } else if override_mode == "auto" && !available_groups.is_empty() {
            let mut details = Vec::new();
            for brief in available_groups.iter().take(4) {
                if let Ok(Some(det)) = fetch_episode_group_detail_cached(
                    &coord.db,
                    &http,
                    api_key,
                    &brief.id,
                    series_ended,
                    force_refresh,
                )
                .await
                {
                    details.push(det);
                }
            }
            selected_grouping = select_best_tmdb_grouping(&local_season_max, tv, &details);
            if let SelectedGrouping::TmdbEpisodeGroup { ref id, .. } = selected_grouping {
                selected_group_detail = details.into_iter().find(|d| &d.id == id);
            }
        }
    }

    let mut bangumi_id = override_rec.and_then(|o| o.bangumi_id);
    let mut bangumi_detail = None;
    let should_try_bgm = bangumi_enabled
        && ((!entry.is_movie && override_mode == "bangumi")
            || (fetch_episode_details
                && tv_summary.is_none()
                && movie_summary.is_none()
                && (entry.is_movie || is_likely_anime(entry, tv_summary.as_ref()))));
    if should_try_bgm {
        if bangumi_id.is_none() {
            bangumi_id =
                search_anime_cached(&coord.db, &http, &entry.title, entry.year, force_refresh)
                    .await
                    .ok()
                    .flatten();
        }
        if let Some(bid) = bangumi_id {
            bangumi_detail =
                fetch_subject_and_episodes_cached(&coord.db, &http, bid, force_refresh)
                    .await
                    .ok()
                    .flatten();
            if let Some(ref bd) = bangumi_detail {
                if override_mode == "bangumi" || tv_summary.is_none() {
                    selected_grouping = SelectedGrouping::Bangumi {
                        id: bd.id,
                        name: if bd.name_cn.is_empty() {
                            bd.name.clone()
                        } else {
                            bd.name_cn.clone()
                        },
                    };
                }
            }
        }
    }

    let today = today_ymd();
    let mut seasons = Vec::with_capacity(entry.seasons.len());
    for (&sn, bucket) in &entry.seasons {
        let (official_eps, fallback_cnt): (Option<Vec<TmdbEpisodeInfo>>, u32) =
            match &selected_grouping {
                SelectedGrouping::TmdbEpisodeGroup { .. } => {
                    if let Some(ref gd) = selected_group_detail {
                        let matched = gd.groups.iter().find(|g| g.order == sn);
                        (
                            matched.map(|g| g.episodes.clone()),
                            matched.map(|g| g.episodes.len() as u32).unwrap_or(0),
                        )
                    } else {
                        (None, 0)
                    }
                }
                SelectedGrouping::Bangumi { .. } => {
                    if let Some(ref bd) = bangumi_detail {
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
                SelectedGrouping::TmdbDefault => {
                    let brief_cnt = tv_summary
                        .as_ref()
                        .and_then(|tv| tv.seasons.iter().find(|s| s.season_number == sn))
                        .map(|s| s.episode_count)
                        .unwrap_or(0);
                    let eps = if fetch_episode_details {
                        if let Some(tid) = tmdb_id {
                            fetch_tv_season_cached(
                                &coord.db,
                                &http,
                                api_key,
                                tid,
                                sn,
                                series_ended,
                                force_refresh,
                            )
                            .await
                            .ok()
                            .flatten()
                        } else {
                            None
                        }
                    } else {
                        None
                    };
                    (eps, brief_cnt)
                }
                SelectedGrouping::LocalOnly => (None, 0),
            };
        seasons.push(build_season_detail(
            bucket,
            official_eps.as_deref(),
            fallback_cnt,
            series_ended,
            &today,
        ));
    }

    let any_season_ended = seasons
        .iter()
        .any(|s| s.season_number > 0 && s.season_ended);
    let non_special_seasons: Vec<&SeasonCatalogDetail> =
        seasons.iter().filter(|s| s.season_number > 0).collect();
    let active_seasons = if non_special_seasons.is_empty() {
        seasons.iter().collect::<Vec<_>>()
    } else {
        non_special_seasons
    };
    let expected_episodes: u32 = active_seasons.iter().map(|s| s.expected_episodes).sum();
    let aired_episodes: u32 = active_seasons.iter().map(|s| s.aired_episodes).sum();
    let present_episodes: usize = active_seasons
        .iter()
        .map(|s| {
            s.versions
                .iter()
                .map(|v| v.present_count)
                .max()
                .unwrap_or(0)
        })
        .sum();
    let version_count = active_seasons
        .iter()
        .map(|s| s.versions.len())
        .max()
        .unwrap_or(0);
    let ready_for_archive = if entry.is_movie {
        true
    } else {
        active_seasons
            .iter()
            .any(|s| s.season_ended && s.versions.iter().any(|v| v.complete))
    };

    let (grouping_mode, grouping_label, selected_episode_group_id) = match &selected_grouping {
        SelectedGrouping::LocalOnly => ("local".to_string(), "本地解析".to_string(), String::new()),
        SelectedGrouping::TmdbDefault => (
            "tmdb_default".to_string(),
            "TMDB 默认季".to_string(),
            String::new(),
        ),
        SelectedGrouping::TmdbEpisodeGroup { id, name } => (
            "tmdb_episode_group".to_string(),
            format!("剧集组: {}", name),
            id.clone(),
        ),
        SelectedGrouping::Bangumi { .. } => (
            "bangumi".to_string(),
            "Bangumi 番剧".to_string(),
            String::new(),
        ),
    };

    let poster_url = build_catalog_poster_url(entry, tmdb_id, bangumi_id);
    let movie_versions = if entry.is_movie {
        build_movie_version_rows(entry)
    } else {
        Vec::new()
    };
    let effective_version_count = if entry.is_movie {
        movie_versions.len()
    } else {
        version_count
    };

    let display_title = tv_summary
        .as_ref()
        .map(|t| t.name.trim())
        .filter(|s| !s.is_empty())
        .or_else(|| {
            movie_summary
                .as_ref()
                .map(|m| m.title.trim())
                .filter(|s| !s.is_empty())
        })
        .or_else(|| {
            bangumi_detail
                .as_ref()
                .map(|b| {
                    if b.name_cn.trim().is_empty() {
                        b.name.trim()
                    } else {
                        b.name_cn.trim()
                    }
                })
                .filter(|s| !s.is_empty())
        })
        .map(str::to_string)
        .unwrap_or_else(|| entry.title.clone());
    let original_title = tv_summary
        .as_ref()
        .map(|t| t.original_name.trim())
        .filter(|s| !s.is_empty())
        .or_else(|| {
            movie_summary
                .as_ref()
                .map(|m| m.original_title.trim())
                .filter(|s| !s.is_empty())
        })
        .map(str::to_string)
        .unwrap_or_else(|| entry.original_title.clone());
    let status = if entry.is_movie {
        movie_summary
            .as_ref()
            .map(|m| m.status.clone())
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| "Released".to_string())
    } else {
        tv_summary
            .as_ref()
            .map(|t| t.status.clone())
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| entry.nfo_status.clone())
    };
    let overview = tv_summary
        .as_ref()
        .map(|t| t.overview.clone())
        .filter(|s| !s.trim().is_empty())
        .or_else(|| {
            movie_summary
                .as_ref()
                .map(|m| m.overview.clone())
                .filter(|s| !s.trim().is_empty())
        })
        .unwrap_or_else(|| entry.nfo_plot.clone());

    let seasons_brief = seasons
        .iter()
        .map(|s| SeasonBriefSummary {
            season_number: s.season_number,
            season_name: s.season_name.clone(),
            folder_id: s.folder_id.clone(),
            folder_name: s.folder_name.clone(),
            present_episodes: s
                .versions
                .iter()
                .map(|v| v.present_count)
                .max()
                .unwrap_or(0),
            expected_episodes: s.expected_episodes,
            aired_episodes: s.aired_episodes,
            season_ended: s.season_ended,
            version_count: s.versions.len(),
        })
        .collect();

    let card = MediaCatalogCard {
        series_key: entry.series_key.clone(),
        task_id: entry.task_id.clone(),
        drive_id: entry.drive_id.clone(),
        folder_id: entry.folder_id.clone(),
        folder_name: entry.folder_name.clone(),
        rel_path: entry.rel_path.clone(),
        cloud_path: entry.cloud_path.clone(),
        title: display_title,
        original_title,
        year: entry.year,
        media_kind: if entry.is_movie {
            "movie".to_string()
        } else {
            "tv".to_string()
        },
        tmdb_id,
        bangumi_id,
        status,
        series_ended,
        any_season_ended,
        grouping_mode,
        grouping_label,
        poster_url,
        has_local_poster: entry.has_local_poster,
        season_count: seasons.len(),
        version_count: effective_version_count,
        present_episodes,
        expected_episodes,
        aired_episodes,
        ready_for_archive,
        latest_modified_at: entry.latest_modified_at,
        total_video_files: entry.total_video_files,
        seasons_brief,
    };

    MediaCatalogEntryDetail {
        card,
        overview,
        available_episode_groups: available_groups,
        selected_episode_group_id,
        seasons,
        movie_versions,
        has_tmdb_key,
        bangumi_enabled,
    }
}

fn build_catalog_poster_url(
    entry: &ScannedMediaEntry,
    tmdb_id: Option<i64>,
    bangumi_id: Option<i64>,
) -> String {
    if entry.rel_path.is_empty() && tmdb_id.is_none() && entry.title.trim().is_empty() {
        return String::new();
    }
    let enc_task: String = url::form_urlencoded::byte_serialize(entry.task_id.as_bytes()).collect();
    let enc_rel: String = url::form_urlencoded::byte_serialize(entry.rel_path.as_bytes()).collect();
    let mut q = format!(
        "/api/media-catalog/poster?task_id={}&rel_path={}&media_kind={}",
        enc_task,
        enc_rel,
        if entry.is_movie { "movie" } else { "tv" }
    );
    if !entry.title.trim().is_empty() {
        let enc_title: String =
            url::form_urlencoded::byte_serialize(entry.title.trim().as_bytes()).collect();
        q.push_str(&format!("&title={}", enc_title));
    }
    if let Some(y) = entry.year {
        q.push_str(&format!("&year={}", y));
    }
    if let Some(tid) = tmdb_id {
        q.push_str(&format!("&tmdb_id={}", tid));
    }
    if let Some(bid) = bangumi_id {
        q.push_str(&format!("&bangumi_id={}", bid));
    }
    q
}

fn build_movie_version_rows(entry: &ScannedMediaEntry) -> Vec<VersionProgressRow> {
    let mut grouped: BTreeMap<String, Vec<&super::parser::ParsedEpisodeFile>> = BTreeMap::new();
    for mv in &entry.movie_versions {
        let vkey = build_version_key(&mv.release_group, &mv.quality);
        grouped.entry(vkey).or_default().push(mv);
    }
    let mut out = Vec::with_capacity(grouped.len());
    for (vkey, files) in grouped {
        let first = files[0];
        let mut file_ids = Vec::new();
        let mut latest_modified_at = 0i64;
        let mut cells = Vec::new();
        for (idx, f) in files.iter().enumerate() {
            if !f.file_id.is_empty() && !file_ids.contains(&f.file_id) {
                file_ids.push(f.file_id.clone());
            }
            latest_modified_at = latest_modified_at.max(f.modified_time);
            cells.push(VersionEpisodeCell {
                episode: (idx as u32) + 1,
                state: EpisodeCellState::Present,
                file_id: f.file_id.clone(),
                file_name: f.file_name.clone(),
                file_size: f.file_size,
                air_date: String::new(),
                ep_title: f.file_name.clone(),
            });
        }
        out.push(VersionProgressRow {
            version_key: vkey,
            release_group: first.release_group.clone(),
            quality: first.quality.clone(),
            language: first.language.clone(),
            present_count: files.len(),
            expected_count: files.len(),
            aired_count: files.len(),
            complete: true,
            latest_modified_at,
            file_ids,
            cells,
        });
    }
    out
}

fn read_map_cached_json<T: DeserializeOwned>(
    cache_map: &HashMap<String, MediaMetaCacheRecord>,
    key: &str,
) -> Option<T> {
    let rec = cache_map.get(key)?;
    serde_json::from_str::<T>(&rec.payload_json).ok()
}

#[allow(clippy::too_many_lines)]
pub(super) fn build_card_from_cached_meta(
    entry: &ScannedMediaEntry,
    override_rec: Option<&MediaSeriesOverrideRecord>,
    cache_map: &HashMap<String, MediaMetaCacheRecord>,
    has_tmdb_key: bool,
    bangumi_enabled: bool,
    today: &str,
) -> (MediaCatalogCard, bool) {
    let mut tmdb_id = override_rec.and_then(|o| o.tmdb_id).or(entry.tmdb_id);
    let mut needs_remote_enrich = false;

    if tmdb_id.is_none() && has_tmdb_key {
        let clean = entry.title.trim().to_ascii_lowercase();
        if !clean.is_empty() {
            let search_key = format!(
                "tmdb:search:{}:{}:{}",
                if entry.is_movie { "movie" } else { "tv" },
                clean,
                entry.year.map(|y| y.to_string()).unwrap_or_default()
            );
            if let Some(found) = read_map_cached_json::<Option<i64>>(cache_map, &search_key) {
                tmdb_id = found;
            } else {
                needs_remote_enrich = true;
            }
        }
    }

    let movie_summary = if let (Some(tid), true) = (tmdb_id, has_tmdb_key && entry.is_movie) {
        let key = format!("tmdb:movie:{}", tid);
        let hit = read_map_cached_json::<TmdbMovieSummary>(cache_map, &key);
        if hit.is_none() {
            needs_remote_enrich = true;
        }
        hit
    } else {
        None
    };

    let tv_summary = if let (Some(tid), true) = (tmdb_id, has_tmdb_key && !entry.is_movie) {
        let key = format!("tmdb:tv:{}", tid);
        let hit = read_map_cached_json::<TmdbTvSummary>(cache_map, &key);
        if hit.is_none() {
            needs_remote_enrich = true;
        }
        hit
    } else {
        None
    };

    let mut selected_group_detail: Option<TmdbEpisodeGroupDetail> = None;
    let mut selected_grouping = if tv_summary.is_some() {
        SelectedGrouping::TmdbDefault
    } else {
        SelectedGrouping::LocalOnly
    };

    let local_season_max: BTreeMap<u32, u32> = entry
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
        .collect();

    let series_ended = tv_summary
        .as_ref()
        .map(|t| is_tmdb_series_ended(&t.status))
        .unwrap_or_else(|| is_tmdb_series_ended(&entry.nfo_status));

    let override_mode = override_rec
        .map(|o| o.grouping_mode.as_str())
        .unwrap_or("auto");

    if let (Some(tid), Some(tv)) = (tmdb_id, tv_summary.as_ref()) {
        if override_mode == "tmdb_episode_group" {
            let gid = override_rec
                .map(|o| o.episode_group_id.as_str())
                .unwrap_or("");
            if !gid.is_empty() {
                if let Some(det) = read_map_cached_json::<TmdbEpisodeGroupDetail>(
                    cache_map,
                    &format!("tmdb:eg:{}", gid),
                ) {
                    selected_grouping = SelectedGrouping::TmdbEpisodeGroup {
                        id: det.id.clone(),
                        name: det.name.clone(),
                    };
                    selected_group_detail = Some(det);
                } else {
                    needs_remote_enrich = true;
                }
            }
        } else if override_mode == "auto" {
            let mismatch = !local_season_max.iter().all(|(&sn, &mx)| {
                sn == 0
                    || tv
                        .seasons
                        .iter()
                        .find(|s| s.season_number == sn)
                        .is_some_and(|s| s.episode_count > 0 && mx <= s.episode_count)
            });
            if mismatch {
                let eg_list_key = format!("tmdb:tv:{}:eg_list", tid);
                if let Some(groups) =
                    read_map_cached_json::<Vec<TmdbEpisodeGroupBrief>>(cache_map, &eg_list_key)
                {
                    let mut details = Vec::new();
                    for brief in groups.iter().take(4) {
                        if let Some(det) = read_map_cached_json::<TmdbEpisodeGroupDetail>(
                            cache_map,
                            &format!("tmdb:eg:{}", brief.id),
                        ) {
                            details.push(det);
                        }
                    }
                    if !details.is_empty() {
                        selected_grouping =
                            select_best_tmdb_grouping(&local_season_max, tv, &details);
                        if let SelectedGrouping::TmdbEpisodeGroup { ref id, .. } = selected_grouping
                        {
                            selected_group_detail = details.into_iter().find(|d| &d.id == id);
                        }
                    } else if !groups.is_empty() {
                        needs_remote_enrich = true;
                    }
                } else {
                    needs_remote_enrich = true;
                }
            }
        }
    }

    let mut bangumi_id = override_rec.and_then(|o| o.bangumi_id);
    let mut bangumi_detail: Option<BangumiSubjectDetail> = None;
    if bangumi_enabled && !entry.is_movie && override_mode == "bangumi" {
        if bangumi_id.is_none() {
            let clean = entry.title.trim().to_ascii_lowercase();
            let key = format!(
                "bgm:search:{}:{}",
                clean,
                entry.year.map(|y| y.to_string()).unwrap_or_default()
            );
            if let Some(found) = read_map_cached_json::<Option<i64>>(cache_map, &key) {
                bangumi_id = found;
            } else {
                needs_remote_enrich = true;
            }
        }
        if let Some(bid) = bangumi_id {
            if let Some(bd) = read_map_cached_json::<BangumiSubjectDetail>(
                cache_map,
                &format!("bgm:subject:{}", bid),
            ) {
                selected_grouping = SelectedGrouping::Bangumi {
                    id: bd.id,
                    name: if bd.name_cn.is_empty() {
                        bd.name.clone()
                    } else {
                        bd.name_cn.clone()
                    },
                };
                bangumi_detail = Some(bd);
            } else {
                needs_remote_enrich = true;
            }
        }
    }

    let mut seasons = Vec::with_capacity(entry.seasons.len());
    for (&sn, bucket) in &entry.seasons {
        let (official_eps, fallback_cnt): (Option<Vec<TmdbEpisodeInfo>>, u32) =
            match &selected_grouping {
                SelectedGrouping::TmdbEpisodeGroup { .. } => {
                    if let Some(ref gd) = selected_group_detail {
                        let matched = gd.groups.iter().find(|g| g.order == sn);
                        (
                            matched.map(|g| g.episodes.clone()),
                            matched.map(|g| g.episodes.len() as u32).unwrap_or(0),
                        )
                    } else {
                        (None, 0)
                    }
                }
                SelectedGrouping::Bangumi { .. } => {
                    if let Some(ref bd) = bangumi_detail {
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
                SelectedGrouping::TmdbDefault => {
                    let brief_cnt = tv_summary
                        .as_ref()
                        .and_then(|tv| tv.seasons.iter().find(|s| s.season_number == sn))
                        .map(|s| s.episode_count)
                        .unwrap_or(0);
                    let cached_eps = tmdb_id.and_then(|tid| {
                        read_map_cached_json::<Vec<TmdbEpisodeInfo>>(
                            cache_map,
                            &format!("tmdb:tv:{}:s:{}", tid, sn),
                        )
                    });
                    (cached_eps, brief_cnt)
                }
                SelectedGrouping::LocalOnly => (None, 0),
            };
        seasons.push(build_season_detail(
            bucket,
            official_eps.as_deref(),
            fallback_cnt,
            series_ended,
            today,
        ));
    }

    let any_season_ended = seasons
        .iter()
        .any(|s| s.season_number > 0 && s.season_ended);
    let non_special_seasons: Vec<&SeasonCatalogDetail> =
        seasons.iter().filter(|s| s.season_number > 0).collect();
    let active_seasons = if non_special_seasons.is_empty() {
        seasons.iter().collect::<Vec<_>>()
    } else {
        non_special_seasons
    };
    let expected_episodes: u32 = active_seasons.iter().map(|s| s.expected_episodes).sum();
    let aired_episodes: u32 = active_seasons.iter().map(|s| s.aired_episodes).sum();
    let present_episodes: usize = active_seasons
        .iter()
        .map(|s| {
            s.versions
                .iter()
                .map(|v| v.present_count)
                .max()
                .unwrap_or(0)
        })
        .sum();
    let version_count = active_seasons
        .iter()
        .map(|s| s.versions.len())
        .max()
        .unwrap_or(0);
    let ready_for_archive = if entry.is_movie {
        true
    } else {
        active_seasons
            .iter()
            .any(|s| s.season_ended && s.versions.iter().any(|v| v.complete))
    };

    let (grouping_mode, grouping_label) = match &selected_grouping {
        SelectedGrouping::LocalOnly => ("local".to_string(), "本地解析".to_string()),
        SelectedGrouping::TmdbDefault => ("tmdb_default".to_string(), "TMDB 默认季".to_string()),
        SelectedGrouping::TmdbEpisodeGroup { name, .. } => (
            "tmdb_episode_group".to_string(),
            format!("剧集组: {}", name),
        ),
        SelectedGrouping::Bangumi { .. } => ("bangumi".to_string(), "Bangumi 番剧".to_string()),
    };

    let poster_url = build_catalog_poster_url(entry, tmdb_id, bangumi_id);
    let effective_version_count = if entry.is_movie {
        build_movie_version_rows(entry).len()
    } else {
        version_count
    };

    let display_title = tv_summary
        .as_ref()
        .map(|t| t.name.trim())
        .filter(|s| !s.is_empty())
        .or_else(|| {
            movie_summary
                .as_ref()
                .map(|m| m.title.trim())
                .filter(|s| !s.is_empty())
        })
        .map(str::to_string)
        .unwrap_or_else(|| entry.title.clone());
    let original_title = tv_summary
        .as_ref()
        .map(|t| t.original_name.trim())
        .filter(|s| !s.is_empty())
        .or_else(|| {
            movie_summary
                .as_ref()
                .map(|m| m.original_title.trim())
                .filter(|s| !s.is_empty())
        })
        .map(str::to_string)
        .unwrap_or_else(|| entry.original_title.clone());
    let status = if entry.is_movie {
        movie_summary
            .as_ref()
            .map(|m| m.status.clone())
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| "Released".to_string())
    } else {
        tv_summary
            .as_ref()
            .map(|t| t.status.clone())
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| entry.nfo_status.clone())
    };

    let seasons_brief = seasons
        .iter()
        .map(|s| SeasonBriefSummary {
            season_number: s.season_number,
            season_name: s.season_name.clone(),
            folder_id: s.folder_id.clone(),
            folder_name: s.folder_name.clone(),
            present_episodes: s
                .versions
                .iter()
                .map(|v| v.present_count)
                .max()
                .unwrap_or(0),
            expected_episodes: s.expected_episodes,
            aired_episodes: s.aired_episodes,
            season_ended: s.season_ended,
            version_count: s.versions.len(),
        })
        .collect();

    let card = MediaCatalogCard {
        series_key: entry.series_key.clone(),
        task_id: entry.task_id.clone(),
        drive_id: entry.drive_id.clone(),
        folder_id: entry.folder_id.clone(),
        folder_name: entry.folder_name.clone(),
        rel_path: entry.rel_path.clone(),
        cloud_path: entry.cloud_path.clone(),
        title: display_title,
        original_title,
        year: entry.year,
        media_kind: if entry.is_movie {
            "movie".to_string()
        } else {
            "tv".to_string()
        },
        tmdb_id,
        bangumi_id,
        status,
        series_ended,
        any_season_ended,
        grouping_mode,
        grouping_label,
        poster_url,
        has_local_poster: entry.has_local_poster,
        season_count: seasons.len(),
        version_count: effective_version_count,
        present_episodes,
        expected_episodes,
        aired_episodes,
        ready_for_archive,
        latest_modified_at: entry.latest_modified_at,
        total_video_files: entry.total_video_files,
        seasons_brief,
    };
    (card, needs_remote_enrich)
}
