use super::assembly::{
    assemble_catalog_card, build_movie_version_rows, resolve_entry_overview, CardAssemblyContext,
};
use super::season::{
    build_season_detail, resolve_bangumi_season_episodes, resolve_non_default_season_episodes,
    today_ymd,
};
use super::selection::{
    is_likely_anime, local_season_max_episodes, prioritize_episode_groups,
    select_best_tmdb_grouping, should_probe_tmdb_episode_groups, SelectedGrouping,
};
use crate::engine::SyncCoordinator;
use crate::integrations::media_meta::{
    fetch_episode_group_detail_cached, fetch_movie_details_cached,
    fetch_subject_and_episodes_cached, fetch_tv_details_cached, fetch_tv_episode_groups_cached,
    fetch_tv_season_cached, is_tmdb_series_ended, resolve_bangumi_season_subjects_cached,
    search_anime_with_hints_cached, search_movie_cached, search_tv_cached, BangumiSubjectDetail,
    TmdbEpisodeGroupBrief, TmdbEpisodeGroupDetail, TmdbEpisodeInfo, TmdbMovieSummary,
    TmdbTvSummary,
};
use crate::media_catalog::scanner::ScannedMediaEntry;
use crate::media_catalog::types::{MediaCatalogEntryDetail, SeasonCatalogDetail};
use crate::models::{resolve_effective_tmdb_api_key, AppConfig, MediaSeriesOverrideRecord};
use std::collections::BTreeMap;

struct EnrichClient<'a> {
    coord: &'a SyncCoordinator,
    http: &'a reqwest::Client,
    api_key: &'a str,
    force_refresh: bool,
}

struct RemoteTmdbMeta {
    tmdb_id: Option<i64>,
    movie_summary: Option<TmdbMovieSummary>,
    tv_summary: Option<TmdbTvSummary>,
}

struct RemoteGroupingResolution {
    available_groups: Vec<TmdbEpisodeGroupBrief>,
    selected_group_detail: Option<TmdbEpisodeGroupDetail>,
    selected_grouping: SelectedGrouping,
}

async fn resolve_remote_tmdb_meta(
    client: &EnrichClient<'_>,
    entry: &ScannedMediaEntry,
    override_rec: Option<&MediaSeriesOverrideRecord>,
    has_tmdb_key: bool,
) -> RemoteTmdbMeta {
    let mut tmdb_id = override_rec.and_then(|o| o.tmdb_id).or(entry.tmdb_id);
    if tmdb_id.is_none() && has_tmdb_key {
        tmdb_id = if entry.is_movie {
            search_movie_cached(
                &client.coord.db,
                client.http,
                client.api_key,
                &entry.title,
                entry.year,
                client.force_refresh,
            )
            .await
            .ok()
            .flatten()
        } else {
            search_tv_cached(
                &client.coord.db,
                client.http,
                client.api_key,
                &entry.title,
                entry.year,
                client.force_refresh,
            )
            .await
            .ok()
            .flatten()
        };
    }

    let movie_summary = if let (Some(tid), true) = (tmdb_id, has_tmdb_key && entry.is_movie) {
        fetch_movie_details_cached(
            &client.coord.db,
            client.http,
            client.api_key,
            tid,
            client.force_refresh,
        )
        .await
        .ok()
        .flatten()
    } else {
        None
    };

    let tv_summary = if let (Some(tid), true) = (tmdb_id, has_tmdb_key && !entry.is_movie) {
        fetch_tv_details_cached(
            &client.coord.db,
            client.http,
            client.api_key,
            tid,
            client.force_refresh,
        )
        .await
        .ok()
        .flatten()
    } else {
        None
    };

    RemoteTmdbMeta {
        tmdb_id,
        movie_summary,
        tv_summary,
    }
}

async fn resolve_remote_tmdb_grouping(
    client: &EnrichClient<'_>,
    entry: &ScannedMediaEntry,
    tv: &TmdbTvSummary,
    local_season_max: &BTreeMap<u32, u32>,
    override_rec: Option<&MediaSeriesOverrideRecord>,
    series_ended: bool,
    fetch_episode_details: bool,
) -> RemoteGroupingResolution {
    let tmdb_id = tv.id;
    let override_mode = override_rec
        .map(|o| o.grouping_mode.as_str())
        .unwrap_or("auto");
    let mut available_groups = Vec::new();
    let mut selected_group_detail = None;
    let mut selected_grouping = SelectedGrouping::TmdbDefault;

    let needs_groups = fetch_episode_details
        || override_mode == "tmdb_episode_group"
        || should_probe_tmdb_episode_groups(entry, tv, local_season_max);

    if needs_groups {
        available_groups = fetch_tv_episode_groups_cached(
            &client.coord.db,
            client.http,
            client.api_key,
            tmdb_id,
            client.force_refresh,
        )
        .await
        .unwrap_or_default();
    }

    if override_mode == "tmdb_episode_group" {
        let gid = override_rec
            .map(|o| o.episode_group_id.as_str())
            .unwrap_or("");
        if !gid.is_empty() {
            if let Ok(Some(det)) = fetch_episode_group_detail_cached(
                &client.coord.db,
                client.http,
                client.api_key,
                gid,
                series_ended,
                client.force_refresh,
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
        for brief in prioritize_episode_groups(&available_groups, local_season_max) {
            if let Ok(Some(det)) = fetch_episode_group_detail_cached(
                &client.coord.db,
                client.http,
                client.api_key,
                &brief.id,
                series_ended,
                client.force_refresh,
            )
            .await
            {
                details.push(det);
            }
        }
        selected_grouping = select_best_tmdb_grouping(local_season_max, tv, &details);
        if let SelectedGrouping::TmdbEpisodeGroup { ref id, .. } = selected_grouping {
            selected_group_detail = details.into_iter().find(|d| &d.id == id);
        }
    }

    RemoteGroupingResolution {
        available_groups,
        selected_group_detail,
        selected_grouping,
    }
}

async fn resolve_remote_bangumi_fallback(
    client: &EnrichClient<'_>,
    entry: &ScannedMediaEntry,
    local_season_max: &BTreeMap<u32, u32>,
    override_rec: Option<&MediaSeriesOverrideRecord>,
    tmdb_meta: &RemoteTmdbMeta,
    bangumi_enabled: bool,
    selected_grouping: &mut SelectedGrouping,
) -> (Option<i64>, BTreeMap<u32, BangumiSubjectDetail>) {
    let override_mode = override_rec
        .map(|o| o.grouping_mode.as_str())
        .unwrap_or("auto");
    let mut bangumi_id = override_rec.and_then(|o| o.bangumi_id);
    let mut bangumi_seasons: BTreeMap<u32, BangumiSubjectDetail> = BTreeMap::new();
    let should_try_bgm = bangumi_enabled
        && ((!entry.is_movie && override_mode == "bangumi")
            || (tmdb_meta.tv_summary.is_none()
                && tmdb_meta.movie_summary.is_none()
                && (entry.is_movie || is_likely_anime(entry, tmdb_meta.tv_summary.as_ref()))));

    if should_try_bgm {
        if bangumi_id.is_none() {
            bangumi_id = search_anime_with_hints_cached(
                &client.coord.db,
                client.http,
                &entry.title,
                &entry.original_title,
                entry.year,
                client.force_refresh,
            )
            .await
            .ok()
            .flatten();
        }
        if let Some(bid) = bangumi_id {
            if let Ok(Some(bd)) = fetch_subject_and_episodes_cached(
                &client.coord.db,
                client.http,
                bid,
                client.force_refresh,
            )
            .await
            {
                if override_mode == "bangumi" || tmdb_meta.tv_summary.is_none() {
                    *selected_grouping = SelectedGrouping::Bangumi {
                        id: bd.id,
                        name: if bd.name_cn.is_empty() {
                            bd.name.clone()
                        } else {
                            bd.name_cn.clone()
                        },
                    };
                }
                if !entry.is_movie {
                    bangumi_seasons = resolve_bangumi_season_subjects_cached(
                        &client.coord.db,
                        client.http,
                        bd,
                        local_season_max,
                        client.force_refresh,
                    )
                    .await;
                } else {
                    bangumi_seasons.insert(1, bd);
                }
            }
        }
    }

    (bangumi_id, bangumi_seasons)
}

async fn build_enriched_seasons(
    client: &EnrichClient<'_>,
    entry: &ScannedMediaEntry,
    tmdb_meta: &RemoteTmdbMeta,
    grouping: &RemoteGroupingResolution,
    bangumi_seasons: &BTreeMap<u32, BangumiSubjectDetail>,
    series_ended: bool,
    fetch_episode_details: bool,
) -> Vec<SeasonCatalogDetail> {
    let today = today_ymd();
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
                    let eps = if (fetch_episode_details || sn > 0) && brief_cnt > 0 {
                        if let Some(tid) = tmdb_meta.tmdb_id {
                            fetch_tv_season_cached(
                                &client.coord.db,
                                client.http,
                                client.api_key,
                                tid,
                                sn,
                                series_ended,
                                client.force_refresh,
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
            &today,
        ));
    }
    seasons
}

pub(crate) async fn enrich_scanned_entry(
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
    let client = EnrichClient {
        coord,
        http: &http,
        api_key,
        force_refresh,
    };

    let tmdb_meta = resolve_remote_tmdb_meta(&client, entry, override_rec, has_tmdb_key).await;
    let local_season_max = local_season_max_episodes(entry);
    let series_ended = tmdb_meta
        .tv_summary
        .as_ref()
        .map(|t| is_tmdb_series_ended(&t.status))
        .unwrap_or_else(|| is_tmdb_series_ended(&entry.nfo_status));

    let mut grouping = if let Some(tv) = tmdb_meta.tv_summary.as_ref() {
        resolve_remote_tmdb_grouping(
            &client,
            entry,
            tv,
            &local_season_max,
            override_rec,
            series_ended,
            fetch_episode_details,
        )
        .await
    } else {
        RemoteGroupingResolution {
            available_groups: Vec::new(),
            selected_group_detail: None,
            selected_grouping: SelectedGrouping::LocalOnly,
        }
    };

    let (bangumi_id, bangumi_seasons) = resolve_remote_bangumi_fallback(
        &client,
        entry,
        &local_season_max,
        override_rec,
        &tmdb_meta,
        bangumi_enabled,
        &mut grouping.selected_grouping,
    )
    .await;

    let seasons = build_enriched_seasons(
        &client,
        entry,
        &tmdb_meta,
        &grouping,
        &bangumi_seasons,
        series_ended,
        fetch_episode_details,
    )
    .await;

    let movie_versions = if entry.is_movie {
        build_movie_version_rows(entry)
    } else {
        Vec::new()
    };
    let (_, _, selected_episode_group_id) = grouping.selected_grouping.mode_label_and_group_id();
    let overview = resolve_entry_overview(
        entry,
        tmdb_meta.tv_summary.as_ref(),
        tmdb_meta.movie_summary.as_ref(),
    );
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
        movie_version_count: movie_versions.len(),
    });

    let seasons_summary = seasons
        .iter()
        .filter(|s| s.season_number > 0)
        .map(|s| {
            format!(
                "S{}:{}/{}{}",
                s.season_number,
                s.aired_episodes,
                s.expected_episodes,
                if s.season_ended { "✓" } else { "" }
            )
        })
        .collect::<Vec<_>>()
        .join(",");
    tracing::debug!(
        title = %card.title,
        grouping = %card.grouping_label,
        tmdb_id = ?card.tmdb_id,
        bangumi_id = ?card.bangumi_id,
        series_ended = card.series_ended,
        seasons = %seasons_summary,
        "完成单条目官方数据判定"
    );

    MediaCatalogEntryDetail {
        card,
        overview,
        available_episode_groups: grouping.available_groups,
        selected_episode_group_id,
        seasons,
        movie_versions,
        has_tmdb_key,
        bangumi_enabled,
    }
}
