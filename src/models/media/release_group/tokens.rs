use super::super::language::extract_language_from_text;
use super::super::path::is_season_episode_token;
use super::super::specs::parse_specs_from_text;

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
    "v4",
    "v5",
    "repack",
    "proper",
    "fixed",
    "rerip",
    "internal",
    "complete",
    "uncensored",
    "remastered",
    "imax",
    "extended",
    "unrated",
    "hybrid",
    "theatrical",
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
    if low.is_empty() || low.chars().count() > 48 || low.chars().all(|c| c.is_ascii_digit()) {
        return true;
    }
    NON_GROUP_EXACT_TOKENS.contains(&low.as_str())
        || is_season_episode_token(&low)
        || NON_GROUP_PREFIXES
            .iter()
            .any(|prefix| low.starts_with(prefix))
        || NON_GROUP_SUBSTRINGS
            .iter()
            .any(|substr| low.contains(substr))
}

pub(super) fn is_valid_group_candidate(candidate: &str) -> bool {
    let trimmed = candidate.trim();
    let cand_chars = trimmed.chars().count();
    if !(2..=48).contains(&cand_chars) {
        return false;
    }
    let has_letter_or_cjk = trimmed.chars().any(char::is_alphabetic);
    let valid_chars = trimmed.chars().all(|c| {
        !c.is_whitespace()
            && !c.is_control()
            && !matches!(c, '/' | '\\' | '[' | ']' | '(' | ')' | '【' | '】')
    });
    has_letter_or_cjk && valid_chars && !is_non_group_token(trimmed)
}

pub(super) fn is_anchor_segment(seg: &str) -> bool {
    let trimmed = seg.trim();
    !trimmed.is_empty()
        && (!parse_specs_from_text(trimmed, false).is_empty()
            || !extract_language_from_text(trimmed).is_empty()
            || is_season_episode_token(trimmed))
}

pub(super) fn is_compound_tech_join(left: &str, right: &str) -> bool {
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

pub(super) fn is_audio_channel_fraction(before_dot: Option<&str>, left: &str) -> bool {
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
    prev_tok.ends_with(['2', '5', '7'])
}
