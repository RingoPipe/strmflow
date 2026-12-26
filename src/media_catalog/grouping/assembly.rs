use super::selection::SelectedGrouping;
use crate::integrations::media_meta::{BangumiSubjectDetail, TmdbMovieSummary, TmdbTvSummary};
use crate::media_catalog::parser::{build_version_key, ParsedEpisodeFile};
use crate::media_catalog::scanner::ScannedMediaEntry;
use crate::media_catalog::types::{
    EpisodeCellState, MediaCatalogCard, SeasonBriefSummary, SeasonCatalogDetail,
    VersionEpisodeCell, VersionProgressRow,
};
use std::collections::{BTreeMap, HashSet};
use std::fmt::Write as _;

pub(in crate::media_catalog) struct CardAssemblyContext<'a> {
    pub(in crate::media_catalog) entry: &'a ScannedMediaEntry,
    pub(in crate::media_catalog) tmdb_id: Option<i64>,
    pub(in crate::media_catalog) bangumi_id: Option<i64>,
    pub(in crate::media_catalog) movie_summary: Option<&'a TmdbMovieSummary>,
    pub(in crate::media_catalog) tv_summary: Option<&'a TmdbTvSummary>,
    pub(in crate::media_catalog) bangumi_title_fallback: Option<&'a BangumiSubjectDetail>,
    pub(in crate::media_catalog) selected_grouping: &'a SelectedGrouping,
    pub(in crate::media_catalog) series_ended: bool,
    pub(in crate::media_catalog) seasons: &'a [SeasonCatalogDetail],
    pub(in crate::media_catalog) movie_version_count: usize,
}

pub(in crate::media_catalog) fn build_catalog_poster_url(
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
        let _ = write!(q, "&title={enc_title}");
    }
    if let Some(y) = entry.year {
        let _ = write!(q, "&year={y}");
    }
    if let Some(tid) = tmdb_id {
        let _ = write!(q, "&tmdb_id={tid}");
    }
    if let Some(bid) = bangumi_id {
        let _ = write!(q, "&bangumi_id={bid}");
    }
    q
}

pub(in crate::media_catalog) fn build_movie_version_rows(
    entry: &ScannedMediaEntry,
) -> Vec<VersionProgressRow> {
    let mut grouped: BTreeMap<String, Vec<&ParsedEpisodeFile>> = BTreeMap::new();
    for mv in &entry.movie_versions {
        let vkey = build_version_key(&mv.release_group, &mv.quality);
        grouped.entry(vkey).or_default().push(mv);
    }
    let mut out = Vec::with_capacity(grouped.len());
    for (vkey, files) in grouped {
        let first = files[0];
        let mut file_ids = Vec::new();
        let mut seen_file_ids = HashSet::new();
        let mut latest_modified_at = 0i64;
        let mut cells = Vec::with_capacity(files.len());
        for (idx, f) in files.iter().enumerate() {
            if !f.file_id.is_empty() && seen_file_ids.insert(f.file_id.as_str()) {
                file_ids.push(f.file_id.clone());
            }
            latest_modified_at = latest_modified_at.max(f.modified_time);
            cells.push(VersionEpisodeCell {
                episode: u32::try_from(idx).unwrap_or(u32::MAX - 1).saturating_add(1),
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

pub(in crate::media_catalog) fn resolve_entry_overview(
    entry: &ScannedMediaEntry,
    tv_summary: Option<&TmdbTvSummary>,
    movie_summary: Option<&TmdbMovieSummary>,
) -> String {
    tv_summary
        .map(|t| t.overview.clone())
        .filter(|s| !s.trim().is_empty())
        .or_else(|| {
            movie_summary
                .map(|m| m.overview.clone())
                .filter(|s| !s.trim().is_empty())
        })
        .unwrap_or_else(|| entry.nfo_plot.clone())
}

pub(in crate::media_catalog) fn assemble_catalog_card(
    ctx: &CardAssemblyContext<'_>,
) -> MediaCatalogCard {
    let entry = ctx.entry;
    let seasons = ctx.seasons;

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
    let expected_episodes: u32 = active_seasons
        .iter()
        .fold(0u32, |acc, s| acc.saturating_add(s.expected_episodes));
    let aired_episodes: u32 = active_seasons
        .iter()
        .fold(0u32, |acc, s| acc.saturating_add(s.aired_episodes));
    let present_episodes: usize = active_seasons.iter().fold(0usize, |acc, s| {
        acc.saturating_add(
            s.versions
                .iter()
                .map(|v| v.present_count)
                .max()
                .unwrap_or(0),
        )
    });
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

    let (grouping_mode, grouping_label, _) = ctx.selected_grouping.mode_label_and_group_id();
    let poster_url = build_catalog_poster_url(entry, ctx.tmdb_id, ctx.bangumi_id);
    let effective_version_count = if entry.is_movie {
        ctx.movie_version_count
    } else {
        version_count
    };

    let display_title = ctx
        .tv_summary
        .map(|t| t.name.trim())
        .filter(|s| !s.is_empty())
        .or_else(|| {
            ctx.movie_summary
                .map(|m| m.title.trim())
                .filter(|s| !s.is_empty())
        })
        .or_else(|| {
            ctx.bangumi_title_fallback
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
    let original_title = ctx
        .tv_summary
        .map(|t| t.original_name.trim())
        .filter(|s| !s.is_empty())
        .or_else(|| {
            ctx.movie_summary
                .map(|m| m.original_title.trim())
                .filter(|s| !s.is_empty())
        })
        .map(str::to_string)
        .unwrap_or_else(|| entry.original_title.clone());
    let status = if entry.is_movie {
        ctx.movie_summary
            .map(|m| m.status.clone())
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| "Released".to_string())
    } else {
        ctx.tv_summary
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

    MediaCatalogCard {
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
        tmdb_id: ctx.tmdb_id,
        bangumi_id: ctx.bangumi_id,
        status,
        series_ended: ctx.series_ended,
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
    }
}
