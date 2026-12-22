use super::ast::template_mentions_var;
use super::compiler::compile_filename_template;
use crate::models::media::{
    contains_season_episode_token, extract_language_from_text, is_non_group_token,
    parse_media_specs, parse_specs_from_text, strip_known_media_extension, ParsedMediaSpecs,
};
use regex::Regex;
use serde::Serialize;
use std::sync::OnceLock;

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct MpTemplateParseResult {
    /// Source that produced the match: "movie_template" | "tv_template" | "regex_fallback"
    pub matched_by: String,
    pub specs: ParsedMediaSpecs,
    pub title: String,
    pub year: String,
    pub season_episode: String,
    pub quality: String,
    pub media_specs: String,
}

fn extract_stem(path_or_name: &str) -> &str {
    let file_name = path_or_name
        .trim()
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(path_or_name.trim());
    strip_known_media_extension(file_name)
}

fn format_season_episode_parts(season_raw: &str, episode_raw: &str) -> String {
    let format_part = |raw: &str, prefix_char: char, allow_ep_prefix: bool| -> String {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return String::new();
        }
        let rest = if allow_ep_prefix {
            trimmed
                .strip_prefix("EP")
                .or_else(|| trimmed.strip_prefix("Ep"))
                .or_else(|| trimmed.strip_prefix("eP"))
                .or_else(|| trimmed.strip_prefix("ep"))
                .or_else(|| trimmed.strip_prefix('E'))
                .or_else(|| trimmed.strip_prefix('e'))
                .unwrap_or(trimmed)
        } else {
            trimmed
                .strip_prefix(prefix_char)
                .or_else(|| trimmed.strip_prefix(prefix_char.to_ascii_lowercase()))
                .unwrap_or(trimmed)
        }
        .trim();
        if rest.is_empty() {
            return String::new();
        }
        if let Ok(num) = rest.parse::<u32>() {
            format!("{}{:02}", prefix_char, num)
        } else {
            format!("{}{}", prefix_char, rest.to_ascii_uppercase())
        }
    };

    let season = format_part(season_raw, 'S', false);
    let episode = format_part(episode_raw, 'E', true);
    match (season.is_empty(), episode.is_empty()) {
        (false, false) => format!("{}{}", season, episode),
        (true, false) => episode,
        (false, true) => season,
        (true, true) => String::new(),
    }
}

pub(super) fn try_apply_template(
    template: &str,
    stem: &str,
) -> Option<(ParsedMediaSpecs, String, String, String)> {
    let re = compile_filename_template(template)?;
    let caps = re.captures(stem)?;

    let cap_str = |name: &str| -> String {
        let prefix = format!("{}__", name);
        for group_name in re.capture_names().flatten() {
            let matches_key = group_name == name
                || group_name.strip_prefix(&prefix).is_some_and(|suffix| {
                    !suffix.is_empty() && suffix.bytes().all(|b| b.is_ascii_digit())
                });
            if matches_key {
                if let Some(m) = caps.name(group_name) {
                    let val = m.as_str().trim();
                    if !val.is_empty() {
                        return val.to_string();
                    }
                }
            }
        }
        String::new()
    };

    let title = cap_str("title");
    let year = cap_str("year");
    let mut season_episode = cap_str("season_episode").to_ascii_uppercase();
    if season_episode.is_empty() {
        season_episode = format_season_episode_parts(&cap_str("season"), &cap_str("episode"));
    }

    let mut specs = ParsedMediaSpecs::default();
    for field in [
        "video_format",
        "resource_type",
        "video_codec",
        "audio_codec",
        "effect",
    ] {
        let val = cap_str(field);
        if !val.is_empty() {
            specs.merge_fallback(parse_specs_from_text(&val, false));
        }
    }

    let raw_lang = cap_str("language");
    if !raw_lang.is_empty() {
        let parsed_lang = extract_language_from_text(&raw_lang);
        specs.language = if parsed_lang.is_empty() {
            raw_lang
        } else {
            parsed_lang
        };
    }

    let raw_custom = cap_str("customization");
    let custom_specs = if !raw_custom.is_empty() {
        let parsed = parse_specs_from_text(&raw_custom, false);
        if specs.language.is_empty() {
            let lang = extract_language_from_text(&raw_custom);
            if !lang.is_empty() {
                specs.language = lang;
            }
        }
        specs.merge_fallback(parsed.clone());
        parsed
    } else {
        ParsedMediaSpecs::default()
    };

    let mut raw_group = cap_str("release_group");
    if !raw_custom.is_empty()
        && !raw_group.is_empty()
        && custom_specs.is_empty()
        && extract_language_from_text(&raw_custom).is_empty()
    {
        let joined = format!("{}-{}", raw_custom, raw_group);
        if stem.ends_with(&joined)
            && !is_non_group_token(&raw_custom)
            && !is_non_group_token(&joined)
        {
            raw_group = joined;
        }
    }
    if !raw_group.is_empty() && !is_non_group_token(&raw_group) {
        specs.release_group = raw_group;
    }

    if specs.is_empty() && year.is_empty() && season_episode.is_empty() {
        return None;
    }

    Some((specs, title, year, season_episode))
}

/// Anchor-guided template fallback: when a real filename has missing un-guarded fields or
/// extra unmodeled tech tags (e.g. `.x265` not listed in the template), anchor on `SxxExx` or
/// `(YYYY)` per the template's kind and let the span-residual parser extract specs and group from
/// the post-anchor tail without splitting `-`/`.`/`@` inside `title` or `release_group`.
pub(super) fn try_anchor_guided_template(
    template: &str,
    stem: &str,
) -> Option<(ParsedMediaSpecs, String, String, String)> {
    static RE_SE: OnceLock<Regex> = OnceLock::new();
    static RE_YEAR_PAREN: OnceLock<Regex> = OnceLock::new();

    if template_mentions_var(template, "season_episode")
        || (template_mentions_var(template, "season") && template_mentions_var(template, "episode"))
    {
        let re_se = RE_SE.get_or_init(|| {
            Regex::new(r"(?i)(?:^|[^a-z0-9])(s\d{1,2}e\d{1,4}(?:[-~]e?\d{1,4})?)(?:[^a-z0-9]|$)")
                .unwrap()
        });
        if let Some(caps) = re_se.captures(stem) {
            if let Some(m) = caps.get(1) {
                let title = stem[..m.start()]
                    .trim()
                    .trim_end_matches(|c: char| c.is_whitespace() || matches!(c, '-' | '.' | '_'))
                    .trim()
                    .to_string();
                let season_episode = m.as_str().to_ascii_uppercase();
                let tail_with_anchor = &stem[m.start()..];
                let specs = parse_specs_from_text(tail_with_anchor, true);
                if !specs.is_empty() {
                    return Some((specs, title, String::new(), season_episode));
                }
            }
        }
    }

    if template_mentions_var(template, "year") {
        let re_yr = RE_YEAR_PAREN.get_or_init(|| Regex::new(r"\(((?:19|20)\d{2})\)").unwrap());
        if let Some(caps) = re_yr.captures(stem) {
            if let (Some(full), Some(yr)) = (caps.get(0), caps.get(1)) {
                let title = stem[..full.start()]
                    .trim()
                    .trim_end_matches(|c: char| c.is_whitespace() || matches!(c, '-' | '.' | '_'))
                    .trim()
                    .to_string();
                let tail = stem[full.end()..].trim();
                let specs = parse_specs_from_text(tail, true);
                if !specs.is_empty() {
                    return Some((specs, title, yr.as_str().to_string(), String::new()));
                }
            }
        }
    }

    None
}

/// Parses media specs using configured MoviePilot/NEO rename templates first, then falls back
/// to the built-in general filename regex parser for any remaining empty fields.
pub fn parse_media_specs_with_templates(
    path_or_name: &str,
    media_kind: &str,
    movie_template: &str,
    tv_template: &str,
) -> MpTemplateParseResult {
    let stem = extract_stem(path_or_name);
    let fallback_specs = parse_media_specs(path_or_name);

    let prefer_tv = if media_kind.eq_ignore_ascii_case("movie") {
        false
    } else if media_kind.eq_ignore_ascii_case("episode")
        || media_kind.eq_ignore_ascii_case("series")
        || media_kind.eq_ignore_ascii_case("tv")
    {
        true
    } else {
        contains_season_episode_token(stem)
    };

    let order: [(&str, &str); 2] = if prefer_tv {
        [
            ("tv_template", tv_template),
            ("movie_template", movie_template),
        ]
    } else {
        [
            ("movie_template", movie_template),
            ("tv_template", tv_template),
        ]
    };

    for (label, tpl) in order {
        if tpl.trim().is_empty() {
            continue;
        }
        if let Some((mut specs, title, year, season_episode)) =
            try_apply_template(tpl, stem).or_else(|| try_anchor_guided_template(tpl, stem))
        {
            specs.merge_fallback(fallback_specs.clone());
            let quality = specs.quality_label();
            let media_specs = specs.summary_line();
            return MpTemplateParseResult {
                matched_by: label.to_string(),
                specs,
                title,
                year,
                season_episode,
                quality,
                media_specs,
            };
        }
    }

    let quality = fallback_specs.quality_label();
    let media_specs = fallback_specs.summary_line();
    MpTemplateParseResult {
        matched_by: "regex_fallback".to_string(),
        specs: fallback_specs,
        title: String::new(),
        year: String::new(),
        season_episode: String::new(),
        quality,
        media_specs,
    }
}
