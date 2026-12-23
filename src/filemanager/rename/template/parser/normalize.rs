pub(super) fn normalize_resolution(raw: &str) -> String {
    match raw.to_ascii_lowercase().as_str() {
        "4k" | "uhd" => "2160p".to_string(),
        other => other.to_string(),
    }
}

pub(super) fn normalize_video_codec(raw: &str) -> String {
    match raw.to_ascii_lowercase().as_str() {
        "hevc" | "h265" | "h.265" | "x265" => "HEVC".to_string(),
        "avc" | "h264" | "h.264" | "x264" => "H.264".to_string(),
        "av1" => "AV1".to_string(),
        "vp9" => "VP9".to_string(),
        other => other.to_ascii_uppercase(),
    }
}

pub(super) fn normalize_audio_codec(raw: &str) -> String {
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

pub(super) fn normalize_source(raw: &str) -> String {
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
