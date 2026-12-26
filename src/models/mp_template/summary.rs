use super::matcher::parse_media_specs_with_templates;
use crate::models::media::MediaActivityRecord;

/// Builds a concise, deduplicated release/spec summary for a dashboard media activity row.
///
/// Uses configured MoviePilot/NEO rename templates first, then falls back to built-in regex
/// extraction so users without MP templates still get clean release summaries.
#[must_use]
pub fn build_activity_release_summary(
    rec: &MediaActivityRecord,
    movie_template: &str,
    tv_template: &str,
) -> Option<String> {
    if rec.action == "folder_deleted" {
        return None;
    }
    let source_name = if !rec.file_name.trim().is_empty() {
        rec.file_name.as_str()
    } else if !rec.rel_path.trim().is_empty() {
        rec.rel_path.as_str()
    } else {
        return None;
    };

    let ep_low = rec.episode_label.to_ascii_lowercase();
    let media_kind = if rec
        .episode_label
        .as_bytes()
        .windows(2)
        .any(|w| w[0].eq_ignore_ascii_case(&b's') && w[1].is_ascii_digit())
    {
        "episode"
    } else {
        "movie"
    };

    let parsed =
        parse_media_specs_with_templates(source_name, media_kind, movie_template, tv_template);
    let specs = parsed.specs;

    let mut parts: Vec<String> = Vec::new();
    let mut push_unique = |val: &str| {
        let trimmed = val.trim();
        if trimmed.is_empty() {
            return;
        }
        if !parts.iter().any(|p| p.eq_ignore_ascii_case(trimmed)) {
            parts.push(trimmed.to_string());
        }
    };

    if !specs.resolution.is_empty() && !ep_low.contains(&specs.resolution.to_ascii_lowercase()) {
        push_unique(&specs.resolution);
    }
    push_unique(&specs.source);
    push_unique(&specs.video_codec);
    if !specs.hdr_range.is_empty() {
        push_unique(&specs.hdr_range);
    } else if !specs.bit_depth.is_empty() {
        push_unique(&specs.bit_depth);
    }
    push_unique(&specs.language);
    push_unique(&specs.release_group);

    if parts.is_empty() {
        None
    } else {
        Some(parts.join(" · "))
    }
}
