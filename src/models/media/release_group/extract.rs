use super::super::language::extract_language_from_text;
use super::super::specs::parse_specs_from_text;
use super::parsing::{
    extract_group_from_residual_tail, find_last_season_episode_end,
    split_tech_prefix_before_hyphen, strip_trailing_revision_tags,
};
use super::tokens::{is_anchor_segment, is_non_group_token, is_valid_group_candidate};
use regex::Regex;
use std::sync::OnceLock;

fn extract_leading_bracket_group(trimmed: &str) -> Option<String> {
    static RE_LEADING_BRACKET: OnceLock<Regex> = OnceLock::new();
    // Leading anime fansub bracket prefix (supports joint groups with `&` / `@`), e.g.
    // `[NC-Raws]`, `[VCB-Studio]`, `[LoliHouse&桜都字幕组]`, `【幻樱字幕组】`.
    let re_bracket = RE_LEADING_BRACKET
        .get_or_init(|| Regex::new(r"^(?:\[([^\[\]]{2,48})\]|【([^【】]{2,48})】)").unwrap());
    let caps = re_bracket.captures(trimmed)?;
    let candidate = caps
        .get(1)
        .or_else(|| caps.get(2))
        .map(|m| m.as_str().trim())
        .unwrap_or("");
    (!is_non_group_token(candidate)).then(|| candidate.to_string())
}

fn extract_from_anchor_residual(
    tail_clean: &str,
    last_tech_or_lang_end: Option<usize>,
) -> Option<String> {
    // Span-residual extraction: keep everything after the last recognized tech/language span (or
    // explicitly delimited season_episode anchor) intact so internal `-`, `@`, `&`, CJK, or
    // superscripts (`VCB-Studio`, `DBD-Raws`, `Cr@Nest@ADWeb`) are preserved.
    let clamped_tech_end = last_tech_or_lang_end.map(|end| end.min(tail_clean.len()));
    let (anchor_end, has_tech_or_lang_anchor) = match clamped_tech_end {
        Some(end) => (Some(end), true),
        None => (find_last_season_episode_end(tail_clean), false),
    };
    let end_idx = anchor_end?;
    if end_idx >= tail_clean.len() || !tail_clean.is_char_boundary(end_idx) {
        return None;
    }
    let residual = &tail_clean[end_idx..];
    // Without a tech/language anchor, require an explicit non-whitespace delimiter
    // (`.`, `-`, `_`) immediately after `SxxExx` so episode titles after spaces are not
    // misclassified as release groups.
    let has_valid_delim = residual.chars().next().is_some_and(|c| {
        if has_tech_or_lang_anchor {
            c.is_whitespace() || matches!(c, '.' | '-' | '_')
        } else {
            matches!(c, '.' | '-' | '_')
        }
    });
    if !has_valid_delim {
        return None;
    }
    extract_group_from_residual_tail(residual, Some(&tail_clean[..end_idx]))
}

fn extract_from_dot_tail(tail_clean: &str) -> Option<String> {
    // Dot-separated tail fallback when the group has a tech prefix in the same segment.
    let (before_dot, raw_tail) = tail_clean.rsplit_once('.')?;
    let seg = raw_tail.trim();
    if seg.contains(char::is_whitespace) {
        return None;
    }
    if let Some(group) = split_tech_prefix_before_hyphen(seg, Some(before_dot)) {
        return Some(group.to_string());
    }
    if is_valid_group_candidate(seg) {
        let prev_seg = before_dot
            .rsplit(['.', ' ', '_', ']'])
            .next()
            .unwrap_or("")
            .trim();
        if is_anchor_segment(prev_seg) {
            return Some(seg.to_string());
        }
    }
    None
}

fn extract_from_whitespace_tail(tail_clean: &str) -> Option<String> {
    // Whitespace / hyphen-separated tail fallback.
    let last_tok = tail_clean.split_whitespace().last()?;
    if let Some(after_dash) = last_tok.strip_prefix('-') {
        if is_valid_group_candidate(after_dash) {
            return Some(after_dash.to_string());
        }
    }
    if let Some(group) = split_tech_prefix_before_hyphen(last_tok, None) {
        return Some(group.to_string());
    }
    let prefix_before_sep = tail_clean
        .strip_suffix(last_tok)
        .map(str::trim_end)
        .and_then(|s| s.strip_suffix('-'))
        .map(str::trim_end)?;
    let prev_tok = prefix_before_sep
        .rsplit(['.', ' ', '_', ']'])
        .next()
        .unwrap_or("")
        .trim();
    // Require a tech or language anchor before ` - <group>` so `Show - S01E01 - Title`
    // does not treat the episode title as a release group.
    let prev_is_tech_or_lang = !prev_tok.is_empty()
        && (!parse_specs_from_text(prev_tok, false).is_empty()
            || !extract_language_from_text(prev_tok).is_empty());
    if prev_is_tech_or_lang && is_valid_group_candidate(last_tok) {
        return Some(last_tok.to_string());
    }
    None
}

fn extract_trailing_at_group(tail_clean: &str) -> Option<String> {
    static RE_TRAILING_AT: OnceLock<Regex> = OnceLock::new();
    // Fallback trailing `@Group` when no dot or hyphen anchor matched.
    let re_at = RE_TRAILING_AT
        .get_or_init(|| Regex::new(r"@([A-Za-z][A-Za-z0-9_-]{1,24})(?:\[[^\]]*\])*$").unwrap());
    let caps = re_at.captures(tail_clean)?;
    let candidate = caps.get(1).map(|m| m.as_str().trim()).unwrap_or("");
    (!is_non_group_token(candidate)).then(|| candidate.to_string())
}

pub(in super::super) fn extract_release_group_from_stem_with_anchor(
    stem: &str,
    last_tech_or_lang_end: Option<usize>,
) -> String {
    let trimmed = stem.trim();
    if trimmed.is_empty() {
        return String::new();
    }

    if let Some(group) = extract_leading_bracket_group(trimmed) {
        return group;
    }

    // Strip trailing size/annotation brackets like `[10.5GB]` and revision suffixes like `.v2`.
    let tail_clean = strip_trailing_revision_tags(trimmed);
    if tail_clean.is_empty() {
        return String::new();
    }

    extract_from_anchor_residual(tail_clean, last_tech_or_lang_end)
        .or_else(|| extract_from_dot_tail(tail_clean))
        .or_else(|| extract_from_whitespace_tail(tail_clean))
        .or_else(|| extract_trailing_at_group(tail_clean))
        .unwrap_or_default()
}
