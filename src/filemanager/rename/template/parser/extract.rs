use super::super::validate::is_non_group_suffix;
use super::normalize::{
    normalize_audio_codec, normalize_resolution, normalize_source, normalize_video_codec,
};
use super::patterns::{
    audio_codec_regex, leading_fansub_group_regex, resolution_regex, source_regex,
    subtitle_tag_regex, trailing_release_group_regex, video_codec_regex, year_regex,
};
use crate::filemanager::rename::rules::parse_episode_parts;

pub(in super::super) struct ParsedMediaFields {
    pub(in super::super) title: String,
    pub(in super::super) year: String,
    pub(in super::super) detected_season: Option<u32>,
    pub(in super::super) detected_episode: Option<i32>,
    pub(in super::super) resolution: String,
    pub(in super::super) video_codec: String,
    pub(in super::super) audio_codec: String,
    pub(in super::super) source: String,
    pub(in super::super) release_group: String,
    pub(in super::super) subtitle_tag: String,
}

fn extract_release_group(stem: &str) -> String {
    if let Some(c) = trailing_release_group_regex().captures(stem) {
        let g = c[1].trim();
        let low = g.to_ascii_lowercase();
        if !is_non_group_suffix(&low) {
            return g.to_string();
        }
    }
    if let Some(c) = leading_fansub_group_regex().captures(stem) {
        return c[1].trim().to_string();
    }
    String::new()
}

fn clean_detected_title(raw_title: &str) -> String {
    let trimmed_raw = raw_title.trim();
    let is_dotfile = trimmed_raw.starts_with('.') && !trimmed_raw.starts_with("..");
    let mut s = raw_title.to_string();
    if let Some(c) = leading_fansub_group_regex().captures(&s) {
        s = s[c.get(0).map(|m| m.end()).unwrap_or(0)..].to_string();
    }
    if let Some(m) = year_regex().find(&s) {
        let prefix = s[..m.start()].trim_matches(['.', ' ', '-', '_', '(', '[']);
        if !prefix.is_empty() {
            s = prefix.to_string();
        }
    }
    for re in [resolution_regex(), video_codec_regex(), source_regex()] {
        if let Some(m) = re.find(&s) {
            let prefix = s[..m.start()].trim_matches(['.', ' ', '-', '_', '(', '[']);
            if !prefix.is_empty() {
                s = prefix.to_string();
            }
        }
    }
    let cleaned = if is_dotfile {
        s.trim_start_matches([' ', '-', '_'])
            .trim_end_matches(['.', ' ', '-', '_'])
            .to_string()
    } else {
        s.trim_matches(['.', ' ', '-', '_']).to_string()
    };
    if cleaned.is_empty() {
        trimmed_raw.to_string()
    } else {
        cleaned
    }
}

pub(in super::super) fn parse_media_fields(stem: &str) -> ParsedMediaFields {
    let (ep_title, detected_season, detected_episode, _) = parse_episode_parts(stem);

    let title = clean_detected_title(if !ep_title.is_empty() {
        &ep_title
    } else {
        stem
    });
    let year = year_regex()
        .captures(stem)
        .map(|c| c[1].to_string())
        .unwrap_or_default();
    let resolution = resolution_regex()
        .captures(stem)
        .map(|c| normalize_resolution(&c[1]))
        .unwrap_or_default();
    let video_codec = video_codec_regex()
        .captures(stem)
        .map(|c| normalize_video_codec(&c[1]))
        .unwrap_or_default();
    let audio_codec = audio_codec_regex()
        .captures(stem)
        .map(|c| normalize_audio_codec(&c[1]))
        .unwrap_or_default();
    let source = source_regex()
        .captures(stem)
        .map(|c| normalize_source(&c[1]))
        .unwrap_or_default();
    let release_group = extract_release_group(stem);
    let subtitle_tag = subtitle_tag_regex()
        .captures(stem)
        .map(|c| c[1].to_string())
        .unwrap_or_default();

    ParsedMediaFields {
        title,
        year,
        detected_season,
        detected_episode,
        resolution,
        video_codec,
        audio_codec,
        source,
        release_group,
        subtitle_tag,
    }
}
