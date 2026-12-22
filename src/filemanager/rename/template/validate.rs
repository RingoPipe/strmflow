use std::collections::HashMap;

pub(super) fn is_non_group_suffix(lower: &str) -> bool {
    matches!(
        lower,
        "dl" | "rip" | "ray" | "hd" | "1080p" | "2160p" | "720p" | "hevc" | "x265" | "x264"
    )
}

pub(super) fn parse_season_override(overrides: &HashMap<String, String>) -> Option<u32> {
    overrides
        .get("season")
        .and_then(|v| v.trim().trim_start_matches(['S', 's']).parse::<u32>().ok())
}

pub(super) fn normalize_override_value(key: &str, raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if key == "ext" && !trimmed.starts_with('.') {
        return Some(format!(".{}", trimmed));
    }
    Some(trimmed.to_string())
}

pub(super) fn sanitize_filename_chars(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut prev_space = false;
    for ch in raw.chars() {
        if matches!(ch, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') || ch.is_control() {
            continue;
        }
        if ch == ' ' {
            if !prev_space {
                out.push(' ');
            }
            prev_space = true;
        } else {
            out.push(ch);
            prev_space = false;
        }
    }
    out.trim().to_string()
}
