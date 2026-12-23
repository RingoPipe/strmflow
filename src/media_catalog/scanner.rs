use super::parser::{
    build_version_key, extract_folder_identity, extract_season_from_folder_name,
    parse_movie_version, parse_video_episode_and_version, ParsedEpisodeFile,
};
use crate::engine::SyncCoordinator;
use crate::metadata::{parse_nfo_file, ParsedNfoMetadata};
use crate::models::{AppConfig, CloudNode, DriveRecord, SyncTask};
use crate::path_utils::{norm_slash_path, to_windows_io_path};
use anyhow::Result;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub(super) struct ScannedSeasonBucket {
    pub season_number: u32,
    pub folder_id: String,
    pub folder_name: String,
    pub versions: BTreeMap<String, ScannedVersionBucket>,
}

#[derive(Debug, Clone, Default)]
pub(super) struct ScannedVersionBucket {
    pub release_group: String,
    pub quality: String,
    pub language: String,
    pub latest_modified_at: i64,
    pub episodes: BTreeMap<u32, ParsedEpisodeFile>,
}

#[derive(Debug, Clone)]
pub(super) struct ScannedMediaEntry {
    pub series_key: String,
    pub task_id: String,
    pub drive_id: String,
    pub folder_id: String,
    pub folder_name: String,
    pub rel_path: String,
    pub cloud_path: String,
    pub has_local_poster: bool,
    pub title: String,
    pub original_title: String,
    pub year: Option<u32>,
    pub tmdb_id: Option<i64>,
    pub nfo_status: String,
    pub nfo_plot: String,
    pub is_movie: bool,
    pub total_video_files: usize,
    pub latest_modified_at: i64,
    pub seasons: BTreeMap<u32, ScannedSeasonBucket>,
    pub movie_versions: Vec<ParsedEpisodeFile>,
}

fn task_video_exts(task: &SyncTask) -> HashSet<String> {
    task.strm_exts
        .split(';')
        .map(|s| s.trim().trim_start_matches('.').to_ascii_lowercase())
        .filter(|s| !s.is_empty())
        .collect()
}

fn is_video_name(name: &str, exts: &HashSet<String>) -> bool {
    Path::new(name)
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
        .is_some_and(|ext| exts.contains(&ext))
}

fn is_poster_filename(lower: &str) -> bool {
    let is_img = lower.ends_with(".jpg")
        || lower.ends_with(".jpeg")
        || lower.ends_with(".png")
        || lower.ends_with(".webp");
    is_img
        && (lower.starts_with("poster.")
            || lower.starts_with("folder.")
            || lower.starts_with("cover.")
            || lower.starts_with("fanart.")
            || lower.contains("poster"))
}

pub(super) fn is_movie_library_path(cloud_path: &str) -> bool {
    cloud_path.replace('\\', "/").split('/').any(|seg| {
        let lower = seg.trim().to_ascii_lowercase();
        matches!(
            lower.as_str(),
            "movie" | "movies" | "film" | "films" | "anime_movie" | "anime-movie"
        ) || seg.contains("电影")
            || seg.contains("剧场版")
    })
}

fn has_explicit_tv_episode_tag(file_name: &str) -> bool {
    let lower = file_name.to_ascii_lowercase();
    let bytes = lower.as_bytes();
    for i in 0..bytes.len().saturating_sub(3) {
        if bytes[i] == b's' && bytes[i + 1].is_ascii_digit() {
            let mut j = i + 2;
            if j < bytes.len() && bytes[j].is_ascii_digit() {
                j += 1;
            }
            if j + 1 < bytes.len() && bytes[j] == b'e' && bytes[j + 1].is_ascii_digit() {
                return true;
            }
        }
    }
    file_name.contains('第')
        && (file_name.contains('集') || file_name.contains('话') || file_name.contains('話'))
}

fn scan_local_dir_fast(dir: &Path) -> (bool, Option<ParsedNfoMetadata>, bool, bool) {
    let dir_io = to_windows_io_path(dir);
    let Ok(rd) = std::fs::read_dir(dir_io.as_ref()) else {
        return (false, None, false, false);
    };
    let mut has_poster = false;
    let mut tvshow_nfo: Option<PathBuf> = None;
    let mut movie_nfo: Option<PathBuf> = None;
    for ent in rd.flatten() {
        let ent_path = ent.path();
        if !ent_path.is_file() {
            continue;
        }
        let fname = ent.file_name();
        let lower = fname.to_string_lossy().to_ascii_lowercase();
        if !has_poster && is_poster_filename(&lower) {
            has_poster = true;
        }
        if lower == "tvshow.nfo" {
            tvshow_nfo = Some(dir.join(&fname));
        } else if lower == "movie.nfo" {
            movie_nfo = Some(dir.join(&fname));
        }
    }
    let has_movie_nfo = movie_nfo.is_some();
    let has_tvshow_nfo = tvshow_nfo.is_some();
    let nfo = tvshow_nfo
        .as_deref()
        .and_then(parse_nfo_file)
        .or_else(|| movie_nfo.as_deref().and_then(parse_nfo_file));
    (has_poster, nfo, has_movie_nfo, has_tvshow_nfo)
}

pub(super) fn group_bulk_subtree_into_raw_entries(
    root_id: &str,
    all_nodes: Vec<(CloudNode, String)>,
) -> Vec<RawScannedEntry> {
    let mut parent_by_id: HashMap<String, String> = HashMap::with_capacity(all_nodes.len());
    let mut top_shows: HashMap<String, CloudNode> = HashMap::new();
    for (node, _) in &all_nodes {
        parent_by_id.insert(node.id.clone(), node.parent_id.clone());
        if node.parent_id == root_id && node.is_dir && !node.trashed {
            top_shows.insert(node.id.clone(), node.clone());
        }
    }
    if top_shows.is_empty() {
        return Vec::new();
    }

    let mut direct_children_by_show: HashMap<String, Vec<CloudNode>> =
        HashMap::with_capacity(top_shows.len());
    let mut subtree_files_by_show: HashMap<String, Vec<(CloudNode, String)>> =
        HashMap::with_capacity(top_shows.len());

    let resolve_top_show = |start_parent: &str| -> Option<String> {
        let mut cur = start_parent;
        for _ in 0..32 {
            if top_shows.contains_key(cur) {
                return Some(cur.to_string());
            }
            if cur == root_id {
                return None;
            }
            match parent_by_id.get(cur) {
                Some(p) if p != cur => cur = p.as_str(),
                _ => return None,
            }
        }
        None
    };

    for (node, full_rel) in all_nodes {
        if node.trashed || node.parent_id == root_id {
            continue;
        }
        if top_shows.contains_key(&node.parent_id) {
            direct_children_by_show
                .entry(node.parent_id.clone())
                .or_default()
                .push(node.clone());
        }
        if !node.is_dir {
            if let Some(show_id) = resolve_top_show(&node.parent_id) {
                let rel_under_entry = full_rel
                    .split_once('/')
                    .map(|(_, rest)| rest.to_string())
                    .unwrap_or_else(|| node.name.clone());
                subtree_files_by_show
                    .entry(show_id)
                    .or_default()
                    .push((node, rel_under_entry));
            }
        }
    }

    let mut entries = Vec::with_capacity(top_shows.len());
    for (show_id, show_node) in top_shows {
        let direct = direct_children_by_show.remove(&show_id).unwrap_or_default();
        let files = subtree_files_by_show.remove(&show_id).unwrap_or_default();
        entries.push((show_node, direct, files));
    }
    entries
}

fn resolve_task_root_cloud_and_local(
    drive: &DriveRecord,
    task: &SyncTask,
) -> Option<(String, PathBuf)> {
    let monitor = norm_slash_path(&task.cloud_monitor_path);
    let local_root = task.strm_output_dir.trim();
    if !monitor.is_empty() && !local_root.is_empty() {
        return Some((monitor, PathBuf::from(local_root)));
    }
    for m in &task.folder_mappings {
        let cp = norm_slash_path(&m.cloud_path);
        let sub = m.strm_sub_dir.trim();
        if !cp.is_empty() {
            if !local_root.is_empty() {
                return Some((
                    cp,
                    SyncCoordinator::resolve_mapping_strm_root(Path::new(local_root), sub),
                ));
            }
            if !sub.is_empty()
                && (Path::new(sub).is_absolute() || crate::path_utils::is_absolute_path_str(sub))
            {
                return Some((cp, PathBuf::from(sub)));
            }
        }
    }
    let fallback = format!("/{}", drive.drive_name.trim_matches('/'));
    if !local_root.is_empty() {
        Some((fallback, PathBuf::from(local_root)))
    } else {
        None
    }
}

type RawScannedEntry = (CloudNode, Vec<CloudNode>, Vec<(CloudNode, String)>);

#[allow(clippy::too_many_lines)]
pub(super) async fn scan_task_media_entries(
    coord: &SyncCoordinator,
    cfg: &AppConfig,
    drive: &DriveRecord,
    task: &SyncTask,
    only_folder_id: Option<&str>,
) -> Result<Vec<ScannedMediaEntry>> {
    let Some((root_cloud_path, local_strm_root)) = resolve_task_root_cloud_and_local(drive, task)
    else {
        return Ok(Vec::new());
    };
    let drive_id = drive.drive_id.clone();
    let drive_name = drive.drive_name.clone();
    let root_cp_clone = root_cloud_path.clone();
    let only_fid = only_folder_id.map(str::to_string);

    let raw_entries: Vec<RawScannedEntry> = coord
        .db
        .run_blocking(move |db| {
            let root_id = if root_cp_clone == "/"
                || root_cp_clone.eq_ignore_ascii_case(&format!("/{}", drive_name))
            {
                drive_id.clone()
            } else {
                match db.find_folder_id_by_path(&drive_id, &root_cp_clone)? {
                    Some(id) => id,
                    None => return Ok(Vec::new()),
                }
            };
            if let Some(ref want) = only_fid {
                let Some(child) = db.get_node(want)? else {
                    return Ok(Vec::new());
                };
                if !child.is_dir || child.trashed || child.drive_id != drive_id {
                    return Ok(Vec::new());
                }
                let direct_children = db.list_children(&drive_id, &child.id)?;
                let subtree_files = db.list_subtree_files_with_rel_path(&drive_id, &child.id)?;
                return Ok(vec![(child, direct_children, subtree_files)]);
            }
            let all_nodes = db.list_subtree_files_with_rel_path(&drive_id, &root_id)?;
            Ok(group_bulk_subtree_into_raw_entries(&root_id, all_nodes))
        })
        .await?;

    let video_exts = task_video_exts(task);
    let task_id = task.id.clone();
    let drive_id_owned = drive.drive_id.clone();
    let cfg_clone = cfg.clone();

    tokio::task::spawn_blocking(move || {
        let mut results = Vec::with_capacity(raw_entries.len());
        for (entry_node, direct_children, subtree_files) in raw_entries {
            let mut season_dirs_by_num: HashMap<u32, (String, String)> = HashMap::new();
            let mut season_num_by_dir_name: HashMap<String, u32> = HashMap::new();
            for ch in &direct_children {
                if ch.is_dir && !ch.trashed {
                    if let Some(sn) = extract_season_from_folder_name(&ch.name) {
                        season_dirs_by_num
                            .entry(sn)
                            .or_insert_with(|| (ch.id.clone(), ch.name.clone()));
                        season_num_by_dir_name.insert(ch.name.to_ascii_lowercase(), sn);
                    }
                }
            }

            let mut seasons: BTreeMap<u32, ScannedSeasonBucket> = BTreeMap::new();
            let mut movie_versions: Vec<ParsedEpisodeFile> = Vec::new();
            let mut has_explicit_tv_ep = false;
            let mut total_video_files = 0usize;
            let mut latest_modified_at = entry_node.modified_time;

            for (file_node, rel_under_entry) in &subtree_files {
                if file_node.is_dir
                    || file_node.trashed
                    || !is_video_name(&file_node.name, &video_exts)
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
                    season_num_by_dir_name
                        .get(&first_seg.to_ascii_lowercase())
                        .copied()
                        .or_else(|| extract_season_from_folder_name(first_seg))
                } else {
                    None
                };
                let full_rel_for_parse = format!("{}/{}", entry_node.name, norm_rel);
                movie_versions.push(parse_movie_version(
                    &file_node.id,
                    &full_rel_for_parse,
                    &file_node.name,
                    file_node.size,
                    file_node.modified_time,
                    &cfg_clone,
                ));
                if let Some(ep_file) = parse_video_episode_and_version(
                    &file_node.id,
                    &full_rel_for_parse,
                    &file_node.name,
                    folder_season,
                    file_node.size,
                    file_node.modified_time,
                    &cfg_clone,
                ) {
                    let (sf_id, sf_name) = season_dirs_by_num
                        .get(&ep_file.season)
                        .cloned()
                        .unwrap_or_default();
                    let season_bucket =
                        seasons
                            .entry(ep_file.season)
                            .or_insert_with(|| ScannedSeasonBucket {
                                season_number: ep_file.season,
                                folder_id: sf_id,
                                folder_name: sf_name,
                                versions: BTreeMap::new(),
                            });
                    let vkey = build_version_key(&ep_file.release_group, &ep_file.quality);
                    let vbucket = season_bucket.versions.entry(vkey).or_insert_with(|| {
                        ScannedVersionBucket {
                            release_group: ep_file.release_group.clone(),
                            quality: ep_file.quality.clone(),
                            language: ep_file.language.clone(),
                            latest_modified_at: ep_file.modified_time,
                            episodes: BTreeMap::new(),
                        }
                    });
                    if vbucket.language.is_empty() && !ep_file.language.is_empty() {
                        vbucket.language = ep_file.language.clone();
                    }
                    vbucket.latest_modified_at =
                        vbucket.latest_modified_at.max(ep_file.modified_time);
                    vbucket
                        .episodes
                        .entry(ep_file.episode)
                        .and_modify(|prev| {
                            if ep_file.file_size > prev.file_size {
                                *prev = ep_file.clone();
                            }
                        })
                        .or_insert(ep_file);
                }
            }

            if total_video_files == 0 && season_dirs_by_num.is_empty() {
                continue;
            }

            let local_dir = local_strm_root.join(&entry_node.name);
            let (has_local_poster, nfo, has_movie_nfo, has_tvshow_nfo) =
                scan_local_dir_fast(&local_dir);
            let (folder_title, folder_year, folder_tmdb) =
                extract_folder_identity(&entry_node.name);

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
            let cloud_path = format!(
                "{}/{}",
                root_cloud_path.trim_end_matches('/'),
                entry_node.name
            );
            let is_movie = total_video_files > 0
                && season_dirs_by_num.is_empty()
                && ((has_movie_nfo && !has_tvshow_nfo)
                    || seasons.is_empty()
                    || (is_movie_library_path(&cloud_path) && !has_explicit_tv_ep));
            if is_movie {
                seasons.clear();
            } else {
                movie_versions.clear();
            }

            results.push(ScannedMediaEntry {
                series_key: format!("{}:{}", drive_id_owned, entry_node.id),
                task_id: task_id.clone(),
                drive_id: drive_id_owned.clone(),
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
                is_movie,
                total_video_files,
                latest_modified_at,
                seasons,
                movie_versions,
            });
        }
        results.sort_by(|a, b| {
            b.latest_modified_at
                .cmp(&a.latest_modified_at)
                .then_with(|| a.title.cmp(&b.title))
        });
        results
    })
    .await
    .map_err(Into::into)
}
