use super::super::language::extract_language_from_text;
use super::super::specs::parse_specs_from_text;
use super::tokens::{
    is_audio_channel_fraction, is_compound_tech_join, is_non_group_token, is_valid_group_candidate,
};
use regex::Regex;
use std::sync::OnceLock;

pub(super) fn strip_trailing_revision_tags(mut s: &str) -> &str {
    loop {
        let cleaned = strip_trailing_square_brackets(
            s.trim_end_matches(|c: char| c.is_whitespace() || c == ')')
                .trim(),
        );
        if let Some((before, tail)) = cleaned.rsplit_once('.') {
            let low = tail.trim().to_ascii_lowercase();
            let is_revision = matches!(
                low.as_str(),
                "v2" | "v3" | "v4" | "v5" | "repack" | "proper" | "fixed" | "end" | "fin"
            );
            if is_revision && !before.trim().is_empty() {
                s = before.trim_end();
                continue;
            }
        }
        return cleaned;
    }
}

/// Splits a trailing token like `HEVC-WiKi`, `x265-VCB-Studio`, `Atmos-ADWeb@M-Team`, or
/// `1-ADWeb@MTeam` (from `DDP5.1-ADWeb@MTeam`) at the first hyphen whose left side is a tech/spec
/// token, while preserving internal hyphens inside release group names such as `VCB-Studio` or
/// `DBD-Raws`.
pub(super) fn split_tech_prefix_before_hyphen<'a>(
    segment: &'a str,
    before_dot: Option<&str>,
) -> Option<&'a str> {
    if is_non_group_token(segment) {
        return None;
    }
    for (idx, ch) in segment.char_indices() {
        if ch != '-' {
            continue;
        }
        let left = &segment[..idx];
        let right = &segment[idx + 1..];
        if left.is_empty() || right.is_empty() {
            continue;
        }
        if is_compound_tech_join(left, right) {
            continue;
        }
        let left_is_tech = is_non_group_token(left)
            || !parse_specs_from_text(left, false).is_empty()
            || !extract_language_from_text(left).is_empty()
            || is_audio_channel_fraction(before_dot, left);
        if left_is_tech && is_valid_group_candidate(right) {
            return Some(right);
        }
    }
    None
}

fn strip_trailing_square_brackets(mut s: &str) -> &str {
    loop {
        let trimmed = s.trim_end();
        if let Some(without_close) = trimmed.strip_suffix(']') {
            if let Some(open_pos) = without_close.rfind('[') {
                let before = without_close[..open_pos].trim_end();
                if !before.is_empty() {
                    s = before;
                    continue;
                }
            }
        }
        if let Some(without_close) = trimmed.strip_suffix('】') {
            if let Some(open_pos) = without_close.rfind('【') {
                let before = without_close[..open_pos].trim_end();
                if !before.is_empty() {
                    s = before;
                    continue;
                }
            }
        }
        return trimmed;
    }
}

fn strip_one_leading_delimiter(s: &str) -> &str {
    let trimmed = s.trim_start();
    trimmed
        .strip_prefix(['-', '.', '_'])
        .map_or(trimmed, str::trim_start)
}

pub(super) fn extract_group_from_residual_tail(
    residual: &str,
    before_residual: Option<&str>,
) -> Option<String> {
    let after_delim = strip_one_leading_delimiter(residual).trim();
    if after_delim.is_empty() {
        return None;
    }
    // If the residual after the last tech/lang token has a dot (e.g. `60fps.VCB-Studio` or
    // `CR.LoliHouse`), take the final dot segment so unrecognized middle tags don't pollute group.
    let (before_dot, candidate) = match after_delim.rsplit_once('.') {
        Some((head, tail)) if !tail.trim().is_empty() => (Some(head), tail.trim()),
        _ => (before_residual, after_delim),
    };
    if let Some(group) = split_tech_prefix_before_hyphen(candidate, before_dot) {
        return Some(group.to_string());
    }
    if is_valid_group_candidate(candidate) {
        Some(candidate.to_string())
    } else {
        None
    }
}

pub(super) fn find_last_season_episode_end(scan: &str) -> Option<usize> {
    static RE_SE_SPAN: OnceLock<Regex> = OnceLock::new();
    let re = RE_SE_SPAN.get_or_init(|| {
        Regex::new(r"(?i)(?:^|[^a-z0-9])(s\d{1,2}e\d{1,4}(?:[-~]e?\d{1,4})?)(?:[^a-z0-9]|$)")
            .unwrap()
    });
    re.captures_iter(scan)
        .filter_map(|c| c.get(1).map(|m| m.end()))
        .last()
}
