use regex::Regex;
use std::sync::OnceLock;

pub(super) fn extract_audio_codec(scan: &str) -> Option<(String, usize)> {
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
