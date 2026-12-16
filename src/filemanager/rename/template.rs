use super::super::types::{FmBatchRenameRule, FmRenameTemplateToken};
use super::rules::parse_episode_parts;
use regex::Regex;
use std::collections::HashMap;
use std::sync::OnceLock;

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
        if !matches!(
            low.as_str(),
            "dl" | "rip" | "ray" | "hd" | "1080p" | "2160p" | "720p" | "hevc" | "x265" | "x264"
        ) {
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

fn extract_media_fields(
    stem: &str,
    ext: &str,
    idx: usize,
    rule: &FmBatchRenameRule,
) -> HashMap<&'static str, String> {
    let (ep_title, det_season, det_ep, _) = parse_episode_parts(stem);
    let pad = rule.ep_pad.clamp(1, 6);

    let title = clean_detected_title(if !ep_title.is_empty() {
        &ep_title
    } else {
        stem
    });
    let year = year_regex()
        .captures(stem)
        .map(|c| c[1].to_string())
        .unwrap_or_default();
    let override_season = rule
        .field_overrides
        .get("season")
        .and_then(|v| v.trim().trim_start_matches(['S', 's']).parse::<u32>().ok());
    let season_num = override_season.or(det_season);
    let season = season_num.map(|s| format!("{:02}", s)).unwrap_or_default();
    let episode = det_ep
        .map(|e| {
            format!(
                "{:0width$}",
                e.saturating_add(rule.ep_offset).max(0),
                width = pad
            )
        })
        .unwrap_or_default();
    let season_episode = match (season_num, det_ep) {
        (Some(s), Some(e)) => format!(
            "S{:02}E{:0width$}",
            s,
            e.saturating_add(rule.ep_offset).max(0),
            width = pad
        ),
        (None, Some(e)) => format!(
            "S01E{:0width$}",
            e.saturating_add(rule.ep_offset).max(0),
            width = pad
        ),
        _ => String::new(),
    };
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
    let seq_num = rule
        .start_num
        .saturating_add(idx.saturating_mul(rule.step.max(1)));
    let index = format!("{:0width$}", seq_num, width = pad);

    HashMap::from([
        ("title", title),
        ("year", year),
        ("season", season),
        ("episode", episode),
        ("season_episode", season_episode),
        ("resolution", resolution),
        ("video_codec", video_codec),
        ("audio_codec", audio_codec),
        ("source", source),
        ("release_group", release_group),
        ("subtitle_tag", subtitle_tag),
        ("custom", String::new()),
        ("index", index),
        ("stem", stem.to_string()),
        ("ext", ext.to_string()),
    ])
}

fn sanitize_filename_chars(raw: &str) -> String {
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

fn resolve_token_value(
    token: &FmRenameTemplateToken,
    auto_fields: &HashMap<&'static str, String>,
    overrides: &HashMap<String, String>,
) -> String {
    let key = token.value.trim();
    if let Some(ov) = overrides.get(key) {
        let trimmed = ov.trim();
        if !trimmed.is_empty() {
            if key == "ext" && !trimmed.starts_with('.') {
                return format!(".{}", trimmed);
            }
            return trimmed.to_string();
        }
    }
    auto_fields.get(key).cloned().unwrap_or_default()
}

pub(super) fn apply_template_tokens_rule(
    stem: &str,
    ext: &str,
    idx: usize,
    rule: &FmBatchRenameRule,
) -> String {
    if rule.template_tokens.is_empty() {
        return format!("{}{}", stem, ext);
    }
    let auto_fields = extract_media_fields(stem, ext, idx, rule);
    let mut out = String::new();
    for tok in &rule.template_tokens {
        if tok.kind == "text" {
            out.push_str(&tok.value);
            continue;
        }
        let val = resolve_token_value(tok, &auto_fields, &rule.field_overrides);
        if val.is_empty() {
            if !tok.optional {
                out.push_str(&tok.prefix);
                out.push_str(&tok.suffix);
            }
            continue;
        }
        out.push_str(&tok.prefix);
        out.push_str(&val);
        out.push_str(&tok.suffix);
    }
    sanitize_filename_chars(&out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tok_field(key: &str, prefix: &str, suffix: &str, optional: bool) -> FmRenameTemplateToken {
        FmRenameTemplateToken {
            kind: "field".into(),
            value: key.into(),
            prefix: prefix.into(),
            suffix: suffix.into(),
            optional,
        }
    }

    fn tok_text(text: &str) -> FmRenameTemplateToken {
        FmRenameTemplateToken {
            kind: "text".into(),
            value: text.into(),
            prefix: String::new(),
            suffix: String::new(),
            optional: false,
        }
    }

    fn base_template_rule(tokens: Vec<FmRenameTemplateToken>) -> FmBatchRenameRule {
        FmBatchRenameRule {
            mode: "template".into(),
            find: String::new(),
            replace: String::new(),
            use_regex: false,
            case_sensitive: false,
            include_ext: false,
            prefix: String::new(),
            suffix: String::new(),
            trim_start: 0,
            trim_end: 0,
            title: String::new(),
            season: None,
            ep_offset: 0,
            ep_pad: 2,
            keep_tags: false,
            start_num: 1,
            step: 1,
            template: String::new(),
            template_tokens: tokens,
            field_overrides: HashMap::new(),
        }
    }

    #[test]
    fn test_template_tokens_auto_extract_and_omit_empty_optional_blocks() {
        let mut rule = base_template_rule(vec![
            tok_field("title", "", "", false),
            tok_field("year", " (", ")", true),
            tok_text(" - "),
            tok_field("season_episode", "", "", true),
            tok_field("resolution", " - ", "", true),
            tok_field("video_codec", ".", "", true),
            tok_field("audio_codec", ".", "", true),
            tok_field("custom", ".", "", true),
            tok_field("release_group", ".", "", true),
            tok_field("ext", "", "", false),
        ]);

        let out = apply_template_tokens_rule(
            "[LoliHouse] Frieren S01E05 1080p x265 FLAC",
            ".mkv",
            0,
            &rule,
        );
        assert_eq!(out, "Frieren - S01E05 - 1080p.HEVC.FLAC.LoliHouse.mkv");

        // User overrides custom placeholder and missing year across the batch
        rule.field_overrides.insert("year".into(), "2023".into());
        rule.field_overrides.insert("custom".into(), "BDRip".into());
        let out_override = apply_template_tokens_rule(
            "[LoliHouse] Frieren S01E05 1080p x265 FLAC",
            ".mkv",
            0,
            &rule,
        );
        assert_eq!(
            out_override,
            "Frieren (2023) - S01E05 - 1080p.HEVC.FLAC.BDRip.LoliHouse.mkv"
        );
    }

    #[test]
    fn test_template_tokens_omit_missing_optional_fields_cleanly() {
        let rule = base_template_rule(vec![
            tok_field("title", "", "", false),
            tok_field("year", " (", ")", true),
            tok_field("resolution", " - ", "", true),
            tok_field("video_codec", ".", "", true),
            tok_field("release_group", ".", "", true),
            tok_field("ext", "", "", false),
        ]);
        let out = apply_template_tokens_rule("Spirited Away (2001) 1080p", ".mp4", 0, &rule);
        assert_eq!(out, "Spirited Away (2001) - 1080p.mp4");
    }

    #[test]
    fn test_template_mode_preserves_detected_season_and_honors_override() {
        let mut rule = base_template_rule(vec![
            tok_field("title", "", "", false),
            tok_field("season_episode", " - ", "", true),
            tok_field("ext", "", "", false),
        ]);
        // Even if a stale caller sends episode-tab season=1, template mode keeps detected S02
        rule.season = Some(1);
        let kept = apply_template_tokens_rule("Show S02E05", ".mkv", 0, &rule);
        assert_eq!(kept, "Show - S02E05.mkv");

        // Explicit field_overrides["season"] overrides detected season
        rule.field_overrides.insert("season".into(), "S03".into());
        let overridden = apply_template_tokens_rule("Show S02E05", ".mkv", 0, &rule);
        assert_eq!(overridden, "Show - S03E05.mkv");
    }

    #[test]
    fn test_template_mode_saturating_arithmetic_handles_extreme_values() {
        let mut rule = base_template_rule(vec![
            tok_field("title", "", "", false),
            tok_field("season_episode", " - ", "", true),
            tok_field("index", " #", "", false),
            tok_field("ext", "", "", false),
        ]);
        rule.ep_offset = i32::MAX;
        rule.start_num = usize::MAX;
        rule.step = usize::MAX;
        let out = apply_template_tokens_rule("Show S01E05", ".mkv", 2, &rule);
        assert_eq!(out, format!("Show - S01E{} #{}.mkv", i32::MAX, usize::MAX));

        rule.ep_offset = i32::MIN;
        let out_neg = apply_template_tokens_rule("Show S01E05", ".mkv", 0, &rule);
        assert_eq!(out_neg, format!("Show - S01E00 #{}.mkv", usize::MAX));
    }

    #[test]
    fn test_template_mode_preserves_dotfiles_and_bracketed_years() {
        let rule = base_template_rule(vec![
            tok_field("title", "", "", false),
            tok_field("year", " (", ")", true),
            tok_field("season_episode", " - ", "", true),
            tok_field("ext", "", "", false),
        ]);
        assert_eq!(
            apply_template_tokens_rule(".gitignore", "", 0, &rule),
            ".gitignore"
        );
        assert_eq!(
            apply_template_tokens_rule("Spirited Away [2001] 1080p", ".mkv", 0, &rule),
            "Spirited Away (2001).mkv"
        );
    }
}
