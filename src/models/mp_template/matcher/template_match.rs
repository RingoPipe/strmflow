use super::super::compiler::compile_filename_template;
use super::normalize::format_season_episode_parts;
use crate::models::media::{
    extract_language_from_text, is_non_group_token, parse_specs_from_text, ParsedMediaSpecs,
};

pub(in super::super) fn try_apply_template(
    template: &str,
    stem: &str,
) -> Option<(ParsedMediaSpecs, String, String, String)> {
    let re = compile_filename_template(template)?;
    let caps = re.captures(stem)?;

    let cap_str = |name: &str| -> &str {
        for group_name in re.capture_names().flatten() {
            let matches_key = group_name == name
                || group_name
                    .strip_prefix(name)
                    .and_then(|rest| rest.strip_prefix("__"))
                    .is_some_and(|suffix| {
                        !suffix.is_empty() && suffix.bytes().all(|b| b.is_ascii_digit())
                    });
            if matches_key {
                if let Some(m) = caps.name(group_name) {
                    let val = m.as_str().trim();
                    if !val.is_empty() {
                        return val;
                    }
                }
            }
        }
        ""
    };

    let title = cap_str("title").to_string();
    let year = cap_str("year").to_string();
    let mut season_episode = cap_str("season_episode").to_ascii_uppercase();
    if season_episode.is_empty() {
        season_episode = format_season_episode_parts(cap_str("season"), cap_str("episode"));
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
            specs.merge_fallback(parse_specs_from_text(val, false));
        }
    }

    let raw_lang = cap_str("language");
    if !raw_lang.is_empty() {
        let parsed_lang = extract_language_from_text(raw_lang);
        specs.language = if parsed_lang.is_empty() {
            raw_lang.to_string()
        } else {
            parsed_lang
        };
    }

    let raw_custom = cap_str("customization");
    let mut custom_has_lang = false;
    let custom_specs_empty = if raw_custom.is_empty() {
        true
    } else {
        let parsed = parse_specs_from_text(raw_custom, false);
        let lang = extract_language_from_text(raw_custom);
        if !lang.is_empty() {
            custom_has_lang = true;
            if specs.language.is_empty() {
                specs.language = lang;
            }
        }
        let is_empty = parsed.is_empty();
        specs.merge_fallback(parsed);
        is_empty
    };

    let mut raw_group = cap_str("release_group").to_string();
    if !raw_custom.is_empty() && !raw_group.is_empty() && custom_specs_empty && !custom_has_lang {
        let joined = format!("{raw_custom}-{raw_group}");
        if stem.ends_with(&joined)
            && !is_non_group_token(raw_custom)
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
