use super::language::extract_language_from_text;
use super::path::is_season_episode_token;
use super::specs::parse_specs_from_text;
use regex::Regex;
use std::sync::OnceLock;

const NON_GROUP_EXACT_TOKENS: &[&str] = &[
    "2160p",
    "4k",
    "uhd",
    "1440p",
    "1080p",
    "1080i",
    "720p",
    "576p",
    "480p",
    "web",
    "dl",
    "web-dl",
    "webdl",
    "webrip",
    "bluray",
    "blu-ray",
    "bdrip",
    "remux",
    "hdtv",
    "dvdrip",
    "hevc",
    "h265",
    "h.265",
    "x265",
    "avc",
    "h264",
    "h.264",
    "x264",
    "av1",
    "vp9",
    "hdr",
    "hdr10",
    "hdr10+",
    "dv",
    "dovi",
    "sdr",
    "hlg",
    "10bit",
    "8bit",
    "12bit",
    "aac",
    "flac",
    "ac3",
    "eac3",
    "ddp",
    "ddp5.1",
    "dts",
    "truehd",
    "atmos",
    "opus",
    "chs",
    "cht",
    "chs&cht",
    "chs_cht",
    "jpsc",
    "jptc",
    "gb",
    "big5",
    "jpn",
    "eng",
    "chi",
    "zh",
    "cn",
    "sc",
    "tc",
    "ass",
    "srt",
    "sub",
    "fin",
    "end",
    "ova",
    "oad",
    "sp",
    "special",
    "specials",
    "v2",
    "v3",
    "repack",
    "proper",
    "complete",
    "uncensored",
    "thumb",
    "poster",
    "fanart",
    "clearlogo",
    "old",
    "new",
    "sample",
    "ray",
    "hd",
    "ma",
    "dd",
    "mp4",
    "mkv",
    "strm",
    "nfo",
    "pcm",
    "lpcm",
    "ma10p",
    "ma444-10p",
    "hi10p",
    "hevc10",
    "avc8",
    "bdremux",
    "bd-remux",
    "bd-rip",
    "2flac",
    "flacx2",
    "2aac",
    "aacx2",
    "dd+",
    "ddp2.0",
    "ddp7.1",
    "aac2.0",
    "bdmv",
    "tvrip",
];

const NON_GROUP_PREFIXES: &[&str] = &["s0", "s1", "e0", "e1"];

const NON_GROUP_SUBSTRINGS: &[&str] = &[
    "简", "繁", "内封", "内嵌", "外挂", "双语", "中字", "中英", "国粤", "国语", "粤语", "合集",
    "全集", "完结", "season", "tmdbid=", "imdbid=",
];

pub(crate) fn is_non_group_token(token: &str) -> bool {
    let low = token.trim().to_ascii_lowercase();
    if low.is_empty() || low.len() > 48 || low.chars().all(|c| c.is_ascii_digit()) {
        return true;
    }
    NON_GROUP_EXACT_TOKENS.contains(&low.as_str())
        || NON_GROUP_PREFIXES
            .iter()
            .any(|prefix| low.starts_with(prefix))
        || NON_GROUP_SUBSTRINGS
            .iter()
            .any(|substr| low.contains(substr))
}

fn strip_trailing_revision_tags(mut s: &str) -> &str {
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

fn is_valid_group_candidate(candidate: &str) -> bool {
    let trimmed = candidate.trim();
    let cand_chars = trimmed.chars().count();
    if !(2..=48).contains(&cand_chars) {
        return false;
    }
    let has_letter_or_cjk = trimmed
        .chars()
        .any(|c| c.is_ascii_alphabetic() || (!c.is_ascii() && !c.is_whitespace()));
    let valid_chars = trimmed.chars().all(|c| {
        !c.is_whitespace() && !matches!(c, '/' | '\\' | '[' | ']' | '(' | ')' | '【' | '】')
    });
    has_letter_or_cjk && valid_chars && !is_non_group_token(trimmed)
}

fn is_anchor_segment(seg: &str) -> bool {
    let trimmed = seg.trim();
    !trimmed.is_empty()
        && (!parse_specs_from_text(trimmed, false).is_empty()
            || !extract_language_from_text(trimmed).is_empty()
            || is_season_episode_token(trimmed))
}

fn is_compound_tech_join(left: &str, right: &str) -> bool {
    let left_low = left.to_ascii_lowercase();
    let right_low = right.to_ascii_lowercase();
    let right_first = right_low.split('-').next().unwrap_or("");
    matches!(
        (left_low.as_str(), right_first),
        ("web", "dl" | "rip")
            | ("blu", "ray")
            | ("bd", "rip" | "remux")
            | ("dts", "hd" | "x" | "ma")
            | ("hd", "ma" | "tv" | "dvd")
            | ("e", "ac3" | "ac")
            | ("dd", "p" | "plus")
            | ("h" | "x", "264" | "265")
            | ("vc", "1")
            | ("ac", "3")
            | ("av", "1")
            | ("ma444", "10p")
    )
}

fn is_audio_channel_fraction(before_dot: Option<&str>, left: &str) -> bool {
    if !matches!(left, "0" | "1") {
        return false;
    }
    let Some(prefix) = before_dot else {
        return false;
    };
    let prev_tok = prefix
        .rsplit(['.', ' ', '_', '-', ']'])
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    matches!(prev_tok.as_str(), "2" | "5" | "7")
        || prev_tok.ends_with('5')
        || prev_tok.ends_with('7')
        || prev_tok.ends_with('2')
}

/// Splits a trailing token like `HEVC-WiKi`, `x265-VCB-Studio`, `Atmos-ADWeb@M-Team`, or
/// `1-ADWeb@MTeam` (from `DDP5.1-ADWeb@MTeam`) at the first hyphen whose left side is a tech/spec
/// token, while preserving internal hyphens inside release group names such as `VCB-Studio` or
/// `DBD-Raws`.
fn split_tech_prefix_before_hyphen<'a>(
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
        return trimmed;
    }
}

fn strip_one_leading_delimiter(s: &str) -> &str {
    let trimmed = s.trim_start();
    if let Some(rest) = trimmed.strip_prefix('-') {
        return rest.trim_start();
    }
    if let Some(rest) = trimmed.strip_prefix('.') {
        return rest.trim_start();
    }
    if let Some(rest) = trimmed.strip_prefix('_') {
        return rest.trim_start();
    }
    trimmed
}

fn extract_group_from_residual_tail(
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

fn find_last_season_episode_end(scan: &str) -> Option<usize> {
    static RE_SE_SPAN: OnceLock<Regex> = OnceLock::new();
    let re = RE_SE_SPAN.get_or_init(|| {
        Regex::new(r"(?i)(?:^|[^a-z0-9])(s\d{1,2}e\d{1,4}(?:[-~]e?\d{1,4})?)(?:[^a-z0-9]|$)")
            .unwrap()
    });
    re.captures_iter(scan)
        .filter_map(|c| c.get(1).map(|m| m.end()))
        .last()
}

pub(super) fn extract_release_group_from_stem_with_anchor(
    stem: &str,
    last_tech_or_lang_end: Option<usize>,
) -> String {
    static RE_LEADING_BRACKET: OnceLock<Regex> = OnceLock::new();
    static RE_TRAILING_AT: OnceLock<Regex> = OnceLock::new();

    let trimmed = stem.trim();
    if trimmed.is_empty() {
        return String::new();
    }

    // Leading anime fansub bracket prefix (supports joint groups with `&` / `@`), e.g.
    // `[NC-Raws]`, `[VCB-Studio]`, `[LoliHouse&桜都字幕组]`, `【幻樱字幕组】`.
    let re_bracket = RE_LEADING_BRACKET
        .get_or_init(|| Regex::new(r"^(?:\[([^\[\]]{2,48})\]|【([^【】]{2,48})】)").unwrap());
    if let Some(caps) = re_bracket.captures(trimmed) {
        let candidate = caps
            .get(1)
            .or_else(|| caps.get(2))
            .map(|m| m.as_str().trim())
            .unwrap_or("");
        if !is_non_group_token(candidate) {
            return candidate.to_string();
        }
    }

    // Strip trailing size/annotation brackets like `[10.5GB]` and revision suffixes like `.v2`.
    let tail_clean = strip_trailing_revision_tags(trimmed);
    if tail_clean.is_empty() {
        return String::new();
    }

    // Span-residual extraction: keep everything after the last recognized tech/language span (or
    // explicitly delimited season_episode anchor) intact so internal `-`, `@`, `&`, CJK, or
    // superscripts (`VCB-Studio`, `DBD-Raws`, `Cr@Nest@ADWeb`) are preserved.
    let clamped_tech_end = last_tech_or_lang_end.map(|end| end.min(tail_clean.len()));
    let (anchor_end, has_tech_or_lang_anchor) = match clamped_tech_end {
        Some(end) => (Some(end), true),
        None => (find_last_season_episode_end(tail_clean), false),
    };
    if let Some(end_idx) = anchor_end {
        if end_idx < tail_clean.len() && tail_clean.is_char_boundary(end_idx) {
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
            if has_valid_delim {
                if let Some(group) =
                    extract_group_from_residual_tail(residual, Some(&tail_clean[..end_idx]))
                {
                    return group;
                }
            }
        }
    }

    // Dot-separated tail fallback when the group has a tech prefix in the same segment.
    if let Some((before_dot, raw_tail)) = tail_clean.rsplit_once('.') {
        let seg = raw_tail.trim();
        if !seg.contains(char::is_whitespace) {
            if let Some(group) = split_tech_prefix_before_hyphen(seg, Some(before_dot)) {
                return group.to_string();
            }
            if is_valid_group_candidate(seg) {
                let prev_seg = before_dot
                    .rsplit(['.', ' ', '_', ']'])
                    .next()
                    .unwrap_or("")
                    .trim();
                if is_anchor_segment(prev_seg) {
                    return seg.to_string();
                }
            }
        }
    }

    // Whitespace / hyphen-separated tail fallback.
    if let Some(last_tok) = tail_clean.split_whitespace().last() {
        if let Some(after_dash) = last_tok.strip_prefix('-') {
            if is_valid_group_candidate(after_dash) {
                return after_dash.to_string();
            }
        }
        if let Some(group) = split_tech_prefix_before_hyphen(last_tok, None) {
            return group.to_string();
        }
        if let Some(prefix_before_sep) = tail_clean
            .strip_suffix(last_tok)
            .map(str::trim_end)
            .and_then(|s| s.strip_suffix('-'))
            .map(str::trim_end)
        {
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
                return last_tok.to_string();
            }
        }
    }

    // Fallback trailing `@Group` when no dot or hyphen anchor matched.
    let re_at = RE_TRAILING_AT
        .get_or_init(|| Regex::new(r"@([A-Za-z][A-Za-z0-9_-]{1,24})(?:\[[^\]]*\])*$").unwrap());
    if let Some(caps) = re_at.captures(tail_clean) {
        let candidate = caps.get(1).map(|m| m.as_str().trim()).unwrap_or("");
        if !is_non_group_token(candidate) {
            return candidate.to_string();
        }
    }

    String::new()
}
