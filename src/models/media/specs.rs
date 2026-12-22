use super::language::extract_language_with_span;
use super::path::{is_season_folder, is_year_only_folder, strip_known_media_extension};
use super::release_group::extract_release_group_from_stem_with_anchor;
use super::types::ParsedMediaSpecs;
use regex::Regex;
use std::sync::OnceLock;

fn extract_resolution(scan: &str) -> Option<(String, usize)> {
    static RE_RES: OnceLock<Regex> = OnceLock::new();
    let re_res = RE_RES.get_or_init(|| {
        Regex::new(r"(?i)(?:^|[^a-z0-9])(4320p|3840x2160|2160p|4k|uhd|1440p|1920x1080|1080p|1080i|1280x720|720p|576p|480p)(?:[^a-z0-9]|$)")
            .unwrap()
    });
    let m_match = re_res.captures(scan)?.get(1)?;
    let m = m_match.as_str().to_ascii_lowercase();
    let label = match m.as_str() {
        "4320p" => "8K",
        "3840x2160" | "2160p" | "4k" | "uhd" => "2160p",
        "1440p" => "1440p",
        "1920x1080" | "1080p" => "1080p",
        "1080i" => "1080i",
        "1280x720" | "720p" => "720p",
        "576p" => "576p",
        "480p" => "480p",
        _ => "",
    };
    Some((label.to_string(), m_match.end()))
}

fn extract_source(scan: &str) -> Option<(String, Option<usize>)> {
    static RE_REMUX: OnceLock<Regex> = OnceLock::new();
    static RE_SOURCE: OnceLock<Regex> = OnceLock::new();

    let re_remux = RE_REMUX.get_or_init(|| {
        Regex::new(r"(?i)(?:^|[^a-z0-9])((?:bd[\s._-]*)?remux)(?:[^a-z0-9]|$)").unwrap()
    });
    if let Some(caps) = re_remux.captures(scan) {
        let end = caps.get(1).map(|m| m.end());
        return Some(("REMUX".to_string(), end));
    }

    let re_source = RE_SOURCE.get_or_init(|| {
        Regex::new(r"(?i)(?:^|[^a-z0-9])(bd[\s._-]*remux|remux|uhd[\s._-]*blu[\s._-]*ray|blu[\s._-]*ray|bd[\s._-]*rip|bdmv|web[\s._-]*dl|webrip|hdtv|tvrip|dvdrip)(?:[^a-z0-9]|$)")
            .unwrap()
    });
    let m_match = re_source.captures(scan)?.get(1)?;
    let m = m_match.as_str().to_ascii_lowercase();
    let label = if m.contains("uhd") {
        "UHD BluRay"
    } else if m.contains("blu") {
        "BluRay"
    } else if m.contains("bdmv") {
        "BDMV"
    } else if m.contains("bd") && m.contains("rip") {
        "BDRip"
    } else if m.contains("webrip") {
        "WEBRip"
    } else if m.contains("web") {
        "WEB-DL"
    } else if m.contains("hdtv") {
        "HDTV"
    } else if m.contains("tvrip") {
        "TVRip"
    } else {
        "DVDRip"
    };
    Some((label.to_string(), Some(m_match.end())))
}

fn extract_video_codec(scan: &str) -> Option<(String, usize)> {
    static RE_VCODEC: OnceLock<Regex> = OnceLock::new();
    let re_vcodec = RE_VCODEC.get_or_init(|| {
        Regex::new(
            r"(?i)(?:^|[^a-z0-9])(av1|hevc(?:10)?|h\.?265|x265|avc|h\.?264|x264|vp9|vc-?1)(?:[^a-z0-9]|$)",
        )
        .unwrap()
    });
    let m_match = re_vcodec.captures(scan)?.get(1)?;
    let m = m_match.as_str().to_ascii_lowercase();
    let label = if m == "av1" {
        "AV1"
    } else if m.contains("265") || m.starts_with("hevc") {
        "HEVC"
    } else if m.contains("264") || m == "avc" {
        "AVC"
    } else if m == "vp9" {
        "VP9"
    } else {
        "VC-1"
    };
    Some((label.to_string(), m_match.end()))
}

fn extract_hdr_range(scan: &str) -> (String, Option<usize>) {
    static RE_HDR: OnceLock<Regex> = OnceLock::new();
    let re_hdr = RE_HDR.get_or_init(|| {
        Regex::new(r"(?i)\b(dolby[\s._-]*vision|dovi|dv|hdr10\+|hdr10plus|hdr10|hlg|hdr)\b")
            .unwrap()
    });

    let mut best_hdr: Option<(u8, &'static str)> = None;
    let mut max_end: Option<usize> = None;
    let mut record = |end: usize| {
        max_end = Some(max_end.map_or(end, |prev| prev.max(end)));
    };

    let scan_low = scan.to_ascii_lowercase();
    if let Some(pos) = scan_low.find("hdr10+") {
        record(pos + "hdr10+".len());
        best_hdr = Some((4, "HDR10+"));
    }
    for caps in re_hdr.captures_iter(scan) {
        if let Some(m_match) = caps.get(1) {
            record(m_match.end());
            let m = m_match.as_str().to_ascii_lowercase();
            let candidate = if m.contains("vision") || m == "dovi" || m == "dv" {
                (5, "DoVi")
            } else if m.contains("10plus") || m == "hdr10+" {
                (4, "HDR10+")
            } else if m.contains("10") {
                (3, "HDR10")
            } else if m == "hlg" {
                (2, "HLG")
            } else {
                (1, "HDR")
            };
            if best_hdr.map(|(p, _)| candidate.0 > p).unwrap_or(true) {
                best_hdr = Some(candidate);
            }
        }
    }

    let label = best_hdr.map(|(_, l)| l.to_string()).unwrap_or_default();
    (label, max_end)
}

fn extract_bit_depth(scan: &str) -> Option<(String, usize)> {
    static RE_BIT: OnceLock<Regex> = OnceLock::new();
    let re_bit = RE_BIT.get_or_init(|| {
        Regex::new(
            r"(?i)(?:^|[^a-z0-9])(12[\s._-]*bit|10[\s._-]*bit|8[\s._-]*bit|ma10p|ma444[\s._-]*10p|hi10p|hevc10)(?:[^a-z0-9]|$)",
        )
        .unwrap()
    });
    let m_match = re_bit.captures(scan)?.get(1)?;
    let m = m_match.as_str().to_ascii_lowercase();
    let label = if m.contains("12") {
        "12bit"
    } else if m.contains("10") {
        "10bit"
    } else {
        "8bit"
    };
    Some((label.to_string(), m_match.end()))
}

fn extract_audio_codec(scan: &str) -> Option<(String, usize)> {
    static RE_AUDIO: OnceLock<Regex> = OnceLock::new();
    let re_audio = RE_AUDIO.get_or_init(|| {
        Regex::new(r"(?i)(?:^|[^a-z0-9])(truehd(?:[\s._-]+(?:7\.1|5\.1|2\.0))?[\s._-]*atmos|truehd|dts[\s._-]*hd[\s._-]*ma|dts[\s._-]*x|ddp(?:[\s._-]+(?:7\.1|5\.1|2\.0))?[\s._-]*atmos|dd\+(?:[\s._-]*(?:7\.1|5\.1|2\.0))?[\s._-]*atmos|ddp[\s._-]*(?:7\.1|5\.1|2\.0)|dd\+[\s._-]*(?:7\.1|5\.1|2\.0)|ddp|dd\+|e-?ac-?3|dd5\.1|ac-?3|[234]?flac(?:x[234])?|[234]?aac(?:x[234]|[\s._-]*2\.0)?|opus|dts)(?:[^a-z0-9]|$)")
            .unwrap()
    });
    let m_match = re_audio.captures(scan)?.get(1)?;
    let m = m_match.as_str().to_ascii_lowercase();
    let label = if m.contains("truehd") && m.contains("atmos") {
        "TrueHD Atmos"
    } else if m.contains("truehd") {
        "TrueHD"
    } else if m.contains("ma") {
        "DTS-HD MA"
    } else if m.contains("dts") && m.contains('x') {
        "DTS:X"
    } else if (m.contains("ddp") || m.contains("dd+")) && m.contains("atmos") {
        "DDP Atmos"
    } else if m.contains("ddp") || m.contains("dd+") {
        "DDP"
    } else if m.contains("eac") || m.contains("e-ac") {
        "EAC3"
    } else if m.contains("ac3") || m.contains("ac-3") || m.contains("dd5") {
        "AC3"
    } else if m.contains("flac") {
        "FLAC"
    } else if m == "opus" {
        "Opus"
    } else if m == "dts" {
        "DTS"
    } else {
        "AAC"
    };
    Some((label.to_string(), m_match.end()))
}

pub(crate) fn parse_specs_from_text(scan: &str, extract_group: bool) -> ParsedMediaSpecs {
    let mut specs = ParsedMediaSpecs::default();
    let scan = scan.trim();
    if scan.is_empty() {
        return specs;
    }
    let mut max_span_end: Option<usize> = None;
    let mut record_end = |end: usize| {
        max_span_end = Some(max_span_end.map_or(end, |prev| prev.max(end)));
    };

    if let Some((res, end)) = extract_resolution(scan) {
        record_end(end);
        specs.resolution = res;
    }
    if let Some((source, end)) = extract_source(scan) {
        if let Some(end) = end {
            record_end(end);
        }
        specs.source = source;
    }
    if let Some((vcodec, end)) = extract_video_codec(scan) {
        record_end(end);
        specs.video_codec = vcodec;
    }

    let (hdr, hdr_end) = extract_hdr_range(scan);
    if let Some(end) = hdr_end {
        record_end(end);
    }
    specs.hdr_range = hdr;

    if let Some((bit_depth, end)) = extract_bit_depth(scan) {
        record_end(end);
        specs.bit_depth = bit_depth;
    }
    if let Some((audio, end)) = extract_audio_codec(scan) {
        record_end(end);
        specs.audio_codec = audio;
    }

    let (lang, lang_end) = extract_language_with_span(scan);
    if let Some(end) = lang_end {
        record_end(end);
    }
    specs.language = lang;

    if extract_group {
        specs.release_group = extract_release_group_from_stem_with_anchor(scan, max_span_end);
    }
    specs
}

/// Parses resolution, source, video codec, HDR range, bit depth, audio codec, and release group
/// from a media filename or path (filename stem takes priority over immediate parent folder).
pub fn parse_media_specs(path_or_name: &str) -> ParsedMediaSpecs {
    let norm = path_or_name.replace('\\', "/");
    let parts: Vec<&str> = norm
        .split('/')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    let Some(&file_name) = parts.last() else {
        return ParsedMediaSpecs::default();
    };
    let stem = strip_known_media_extension(file_name);

    let mut specs = parse_specs_from_text(stem, true);
    if parts.len() >= 2 {
        let parent = parts[parts.len() - 2];
        if !is_season_folder(parent) && !is_year_only_folder(parent) {
            specs.merge_fallback(parse_specs_from_text(parent, false));
        } else if is_season_folder(parent) && parts.len() >= 3 {
            let grand = parts[parts.len() - 3];
            if !is_season_folder(grand) && !is_year_only_folder(grand) {
                specs.merge_fallback(parse_specs_from_text(grand, false));
            }
        }
    }
    specs
}
