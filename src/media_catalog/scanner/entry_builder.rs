use super::super::parser::{
    build_version_key, extract_folder_identity, extract_season_from_folder_name,
    parse_movie_version, parse_video_episode_and_version, ParsedEpisodeFile,
};
use super::classify::{
    has_explicit_tv_episode_tag, is_movie_library_path, is_video_name, scan_local_dir_fast,
};
use super::types::{RawScannedEntry, ScannedMediaEntry, ScannedSeasonBucket, ScannedVersionBucket};
use crate::db::Database;
use crate::engine::SyncCoordinator;
use crate::models::{AppConfig, CloudNode};
use crate::path_utils::{canonicalize_clean, path_strictly_within};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};

pub(in crate::media_catalog) struct EntryScanContext {
    pub task_id: String,
    pub drive_id: String,
    pub root_cloud_path: String,
    pub local_strm_root: PathBuf,
    pub video_exts: HashSet<String>,
    pub cfg: AppConfig,
}

struct SeasonDirIndex {
    by_num: HashMap<u32, (String, String)>,
    num_by_name: HashMap<String, u32>,
}

struct ScannedFilesSummary {
    seasons: BTreeMap<u32, ScannedSeasonBucket>,
    movie_versions: Vec<ParsedEpisodeFile>,
    has_explicit_tv_ep: bool,
    total_video_files: usize,
    latest_modified_at: i64,
}

fn collect_season_dirs(direct_children: &[CloudNode]) -> SeasonDirIndex {
    let mut by_num: HashMap<u32, (String, String)> = HashMap::new();
    let mut num_by_name: HashMap<String, u32> = HashMap::new();
    for ch in direct_children {
        if ch.is_dir && !ch.trashed {
            if let Some(sn) = extract_season_from_folder_name(&ch.name) {
                by_num
                    .entry(sn)
                    .or_insert_with(|| (ch.id.clone(), ch.name.clone()));
                num_by_name.insert(ch.name.to_ascii_lowercase(), sn);
            }
        }
    }
    SeasonDirIndex {
        by_num,
        num_by_name,
    }
}

fn scan_entry_video_files(
    ctx: &EntryScanContext,
    entry_node: &CloudNode,
    season_dirs: &SeasonDirIndex,
    subtree_files: &[(CloudNode, String)],
) -> ScannedFilesSummary {
    let mut seasons: BTreeMap<u32, ScannedSeasonBucket> = BTreeMap::new();
    let mut movie_versions: Vec<ParsedEpisodeFile> = Vec::new();
    let mut has_explicit_tv_ep = false;
    let mut total_video_files = 0usize;
    let mut latest_modified_at = entry_node.modified_time;
    let may_be_movie = season_dirs.by_num.is_empty();
    let has_custom_templates = !ctx.cfg.moviepilot.tv_rename_format.trim().is_empty()
        || !ctx.cfg.moviepilot.movie_rename_format.trim().is_empty();

    for (file_node, rel_under_entry) in subtree_files {
        if file_node.is_dir || file_node.trashed || !is_video_name(&file_node.name, &ctx.video_exts)
        {
            continue;
        }
        total_video_files += 1;
        latest_modified_at = latest_modified_at.max(file_node.modified_time);
        if has_explicit_tv_episode_tag(&file_node.name) {
            has_explicit_tv_ep = true;
        }

        let norm_rel = rel_under_entry.replace('\\', "/");
        let first_seg = norm_rel.split('/').next().unwrap_or("");
        let folder_season = if norm_rel.contains('/') {
            season_dirs
                .num_by_name
                .get(&first_seg.to_ascii_lowercase())
                .copied()
                .or_else(|| extract_season_from_folder_name(first_seg))
        } else {
            None
        };
        let full_rel_for_parse = format!("{}/{}", entry_node.name, norm_rel);
        let parsed_ep = parse_video_episode_and_version(
            &file_node.id,
            &full_rel_for_parse,
            &file_node.name,
            folder_season,
            file_node.size,
            file_node.modified_time,
            &ctx.cfg,
        );
        if may_be_movie {
            let mv = match (&parsed_ep, has_custom_templates) {
                (Some(ep), false) => ParsedEpisodeFile {
                    file_id: ep.file_id.clone(),
                    season: 1,
                    episode: 1,
                    release_group: ep.release_group.clone(),
                    quality: ep.quality.clone(),
                    language: ep.language.clone(),
                    file_name: ep.file_name.clone(),
                    file_size: ep.file_size,
                    modified_time: ep.modified_time,
                },
                _ => parse_movie_version(
                    &file_node.id,
                    &full_rel_for_parse,
                    &file_node.name,
                    file_node.size,
                    file_node.modified_time,
                    &ctx.cfg,
                ),
            };
            movie_versions.push(mv);
        }
        if let Some(ep_file) = parsed_ep {
            insert_episode_into_seasons(&mut seasons, &season_dirs.by_num, ep_file);
        }
    }

    ScannedFilesSummary {
        seasons,
        movie_versions,
        has_explicit_tv_ep,
        total_video_files,
        latest_modified_at,
    }
}

fn insert_episode_into_seasons(
    seasons: &mut BTreeMap<u32, ScannedSeasonBucket>,
    season_dirs_by_num: &HashMap<u32, (String, String)>,
    ep_file: ParsedEpisodeFile,
) {
    let (sf_id, sf_name) = season_dirs_by_num
        .get(&ep_file.season)
        .cloned()
        .unwrap_or_default();
    let season_bucket = seasons
        .entry(ep_file.season)
        .or_insert_with(|| ScannedSeasonBucket {
            season_number: ep_file.season,
            folder_id: sf_id,
            folder_name: sf_name,
            versions: BTreeMap::new(),
        });
    let vkey = build_version_key(&ep_file.release_group, &ep_file.quality);
    let vbucket = season_bucket
        .versions
        .entry(vkey)
        .or_insert_with(|| ScannedVersionBucket {
            release_group: ep_file.release_group.clone(),
            quality: ep_file.quality.clone(),
            language: ep_file.language.clone(),
            latest_modified_at: ep_file.modified_time,
            episodes: BTreeMap::new(),
        });
    if vbucket.language.is_empty() && !ep_file.language.is_empty() {
        vbucket.language = ep_file.language.clone();
    }
    vbucket.latest_modified_at = vbucket.latest_modified_at.max(ep_file.modified_time);
    vbucket
        .episodes
        .entry(ep_file.episode)
        .and_modify(|prev| {
            let prefer_new = ep_file.file_size > prev.file_size
                || (ep_file.file_size == prev.file_size
                    && (ep_file.modified_time > prev.modified_time
                        || (ep_file.modified_time == prev.modified_time
                            && ep_file.file_id < prev.file_id)));
            if prefer_new {
                *prev = ep_file.clone();
            }
        })
        .or_insert(ep_file);
}

fn resolve_confined_local_entry_dir(root: &Path, folder_name: &str) -> Option<PathBuf> {
    let candidate = SyncCoordinator::join_rel(root, folder_name)
        .ok()
        .or_else(|| {
            let sanitized = Database::sanitize_drive_segment(folder_name);
            if sanitized != folder_name {
                SyncCoordinator::join_rel(root, &sanitized).ok()
            } else {
                None
            }
        })?;
    let canon_root = canonicalize_clean(root).ok()?;
    let canon_dir = canonicalize_clean(&candidate).ok()?;
    if canon_dir.is_dir() && path_strictly_within(&canon_dir, &canon_root) {
        Some(canon_dir)
    } else {
        None
    }
}

pub(in crate::media_catalog) fn build_scanned_media_entry(
    ctx: &EntryScanContext,
    (entry_node, direct_children, subtree_files): RawScannedEntry,
) -> Option<ScannedMediaEntry> {
    let season_dirs = collect_season_dirs(&direct_children);
    let mut summary = scan_entry_video_files(ctx, &entry_node, &season_dirs, &subtree_files);

    if summary.total_video_files == 0 && season_dirs.by_num.is_empty() {
        return None;
    }

    let (has_local_poster, nfo, has_movie_nfo, has_tvshow_nfo) =
        resolve_confined_local_entry_dir(&ctx.local_strm_root, &entry_node.name)
            .map(|local_dir| scan_local_dir_fast(&local_dir))
            .unwrap_or((false, None, false, false));
    let (folder_title, folder_year, folder_tmdb) = extract_folder_identity(&entry_node.name);

    let title = nfo
        .as_ref()
        .map(|n| n.title.trim())
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .unwrap_or(folder_title);
    let original_title = nfo
        .as_ref()
        .map(|n| n.original_title.clone())
        .unwrap_or_default();
    let year = nfo.as_ref().and_then(|n| n.year).or(folder_year);
    let tmdb_id = nfo.as_ref().and_then(|n| n.tmdb_id).or(folder_tmdb);
    let nfo_status = nfo.as_ref().map(|n| n.status.clone()).unwrap_or_default();
    let nfo_plot = nfo.as_ref().map(|n| n.plot.clone()).unwrap_or_default();
    let nfo_genres = nfo.as_ref().map(|n| n.genres.clone()).unwrap_or_default();
    let cloud_path = format!(
        "{}/{}",
        ctx.root_cloud_path.trim_end_matches('/'),
        entry_node.name
    );
    let is_movie = summary.total_video_files > 0
        && season_dirs.by_num.is_empty()
        && ((has_movie_nfo && !has_tvshow_nfo)
            || summary.seasons.is_empty()
            || (is_movie_library_path(&cloud_path) && !summary.has_explicit_tv_ep));
    if is_movie {
        summary.seasons.clear();
    } else {
        summary.movie_versions.clear();
    }

    Some(ScannedMediaEntry {
        series_key: format!("{}:{}", ctx.drive_id, entry_node.id),
        task_id: ctx.task_id.clone(),
        drive_id: ctx.drive_id.clone(),
        folder_id: entry_node.id,
        folder_name: entry_node.name.clone(),
        rel_path: entry_node.name,
        cloud_path,
        has_local_poster,
        title,
        original_title,
        year,
        tmdb_id,
        nfo_status,
        nfo_plot,
        nfo_genres,
        is_movie,
        total_video_files: summary.total_video_files,
        latest_modified_at: summary.latest_modified_at,
        seasons: summary.seasons,
        movie_versions: summary.movie_versions,
    })
}
