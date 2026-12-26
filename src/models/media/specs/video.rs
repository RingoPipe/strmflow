use regex::Regex;
use std::sync::OnceLock;

pub(super) fn extract_resolution(scan: &str) -> Option<(String, usize)> {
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

pub(super) fn extract_video_codec(scan: &str) -> Option<(String, usize)> {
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

pub(super) fn extract_hdr_range(scan: &str) -> (String, Option<usize>) {
    static RE_HDR: OnceLock<Regex> = OnceLock::new();
    let re_hdr = RE_HDR.get_or_init(|| {
        Regex::new(r"(?i)(dolby[\s._-]*vision|dovi|dv|hdr10\+|hdr10plus|hdr10|hlg|hdr)").unwrap()
    });

    let mut best_hdr: Option<(u8, &'static str)> = None;
    let mut max_end: Option<usize> = None;
    let mut offset = 0usize;

    while offset < scan.len() {
        let Some(m_match) = re_hdr.find_at(scan, offset) else {
            break;
        };
        let start = m_match.start();
        let end = m_match.end();
        let left_ok = scan[..start]
            .chars()
            .next_back()
            .is_none_or(|c| !c.is_ascii_alphanumeric());
        let right_ok = scan[end..]
            .chars()
            .next()
            .is_none_or(|c| !c.is_ascii_alphanumeric());

        if left_ok && right_ok {
            max_end = Some(max_end.map_or(end, |prev| prev.max(end)));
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
            if best_hdr.is_none_or(|(p, _)| candidate.0 > p) {
                best_hdr = Some(candidate);
            }
            offset = end;
        } else {
            offset = start + scan[start..].chars().next().map_or(1, char::len_utf8);
        }
    }

    let label = best_hdr.map_or_else(String::new, |(_, l)| l.to_string());
    (label, max_end)
}

pub(super) fn extract_bit_depth(scan: &str) -> Option<(String, usize)> {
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
