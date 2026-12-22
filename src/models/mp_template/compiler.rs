use super::ast::{
    canonical_var_key, extract_filename_template, parse_template_nodes, TemplateNode,
};
use super::cache::{
    template_regex_cache, TemplateRegexCache, MAX_COMPILED_REGEX_BYTES, MAX_TEMPLATE_LEN,
};
use parking_lot::Mutex;
use regex::{Regex, RegexBuilder};
use std::collections::HashMap;
use std::sync::Arc;

fn pattern_for_var(canon: &str, last_char: Option<char>) -> &'static str {
    let preceded_by_dot = matches!(last_char, Some('.'));
    let preceded_by_dot_or_hyphen = matches!(last_char, Some('.') | Some('-'));
    match canon {
        "title" => r".+?",
        "year" => r"(?:19|20)\d{2}",
        "season_episode" => r"[Ss]\d{1,2}[Ee]\d{1,4}(?:[-~][Ee]?\d{1,4})?",
        "season" => r"(?:[Ss])?\d{1,2}",
        "episode" => r"(?:[Ee][Pp]?)?\d{1,4}",
        "episode_title" => r"[^/\\]+?",
        "video_format" => {
            r"(?i:4320p|3840x2160|2160p|4k|uhd|1440p|1920x1080|1080p|1080i|1280x720|720p|576p|480p)"
        }
        "resource_type" => {
            r"(?i:(?:uhd[\s._-]*)?blu[\s._-]*ray(?:[\s._-]*remux)?|bd[\s._-]*remux|remux|bd[\s._-]*rip|bdmv|web[\s._-]*dl|webrip|hdtv|tvrip|dvdrip|hq|rip)"
        }
        "video_codec" => {
            r"(?i:av1|hevc(?:10)?|h\.?265|x265|avc|h\.?264|x264|vp9|vc-?1|ma10p|hi10p|10bit|8bit|12bit)(?:[\s._-]*(?i:10bit|8bit|12bit|hdr10\+?|hdr|dv|dovi))?"
        }
        "audio_codec" => {
            r"(?i:truehd(?:[\s._-]*(?:7\.1|5\.1|2\.0))?(?:[\s._-]*atmos)?|dts[\s._-]*hd[\s._-]*ma|dts[\s._-]*x|dd(?:p|\+)(?:[\s._-]*(?:7\.1|5\.1|2\.0))?(?:[\s._-]*atmos)?|e-?ac-?3|ac-?3|dd5\.1|[234]?flac(?:x[234])?|[234]?aac(?:x[234]|[\s._-]*2\.0)?|opus|dts|lpcm|pcm)"
        }
        "effect" => {
            r"(?i:dolby[\s._-]*vision|dovi|dv|hdr10\+?|hlg|hdr|ma10p|hi10p|10bit|12bit|8bit|sdr)(?:[\s._-]*(?i:hdr10\+?|hdr|dv|dovi|10bit|12bit))?"
        }
        "language" => concat!(
            r"(?:",
            r"(?:内封|内嵌|外挂)(?:简繁日|简繁英|简繁|简日|繁日|简英|繁英|中英|中日|国粤|国日|国语|粤语|简中|繁中|简体|繁体|双语|中字)(?:双语|双字|多语|特效|官字|软字幕|硬字幕|字幕){0,2}",
            r"|",
            r"(?:简繁日|简繁英|简繁|简日|繁日|简英|繁英|中英|中日|国粤|国日|国语|粤语|简中|繁中|简体|繁体|双语|中字)(?:双语|双字|多语|特效|官字|内封|内嵌|外挂|软字幕|硬字幕|字幕){0,3}",
            r")|(?i:chs&cht|chs_cht|jpsc|jptc|chs|cht|sc|tc|jpn)"
        ),
        "release_group" => {
            if preceded_by_dot_or_hyphen {
                r"[^./\\\[\]()\s]{2,48}"
            } else {
                r"[^/\\\[\]()]{2,48}"
            }
        }
        "customization" => {
            if preceded_by_dot {
                r"[^./\\]{1,48}"
            } else {
                r"[^/\\]{1,48}"
            }
        }
        _ => r"[^/\\]+?",
    }
}

fn is_pure_separator_literal(lit: &str) -> bool {
    !lit.is_empty()
        && lit
            .chars()
            .all(|c| c.is_whitespace() || matches!(c, '.' | '-' | '_'))
}

fn is_auto_optional_slot(canon: &str) -> bool {
    matches!(
        canon,
        "video_format"
            | "resource_type"
            | "video_codec"
            | "audio_codec"
            | "effect"
            | "language"
            | "customization"
            | "release_group"
            | "episode_title"
    )
}

fn emit_var_pattern(
    canon: &'static str,
    last_char: Option<char>,
    group_counts: &mut HashMap<&'static str, usize>,
    out: &mut String,
) {
    let pat = pattern_for_var(canon, last_char);
    if canon != "ignored" {
        let count = group_counts.entry(canon).or_insert(0);
        let idx = *count;
        *count += 1;
        if idx == 0 {
            out.push_str(&format!("(?P<{}>{})", canon, pat));
        } else {
            out.push_str(&format!("(?P<{}__{}>{})", canon, idx, pat));
        }
    } else {
        out.push_str(&format!("(?:{})", pat));
    }
}

fn emit_nodes(
    nodes: &[TemplateNode],
    group_counts: &mut HashMap<&'static str, usize>,
    out: &mut String,
    last_char: &mut Option<char>,
    inside_optional: bool,
) {
    let mut i = 0usize;
    while i < nodes.len() {
        // When a non-anchor metadata slot is preceded by a pure separator literal (`.`, `-`, ` `)
        // outside `{% if %}`, automatically make `<sep><slot>` optional so filenames missing that
        // field still match the user's template instead of failing the whole regex.
        if !inside_optional && i + 1 < nodes.len() {
            if let (TemplateNode::Literal(sep), TemplateNode::Var(raw_name)) =
                (&nodes[i], &nodes[i + 1])
            {
                let canon = canonical_var_key(raw_name).unwrap_or("ignored");
                let followed_by_closing_bracket = matches!(
                    nodes.get(i + 2),
                    Some(TemplateNode::Literal(next_lit))
                        if next_lit.starts_with(']') || next_lit.starts_with(')')
                );
                if is_pure_separator_literal(sep)
                    && is_auto_optional_slot(canon)
                    && !followed_by_closing_bracket
                {
                    let sep_last = sep.chars().last();
                    out.push_str("(?:");
                    out.push_str(&regex::escape(sep));
                    emit_var_pattern(canon, sep_last, group_counts, out);
                    out.push_str(")?");
                    *last_char = None;
                    i += 2;
                    continue;
                }
            }
        }
        match &nodes[i] {
            TemplateNode::Literal(lit) => {
                if let Some(c) = lit.chars().last() {
                    *last_char = Some(c);
                }
                out.push_str(&regex::escape(lit));
            }
            TemplateNode::Var(raw_name) => {
                let canon = canonical_var_key(raw_name).unwrap_or("ignored");
                emit_var_pattern(canon, *last_char, group_counts, out);
                *last_char = None;
            }
            TemplateNode::Conditional { branches, has_else } => {
                let non_empty: Vec<&[TemplateNode]> = branches
                    .iter()
                    .filter(|b| !b.is_empty())
                    .map(Vec::as_slice)
                    .collect();
                if !non_empty.is_empty() {
                    let any_empty = non_empty.len() < branches.len();
                    let is_optional = !*has_else || any_empty;
                    let entry_last = *last_char;
                    out.push_str("(?:");
                    for (branch_idx, branch) in non_empty.iter().enumerate() {
                        if branch_idx > 0 {
                            out.push('|');
                        }
                        let mut branch_last = entry_last;
                        emit_nodes(branch, group_counts, out, &mut branch_last, true);
                    }
                    out.push(')');
                    if is_optional {
                        out.push('?');
                    } else {
                        *last_char = None;
                    }
                }
            }
        }
        i += 1;
    }
}

fn compile_filename_template_uncached(filename_tpl: &str) -> Option<Arc<Regex>> {
    let nodes = parse_template_nodes(filename_tpl);
    if nodes.is_empty() {
        return None;
    }
    let mut group_counts = HashMap::new();
    let mut pattern = String::from("^");
    let mut last_char = None;
    emit_nodes(
        &nodes,
        &mut group_counts,
        &mut pattern,
        &mut last_char,
        false,
    );
    pattern.push('$');

    RegexBuilder::new(&pattern)
        .size_limit(MAX_COMPILED_REGEX_BYTES)
        .build()
        .ok()
        .map(Arc::new)
}

pub(super) fn compile_filename_template_with_cache(
    cache: &Mutex<TemplateRegexCache>,
    raw: &str,
) -> Option<Arc<Regex>> {
    let filename_tpl = extract_filename_template(raw);
    if filename_tpl.is_empty() || filename_tpl.len() > MAX_TEMPLATE_LEN {
        return None;
    }
    if let Some(cached) = cache.lock().get(&filename_tpl) {
        return cached;
    }
    // Compile outside the cache lock so concurrent workers do not block each other.
    let compiled = compile_filename_template_uncached(&filename_tpl);
    cache.lock().insert(filename_tpl, compiled)
}

pub(super) fn compile_filename_template(raw: &str) -> Option<Arc<Regex>> {
    compile_filename_template_with_cache(template_regex_cache(), raw)
}
