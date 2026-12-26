use super::assembly::{assemble_catalog_card, CardAssemblyContext};
use super::season::{
    build_season_detail, resolve_bangumi_season_episodes, resolve_non_default_season_episodes,
};
use super::selection::{
    is_likely_anime, local_season_max_episodes, select_best_tmdb_grouping,
    tmdb_default_seasons_fit, SelectedGrouping,
};
use crate::integrations::media_meta::{
    build_bangumi_search_cache_key, is_tmdb_series_ended, BangumiSubjectDetail,
    TmdbEpisodeGroupBrief, TmdbEpisodeGroupDetail, TmdbEpisodeInfo, TmdbMovieSummary,
    TmdbTvSummary,
};
use crate::media_catalog::parser::build_version_key;
use crate::media_catalog::scanner::ScannedMediaEntry;
use crate::media_catalog::types::{MediaCatalogCard, SeasonCatalogDetail};
use crate::models::{MediaMetaCacheRecord, MediaSeriesOverrideRecord};
use serde::de::DeserializeOwned;
use std::collections::{BTreeMap, HashMap, HashSet};

struct CachedTmdbMeta {
    tmdb_id: Option<i64>,
    movie_summary: Option<TmdbMovieSummary>,
    tv_summary: Option<TmdbTvSummary>,
}

struct CachedGroupingResolution {
    selected_grouping: SelectedGrouping,
    selected_group_detail: Option<TmdbEpisodeGroupDetail>,
}

fn read_map_cached_json<T: DeserializeOwned>(
    cache_map: &HashMap<String, MediaMetaCacheRecord>,
    key: &str,
) -> Option<T> {
    let rec = cache_map.get(key)?;
    serde_json::from_str::<T>(&rec.payload_json).ok()
}

fn resolve_cached_tmdb_meta(
    entry: &ScannedMediaEntry,
    override_rec: Option<&MediaSeriesOverrideRecord>,
    cache_map: &HashMap<String, MediaMetaCacheRecord>,
    has_tmdb_key: bool,
    needs_remote_enrich: &mut bool,
) -> CachedTmdbMeta {
    let mut tmdb_id = override_rec.and_then(|o| o.tmdb_id).or(entry.tmdb_id);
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
                *needs_remote_enrich = true;
            }
        }
    }

    let movie_summary = if let (Some(tid), true) = (tmdb_id, has_tmdb_key && entry.is_movie) {
        let key = format!("tmdb:movie:{}", tid);
        let hit = read_map_cached_json::<TmdbMovieSummary>(cache_map, &key);
        if hit.is_none() {
            *needs_remote_enrich = true;
        }
        hit
    } else {
        None
    };

    let tv_summary = if let (Some(tid), true) = (tmdb_id, has_tmdb_key && !entry.is_movie) {
        let key = format!("tmdb:tv:{}", tid);
        let hit = read_map_cached_json::<TmdbTvSummary>(cache_map, &key);
        if hit.is_none() {
            *needs_remote_enrich = true;
        }
        hit
    } else {
        None
    };

    CachedTmdbMeta {
        tmdb_id,
        movie_summary,
        tv_summary,
    }
}

fn resolve_cached_tmdb_grouping(
    tmdb_id: i64,
    tv: &TmdbTvSummary,
    local_season_max: &BTreeMap<u32, u32>,
    override_rec: Option<&MediaSeriesOverrideRecord>,
    cache_map: &HashMap<String, MediaMetaCacheRecord>,
    needs_remote_enrich: &mut bool,
) -> CachedGroupingResolution {
    let override_mode = override_rec
        .map(|o| o.grouping_mode.as_str())
        .unwrap_or("auto");
    let mut selected_grouping = SelectedGrouping::TmdbDefault;
    let mut selected_group_detail = None;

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
                *needs_remote_enrich = true;
            }
        }
    } else if override_mode == "auto" && !tmdb_default_seasons_fit(local_season_max, tv) {
        let eg_list_key = format!("tmdb:tv:{}:eg_list", tmdb_id);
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
                selected_grouping = select_best_tmdb_grouping(local_season_max, tv, &details);
                if let SelectedGrouping::TmdbEpisodeGroup { ref id, .. } = selected_grouping {
                    selected_group_detail = details.into_iter().find(|d| &d.id == id);
                }
            } else if !groups.is_empty() {
                *needs_remote_enrich = true;
            }
        } else {
            *needs_remote_enrich = true;
        }
    }

    CachedGroupingResolution {
        selected_grouping,
        selected_group_detail,
    }
}

fn resolve_cached_bangumi_meta(
    entry: &ScannedMediaEntry,
    override_rec: Option<&MediaSeriesOverrideRecord>,
    cache_map: &HashMap<String, MediaMetaCacheRecord>,
    has_tmdb_key: bool,
    bangumi_enabled: bool,
    selected_grouping: &mut SelectedGrouping,
    needs_remote_enrich: &mut bool,
) -> (Option<i64>, BTreeMap<u32, BangumiSubjectDetail>) {
    let override_mode = override_rec
        .map(|o| o.grouping_mode.as_str())
        .unwrap_or("auto");
    let mut bangumi_id = override_rec.and_then(|o| o.bangumi_id);
    let mut bangumi_seasons: BTreeMap<u32, BangumiSubjectDetail> = BTreeMap::new();

    let auto_anime_fallback = override_mode == "auto"
        && !has_tmdb_key
        && matches!(selected_grouping, SelectedGrouping::LocalOnly)
        && is_likely_anime(entry, None);
    let should_use_bgm =
        bangumi_enabled && !entry.is_movie && (override_mode == "bangumi" || auto_anime_fallback);

    if should_use_bgm {
        if bangumi_id.is_none() {
            let key_v2 =
                build_bangumi_search_cache_key(&entry.title, &entry.original_title, entry.year);
            let legacy_key = format!(
                "bgm:search:{}:{}",
                entry.title.trim().to_ascii_lowercase(),
                entry.year.map(|y| y.to_string()).unwrap_or_default()
            );
            if let Some(found) = read_map_cached_json::<Option<i64>>(cache_map, &key_v2) {
                bangumi_id = found;
            } else if let Some(found) =
                read_map_cached_json::<Option<i64>>(cache_map, &legacy_key).filter(|v| v.is_some())
            {
                bangumi_id = found;
            } else {
                *needs_remote_enrich = true;
            }
        }
        if let Some(bid) = bangumi_id {
            if let Some(bd) = read_map_cached_json::<BangumiSubjectDetail>(
                cache_map,
                &format!("bgm:subject:{}", bid),
            ) {
                *selected_grouping = SelectedGrouping::Bangumi {
                    id: bd.id,
                    name: if bd.name_cn.is_empty() {
                        bd.name.clone()
                    } else {
                        bd.name_cn.clone()
                    },
                };
                bangumi_seasons.insert(1, bd);

                // Walk cached sequel relations for multi-season entries.
                let max_sn = entry
                    .seasons
                    .keys()
                    .copied()
                    .filter(|&sn| sn > 0)
                    .max()
                    .unwrap_or(1)
                    .min(8);
                let mut cur_id = bid;
                let mut visited = HashSet::from([bid]);
                for sn in 2..=max_sn {
                    let rel_key = format!("bgm:rel:{}", cur_id);
                    let Some(next_opt) = read_map_cached_json::<Option<i64>>(cache_map, &rel_key)
                    else {
                        *needs_remote_enrich = true;
                        break;
                    };
                    let Some(next_id) = next_opt.filter(|id| *id > 0 && visited.insert(*id)) else {
                        break;
                    };
                    if let Some(next_detail) = read_map_cached_json::<BangumiSubjectDetail>(
                        cache_map,
                        &format!("bgm:subject:{}", next_id),
                    ) {
                        bangumi_seasons.insert(sn, next_detail);
                        cur_id = next_id;
                    } else {
                        *needs_remote_enrich = true;
                        break;
                    }
                }
            } else {
                *needs_remote_enrich = true;
            }
        }
    }

    (bangumi_id, bangumi_seasons)
}

fn build_cached_seasons(
    entry: &ScannedMediaEntry,
    tmdb_meta: &CachedTmdbMeta,
    grouping: &CachedGroupingResolution,
    bangumi_seasons: &BTreeMap<u32, BangumiSubjectDetail>,
    cache_map: &HashMap<String, MediaMetaCacheRecord>,
    series_ended: bool,
    today: &str,
) -> Vec<SeasonCatalogDetail> {
    let mut seasons = Vec::with_capacity(entry.seasons.len());
    for (&sn, bucket) in &entry.seasons {
        let (official_eps, fallback_cnt): (Option<Vec<TmdbEpisodeInfo>>, u32) =
            match &grouping.selected_grouping {
                SelectedGrouping::TmdbDefault => {
                    let brief_cnt = tmdb_meta
                        .tv_summary
                        .as_ref()
                        .and_then(|tv| tv.seasons.iter().find(|s| s.season_number == sn))
                        .map(|s| s.episode_count)
                        .unwrap_or(0);
                    let cached_eps = tmdb_meta.tmdb_id.and_then(|tid| {
                        read_map_cached_json::<Vec<TmdbEpisodeInfo>>(
                            cache_map,
                            &format!("tmdb:tv:{}:s:{}", tid, sn),
                        )
                    });
                    (cached_eps, brief_cnt)
                }
                SelectedGrouping::Bangumi { .. } => {
                    resolve_bangumi_season_episodes(bangumi_seasons, sn)
                }
                _ => resolve_non_default_season_episodes(
                    &grouping.selected_grouping,
                    grouping.selected_group_detail.as_ref(),
                    None,
                    sn,
                ),
            };
        seasons.push(build_season_detail(
            bucket,
            official_eps.as_deref(),
            fallback_cnt,
            series_ended,
            today,
        ));
    }
    seasons
}

pub(crate) fn build_card_from_cached_meta(
    entry: &ScannedMediaEntry,
    override_rec: Option<&MediaSeriesOverrideRecord>,
    cache_map: &HashMap<String, MediaMetaCacheRecord>,
    has_tmdb_key: bool,
    bangumi_enabled: bool,
    today: &str,
) -> (MediaCatalogCard, bool) {
    let mut needs_remote_enrich = false;
    let tmdb_meta = resolve_cached_tmdb_meta(
        entry,
        override_rec,
        cache_map,
        has_tmdb_key,
        &mut needs_remote_enrich,
    );
    let local_season_max = local_season_max_episodes(entry);
    let series_ended = tmdb_meta
        .tv_summary
        .as_ref()
        .map(|t| is_tmdb_series_ended(&t.status))
        .unwrap_or_else(|| is_tmdb_series_ended(&entry.nfo_status));

    let mut grouping =
        if let (Some(tid), Some(tv)) = (tmdb_meta.tmdb_id, tmdb_meta.tv_summary.as_ref()) {
            resolve_cached_tmdb_grouping(
                tid,
                tv,
                &local_season_max,
                override_rec,
                cache_map,
                &mut needs_remote_enrich,
            )
        } else {
            CachedGroupingResolution {
                selected_grouping: SelectedGrouping::LocalOnly,
                selected_group_detail: None,
            }
        };

    let (bangumi_id, bangumi_seasons) = resolve_cached_bangumi_meta(
        entry,
        override_rec,
        cache_map,
        has_tmdb_key,
        bangumi_enabled,
        &mut grouping.selected_grouping,
        &mut needs_remote_enrich,
    );

    let seasons = build_cached_seasons(
        entry,
        &tmdb_meta,
        &grouping,
        &bangumi_seasons,
        cache_map,
        series_ended,
        today,
    );

    let movie_version_count = if entry.is_movie {
        entry
            .movie_versions
            .iter()
            .map(|mv| build_version_key(&mv.release_group, &mv.quality))
            .collect::<HashSet<_>>()
            .len()
    } else {
        0
    };
    let card = assemble_catalog_card(&CardAssemblyContext {
        entry,
        tmdb_id: tmdb_meta.tmdb_id,
        bangumi_id,
        movie_summary: tmdb_meta.movie_summary.as_ref(),
        tv_summary: tmdb_meta.tv_summary.as_ref(),
        bangumi_title_fallback: bangumi_seasons.get(&1),
        selected_grouping: &grouping.selected_grouping,
        series_ended,
        seasons: &seasons,
        movie_version_count,
    });

    (card, needs_remote_enrich)
}
