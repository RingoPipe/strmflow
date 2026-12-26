use super::anchor::try_anchor_guided_template;
use super::normalize::extract_stem;
use super::template_match::try_apply_template;
use crate::models::media::{contains_season_episode_token, parse_media_specs, ParsedMediaSpecs};
use serde::Serialize;

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct MpTemplateParseResult {
    /// Source that produced the match: `movie_template` | `tv_template` | `regex_fallback`
    pub matched_by: String,
    pub specs: ParsedMediaSpecs,
    pub title: String,
    pub year: String,
    pub season_episode: String,
    pub quality: String,
    pub media_specs: String,
}

/// Parses media specs using configured MoviePilot/NEO rename templates first, then falls back
/// to the built-in general filename regex parser for any remaining empty fields.
#[must_use]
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
            specs.merge_fallback(fallback_specs);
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
