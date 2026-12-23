use crate::filemanager::parse_episode_parts;
use crate::models::{parse_media_specs, parse_media_specs_with_templates, AppConfig};
use regex::Regex;
use std::path::Path;
use std::sync::OnceLock;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct ParsedEpisodeFile {
    pub file_id: String,
    pub season: u32,
    pub episode: u32,
    pub release_group: String,
    pub quality: String,
    pub language: String,
    pub file_name: String,
    pub file_size: i64,
    pub modified_time: i64,
}

fn re_season_dir() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?i)^(?:season\s*|s|第\s*)(\d{1,2})(?:\s*季)?$").expect("valid season regex")
    })
}

fn re_folder_tmdb_tag() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?i)[\{\[\(]\s*tmdb(?:id)?[-=:\s]*(\d+)\s*[\}\]\)]")
            .expect("valid folder tmdb tag regex")
    })
}

fn re_folder_year_tag() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"[\(\[（【]\s*((?:19|20)\d{2})\s*[\)\]）】]").expect("valid folder year regex")
    })
}

pub(super) fn extract_season_from_folder_name(name: &str) -> Option<u32> {
    let trimmed = name.trim();
    if trimmed.eq_ignore_ascii_case("specials")
        || trimmed.eq_ignore_ascii_case("sp")
        || trimmed == "特别篇"
    {
        return Some(0);
    }
    if let Some(cap) = re_season_dir().captures(trimmed) {
        return cap[1].parse::<u32>().ok();
    }
    None
}

pub(super) fn extract_folder_identity(name: &str) -> (String, Option<u32>, Option<i64>) {
    let tmdb_id = re_folder_tmdb_tag()
        .captures(name)
        .and_then(|c| c[1].parse::<i64>().ok())
        .filter(|&id| id > 0);
    let year = re_folder_year_tag()
        .captures(name)
        .and_then(|c| c[1].parse::<u32>().ok());
    let without_tmdb = re_folder_tmdb_tag().replace_all(name, " ");
    let without_year = re_folder_year_tag().replace_all(&without_tmdb, " ");
    let clean = without_year
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .trim_matches(['-', '_', '.', ' '])
        .to_string();
    let title = if clean.is_empty() {
        name.trim().to_string()
    } else {
        clean
    };
    (title, year, tmdb_id)
}

pub(super) fn parse_video_episode_and_version(
    file_id: &str,
    rel_path: &str,
    file_name: &str,
    folder_season: Option<u32>,
    file_size: i64,
    modified_time: i64,
    cfg: &AppConfig,
) -> Option<ParsedEpisodeFile> {
    let stem = Path::new(file_name)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or(file_name);
    let (_title, parsed_season, parsed_ep, _tail) = parse_episode_parts(stem);
    let ep_num = parsed_ep.filter(|&e| e > 0)? as u32;
    let season = parsed_season.or(folder_season).unwrap_or(1);

    let tv_tpl = cfg.moviepilot.tv_rename_format.trim();
    let movie_tpl = cfg.moviepilot.movie_rename_format.trim();
    let specs = if !tv_tpl.is_empty() || !movie_tpl.is_empty() {
        parse_media_specs_with_templates(rel_path, "tv", movie_tpl, tv_tpl).specs
    } else {
        parse_media_specs(rel_path)
    };

    let release_group = if specs.release_group.trim().is_empty() {
        "未标注制作组".to_string()
    } else {
        specs.release_group.trim().to_string()
    };
    let quality = {
        let q = specs.quality_label();
        if q.trim().is_empty() {
            specs.resolution.trim().to_string()
        } else {
            q
        }
    };
    Some(ParsedEpisodeFile {
        file_id: file_id.to_string(),
        season,
        episode: ep_num,
        release_group,
        quality,
        language: specs.language.trim().to_string(),
        file_name: file_name.to_string(),
        file_size,
        modified_time,
    })
}

pub(super) fn parse_movie_version(
    file_id: &str,
    rel_path: &str,
    file_name: &str,
    file_size: i64,
    modified_time: i64,
    cfg: &AppConfig,
) -> ParsedEpisodeFile {
    let tv_tpl = cfg.moviepilot.tv_rename_format.trim();
    let movie_tpl = cfg.moviepilot.movie_rename_format.trim();
    let specs = if !tv_tpl.is_empty() || !movie_tpl.is_empty() {
        parse_media_specs_with_templates(rel_path, "movie", movie_tpl, tv_tpl).specs
    } else {
        parse_media_specs(rel_path)
    };
    let release_group = if specs.release_group.trim().is_empty() {
        "未标注制作组".to_string()
    } else {
        specs.release_group.trim().to_string()
    };
    let quality = {
        let q = specs.quality_label();
        if q.trim().is_empty() {
            specs.resolution.trim().to_string()
        } else {
            q
        }
    };
    ParsedEpisodeFile {
        file_id: file_id.to_string(),
        season: 1,
        episode: 1,
        release_group,
        quality,
        language: specs.language.trim().to_string(),
        file_name: file_name.to_string(),
        file_size,
        modified_time,
    }
}

pub(super) fn build_version_key(release_group: &str, quality: &str) -> String {
    let g = release_group.trim();
    let q = quality.trim();
    if q.is_empty() {
        g.to_string()
    } else {
        format!("{} · {}", g, q)
    }
}
