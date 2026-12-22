use crate::models::{
    parse_media_specs, parse_media_specs_with_templates, MoviePilotConfig, ParsedMediaSpecs,
};
use chrono::Local;
use regex::Regex;
use std::sync::OnceLock;

use super::super::notifications::EmbyMediaNotifyCard;

pub(super) fn provider_id_ci(item: &serde_json::Value, wanted: &str) -> String {
    item.get("ProviderIds")
        .and_then(|v| v.as_object())
        .and_then(|map| {
            map.iter()
                .find(|(k, _)| k.eq_ignore_ascii_case(wanted))
                .and_then(|(_, v)| v.as_str())
        })
        .map(str::trim)
        .unwrap_or_default()
        .to_string()
}

#[derive(Debug, Clone, Default)]
pub(crate) struct SpecsConsensus {
    specs: ParsedMediaSpecs,
    resolution_conflict: bool,
    source_conflict: bool,
    video_codec_conflict: bool,
    hdr_range_conflict: bool,
    bit_depth_conflict: bool,
    audio_codec_conflict: bool,
    release_group_conflict: bool,
    language_conflict: bool,
}

impl SpecsConsensus {
    fn fold_field(slot: &mut String, conflict: &mut bool, incoming: &str) {
        let val = incoming.trim();
        if val.is_empty() || *conflict {
            return;
        }
        if slot.is_empty() {
            *slot = val.to_string();
        } else if !slot.eq_ignore_ascii_case(val) {
            slot.clear();
            *conflict = true;
        }
    }

    pub(crate) fn fold(&mut self, incoming: &ParsedMediaSpecs) {
        Self::fold_field(
            &mut self.specs.resolution,
            &mut self.resolution_conflict,
            &incoming.resolution,
        );
        Self::fold_field(
            &mut self.specs.source,
            &mut self.source_conflict,
            &incoming.source,
        );
        Self::fold_field(
            &mut self.specs.video_codec,
            &mut self.video_codec_conflict,
            &incoming.video_codec,
        );
        Self::fold_field(
            &mut self.specs.hdr_range,
            &mut self.hdr_range_conflict,
            &incoming.hdr_range,
        );
        Self::fold_field(
            &mut self.specs.bit_depth,
            &mut self.bit_depth_conflict,
            &incoming.bit_depth,
        );
        Self::fold_field(
            &mut self.specs.audio_codec,
            &mut self.audio_codec_conflict,
            &incoming.audio_codec,
        );
        Self::fold_field(
            &mut self.specs.release_group,
            &mut self.release_group_conflict,
            &incoming.release_group,
        );
        Self::fold_field(
            &mut self.specs.language,
            &mut self.language_conflict,
            &incoming.language,
        );
    }

    pub(crate) fn resolved_specs(&self) -> ParsedMediaSpecs {
        let mut out = self.specs.clone();
        self.apply_conflicts_to(&mut out);
        out
    }

    pub(crate) fn apply_conflicts_to(&self, specs: &mut ParsedMediaSpecs) {
        if self.resolution_conflict {
            specs.resolution.clear();
            specs.source.clear();
            specs.video_codec.clear();
            specs.hdr_range.clear();
            specs.bit_depth.clear();
            specs.audio_codec.clear();
        } else {
            if self.source_conflict {
                specs.source.clear();
            }
            if self.video_codec_conflict {
                specs.video_codec.clear();
            }
            if self.hdr_range_conflict {
                specs.hdr_range.clear();
            }
            if self.bit_depth_conflict {
                specs.bit_depth.clear();
            }
            if self.audio_codec_conflict {
                specs.audio_codec.clear();
            }
        }
        if self.release_group_conflict {
            specs.release_group.clear();
        }
        if self.language_conflict {
            specs.language.clear();
        }
    }

    pub(crate) fn has_resolution_conflict(&self) -> bool {
        self.resolution_conflict
    }

    pub(crate) fn has_release_group_conflict(&self) -> bool {
        self.release_group_conflict
    }

    pub(crate) fn has_any_conflict(&self) -> bool {
        self.resolution_conflict
            || self.source_conflict
            || self.video_codec_conflict
            || self.hdr_range_conflict
            || self.bit_depth_conflict
            || self.audio_codec_conflict
            || self.release_group_conflict
            || self.language_conflict
    }
}

pub(crate) fn specs_from_card(card: &EmbyMediaNotifyCard) -> ParsedMediaSpecs {
    ParsedMediaSpecs {
        resolution: card.resolution.clone(),
        source: card.media_source.clone(),
        video_codec: card.video_codec.clone(),
        hdr_range: card.hdr_range.clone(),
        bit_depth: card.bit_depth.clone(),
        audio_codec: card.audio_codec.clone(),
        release_group: card.release_group.clone(),
        language: card.language.clone(),
    }
}

pub(crate) fn apply_specs_to_card(card: &mut EmbyMediaNotifyCard, specs: ParsedMediaSpecs) {
    card.resolution = specs.resolution;
    card.media_source = specs.source;
    card.video_codec = specs.video_codec;
    card.hdr_range = specs.hdr_range;
    card.bit_depth = specs.bit_depth;
    card.audio_codec = specs.audio_codec;
    card.release_group = specs.release_group;
    card.language = specs.language;
}

struct GroupedEpisodeInfo {
    season: u32,
    episodes: Vec<u32>,
    label: String,
}

fn extract_grouped_episode_count(title: &str) -> Option<usize> {
    static COUNT_RE: OnceLock<Regex> = OnceLock::new();
    let re = COUNT_RE.get_or_init(|| {
        Regex::new(r"(?i)\b(\d{1,3})\s+new\s+episodes?\b").expect("valid episode count regex")
    });
    re.captures(title)
        .and_then(|caps| caps[1].parse::<usize>().ok())
        .filter(|&n| n > 0)
}

fn extract_grouped_episode_info(
    text: &str,
    expected_count: Option<usize>,
) -> Option<GroupedEpisodeInfo> {
    static EP_RE: OnceLock<Regex> = OnceLock::new();
    let re = EP_RE.get_or_init(|| {
        Regex::new(
            r"(?i)\bS(\d{1,2})\s*,?\s*(?:E|Ep\.?\s*)(\d{1,4})(?:\s*[-~]\s*(?:E|Ep\.?\s*)?(\d{1,4}))?\b",
        )
        .expect("valid episode regex")
    });
    let mut season: Option<u32> = None;
    let mut episodes = std::collections::BTreeSet::new();
    for caps in re.captures_iter(text) {
        let Ok(s) = caps[1].parse::<u32>() else {
            continue;
        };
        let Ok(e1) = caps[2].parse::<u32>() else {
            continue;
        };
        let e2 = caps
            .get(3)
            .and_then(|m| m.as_str().parse::<u32>().ok())
            .unwrap_or(e1);
        match season {
            None => season = Some(s),
            Some(prev) if prev != s => continue,
            Some(_) => {}
        }
        let hi = e2.max(e1).min(e1.saturating_add(100));
        for ep in e1..=hi {
            episodes.insert(ep);
        }
    }
    match season {
        Some(s) if !episodes.is_empty() => {
            // Emby grouped notifications can summarize a contiguous span by listing only the
            // boundary episodes while declaring the total count in the title (e.g. "8 new episodes").
            if let (Some(expected), Some(&lo), Some(&hi)) =
                (expected_count, episodes.first(), episodes.last())
            {
                let span = hi.saturating_sub(lo);
                if expected > episodes.len()
                    && span <= 100
                    && (span as usize).saturating_add(1) == expected
                {
                    for ep in lo..=hi {
                        episodes.insert(ep);
                    }
                }
            }
            let label = super::super::notify_queue::format_episode_set(s, &episodes);
            Some(GroupedEpisodeInfo {
                season: s,
                episodes: episodes.into_iter().collect(),
                label,
            })
        }
        _ => None,
    }
}

#[cfg(test)]
pub(crate) fn parse_emby_media_card_from_payload(
    payload: &serde_json::Value,
    public_link: &str,
    uploaded_image: Option<(Vec<u8>, &'static str)>,
) -> (EmbyMediaNotifyCard, String, String) {
    parse_emby_media_card_from_payload_with_mp(payload, public_link, uploaded_image, None)
}

pub(crate) fn parse_emby_media_card_from_payload_with_mp(
    payload: &serde_json::Value,
    public_link: &str,
    uploaded_image: Option<(Vec<u8>, &'static str)>,
    mp: Option<&MoviePilotConfig>,
) -> (EmbyMediaNotifyCard, String, String) {
    let item = payload.get("Item").unwrap_or(&serde_json::Value::Null);
    let item_type = item
        .get("Type")
        .and_then(|v| v.as_str())
        .unwrap_or_default();
    let media_kind = match item_type {
        "Movie" => "movie",
        "Episode" => "episode",
        "Series" | "Season" => "series",
        _ => "other",
    }
    .to_string();

    let item_name = item
        .get("Name")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .unwrap_or_default();
    let series_name = item
        .get("SeriesName")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .unwrap_or_default();
    let title = if (media_kind == "episode" || media_kind == "series") && !series_name.is_empty() {
        series_name.to_string()
    } else if !item_name.is_empty() {
        item_name.to_string()
    } else {
        payload
            .get("Title")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("未知媒体")
            .to_string()
    };

    let parent_idx = item
        .get("ParentIndexNumber")
        .and_then(|v| v.as_u64())
        .and_then(|n| u32::try_from(n).ok());
    let ep_idx = item
        .get("IndexNumber")
        .and_then(|v| v.as_u64())
        .and_then(|n| u32::try_from(n).ok());
    let ep_end = item
        .get("IndexNumberEnd")
        .and_then(|v| v.as_u64())
        .and_then(|n| u32::try_from(n).ok());

    let mut episode_label = if media_kind == "episode" {
        match (parent_idx, ep_idx, ep_end) {
            (Some(s), Some(lo), Some(hi)) if hi > lo => format!("S{:02} E{:02}-E{:02}", s, lo, hi),
            (Some(s), Some(ep), _) => format!("S{:02} E{:02}", s, ep),
            (None, Some(ep), _) => format!("E{:02}", ep),
            _ => String::new(),
        }
    } else if item_type == "Season" {
        ep_idx.map(|s| format!("S{:02}", s)).unwrap_or_default()
    } else {
        String::new()
    };

    let mut season_number = if item_type == "Season" {
        ep_idx.or(parent_idx)
    } else {
        parent_idx
    };
    let mut episode_numbers = Vec::new();
    if media_kind == "episode" {
        if let Some(lo) = ep_idx {
            let hi = ep_end.filter(|&e| e > lo).unwrap_or(lo);
            for ep in lo..=hi.min(lo.saturating_add(100)) {
                episode_numbers.push(ep);
            }
        }
    }

    if (episode_label.is_empty() || (item_type == "Season" && episode_numbers.is_empty()))
        && (media_kind == "episode" || media_kind == "series")
    {
        let desc = payload
            .get("Description")
            .and_then(|v| v.as_str())
            .unwrap_or_default();
        let webhook_title = payload
            .get("Title")
            .and_then(|v| v.as_str())
            .unwrap_or_default();
        let expected_count = extract_grouped_episode_count(webhook_title);
        if let Some(info) = extract_grouped_episode_info(desc, expected_count)
            .or_else(|| extract_grouped_episode_info(webhook_title, expected_count))
        {
            episode_label = info.label;
            if season_number.is_none() {
                season_number = Some(info.season);
            }
            if episode_numbers.is_empty() {
                episode_numbers = info.episodes;
            }
        }
    }

    let year = item
        .get("ProductionYear")
        .and_then(|v| v.as_u64())
        .and_then(|n| u32::try_from(n).ok());
    let rating = item.get("CommunityRating").and_then(|v| v.as_f64());
    let tmdb_id = provider_id_ci(item, "Tmdb");
    let imdb_id = provider_id_ci(item, "Imdb");
    let overview = item
        .get("Overview")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .unwrap_or_default()
        .to_string();
    let item_path = item
        .get("Path")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .unwrap_or_default()
        .to_string();

    let item_id = item
        .get("Id")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .unwrap_or_default()
        .to_string();
    let series_id = item
        .get("SeriesId")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .unwrap_or_default()
        .to_string();

    let (poster_bytes, poster_content_type) = match uploaded_image {
        Some((bytes, ctype)) if !bytes.is_empty() => (Some(bytes), Some(ctype)),
        _ => (None, None),
    };

    let raw_lib_name = payload
        .get("LibraryName")
        .or_else(|| item.get("LibraryName"))
        .and_then(|v| v.as_str())
        .map(str::trim)
        .unwrap_or_default()
        .to_string();

    let mut specs = extract_media_specs_from_emby_item(item);
    let (mp_movie_tpl, mp_tv_tpl) = mp
        .map(|m| (m.movie_rename_format.as_str(), m.tv_rename_format.as_str()))
        .unwrap_or(("", ""));
    if !mp_movie_tpl.trim().is_empty() || !mp_tv_tpl.trim().is_empty() {
        specs.merge_fallback(
            parse_media_specs_with_templates(&item_path, &media_kind, mp_movie_tpl, mp_tv_tpl)
                .specs,
        );
        if specs.release_group.is_empty() {
            specs.merge_fallback(
                parse_media_specs_with_templates(item_name, &media_kind, mp_movie_tpl, mp_tv_tpl)
                    .specs,
            );
        }
    } else {
        specs.merge_fallback(parse_media_specs(&item_path));
        if specs.release_group.is_empty() {
            specs.merge_fallback(parse_media_specs(item_name));
        }
    }

    let card = EmbyMediaNotifyCard {
        media_kind,
        title,
        episode_label,
        year,
        rating,
        library_name: raw_lib_name,
        tmdb_id,
        imdb_id,
        overview,
        item_path,
        public_link: public_link.trim().to_string(),
        timestamp: Local::now().format("%Y-%m-%d %H:%M:%S").to_string(),
        item_id: item_id.clone(),
        series_id: series_id.clone(),
        season_number,
        episode_numbers,
        resolution: specs.resolution,
        media_source: specs.source,
        video_codec: specs.video_codec,
        hdr_range: specs.hdr_range,
        bit_depth: specs.bit_depth,
        audio_codec: specs.audio_codec,
        release_group: specs.release_group,
        language: specs.language,
        suppress_path_spec_fallback: false,
        poster_bytes,
        poster_content_type,
    };
    (card, item_id, series_id)
}

pub(super) fn extract_media_specs_from_emby_item(item: &serde_json::Value) -> ParsedMediaSpecs {
    let streams = item
        .get("MediaSources")
        .and_then(|v| v.as_array())
        .and_then(|a| a.first())
        .and_then(|src| src.get("MediaStreams"))
        .or_else(|| item.get("MediaStreams"))
        .and_then(|v| v.as_array());
    match streams {
        Some(streams) => extract_media_specs_from_streams(streams),
        None => ParsedMediaSpecs::default(),
    }
}

pub(super) fn extract_all_media_specs_from_emby_item(
    item: &serde_json::Value,
    media_kind: &str,
    mp_movie_tpl: &str,
    mp_tv_tpl: &str,
) -> Vec<ParsedMediaSpecs> {
    let item_path = item
        .get("Path")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .unwrap_or_default();
    let parse_path = |path: &str| {
        if path.is_empty() {
            ParsedMediaSpecs::default()
        } else {
            parse_media_specs_with_templates(path, media_kind, mp_movie_tpl, mp_tv_tpl).specs
        }
    };

    if let Some(sources) = item.get("MediaSources").and_then(|v| v.as_array()) {
        if !sources.is_empty() {
            let mut list = Vec::with_capacity(sources.len());
            for src in sources {
                let mut specs = src
                    .get("MediaStreams")
                    .and_then(|v| v.as_array())
                    .map(|s| extract_media_specs_from_streams(s))
                    .unwrap_or_default();
                let src_path = src
                    .get("Path")
                    .and_then(|v| v.as_str())
                    .map(str::trim)
                    .filter(|p| !p.is_empty())
                    .unwrap_or(item_path);
                specs.merge_fallback(parse_path(src_path));
                list.push(specs);
            }
            return list;
        }
    }

    let mut specs = item
        .get("MediaStreams")
        .and_then(|v| v.as_array())
        .map(|s| extract_media_specs_from_streams(s))
        .unwrap_or_default();
    specs.merge_fallback(parse_path(item_path));
    if specs.resolution.is_empty()
        && specs.source.is_empty()
        && specs.video_codec.is_empty()
        && specs.hdr_range.is_empty()
        && specs.bit_depth.is_empty()
        && specs.audio_codec.is_empty()
        && specs.release_group.is_empty()
        && specs.language.is_empty()
    {
        Vec::new()
    } else {
        vec![specs]
    }
}

pub(super) fn episode_matches_target(
    ep: &serde_json::Value,
    target_season: Option<u32>,
    target_episodes: &[u32],
) -> bool {
    if let Some(want_season) = target_season {
        let ep_season = ep
            .get("ParentIndexNumber")
            .and_then(|v| v.as_u64())
            .and_then(|n| u32::try_from(n).ok());
        if ep_season != Some(want_season) {
            return false;
        }
    }
    if target_episodes.is_empty() {
        return true;
    }
    let Some(lo) = ep
        .get("IndexNumber")
        .and_then(|v| v.as_u64())
        .and_then(|n| u32::try_from(n).ok())
    else {
        return false;
    };
    let hi = ep
        .get("IndexNumberEnd")
        .and_then(|v| v.as_u64())
        .and_then(|n| u32::try_from(n).ok())
        .filter(|&end| end > lo)
        .unwrap_or(lo);
    target_episodes.iter().any(|&want| want >= lo && want <= hi)
}

pub(super) fn extract_media_specs_from_streams(streams: &[serde_json::Value]) -> ParsedMediaSpecs {
    let mut specs = ParsedMediaSpecs::default();
    for st in streams {
        let st_type = st.get("Type").and_then(|v| v.as_str()).unwrap_or_default();
        if st_type.eq_ignore_ascii_case("Video") && specs.video_codec.is_empty() {
            let width = st.get("Width").and_then(|v| v.as_u64()).unwrap_or(0);
            let height = st.get("Height").and_then(|v| v.as_u64()).unwrap_or(0);
            if width >= 3600 || height >= 2000 {
                specs.resolution = "2160p".to_string();
            } else if width >= 1800 || height >= 1000 {
                specs.resolution = "1080p".to_string();
            } else if width >= 1200 || height >= 700 {
                specs.resolution = "720p".to_string();
            }
            let codec = st
                .get("Codec")
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_ascii_lowercase();
            specs.video_codec = match codec.as_str() {
                "hevc" | "h265" => "HEVC".to_string(),
                "h264" | "avc" => "AVC".to_string(),
                "av1" => "AV1".to_string(),
                "vp9" => "VP9".to_string(),
                other if !other.is_empty() => other.to_ascii_uppercase(),
                _ => String::new(),
            };
            let vrange = st
                .get("VideoRange")
                .and_then(|v| v.as_str())
                .unwrap_or_default();
            let vrange_title = st
                .get("DisplayTitle")
                .and_then(|v| v.as_str())
                .unwrap_or_default();
            let combined_hdr = format!("{} {}", vrange, vrange_title).to_ascii_lowercase();
            if combined_hdr.contains("dolby") || combined_hdr.contains("dovi") {
                specs.hdr_range = "DoVi".to_string();
            } else if combined_hdr.contains("hdr10+") {
                specs.hdr_range = "HDR10+".to_string();
            } else if combined_hdr.contains("hdr") {
                specs.hdr_range = "HDR".to_string();
            } else if combined_hdr.contains("hlg") {
                specs.hdr_range = "HLG".to_string();
            }
            if let Some(bd) = st.get("BitDepth").and_then(|v| v.as_u64()) {
                if bd >= 10 {
                    specs.bit_depth = format!("{}bit", bd);
                }
            }
        } else if st_type.eq_ignore_ascii_case("Audio") && specs.audio_codec.is_empty() {
            let codec = st
                .get("Codec")
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_ascii_lowercase();
            let title = st
                .get("DisplayTitle")
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_ascii_lowercase();
            specs.audio_codec = if codec.contains("truehd") && title.contains("atmos") {
                "TrueHD Atmos".to_string()
            } else if codec.contains("truehd") {
                "TrueHD".to_string()
            } else if codec == "eac3" && title.contains("atmos") {
                "DDP Atmos".to_string()
            } else if codec == "eac3" {
                "DDP".to_string()
            } else if codec == "ac3" {
                "AC3".to_string()
            } else if codec == "flac" {
                "FLAC".to_string()
            } else if codec == "aac" {
                "AAC".to_string()
            } else if codec == "opus" {
                "Opus".to_string()
            } else if codec.starts_with("dts") {
                if title.contains("hd ma") {
                    "DTS-HD MA".to_string()
                } else {
                    "DTS".to_string()
                }
            } else {
                String::new()
            };
        }
    }

    if specs.language.is_empty() {
        let mut sub_sc = false;
        let mut sub_tc = false;
        let mut audio_lang = String::new();
        for st in streams {
            let st_type = st.get("Type").and_then(|v| v.as_str()).unwrap_or_default();
            let lang = st
                .get("Language")
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_ascii_lowercase();
            let title = st
                .get("DisplayTitle")
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_ascii_lowercase();
            if st_type.eq_ignore_ascii_case("Subtitle") {
                let is_sc = title.contains("简")
                    || title.contains("chs")
                    || title.contains("simplified")
                    || lang == "zh-cn";
                let is_tc = title.contains("繁")
                    || title.contains("cht")
                    || title.contains("traditional")
                    || lang == "zh-tw";
                if is_sc {
                    sub_sc = true;
                }
                if is_tc {
                    sub_tc = true;
                }
                if !is_sc && !is_tc && matches!(lang.as_str(), "chi" | "zho" | "zh") {
                    sub_sc = true;
                }
            } else if st_type.eq_ignore_ascii_case("Audio") && audio_lang.is_empty() {
                audio_lang = match lang.as_str() {
                    "jpn" | "ja" => "日语".to_string(),
                    "chi" | "zho" | "zh" | "cmn" => "国语".to_string(),
                    "yue" => "粤语".to_string(),
                    "eng" | "en" => "英语".to_string(),
                    "kor" | "ko" => "韩语".to_string(),
                    _ => String::new(),
                };
            }
        }
        specs.language = match (sub_sc, sub_tc) {
            (true, true) => "简繁字幕".to_string(),
            (true, false) => "简中字幕".to_string(),
            (false, true) => "繁中字幕".to_string(),
            (false, false) => audio_lang,
        };
    }

    specs
}
