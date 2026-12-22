use regex::Regex;
use serde::{Deserialize, Serialize};
use std::path::Path;
use std::sync::OnceLock;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MediaActivityRecord {
    #[serde(default)]
    pub id: i64,
    pub created_at: String,
    pub task_id: String,
    pub task_name: String,
    /// "added" | "updated" | "deleted" | "folder_deleted" | "spared"
    pub action: String,
    pub media_title: String,
    pub episode_label: String,
    pub file_name: String,
    pub rel_path: String,
    pub file_size: i64,
    pub meta_gc_count: usize,
    #[serde(default)]
    pub poster_url: Option<String>,
    #[serde(default)]
    pub emby_web_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub release_summary: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EmbyLibraryBrief {
    pub name: String,
    pub item_id: String,
    pub locations: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EmbyLibrarySummary {
    pub server_id: String,
    pub server_name: String,
    pub public_host: String,
    pub emby_server_uid: String,
    pub movie_count: i64,
    pub series_count: i64,
    pub episode_count: i64,
    pub libraries: Vec<EmbyLibraryBrief>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EmbyPosterItem {
    pub server_id: String,
    pub server_name: String,
    pub emby_server_uid: String,
    pub item_id: String,
    pub name: String,
    pub item_type: String,
    pub year: Option<i64>,
    pub rating: Option<f64>,
    pub child_count: Option<i64>,
    pub library_id: String,
    pub library_name: String,
    pub date_created: String,
    pub has_primary_image: bool,
    pub poster_url: Option<String>,
    pub emby_web_url: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DashboardMediaResp {
    pub emby_connected: bool,
    pub emby_summaries: Vec<EmbyLibrarySummary>,
    pub latest_items: Vec<EmbyPosterItem>,
    pub recent_added: Vec<MediaActivityRecord>,
    pub recent_deleted: Vec<MediaActivityRecord>,
    pub today_added_count: usize,
    pub today_deleted_count: usize,
}

const KNOWN_MEDIA_OR_SUB_EXTS: &[&str] = &[
    "strm", "mkv", "mp4", "avi", "ts", "m2ts", "mts", "iso", "mov", "wmv", "flv", "rmvb", "rm",
    "webm", "m4v", "mpg", "mpeg", "vob", "ogm", "divx", "ass", "srt", "ssa", "sup", "sub", "idx",
    "vtt", "smi",
];

pub(super) fn strip_known_media_extension(file_name: &str) -> &str {
    let trimmed = file_name.trim();
    if let Some((stem, ext)) = trimmed.rsplit_once('.') {
        if !stem.is_empty()
            && KNOWN_MEDIA_OR_SUB_EXTS
                .iter()
                .any(|known| ext.eq_ignore_ascii_case(known))
        {
            return stem.trim();
        }
    }
    trimmed
}

pub(super) fn is_season_episode_token(seg: &str) -> bool {
    static RE_SEASON_EP_EXACT: OnceLock<Regex> = OnceLock::new();
    let re = RE_SEASON_EP_EXACT
        .get_or_init(|| Regex::new(r"(?i)^S\d{1,2}E\d{1,4}(?:[-~]E?\d{1,4})?$").unwrap());
    re.is_match(seg.trim())
}

pub(super) fn contains_season_episode_token(text: &str) -> bool {
    static RE_SEASON_EP_TOKEN: OnceLock<Regex> = OnceLock::new();
    let re = RE_SEASON_EP_TOKEN.get_or_init(|| {
        Regex::new(r"(?i)(?:^|[^A-Za-z0-9])S\d{1,2}E\d{1,4}(?:[^A-Za-z0-9]|$)").unwrap()
    });
    re.is_match(text)
}

fn is_season_folder(seg: &str) -> bool {
    let low = seg.to_lowercase();
    low.starts_with("season")
        || low.starts_with("special")
        || low == "sp"
        || low == "ova"
        || (seg.starts_with('S') && seg.len() <= 3 && seg[1..].chars().all(|c| c.is_ascii_digit()))
}

fn is_year_only_folder(seg: &str) -> bool {
    seg.len() == 4 && seg.chars().all(|c| c.is_ascii_digit())
}

/// Parses a relative STRM/video path like
/// `BanG.Dream!.YUME∞MITA (2026)/Season 1/BanG.Dream!.YUME∞MITA S01E13 1080p.mkv`
/// into `(media_title, episode_label, file_name)`.
pub fn parse_media_title_and_episode(rel_path: &str) -> (String, String, String) {
    let norm = rel_path.replace('\\', "/");
    let parts: Vec<&str> = norm.split('/').filter(|s| !s.is_empty()).collect();
    if parts.is_empty() {
        return (String::new(), String::new(), String::new());
    }
    let file_name = parts.last().copied().unwrap_or("").to_string();
    let stem = Path::new(&file_name)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or(&file_name)
        .to_string();

    // Pick series/movie folder name (skip `Season N` / `Specials` / pure 4-digit year folder like `1905`)
    let mut folder_title = String::new();
    for seg in parts.iter().take(parts.len().saturating_sub(1)).rev() {
        if !is_season_folder(seg) && !is_year_only_folder(seg) {
            folder_title = seg.to_string();
            break;
        }
    }
    let raw_title = if folder_title.is_empty() {
        stem.clone()
    } else {
        folder_title
    };
    // Strip trailing ` (2026)` year tag for cleaner display & Emby title matching
    let clean_title = strip_trailing_year_tag(&raw_title);

    // Extract SxxExx / Exx / quality tag from filename stem
    let ep_label = extract_episode_badge(&stem);
    (clean_title, ep_label, file_name)
}

fn strip_trailing_year_tag(s: &str) -> String {
    let t = s.trim();
    if t.ends_with(')') && t.len() > 7 {
        if let Some(pos) = t.rfind('(') {
            let inside = &t[pos + 1..t.len() - 1];
            if inside.len() == 4 && inside.chars().all(|c| c.is_ascii_digit()) {
                return t[..pos].trim().to_string();
            }
        }
    }
    t.to_string()
}

fn extract_episode_badge(stem: &str) -> String {
    let bytes = stem.as_bytes();
    let mut found_ep = String::new();
    for i in 0..bytes.len() {
        if (bytes[i] == b'S' || bytes[i] == b's') && i + 4 < bytes.len() {
            let mut j = i + 1;
            while j < bytes.len() && bytes[j].is_ascii_digit() {
                j += 1;
            }
            if j > i + 1 && j < bytes.len() && (bytes[j] == b'E' || bytes[j] == b'e') {
                let mut k = j + 1;
                while k < bytes.len() && bytes[k].is_ascii_digit() {
                    k += 1;
                }
                if k > j + 1 {
                    found_ep = stem[i..k].to_uppercase();
                    break;
                }
            }
        }
    }
    let lower = stem.to_lowercase();
    let quality = if lower.contains("2160p") || lower.contains("4k") {
        "2160p"
    } else if lower.contains("1080p") {
        "1080p"
    } else if lower.contains("720p") {
        "720p"
    } else {
        ""
    };
    match (found_ep.is_empty(), quality.is_empty()) {
        (false, false) => format!("{} · {}", found_ep, quality),
        (false, true) => found_ep,
        (true, false) => quality.to_string(),
        (true, true) => String::new(),
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ParsedMediaSpecs {
    pub resolution: String,
    pub source: String,
    pub video_codec: String,
    pub hdr_range: String,
    pub bit_depth: String,
    pub audio_codec: String,
    pub release_group: String,
    pub language: String,
}

impl ParsedMediaSpecs {
    pub fn is_empty(&self) -> bool {
        self.resolution.is_empty()
            && self.source.is_empty()
            && self.video_codec.is_empty()
            && self.hdr_range.is_empty()
            && self.bit_depth.is_empty()
            && self.audio_codec.is_empty()
            && self.release_group.is_empty()
            && self.language.is_empty()
    }

    pub fn video_tokens(&self) -> Vec<String> {
        let mut tokens: Vec<String> = Vec::new();
        if !self.resolution.is_empty() {
            tokens.push(self.resolution.clone());
        }
        if !self.video_codec.is_empty() {
            tokens.push(self.video_codec.clone());
        }
        if !self.hdr_range.is_empty() {
            tokens.push(self.hdr_range.clone());
        } else if !self.bit_depth.is_empty() {
            tokens.push(self.bit_depth.clone());
        }
        tokens
    }

    pub fn spec_tokens(&self) -> Vec<String> {
        let mut tokens: Vec<String> = Vec::new();
        if !self.resolution.is_empty() {
            tokens.push(self.resolution.clone());
        }
        if !self.source.is_empty() {
            tokens.push(self.source.clone());
        }
        if !self.video_codec.is_empty() {
            tokens.push(self.video_codec.clone());
        }
        if !self.hdr_range.is_empty() {
            tokens.push(self.hdr_range.clone());
        } else if !self.bit_depth.is_empty() {
            tokens.push(self.bit_depth.clone());
        }
        if !self.audio_codec.is_empty() {
            tokens.push(self.audio_codec.clone());
        }
        tokens
    }

    /// Combined quality label pairing source and resolution (e.g. `WEB-DL 1080p`, `REMUX 2160p`).
    pub fn quality_label(&self) -> String {
        match (self.source.is_empty(), self.resolution.is_empty()) {
            (false, false) => format!("{} {}", self.source, self.resolution),
            (false, true) => self.source.clone(),
            (true, false) => self.resolution.clone(),
            (true, true) => String::new(),
        }
    }

    pub fn video_summary_line(&self) -> String {
        self.video_tokens().join(" ")
    }

    pub fn summary_line(&self) -> String {
        self.spec_tokens().join(" ")
    }

    pub fn merge_fallback(&mut self, other: ParsedMediaSpecs) {
        if self.resolution.is_empty() {
            self.resolution = other.resolution;
        }
        if self.source.is_empty() {
            self.source = other.source;
        }
        if self.video_codec.is_empty() {
            self.video_codec = other.video_codec;
        }
        if self.hdr_range.is_empty() {
            self.hdr_range = other.hdr_range;
        }
        if self.bit_depth.is_empty() {
            self.bit_depth = other.bit_depth;
        }
        if self.audio_codec.is_empty() {
            self.audio_codec = other.audio_codec;
        }
        if self.release_group.is_empty() {
            self.release_group = other.release_group;
        }
        if self.language.is_empty() {
            self.language = other.language;
        }
    }
}

pub(crate) fn is_non_group_token(token: &str) -> bool {
    let low = token.trim().to_ascii_lowercase();
    if low.is_empty() || low.len() > 48 {
        return true;
    }
    if low.chars().all(|c| c.is_ascii_digit()) {
        return true;
    }
    matches!(
        low.as_str(),
        "2160p"
            | "4k"
            | "uhd"
            | "1440p"
            | "1080p"
            | "1080i"
            | "720p"
            | "576p"
            | "480p"
            | "web"
            | "dl"
            | "web-dl"
            | "webdl"
            | "webrip"
            | "bluray"
            | "blu-ray"
            | "bdrip"
            | "remux"
            | "hdtv"
            | "dvdrip"
            | "hevc"
            | "h265"
            | "h.265"
            | "x265"
            | "avc"
            | "h264"
            | "h.264"
            | "x264"
            | "av1"
            | "vp9"
            | "hdr"
            | "hdr10"
            | "hdr10+"
            | "dv"
            | "dovi"
            | "sdr"
            | "hlg"
            | "10bit"
            | "8bit"
            | "12bit"
            | "aac"
            | "flac"
            | "ac3"
            | "eac3"
            | "ddp"
            | "ddp5.1"
            | "dts"
            | "truehd"
            | "atmos"
            | "opus"
            | "chs"
            | "cht"
            | "chs&cht"
            | "chs_cht"
            | "jpsc"
            | "jptc"
            | "gb"
            | "big5"
            | "jpn"
            | "eng"
            | "chi"
            | "zh"
            | "cn"
            | "sc"
            | "tc"
            | "ass"
            | "srt"
            | "sub"
            | "fin"
            | "end"
            | "ova"
            | "oad"
            | "sp"
            | "special"
            | "specials"
            | "v2"
            | "v3"
            | "repack"
            | "proper"
            | "complete"
            | "uncensored"
            | "thumb"
            | "poster"
            | "fanart"
            | "clearlogo"
            | "old"
            | "new"
            | "sample"
            | "ray"
            | "hd"
            | "ma"
            | "dd"
            | "mp4"
            | "mkv"
            | "strm"
            | "nfo"
            | "pcm"
            | "lpcm"
            | "ma10p"
            | "ma444-10p"
            | "hi10p"
            | "hevc10"
            | "avc8"
            | "bdremux"
            | "bd-remux"
            | "bd-rip"
            | "2flac"
            | "flacx2"
            | "2aac"
            | "aacx2"
            | "dd+"
            | "ddp2.0"
            | "ddp7.1"
            | "aac2.0"
            | "bdmv"
            | "tvrip"
    ) || low.starts_with("s0")
        || low.starts_with("s1")
        || low.starts_with("e0")
        || low.starts_with("e1")
        || low.contains("简")
        || low.contains("繁")
        || low.contains("内封")
        || low.contains("内嵌")
        || low.contains("外挂")
        || low.contains("双语")
        || low.contains("中字")
        || low.contains("中英")
        || low.contains("国粤")
        || low.contains("国语")
        || low.contains("粤语")
        || low.contains("合集")
        || low.contains("全集")
        || low.contains("完结")
        || low.contains("season")
        || low.contains("tmdbid=")
        || low.contains("imdbid=")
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

fn extract_release_group_from_stem_with_anchor(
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

const CJK_SUBTITLE_LANG_PATTERN: &str = concat!(
    r"(?:",
    r"(?:内封|内嵌|外挂)(?:简繁日|简繁英|简繁|简日|繁日|简英|繁英|中英|中日|国粤|国日|国语|粤语|简中|繁中|简体|繁体|双语|中字)(?:双语|双字|多语|特效|官字|软字幕|硬字幕|字幕){0,2}",
    r"|",
    r"(?:简繁日|简繁英|简繁|简日|繁日|简英|繁英|中英|中日|国粤|国日|国语|粤语|简中|繁中|简体|繁体|中字)(?:双语|双字|多语|特效|官字|内封|内嵌|外挂|软字幕|硬字幕|字幕){0,3}",
    r")",
);

fn extract_language_with_span(scan: &str) -> (String, Option<usize>) {
    static RE_CJK_LANG: OnceLock<Regex> = OnceLock::new();
    static RE_BRACKET_SEG: OnceLock<Regex> = OnceLock::new();

    if scan.trim().is_empty() {
        return (String::new(), None);
    }

    // Prefer explicit CJK subtitle/language tags like `简繁日内封`, `简繁特效`, `简日双语内封`, `内封简繁特效`, `中英双字`, `国粤双语`
    let re_cjk = RE_CJK_LANG.get_or_init(|| Regex::new(CJK_SUBTITLE_LANG_PATTERN).unwrap());
    if let Some(m) = re_cjk.find(scan) {
        return (m.as_str().to_string(), Some(m.end()));
    }

    // Fallback to ASCII subtitle/language tags strictly inside `[...]` or `【...】`
    let re_bracket = RE_BRACKET_SEG
        .get_or_init(|| Regex::new(r"(?:\[([^\[\]]{2,96})\]|【([^【】]{2,96})】)").unwrap());
    let mut has_sc = false;
    let mut has_tc = false;
    let mut has_jp = false;
    let mut max_end: Option<usize> = None;
    for caps in re_bracket.captures_iter(scan) {
        let seg = caps
            .get(1)
            .or_else(|| caps.get(2))
            .map(|m| m.as_str().trim())
            .unwrap_or("");
        let mut matched_seg = false;
        for raw_chunk in
            seg.split(|c: char| c.is_whitespace() || matches!(c, '&' | '+' | '/' | ',' | '_' | '|'))
        {
            let chunk = raw_chunk.trim();
            if chunk.is_empty() || chunk.contains('-') {
                continue;
            }
            match chunk.to_ascii_lowercase().as_str() {
                "chs" | "sc" => {
                    has_sc = true;
                    matched_seg = true;
                }
                "gb" if !seg.chars().any(|c| c.is_ascii_digit()) => {
                    has_sc = true;
                    matched_seg = true;
                }
                "cht" | "big5" | "tc" => {
                    has_tc = true;
                    matched_seg = true;
                }
                "jpn" | "jp" => {
                    has_jp = true;
                    matched_seg = true;
                }
                "jpsc" => {
                    has_jp = true;
                    has_sc = true;
                    matched_seg = true;
                }
                "jptc" => {
                    has_jp = true;
                    has_tc = true;
                    matched_seg = true;
                }
                _ => {}
            }
        }
        if matched_seg {
            if let Some(full) = caps.get(0) {
                max_end = Some(max_end.map_or(full.end(), |prev| prev.max(full.end())));
            }
        }
    }
    let lang = match (has_sc, has_tc, has_jp) {
        (true, true, true) => "简繁日".to_string(),
        (true, true, false) => "简繁".to_string(),
        (true, false, true) => "简日双语".to_string(),
        (false, true, true) => "繁日双语".to_string(),
        (true, false, false) => "简中".to_string(),
        (false, true, false) => "繁中".to_string(),
        _ => String::new(),
    };
    (lang, max_end)
}

pub(crate) fn extract_language_from_text(scan: &str) -> String {
    extract_language_with_span(scan).0
}

pub(crate) fn parse_specs_from_text(scan: &str, extract_group: bool) -> ParsedMediaSpecs {
    static RE_RES: OnceLock<Regex> = OnceLock::new();
    static RE_HDR: OnceLock<Regex> = OnceLock::new();
    static RE_BIT: OnceLock<Regex> = OnceLock::new();
    static RE_VCODEC: OnceLock<Regex> = OnceLock::new();
    static RE_AUDIO: OnceLock<Regex> = OnceLock::new();
    static RE_SOURCE: OnceLock<Regex> = OnceLock::new();

    let mut specs = ParsedMediaSpecs::default();
    let scan = scan.trim();
    if scan.is_empty() {
        return specs;
    }
    let mut max_span_end: Option<usize> = None;
    let mut record_end = |end: usize| {
        max_span_end = Some(max_span_end.map_or(end, |prev| prev.max(end)));
    };

    let re_res = RE_RES.get_or_init(|| {
        Regex::new(r"(?i)(?:^|[^a-z0-9])(4320p|3840x2160|2160p|4k|uhd|1440p|1920x1080|1080p|1080i|1280x720|720p|576p|480p)(?:[^a-z0-9]|$)")
            .unwrap()
    });
    if let Some(caps) = re_res.captures(scan) {
        if let Some(m_match) = caps.get(1) {
            record_end(m_match.end());
            let m = m_match.as_str().to_ascii_lowercase();
            specs.resolution = match m.as_str() {
                "4320p" => "8K",
                "3840x2160" | "2160p" | "4k" | "uhd" => "2160p",
                "1440p" => "1440p",
                "1920x1080" | "1080p" => "1080p",
                "1080i" => "1080i",
                "1280x720" | "720p" => "720p",
                "576p" => "576p",
                "480p" => "480p",
                _ => "",
            }
            .to_string();
        }
    }

    let re_source = RE_SOURCE.get_or_init(|| {
        Regex::new(r"(?i)(?:^|[^a-z0-9])(bd[\s._-]*remux|remux|uhd[\s._-]*blu[\s._-]*ray|blu[\s._-]*ray|bd[\s._-]*rip|bdmv|web[\s._-]*dl|webrip|hdtv|tvrip|dvdrip)(?:[^a-z0-9]|$)")
            .unwrap()
    });
    static RE_REMUX: OnceLock<Regex> = OnceLock::new();
    let re_remux = RE_REMUX.get_or_init(|| {
        Regex::new(r"(?i)(?:^|[^a-z0-9])((?:bd[\s._-]*)?remux)(?:[^a-z0-9]|$)").unwrap()
    });
    if let Some(caps) = re_remux.captures(scan) {
        if let Some(m_match) = caps.get(1) {
            record_end(m_match.end());
        }
        specs.source = "REMUX".to_string();
    } else if let Some(caps) = re_source.captures(scan) {
        if let Some(m_match) = caps.get(1) {
            record_end(m_match.end());
            let m = m_match.as_str().to_ascii_lowercase();
            specs.source = if m.contains("uhd") {
                "UHD BluRay"
            } else if m.contains("blu") {
                "BluRay"
            } else if m.contains("bdmv") {
                "BDMV"
            } else if m.contains("bd") && m.contains("rip") {
                "BDRip"
            } else if m.contains("webrip") {
                "WEBRip"
            } else if m.contains("web") {
                "WEB-DL"
            } else if m.contains("hdtv") {
                "HDTV"
            } else if m.contains("tvrip") {
                "TVRip"
            } else {
                "DVDRip"
            }
            .to_string();
        }
    }

    let re_vcodec = RE_VCODEC.get_or_init(|| {
        Regex::new(
            r"(?i)(?:^|[^a-z0-9])(av1|hevc(?:10)?|h\.?265|x265|avc|h\.?264|x264|vp9|vc-?1)(?:[^a-z0-9]|$)",
        )
        .unwrap()
    });
    if let Some(caps) = re_vcodec.captures(scan) {
        if let Some(m_match) = caps.get(1) {
            record_end(m_match.end());
            let m = m_match.as_str().to_ascii_lowercase();
            specs.video_codec = if m == "av1" {
                "AV1"
            } else if m.contains("265") || m.starts_with("hevc") {
                "HEVC"
            } else if m.contains("264") || m == "avc" {
                "AVC"
            } else if m == "vp9" {
                "VP9"
            } else {
                "VC-1"
            }
            .to_string();
        }
    }

    let re_hdr = RE_HDR.get_or_init(|| {
        Regex::new(r"(?i)\b(dolby[\s._-]*vision|dovi|dv|hdr10\+|hdr10plus|hdr10|hlg|hdr)\b")
            .unwrap()
    });
    let mut best_hdr: Option<(u8, &'static str)> = None;
    let scan_low = scan.to_ascii_lowercase();
    if let Some(pos) = scan_low.find("hdr10+") {
        record_end(pos + "hdr10+".len());
        best_hdr = Some((4, "HDR10+"));
    }
    for caps in re_hdr.captures_iter(scan) {
        if let Some(m_match) = caps.get(1) {
            record_end(m_match.end());
            let m = m_match.as_str().to_ascii_lowercase();
            let candidate = if m.contains("vision") || m == "dovi" || m == "dv" {
                (5, "DoVi")
            } else if m.contains("10plus") || m == "hdr10+" {
                (4, "HDR10+")
            } else if m.contains("10") {
                (3, "HDR10")
            } else if m == "hlg" {
                (2, "HLG")
            } else {
                (1, "HDR")
            };
            if best_hdr.map(|(p, _)| candidate.0 > p).unwrap_or(true) {
                best_hdr = Some(candidate);
            }
        }
    }
    if let Some((_, label)) = best_hdr {
        specs.hdr_range = label.to_string();
    }

    let re_bit = RE_BIT.get_or_init(|| {
        Regex::new(
            r"(?i)(?:^|[^a-z0-9])(12[\s._-]*bit|10[\s._-]*bit|8[\s._-]*bit|ma10p|ma444[\s._-]*10p|hi10p|hevc10)(?:[^a-z0-9]|$)",
        )
        .unwrap()
    });
    if let Some(caps) = re_bit.captures(scan) {
        if let Some(m_match) = caps.get(1) {
            record_end(m_match.end());
            let m = m_match.as_str().to_ascii_lowercase();
            specs.bit_depth = if m.contains("12") {
                "12bit"
            } else if m.contains("10") {
                "10bit"
            } else {
                "8bit"
            }
            .to_string();
        }
    }

    let re_audio = RE_AUDIO.get_or_init(|| {
        Regex::new(r"(?i)(?:^|[^a-z0-9])(truehd(?:[\s._-]+(?:7\.1|5\.1|2\.0))?[\s._-]*atmos|truehd|dts[\s._-]*hd[\s._-]*ma|dts[\s._-]*x|ddp(?:[\s._-]+(?:7\.1|5\.1|2\.0))?[\s._-]*atmos|dd\+(?:[\s._-]*(?:7\.1|5\.1|2\.0))?[\s._-]*atmos|ddp[\s._-]*(?:7\.1|5\.1|2\.0)|dd\+[\s._-]*(?:7\.1|5\.1|2\.0)|ddp|dd\+|e-?ac-?3|dd5\.1|ac-?3|[234]?flac(?:x[234])?|[234]?aac(?:x[234]|[\s._-]*2\.0)?|opus|dts)(?:[^a-z0-9]|$)")
            .unwrap()
    });
    if let Some(caps) = re_audio.captures(scan) {
        if let Some(m_match) = caps.get(1) {
            record_end(m_match.end());
            let m = m_match.as_str().to_ascii_lowercase();
            specs.audio_codec = if m.contains("truehd") && m.contains("atmos") {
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
            }
            .to_string();
        }
    }

    let (lang, lang_end) = extract_language_with_span(scan);
    if let Some(end) = lang_end {
        record_end(end);
    }
    specs.language = lang;

    if extract_group {
        specs.release_group = extract_release_group_from_stem_with_anchor(scan, max_span_end);
    }
    specs
}

/// Parses resolution, source, video codec, HDR range, bit depth, audio codec, and release group
/// from a media filename or path (filename stem takes priority over immediate parent folder).
pub fn parse_media_specs(path_or_name: &str) -> ParsedMediaSpecs {
    let norm = path_or_name.replace('\\', "/");
    let parts: Vec<&str> = norm
        .split('/')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    let Some(&file_name) = parts.last() else {
        return ParsedMediaSpecs::default();
    };
    let stem = strip_known_media_extension(file_name);

    let mut specs = parse_specs_from_text(stem, true);
    if parts.len() >= 2 {
        let parent = parts[parts.len() - 2];
        if !is_season_folder(parent) && !is_year_only_folder(parent) {
            specs.merge_fallback(parse_specs_from_text(parent, false));
        } else if is_season_folder(parent) && parts.len() >= 3 {
            let grand = parts[parts.len() - 3];
            if !is_season_folder(grand) && !is_year_only_folder(grand) {
                specs.merge_fallback(parse_specs_from_text(grand, false));
            }
        }
    }
    specs
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_empty_and_slash_only_paths() {
        assert_eq!(
            parse_media_title_and_episode(""),
            (String::new(), String::new(), String::new())
        );
        assert_eq!(
            parse_media_title_and_episode("///"),
            (String::new(), String::new(), String::new())
        );
        assert_eq!(
            parse_media_title_and_episode("\\\\\\"),
            (String::new(), String::new(), String::new())
        );
    }

    #[test]
    fn test_parse_series_with_season_year_and_quality() {
        let (title, ep, file) = parse_media_title_and_episode(
            "BanG.Dream!.YUME∞MITA (2026)/Season 1/BanG.Dream!.YUME∞MITA S01E13 1080p.mkv",
        );
        assert_eq!(title, "BanG.Dream!.YUME∞MITA");
        assert_eq!(ep, "S01E13 · 1080p");
        assert_eq!(file, "BanG.Dream!.YUME∞MITA S01E13 1080p.mkv");
    }

    #[test]
    fn test_parse_windows_backslash_path_and_lowercase_episode() {
        let (title, ep, file) = parse_media_title_and_episode(
            r"Shows\Breaking Bad (2008)\Season 02\Breaking.Bad.s02e05.2160p.mkv",
        );
        assert_eq!(title, "Breaking Bad");
        assert_eq!(ep, "S02E05 · 2160p");
        assert_eq!(file, "Breaking.Bad.s02e05.2160p.mkv");
    }

    #[test]
    fn test_parse_skips_season_special_sp_ova_short_s_and_year_folders() {
        let (title, ep, file) =
            parse_media_title_and_episode("Anime/Frieren (2023)/Specials/Frieren S00E01 720p.mp4");
        assert_eq!(title, "Frieren");
        assert_eq!(ep, "S00E01 · 720p");
        assert_eq!(file, "Frieren S00E01 720p.mp4");

        let (title2, ep2, file2) =
            parse_media_title_and_episode("Anime/Steins Gate (2011)/SP/OVA/S01/1905/clip.4K.mkv");
        assert_eq!(title2, "Steins Gate");
        assert_eq!(ep2, "2160p");
        assert_eq!(file2, "clip.4K.mkv");
    }

    #[test]
    fn test_parse_falls_back_to_stem_when_all_parent_folders_skipped() {
        let (title, ep, file) = parse_media_title_and_episode("2025/Inception (2010).mkv");
        assert_eq!(title, "Inception");
        assert_eq!(ep, "");
        assert_eq!(file, "Inception (2010).mkv");
    }

    #[test]
    fn test_parse_unicode_cjk_title_and_episode_without_quality() {
        let (title, ep, file) = parse_media_title_and_episode(
            "动漫/葬送的芙莉莲 (2023)/Season 1/葬送的芙莉莲 S01E28.mkv",
        );
        assert_eq!(title, "葬送的芙莉莲");
        assert_eq!(ep, "S01E28");
        assert_eq!(file, "葬送的芙莉莲 S01E28.mkv");
    }

    #[test]
    fn test_strip_trailing_year_tag_edge_cases() {
        assert_eq!(strip_trailing_year_tag("Dune (2021)"), "Dune");
        assert_eq!(strip_trailing_year_tag("  Dune (2021)  "), "Dune");
        assert_eq!(
            strip_trailing_year_tag("The Office (US)"),
            "The Office (US)"
        );
        assert_eq!(strip_trailing_year_tag("(2021)"), "(2021)");
        assert_eq!(strip_trailing_year_tag("NoYear"), "NoYear");
    }

    #[test]
    fn test_extract_episode_badge_variants() {
        assert_eq!(extract_episode_badge("Show.S01E02.1080p"), "S01E02 · 1080p");
        assert_eq!(extract_episode_badge("Show.s10e100.4K"), "S10E100 · 2160p");
        assert_eq!(extract_episode_badge("Show.S03E09"), "S03E09");
        assert_eq!(extract_episode_badge("Movie.2024.720p.BluRay"), "720p");
        assert_eq!(extract_episode_badge("Movie.2024.BluRay"), "");
    }

    #[test]
    fn test_parse_media_specs_anime_fansub_and_cjk_brackets() {
        let s1 = parse_media_specs(
            "/media/动漫/葬送的芙莉莲 (2023)/Season 1/[NC-Raws] 葬送的芙莉莲 - 09 [Baha][WEB-DL][1080p][HEVC 10bit][AAC].mkv",
        );
        assert_eq!(s1.resolution, "1080p");
        assert_eq!(s1.source, "WEB-DL");
        assert_eq!(s1.video_codec, "HEVC");
        assert_eq!(s1.bit_depth, "10bit");
        assert_eq!(s1.audio_codec, "AAC");
        assert_eq!(s1.release_group, "NC-Raws");
        assert_eq!(s1.summary_line(), "1080p WEB-DL HEVC 10bit AAC");

        let s2 = parse_media_specs(
            "【幻樱字幕组】【4月新番】【葬送的芙莉莲】【09】【GB_MP4】【1920X1080】.mp4",
        );
        assert_eq!(s2.resolution, "1080p");
        assert_eq!(s2.release_group, "幻樱字幕组");
    }

    #[test]
    fn test_parse_media_specs_pt_scene_and_no_false_positive_group() {
        let s1 = parse_media_specs(
            "/media/4K 动画电影/铃芽之旅 (2022)/Suzume.2022.2160p.UHD.BluRay.REMUX.HEVC.DoVi.TrueHD.Atmos-WiKi.mkv",
        );
        assert_eq!(s1.resolution, "2160p");
        assert_eq!(s1.source, "REMUX");
        assert_eq!(s1.video_codec, "HEVC");
        assert_eq!(s1.hdr_range, "DoVi");
        assert_eq!(s1.audio_codec, "TrueHD Atmos");
        assert_eq!(s1.release_group, "WiKi");
        assert_eq!(s1.summary_line(), "2160p REMUX HEVC DoVi TrueHD Atmos");

        let s2 = parse_media_specs("/media/4K Movies/Show (2024)/Show.2024.1080p.Blu-Ray.mkv");
        assert_eq!(s2.resolution, "1080p");
        assert_eq!(s2.source, "BluRay");
        assert_eq!(s2.release_group, "");

        let s3 = parse_media_specs("/mnt/strm/Aniup/Show (2024)/Season 1/S01E01.strm");
        assert!(s3.is_empty());
    }

    #[test]
    fn test_parse_joint_release_groups_and_language_tags() {
        let s1 = parse_media_specs(
            "[BeanSub&FZSD&LoliHouse] 葬送的芙莉莲 - 09 [WebRip 1080p HEVC-10bit AAC][简繁日内封].mkv",
        );
        assert_eq!(s1.release_group, "BeanSub&FZSD&LoliHouse");
        assert_eq!(s1.language, "简繁日内封");
        assert_eq!(s1.quality_label(), "WEBRip 1080p");

        let s2 = parse_media_specs("Dune.Part.Two.2024.2160p.WEB-DL.H265.DDP5.1-ADWeb@MTeam.mkv");
        assert_eq!(s2.release_group, "ADWeb@MTeam");
        assert_eq!(s2.language, "");

        let s3 =
            parse_media_specs("[ANi] 葬送的芙莉莲 - 09 [1080P][Baha][WEB-DL][AAC AVC][CHT].mp4");
        assert_eq!(s3.release_group, "ANi");
        assert_eq!(s3.language, "繁中");

        let s4 = parse_media_specs("Movie.2024.2160p.BluRay.HEVC-WiKi.mkv");
        assert_eq!(s4.release_group, "WiKi");

        let s5 = parse_media_specs("Movie.2024.1080p.WEB-DL.H264.AAC-FRDS.mkv");
        assert_eq!(s5.release_group, "FRDS");

        let s6 = parse_media_specs(
            "Dune.2024.2160p.BluRay.HDR.DoVi.TrueHD.7.1.Atmos-ADWeb@M-Team[10.5GB].mkv",
        );
        assert_eq!(s6.release_group, "ADWeb@M-Team");
        assert_eq!(s6.hdr_range, "DoVi");
        assert_eq!(s6.audio_codec, "TrueHD Atmos");
        assert_eq!(s6.language, "");

        let s7 = parse_media_specs("/media/Show [1080p WEB-DL]/Season 1/S01E01.strm");
        assert_eq!(s7.quality_label(), "WEB-DL 1080p");
    }

    #[test]
    fn test_parse_dot_separated_mp_release_groups_and_cjk_groups() {
        let s1 = parse_media_specs(
            "僕のヒーローアカデミア THE MOVIE ユアネクスト《A PIECE OF CAKE》 (2025) 1080p.Moozzi2.strm",
        );
        assert_eq!(s1.resolution, "1080p");
        assert_eq!(s1.release_group, "Moozzi2");

        let s2 = parse_media_specs("药屋少女的呢喃 S01E59 1080p.简日双语.喵萌奶茶屋.strm");
        assert_eq!(s2.resolution, "1080p");
        assert_eq!(s2.language, "简日双语");
        assert_eq!(s2.release_group, "喵萌奶茶屋");

        let s3 = parse_media_specs("弹珠汽水瓶里的千岁同学 S01E23 1080p.WEB-DL.Baha.strm");
        assert_eq!(s3.resolution, "1080p");
        assert_eq!(s3.source, "WEB-DL");
        assert_eq!(s3.release_group, "Baha");

        let s4 = parse_media_specs("幻想水浒传 S01E11 1080p.WEB-DL.LINETV.strm");
        assert_eq!(s4.release_group, "LINETV");

        let s5 = parse_media_specs("Dr.Strange.strm");
        assert_eq!(s5.release_group, "");

        let s6 = parse_media_specs("Dune (2024) 1080p.Moozzi2");
        assert_eq!(s6.resolution, "1080p");
        assert_eq!(s6.release_group, "Moozzi2");

        let s7 = parse_media_specs("Show S01E05.Moozzi2.mkv");
        assert_eq!(s7.release_group, "Moozzi2");

        let s8 = parse_media_specs("Galaxy S10.Ultra.mkv");
        assert_eq!(s8.release_group, "");

        let s9 = parse_media_specs("Model S0.Edition.strm");
        assert_eq!(s9.release_group, "");
    }

    #[test]
    fn test_parse_hyphenated_anime_groups_and_vcb_studio_specs() {
        // Dot-delimited hyphenated release groups must NOT be truncated to their trailing word.
        let s1 = parse_media_specs("葬送的芙莉莲 S01E01 1080p.VCB-Studio.mkv");
        assert_eq!(s1.resolution, "1080p");
        assert_eq!(s1.release_group, "VCB-Studio");

        let s2 = parse_media_specs("葬送的芙莉莲 S01E01 1080p.BDRip.x265-VCB-Studio.mkv");
        assert_eq!(s2.source, "BDRip");
        assert_eq!(s2.video_codec, "HEVC");
        assert_eq!(s2.release_group, "VCB-Studio");

        let s3 = parse_media_specs("我的英雄学院 S00E13 1080p.简繁内封.DBD-Raws.mkv");
        assert_eq!(s3.language, "简繁内封");
        assert_eq!(s3.release_group, "DBD-Raws");

        let s3_eff = parse_media_specs(
            "被流放的开挂魔术师讴歌随心所欲第二人生 S01E11 1080p.简繁特效.Crunchyroll@Nest.mkv",
        );
        assert_eq!(s3_eff.resolution, "1080p");
        assert_eq!(s3_eff.language, "简繁特效");
        assert_eq!(s3_eff.release_group, "Crunchyroll@Nest");

        let s3_eff_in = parse_media_specs("动漫 S01E02 1080p.简繁特效内封.LoliHouse.mkv");
        assert_eq!(s3_eff_in.language, "简繁特效内封");
        assert_eq!(s3_eff_in.release_group, "LoliHouse");

        let s3_prefix_eff = parse_media_specs("动漫 S01E03 1080p.内封简繁特效.VCB-Studio.mkv");
        assert_eq!(s3_prefix_eff.language, "内封简繁特效");
        assert_eq!(s3_prefix_eff.release_group, "VCB-Studio");

        let s4 =
            parse_media_specs("[VCB-Studio] Sousou no Frieren [01][Ma10p_1080p][x265_2flac].mkv");
        assert_eq!(s4.release_group, "VCB-Studio");
        assert_eq!(s4.resolution, "1080p");
        assert_eq!(s4.bit_depth, "10bit");
        assert_eq!(s4.video_codec, "HEVC");
        assert_eq!(s4.audio_codec, "FLAC");

        let s5 = parse_media_specs("命运 奇异赝品 S01E01 1080p.Cr@Nest@ADWeb.mkv");
        assert_eq!(s5.release_group, "Cr@Nest@ADWeb");

        let s6 = parse_media_specs("世界尽头的圣骑士 S01E01 1080p.x265.7³ACG.mkv");
        assert_eq!(s6.video_codec, "HEVC");
        assert_eq!(s6.release_group, "7³ACG");

        let s7 =
            parse_media_specs("命运 奇异赝品 S01E01 1080p.简日双语内封.漫猫字幕社@猫恋汉化组.mkv");
        assert_eq!(s7.language, "简日双语内封");
        assert_eq!(s7.release_group, "漫猫字幕社@猫恋汉化组");

        let s8 = parse_media_specs("Show - S01E01 - 1080p - VCB-Studio.mkv");
        assert_eq!(s8.release_group, "VCB-Studio");

        let s9 = parse_media_specs("Movie 2024 2160p.BDRemux.HEVC10.DD+5.1-VCB-Studio.mkv");
        assert_eq!(s9.source, "REMUX");
        assert_eq!(s9.video_codec, "HEVC");
        assert_eq!(s9.bit_depth, "10bit");
        assert_eq!(s9.audio_codec, "DDP");
        assert_eq!(s9.release_group, "VCB-Studio");

        // Trailing revision tags (.v2 / .PROPER) and extra middle tags (60fps) do not break group.
        let s10 = parse_media_specs("葬送的芙莉莲 S01E01 1080p.VCB-Studio.v2.mkv");
        assert_eq!(s10.resolution, "1080p");
        assert_eq!(s10.release_group, "VCB-Studio");

        let s11 = parse_media_specs("葬送的芙莉莲 S01E01 1080p.WEB-DL.60fps.VCB-Studio.PROPER.mkv");
        assert_eq!(s11.source, "WEB-DL");
        assert_eq!(s11.release_group, "VCB-Studio");

        // Multi-hyphen titles and multi-hyphen groups both stay intact.
        let s12 = parse_media_specs("Re:Zero - Starting Life - S01E01 - 1080p - VCB-Studio.mkv");
        assert_eq!(s12.resolution, "1080p");
        assert_eq!(s12.release_group, "VCB-Studio");

        // Missing videoFormat (only S01E01 anchor + group) still extracts full VCB-Studio.
        let s13 = parse_media_specs("药屋少女的呢喃 S03E10.VCB-Studio.mkv");
        assert_eq!(s13.release_group, "VCB-Studio");
    }

    #[test]
    fn test_episode_titles_after_se_and_residual_tech_prefixes() {
        // Space-separated CJK or English episode titles after SxxExx without tech/lang anchors
        // must not be treated as release groups.
        assert_eq!(
            parse_media_specs("葬送的芙莉莲 S01E01 冒险的终点.mkv").release_group,
            ""
        );
        assert_eq!(
            parse_media_specs("葬送的芙莉莲 - S01E01 - 冒险的终点.mkv").release_group,
            ""
        );
        assert_eq!(
            parse_media_specs("Breaking Bad S01E01 Pilot.mkv").release_group,
            ""
        );
        assert_eq!(
            parse_media_specs("Breaking Bad - S01E01 - Pilot.mkv").release_group,
            ""
        );

        // Leading whitespace before specs must not skew max_span_end byte offsets.
        let leading_space = parse_specs_from_text(" 2160p.WEB-DL.WiKi", true);
        assert_eq!(leading_space.resolution, "2160p");
        assert_eq!(leading_space.source, "WEB-DL");
        assert_eq!(leading_space.release_group, "WiKi");

        // Tech prefixes before hyphens inside residual tails are stripped while keeping group hyphens.
        let proper_group = parse_media_specs("葬送的芙莉莲 S01E01 1080p.PROPER-VCB-Studio.mkv");
        assert_eq!(proper_group.resolution, "1080p");
        assert_eq!(proper_group.release_group, "VCB-Studio");

        let lpcm_group = parse_media_specs("葬送的芙莉莲 S01E01 1080p.LPCM-DBD-Raws.mkv");
        assert_eq!(lpcm_group.resolution, "1080p");
        assert_eq!(lpcm_group.release_group, "DBD-Raws");
    }
}
