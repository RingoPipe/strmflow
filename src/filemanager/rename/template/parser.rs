use super::validate::is_non_group_suffix;
use crate::filemanager::rename::rules::parse_episode_parts;
use regex::Regex;
use std::sync::OnceLock;

pub(super) struct ParsedMediaFields {
    pub(super) title: String,
    pub(super) year: String,
    pub(super) detected_season: Option<u32>,
    pub(super) detected_episode: Option<i32>,
    pub(super) resolution: String,
    pub(super) video_codec: String,
    pub(super) audio_codec: String,
    pub(super) source: String,
    pub(super) release_group: String,
    pub(super) subtitle_tag: String,
}

fn year_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?:^|[\s.(\[_-])((?:19|20)\d{2})(?:[\s.)\]_-]|$)")
            .expect("valid static year regex")
    })
}

fn resolution_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?i)(?:^|[\s.\[\(_-])(2160p|1080p|1080i|720p|480p|4k|uhd)(?:[\s.\]\)\_-]|$)")
            .expect("valid static resolution regex")
    })
}

fn video_codec_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r"(?i)(?:^|[\s.\[\(_-])(hevc|h\.?265|x265|av1|h\.?264|x264|avc|vp9|mpeg2)(?:[\s.\]\)\_-]|$)",
        )
        .expect("valid static video codec regex")
    })
}

fn audio_codec_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r"(?i)(?:^|[\s.\[\(_-])(truehd(?:\.?atmos)?|atmos|dts-?hd(?:\.?ma)?|dts|flac|e-?ac-?3|ddp(?:5\.1|2\.0)?|dd5\.1|ac3|aac|opus)(?:[\s.\]\)\_-]|$)",
        )
        .expect("valid static audio codec regex")
    })
}

fn source_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r"(?i)(?:^|[\s.\[\(_-])(remux|blu-?ray|bdrip|web-?dl|webrip|hdtv|dvdrip|bdr)(?:[\s.\]\)\_-]|$)",
        )
        .expect("valid static media source regex")
    })
}

fn subtitle_tag_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r"(?i)(?:^|[\s.\[\(_-])(简繁日内封|简日双语|繁日双语|简繁内封|简繁|双语|内封|chs&cht|cht&chs|jpsc|jptc|chs|cht|big5|gb)(?:[\s.\]\)\_-]|$)",
        )
        .expect("valid static subtitle tag regex")
    })
}

fn leading_fansub_group_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"^\s*\[([^\[\]]{2,32})\]\s*").expect("valid static leading group regex")
    })
}

fn trailing_release_group_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"-([A-Za-z0-9@][A-Za-z0-9._@]{1,28})$")
            .expect("valid static trailing group regex")
    })
}

fn normalize_resolution(raw: &str) -> String {
    match raw.to_ascii_lowercase().as_str() {
        "4k" | "uhd" => "2160p".to_string(),
        other => other.to_string(),
    }
}

fn normalize_video_codec(raw: &str) -> String {
    match raw.to_ascii_lowercase().as_str() {
        "hevc" | "h265" | "h.265" | "x265" => "HEVC".to_string(),
        "avc" | "h264" | "h.264" | "x264" => "H.264".to_string(),
        "av1" => "AV1".to_string(),
        "vp9" => "VP9".to_string(),
        other => other.to_ascii_uppercase(),
    }
}

fn normalize_audio_codec(raw: &str) -> String {
    let low = raw.to_ascii_lowercase();
    if low.starts_with("truehd") {
        "TrueHD".to_string()
    } else if low == "atmos" {
        "Atmos".to_string()
    } else if low.starts_with("dts-hd") || low.starts_with("dtshd") {
        "DTS-HD".to_string()
    } else if low == "dts" {
        "DTS".to_string()
    } else if low == "flac" {
        "FLAC".to_string()
    } else if low.starts_with("ddp") || low.contains("eac3") || low.contains("e-ac-3") {
        "EAC3".to_string()
    } else if low == "ac3" || low == "dd5.1" {
        "AC3".to_string()
    } else if low == "aac" {
        "AAC".to_string()
    } else if low == "opus" {
        "Opus".to_string()
    } else {
        raw.to_ascii_uppercase()
    }
}

fn normalize_source(raw: &str) -> String {
    match raw.to_ascii_lowercase().as_str() {
        "remux" => "REMUX".to_string(),
        "bluray" | "blu-ray" => "BluRay".to_string(),
        "bdrip" | "bdr" => "BDRip".to_string(),
        "webdl" | "web-dl" => "WEB-DL".to_string(),
        "webrip" => "WEBRip".to_string(),
        "hdtv" => "HDTV".to_string(),
        "dvdrip" => "DVDRip".to_string(),
        _ => raw.to_string(),
    }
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

pub(super) fn parse_media_fields(stem: &str) -> ParsedMediaFields {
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
