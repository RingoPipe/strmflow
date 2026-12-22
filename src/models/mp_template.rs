use super::media::{
    contains_season_episode_token, extract_language_from_text, is_non_group_token,
    parse_media_specs, parse_specs_from_text, strip_known_media_extension, ParsedMediaSpecs,
};
use parking_lot::Mutex;
use regex::{Regex, RegexBuilder};
use serde::Serialize;
use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, OnceLock};

const MAX_TEMPLATE_LEN: usize = 1024;
const MAX_COMPILED_REGEX_BYTES: usize = 256 * 1024;
const TEMPLATE_REGEX_CACHE_CAP: usize = 64;

struct TemplateRegexCache {
    entries: HashMap<String, Option<Arc<Regex>>>,
    order: VecDeque<String>,
    cap: usize,
}

impl TemplateRegexCache {
    fn new(cap: usize) -> Self {
        Self {
            entries: HashMap::with_capacity(cap),
            order: VecDeque::with_capacity(cap),
            cap,
        }
    }

    fn get(&mut self, key: &str) -> Option<Option<Arc<Regex>>> {
        let value = self.entries.get(key)?.clone();
        self.touch(key);
        Some(value)
    }

    fn insert(&mut self, key: String, value: Option<Arc<Regex>>) -> Option<Arc<Regex>> {
        if self.cap == 0 {
            return value;
        }
        if let Some(existing) = self.entries.get(&key).cloned() {
            self.touch(&key);
            return existing;
        }
        while self.entries.len() >= self.cap {
            if let Some(evicted) = self.order.pop_front() {
                self.entries.remove(&evicted);
            } else {
                break;
            }
        }
        self.order.push_back(key.clone());
        self.entries.insert(key, value.clone());
        value
    }

    fn touch(&mut self, key: &str) {
        if let Some(pos) = self.order.iter().position(|k| k == key) {
            if let Some(existing) = self.order.remove(pos) {
                self.order.push_back(existing);
            }
        }
    }
}

fn template_regex_cache() -> &'static Mutex<TemplateRegexCache> {
    static CACHE: OnceLock<Mutex<TemplateRegexCache>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(TemplateRegexCache::new(TEMPLATE_REGEX_CACHE_CAP)))
}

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

#[derive(Debug, Clone)]
enum TemplateNode {
    Literal(String),
    Var(String),
    Conditional {
        branches: Vec<Vec<TemplateNode>>,
        has_else: bool,
    },
}

struct ConditionalFrame {
    branches: Vec<Vec<TemplateNode>>,
    current_branch: Vec<TemplateNode>,
    has_else: bool,
}

fn active_branch_mut<'a>(
    root: &'a mut Vec<TemplateNode>,
    cond_stack: &'a mut [ConditionalFrame],
) -> &'a mut Vec<TemplateNode> {
    if let Some(frame) = cond_stack.last_mut() {
        &mut frame.current_branch
    } else {
        root
    }
}

fn push_conditional_node(
    target: &mut Vec<TemplateNode>,
    mut branches: Vec<Vec<TemplateNode>>,
    current_branch: Vec<TemplateNode>,
    has_else: bool,
) {
    branches.push(current_branch);
    if branches.iter().any(|b| !b.is_empty()) {
        target.push(TemplateNode::Conditional { branches, has_else });
    }
}

fn strip_jinja_trim_markers(inner: &str) -> &str {
    let inner = inner.strip_prefix('-').unwrap_or(inner);
    let inner = inner.strip_suffix('-').unwrap_or(inner);
    inner.trim()
}

fn find_last_path_slash_outside_jinja(input: &str) -> Option<usize> {
    let bytes = input.as_bytes();
    let mut i = 0;
    let mut closing: Option<&[u8]> = None;
    let mut last_slash = None;
    while i < bytes.len() {
        if let Some(end_delim) = closing {
            if bytes[i..].starts_with(end_delim) {
                closing = None;
                i += end_delim.len();
                continue;
            }
            i += 1;
            continue;
        }
        if bytes[i..].starts_with(b"{{") {
            closing = Some(b"}}");
            i += 2;
        } else if bytes[i..].starts_with(b"{%") {
            closing = Some(b"%}");
            i += 2;
        } else {
            if bytes[i] == b'/' {
                last_slash = Some(i);
            }
            i += 1;
        }
    }
    last_slash
}

fn strip_trailing_file_ext_var(input: &str) -> &str {
    let trimmed = input.trim_end();
    if let Some(before_close) = trimmed.strip_suffix("}}") {
        if let Some(open_pos) = before_close.rfind("{{") {
            let expr = strip_jinja_trim_markers(&before_close[open_pos + 2..]);
            let norm: String = expr
                .chars()
                .filter(|c| c.is_ascii_alphanumeric())
                .map(|c| c.to_ascii_lowercase())
                .collect();
            if norm == "fileext" {
                return before_close[..open_pos].trim();
            }
        }
    }
    trimmed
}

/// Extracts the filename stem portion (after the last `/` outside Jinja2 delimiters,
/// excluding trailing `{{fileExt}}`) from a MoviePilot/NEO Jinja2 rename template.
fn extract_filename_template(raw: &str) -> String {
    let normalized = raw.trim().replace('\\', "/");
    if normalized.is_empty() {
        return String::new();
    }
    let last_seg = match find_last_path_slash_outside_jinja(&normalized) {
        Some(pos) => normalized[pos + 1..].trim(),
        None => normalized.as_str(),
    };
    strip_trailing_file_ext_var(last_seg).trim().to_string()
}

fn parse_template_nodes(input: &str) -> Vec<TemplateNode> {
    let mut root: Vec<TemplateNode> = Vec::new();
    let mut cond_stack: Vec<ConditionalFrame> = Vec::new();
    let mut rest = input;
    while !rest.is_empty() {
        let next_var = rest.find("{{");
        let next_tag = rest.find("{%");
        let next_pos = match (next_var, next_tag) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (Some(a), None) => Some(a),
            (None, Some(b)) => Some(b),
            (None, None) => None,
        };
        let Some(pos) = next_pos else {
            active_branch_mut(&mut root, &mut cond_stack)
                .push(TemplateNode::Literal(rest.to_string()));
            break;
        };
        if pos > 0 {
            active_branch_mut(&mut root, &mut cond_stack)
                .push(TemplateNode::Literal(rest[..pos].to_string()));
            rest = &rest[pos..];
        }
        if rest.starts_with("{{") {
            let Some(end) = rest.find("}}") else {
                active_branch_mut(&mut root, &mut cond_stack)
                    .push(TemplateNode::Literal(rest.to_string()));
                break;
            };
            let expr = strip_jinja_trim_markers(&rest[2..end]);
            let var_name = expr
                .split('|')
                .next()
                .unwrap_or(expr)
                .split('.')
                .next()
                .unwrap_or(expr)
                .trim();
            if !var_name.is_empty() {
                active_branch_mut(&mut root, &mut cond_stack)
                    .push(TemplateNode::Var(var_name.to_string()));
            }
            rest = &rest[end + 2..];
        } else if rest.starts_with("{%") {
            let Some(end) = rest.find("%}") else {
                active_branch_mut(&mut root, &mut cond_stack)
                    .push(TemplateNode::Literal(rest.to_string()));
                break;
            };
            let tag = strip_jinja_trim_markers(&rest[2..end]);
            let low = tag.to_ascii_lowercase();
            if low.starts_with("if ") || low.starts_with("if(") {
                cond_stack.push(ConditionalFrame {
                    branches: Vec::new(),
                    current_branch: Vec::new(),
                    has_else: false,
                });
            } else if low.starts_with("elif ") || low.starts_with("elif(") {
                if let Some(frame) = cond_stack.last_mut() {
                    let finished = std::mem::take(&mut frame.current_branch);
                    frame.branches.push(finished);
                }
            } else if low == "else" {
                if let Some(frame) = cond_stack.last_mut() {
                    let finished = std::mem::take(&mut frame.current_branch);
                    frame.branches.push(finished);
                    frame.has_else = true;
                }
            } else if low.starts_with("endif") {
                if let Some(frame) = cond_stack.pop() {
                    let parent = active_branch_mut(&mut root, &mut cond_stack);
                    push_conditional_node(
                        parent,
                        frame.branches,
                        frame.current_branch,
                        frame.has_else,
                    );
                }
            }
            rest = &rest[end + 2..];
        }
    }
    while let Some(frame) = cond_stack.pop() {
        let parent = active_branch_mut(&mut root, &mut cond_stack);
        push_conditional_node(parent, frame.branches, frame.current_branch, false);
    }
    root
}

fn canonical_var_key(raw: &str) -> Option<&'static str> {
    let norm: String = raw
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .map(|c| c.to_ascii_lowercase())
        .collect();
    match norm.as_str() {
        "title" | "entitle" | "originaltitle" | "originalname" | "name" => Some("title"),
        "year" => Some("year"),
        "seasonepisode" => Some("season_episode"),
        "season" | "seasonfmt" | "seasonyear" => Some("season"),
        "episode" | "episodefmt" => Some("episode"),
        "episodetitle" => Some("episode_title"),
        "videoformat" | "pix" | "resourcepix" | "resolution" => Some("video_format"),
        "resourcetype" | "edition" | "source" | "websource" => Some("resource_type"),
        "videocodec" | "videoencode" => Some("video_codec"),
        "audiocodec" | "audioencode" => Some("audio_codec"),
        "effect" | "resourceeffect" | "hdr" | "bitdepth" => Some("effect"),
        "releasegroup" | "resourceteam" | "group" | "team" => Some("release_group"),
        "language" | "lang" | "subtitle" => Some("language"),
        "customization" | "custom" => Some("customization"),
        "part" | "tmdbid" | "imdbid" | "fileext" | "framerate" | "fps" | "version"
        | "mediatype" => Some("ignored"),
        _ => None,
    }
}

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
            r"(?:简繁日|简繁英|简繁|简日|繁日|简英|繁英|中英|中日|国粤|国日|国语|粤语|简中|繁中|简体|繁体|中字)(?:双语|双字|多语|特效|官字|内封|内嵌|外挂|软字幕|硬字幕|字幕){0,3}",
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

fn compile_filename_template_with_cache(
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

fn compile_filename_template(raw: &str) -> Option<Arc<Regex>> {
    compile_filename_template_with_cache(template_regex_cache(), raw)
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

fn try_apply_template(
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

fn template_mentions_var(template: &str, expected: &str) -> bool {
    let filename_tpl = extract_filename_template(template);
    if filename_tpl.is_empty() {
        return false;
    }
    fn walk(nodes: &[TemplateNode], expected: &str) -> bool {
        nodes.iter().any(|n| match n {
            TemplateNode::Var(raw) => canonical_var_key(raw) == Some(expected),
            TemplateNode::Conditional { branches, .. } => {
                branches.iter().any(|b| walk(b, expected))
            }
            TemplateNode::Literal(_) => false,
        })
    }
    walk(&parse_template_nodes(&filename_tpl), expected)
}

/// Layer 2 anchor-guided template fallback: when a real filename has missing un-guarded fields or
/// extra unmodeled tech tags (e.g. `.x265` not listed in the template), anchor on `SxxExx` or
/// `(YYYY)` per the template's kind and let the span-residual parser extract specs and group from
/// the post-anchor tail without splitting `-`/`.`/`@` inside `title` or `release_group`.
fn try_anchor_guided_template(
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

/// Builds a concise, deduplicated release/spec summary for a dashboard media activity row.
/// Uses configured MoviePilot/NEO rename templates first, then falls back to built-in regex
/// extraction so users without MP templates still get clean release summaries.
pub fn build_activity_release_summary(
    rec: &super::media::MediaActivityRecord,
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

#[cfg(test)]
mod tests {
    use super::*;

    const P_SERVER_MOVIE_TPL: &str = "{{title}} ({{year}})/{{title}} ({{year}}) {{videoFormat}}{% if resourceType %}.{{resourceType}}{% endif %}{% if language %}.{{language}}{% endif %}{% if releaseGroup %}.{{releaseGroup}}{% endif %}{{fileExt}}";
    const P_SERVER_TV_TPL: &str = "{{title}} ({{year}})/Season {{season}}/{{title}} {{season_episode}} {{videoFormat}}{% if resourceType %}.{{resourceType}}{% endif %}{% if language %}.{{language}}{% endif %}{% if releaseGroup %}.{{releaseGroup}}{% endif %}{{fileExt}}";

    #[test]
    fn test_mp_template_parses_p_server_movie_and_tv_filenames() {
        let m = parse_media_specs_with_templates(
            "/mnt2/strm/pilipili/动画电影/2025/僕のヒーローアカデミア THE MOVIE ユアネクスト《A PIECE OF CAKE》 (2025)/僕のヒーローアカデミア THE MOVIE ユアネクスト《A PIECE OF CAKE》 (2025) 1080p.Moozzi2.strm",
            "movie",
            P_SERVER_MOVIE_TPL,
            P_SERVER_TV_TPL,
        );
        assert_eq!(m.matched_by, "movie_template");
        assert_eq!(m.specs.resolution, "1080p");
        assert_eq!(m.specs.release_group, "Moozzi2");
        assert_eq!(m.year, "2025");

        let tv1 = parse_media_specs_with_templates(
            "/mnt2/strm/pilipili2/动漫/药屋少女的呢喃 (2023)/Season 1/药屋少女的呢喃 S01E59 1080p.简日双语.喵萌奶茶屋.strm",
            "episode",
            P_SERVER_MOVIE_TPL,
            P_SERVER_TV_TPL,
        );
        assert_eq!(tv1.matched_by, "tv_template");
        assert_eq!(tv1.season_episode, "S01E59");
        assert_eq!(tv1.specs.resolution, "1080p");
        assert_eq!(tv1.specs.language, "简日双语");
        assert_eq!(tv1.specs.release_group, "喵萌奶茶屋");

        let tv2 = parse_media_specs_with_templates(
            "/mnt2/strm/pilipili2/动漫/弹珠汽水瓶里的千岁同学 (2025)/Season 1/弹珠汽水瓶里的千岁同学 S01E23 1080p.WEB-DL.Baha.strm",
            "episode",
            P_SERVER_MOVIE_TPL,
            P_SERVER_TV_TPL,
        );
        assert_eq!(tv2.matched_by, "tv_template");
        assert_eq!(tv2.specs.resolution, "1080p");
        assert_eq!(tv2.specs.source, "WEB-DL");
        assert_eq!(tv2.specs.release_group, "Baha");
        assert_eq!(tv2.quality, "WEB-DL 1080p");
    }

    #[test]
    fn test_mp_template_parses_classic_hyphen_and_bracket_formats() {
        let tv_tpl = "{{title}}{% if year %} ({{year}}){% endif %}/Season {{season}}/{{title}} - {{season_episode}} - [{{videoFormat}}][{{resourceType}}][{{releaseGroup}}]{{fileExt}}";
        let res = parse_media_specs_with_templates(
            "葬送的芙莉莲 - S01E09 - [1080p][WEB-DL][小众新字幕组].strm",
            "episode",
            "",
            tv_tpl,
        );
        assert_eq!(res.matched_by, "tv_template");
        assert_eq!(res.specs.resolution, "1080p");
        assert_eq!(res.specs.source, "WEB-DL");
        assert_eq!(res.specs.release_group, "小众新字幕组");
    }

    #[test]
    fn test_mp_template_falls_back_to_regex_when_unconfigured_or_unmatched() {
        let res = parse_media_specs_with_templates(
            "被流放的开挂魔术师讴歌随心所欲第二人生 S01E11 1080p.WEB-DL.LINETV.strm",
            "episode",
            "",
            "",
        );
        assert_eq!(res.matched_by, "regex_fallback");
        assert_eq!(res.specs.resolution, "1080p");
        assert_eq!(res.specs.source, "WEB-DL");
        assert_eq!(res.specs.release_group, "LINETV");
    }

    #[test]
    fn test_build_activity_release_summary_uses_mp_template_and_graceful_fallback() {
        let make_rec =
            |action: &str, ep: &str, fname: &str| super::super::media::MediaActivityRecord {
                id: 1,
                created_at: "2026-12-16T07:00:00Z".into(),
                task_id: "t-1".into(),
                task_name: "新番连载2".into(),
                action: action.into(),
                media_title: "学生会也有洞!".into(),
                episode_label: ep.into(),
                file_name: fname.into(),
                rel_path: format!("新番连载2/{}", fname),
                file_size: 300_000_000,
                meta_gc_count: 0,
                poster_url: None,
                emby_web_url: None,
                release_summary: None,
            };

        // 1. MP template configured: skips duplicate 1080p already in episode_label
        let rec_mp = make_rec(
            "added",
            "S01E10 · 1080p",
            "学生会也有洞! S01E10 1080p.简繁内封.桜都字幕组.mkv",
        );
        assert_eq!(
            build_activity_release_summary(&rec_mp, P_SERVER_MOVIE_TPL, P_SERVER_TV_TPL).as_deref(),
            Some("简繁内封 · 桜都字幕组")
        );

        let rec_eff = make_rec(
            "added",
            "S01E11 · 1080p",
            "被流放的开挂魔术师讴歌随心所欲第二人生 S01E11 1080p.简繁特效.Crunchyroll@Nest.mkv",
        );
        assert_eq!(
            build_activity_release_summary(&rec_eff, P_SERVER_MOVIE_TPL, P_SERVER_TV_TPL)
                .as_deref(),
            Some("简繁特效 · Crunchyroll@Nest")
        );

        // 2. Unconfigured MP templates: falls back to built-in regex parser
        let rec_fallback = make_rec(
            "added",
            "S01E10 · 1080p",
            "FX战士久留美 S01E10 1080p.WEB-DL.Crunchyroll.mkv",
        );
        assert_eq!(
            build_activity_release_summary(&rec_fallback, "", "").as_deref(),
            Some("WEB-DL · Crunchyroll")
        );

        // 3. Movie without resolution in episode_label includes resolution in summary
        let rec_movie = make_rec("added", "", "Dune (2024) 2160p.REMUX.DV.WiKi.mkv");
        assert_eq!(
            build_activity_release_summary(&rec_movie, "", "").as_deref(),
            Some("2160p · REMUX · DoVi · WiKi")
        );

        // 4. Folder deletion returns None so directory name stays intact
        let rec_folder = make_rec("folder_deleted", "", "Season 7");
        assert_eq!(
            build_activity_release_summary(&rec_folder, P_SERVER_MOVIE_TPL, P_SERVER_TV_TPL),
            None
        );

        // 5. Plain filename without recognizable specs returns None for frontend dedup fallback
        let rec_plain = make_rec("added", "", "extras.mkv");
        assert_eq!(build_activity_release_summary(&rec_plain, "", ""), None);
    }

    #[test]
    fn test_compile_filename_template_reuses_cached_arc_handle() {
        let first = compile_filename_template(P_SERVER_MOVIE_TPL).expect("valid movie template");
        let second = compile_filename_template(P_SERVER_MOVIE_TPL).expect("cached movie template");
        assert!(Arc::ptr_eq(&first, &second));

        // Different directory prefix and whitespace normalize to the same cache key.
        let variant = format!(
            "  CustomDir/SubDir/{}  ",
            extract_filename_template(P_SERVER_MOVIE_TPL)
        );
        let third = compile_filename_template(&variant).expect("normalized template hit");
        assert!(Arc::ptr_eq(&first, &third));
    }

    #[test]
    fn test_compile_filename_template_caches_negative_results() {
        let cache = Mutex::new(TemplateRegexCache::new(TEMPLATE_REGEX_CACHE_CAP));

        // Empty AST template produces None and is stored in the cache.
        assert!(compile_filename_template_with_cache(&cache, "{{}}").is_none());
        {
            let guard = cache.lock();
            assert_eq!(guard.entries.len(), 1);
            assert!(matches!(guard.entries.get("{{}}"), Some(None)));
        }
        assert!(compile_filename_template_with_cache(&cache, "dir/{{}}{{fileExt}}").is_none());
        assert_eq!(cache.lock().entries.len(), 1);

        // Oversized compiled regex (> 256 KiB) also caches None.
        let oversized_regex_tpl = "{{audioCodec}}".repeat(40);
        assert!(oversized_regex_tpl.len() <= MAX_TEMPLATE_LEN);
        assert!(compile_filename_template_with_cache(&cache, &oversized_regex_tpl).is_none());
        {
            let guard = cache.lock();
            assert_eq!(guard.entries.len(), 2);
            assert!(matches!(
                guard.entries.get(&oversized_regex_tpl),
                Some(None)
            ));
        }
    }

    #[test]
    fn test_compile_filename_template_evicts_at_64_entry_cap() {
        let cache = Mutex::new(TemplateRegexCache::new(TEMPLATE_REGEX_CACHE_CAP));
        let mut handles = Vec::with_capacity(TEMPLATE_REGEX_CACHE_CAP);

        for i in 0..TEMPLATE_REGEX_CACHE_CAP {
            let tpl = format!("{{{{title}}}} ({}) {{{{videoFormat}}}}{{{{fileExt}}}}", i);
            let re = compile_filename_template_with_cache(&cache, &tpl).expect("compiled");
            handles.push((tpl, re));
        }
        assert_eq!(cache.lock().entries.len(), TEMPLATE_REGEX_CACHE_CAP);
        assert_eq!(cache.lock().order.len(), TEMPLATE_REGEX_CACHE_CAP);

        // Access entry 0 so entry 1 becomes the least-recently-used key.
        let refreshed_0 = compile_filename_template_with_cache(&cache, &handles[0].0)
            .expect("entry 0 still cached");
        assert!(Arc::ptr_eq(&handles[0].1, &refreshed_0));

        // Inserting a 65th distinct template evicts entry 1 and keeps the cache capped at 64.
        let extra_tpl = "{{title}} (extra) {{videoFormat}}{{fileExt}}";
        assert!(compile_filename_template_with_cache(&cache, extra_tpl).is_some());
        {
            let guard = cache.lock();
            assert_eq!(guard.entries.len(), TEMPLATE_REGEX_CACHE_CAP);
            assert_eq!(guard.order.len(), TEMPLATE_REGEX_CACHE_CAP);
            assert!(guard
                .entries
                .contains_key(&extract_filename_template(&handles[0].0)));
            assert!(!guard
                .entries
                .contains_key(&extract_filename_template(&handles[1].0)));
        }

        // Recompiling the evicted entry produces a fresh Arc instance.
        let recompiled_1 =
            compile_filename_template_with_cache(&cache, &handles[1].0).expect("recompiled");
        assert!(!Arc::ptr_eq(&handles[1].1, &recompiled_1));
    }

    #[test]
    fn test_mp_template_preserves_extensionless_release_group_and_handles_jinja_edge_cases() {
        let extensionless = parse_media_specs_with_templates(
            "Dune Part Two (2024) 1080p.Moozzi2",
            "movie",
            P_SERVER_MOVIE_TPL,
            P_SERVER_TV_TPL,
        );
        assert_eq!(extensionless.matched_by, "movie_template");
        assert_eq!(extensionless.specs.resolution, "1080p");
        assert_eq!(extensionless.specs.release_group, "Moozzi2");

        let trim_tpl = "{{title}} ({{year}})/{{title | replace('/', '-')}} ({{year}}) {{- videoFormat -}}{%- if resourceType -%}.{{- resourceType -}}{%- endif -%}{%- if releaseGroup -%}.{{- releaseGroup -}}{%- endif -%}{{- fileExt -}}";
        let trimmed = parse_media_specs_with_templates(
            "Interstellar (2014) 2160p.WEB-DL.WiKi.mkv",
            "movie",
            trim_tpl,
            "",
        );
        assert_eq!(trimmed.matched_by, "movie_template");
        assert_eq!(trimmed.title, "Interstellar");
        assert_eq!(trimmed.year, "2014");
        assert_eq!(trimmed.specs.resolution, "2160p");
        assert_eq!(trimmed.specs.source, "WEB-DL");
        assert_eq!(trimmed.specs.release_group, "WiKi");

        let movie_with_s1 = parse_media_specs_with_templates(
            "MS08 Team S10 Special (2025) 1080p.Moozzi2.strm",
            "movie",
            P_SERVER_MOVIE_TPL,
            "{{title}} {{videoFormat}}.{{releaseGroup}}{{fileExt}}",
        );
        assert_eq!(movie_with_s1.matched_by, "movie_template");
        assert_eq!(movie_with_s1.specs.release_group, "Moozzi2");

        let auto_movie = parse_media_specs_with_templates(
            "Galaxy S10 Documentary (2025) 1080p.Moozzi2.strm",
            "",
            P_SERVER_MOVIE_TPL,
            "{{title}} {{videoFormat}}.{{releaseGroup}}{{fileExt}}",
        );
        assert_eq!(auto_movie.matched_by, "movie_template");

        let auto_tv = parse_media_specs_with_templates(
            "药屋少女的呢喃 S01E59 1080p.WEB-DL.Baha.strm",
            "",
            P_SERVER_MOVIE_TPL,
            P_SERVER_TV_TPL,
        );
        assert_eq!(auto_tv.matched_by, "tv_template");
        assert_eq!(auto_tv.season_episode, "S01E59");
    }

    #[test]
    fn test_mp_template_preserves_vcb_studio_across_dot_and_hyphen_templates() {
        // Dot-style template with VCB-Studio.
        let dot_res = parse_media_specs_with_templates(
            "葬送的芙莉莲 S01E01 1080p.BDRip.简繁内封.VCB-Studio.mkv",
            "episode",
            P_SERVER_MOVIE_TPL,
            P_SERVER_TV_TPL,
        );
        assert_eq!(dot_res.matched_by, "tv_template");
        assert_eq!(dot_res.specs.resolution, "1080p");
        assert_eq!(dot_res.specs.source, "BDRip");
        assert_eq!(dot_res.specs.language, "简繁内封");
        assert_eq!(dot_res.specs.release_group, "VCB-Studio");

        // Classic hyphen template with customization + -releaseGroup must NOT split .VCB-Studio.
        let custom_hyphen_tpl = "{{title}} ({{year}})/Season {{season}}/{{title}} {{season_episode}}{% if videoFormat %} {{videoFormat}}{% endif %}{% if customization %}.{{customization}}{% endif %}{% if releaseGroup %}-{{releaseGroup}}{% endif %}{{fileExt}}";
        let merged_res = parse_media_specs_with_templates(
            "葬送的芙莉莲 S01E01 1080p.VCB-Studio.mkv",
            "episode",
            "",
            custom_hyphen_tpl,
        );
        assert_eq!(merged_res.specs.resolution, "1080p");
        assert_eq!(merged_res.specs.release_group, "VCB-Studio");

        // Extra unmodeled tech tags (.x265.10bit) still match tv_template via anchor-guided layer.
        let extra_tags_res = parse_media_specs_with_templates(
            "葬送的芙莉莲 S01E01 1080p.x265.10bit.VCB-Studio.mkv",
            "episode",
            "",
            P_SERVER_TV_TPL,
        );
        assert_eq!(extra_tags_res.matched_by, "tv_template");
        assert_eq!(extra_tags_res.title, "葬送的芙莉莲");
        assert_eq!(extra_tags_res.season_episode, "S01E01");
        assert_eq!(extra_tags_res.specs.video_codec, "HEVC");
        assert_eq!(extra_tags_res.specs.bit_depth, "10bit");
        assert_eq!(extra_tags_res.specs.release_group, "VCB-Studio");

        // Missing un-guarded videoFormat in template still matches cleanly.
        let missing_res = parse_media_specs_with_templates(
            "药屋少女的呢喃 S03E10.简繁日内封.VCB-Studio.mkv",
            "episode",
            "",
            P_SERVER_TV_TPL,
        );
        assert_eq!(missing_res.matched_by, "tv_template");
        assert_eq!(missing_res.season_episode, "S03E10");
        assert_eq!(missing_res.specs.language, "简繁日内封");
        assert_eq!(missing_res.specs.release_group, "VCB-Studio");

        // Unguarded multi-field template with omitted middle fields & hyphenated title/group.
        let unguarded_tpl = "{{title}} - {{season_episode}} - {{videoFormat}}.{{resourceType}}.{{videoCodec}}.{{audioCodec}}-{{releaseGroup}}{{fileExt}}";
        let omitted_mid = parse_media_specs_with_templates(
            "Re:Zero - Starting Life - S01E01 - 1080p.x265-VCB-Studio.mkv",
            "episode",
            "",
            unguarded_tpl,
        );
        assert_eq!(omitted_mid.matched_by, "tv_template");
        assert_eq!(omitted_mid.title, "Re:Zero - Starting Life");
        assert_eq!(omitted_mid.season_episode, "S01E01");
        assert_eq!(omitted_mid.specs.resolution, "1080p");
        assert_eq!(omitted_mid.specs.video_codec, "HEVC");
        assert_eq!(omitted_mid.specs.release_group, "VCB-Studio");
    }

    #[test]
    fn test_anchor_guided_movie_tail_with_leading_space_preserves_release_group() {
        let res = try_anchor_guided_template(
            P_SERVER_MOVIE_TPL,
            "Interstellar (2014) 2160p.WEB-DL.x265.VCB-Studio",
        )
        .expect("anchor-guided movie match");
        assert_eq!(res.1, "Interstellar");
        assert_eq!(res.2, "2014");
        assert_eq!(res.0.resolution, "2160p");
        assert_eq!(res.0.source, "WEB-DL");
        assert_eq!(res.0.video_codec, "HEVC");
        assert_eq!(res.0.release_group, "VCB-Studio");
    }

    #[test]
    fn test_mp_template_composes_separate_season_and_episode_tokens() {
        let split_tpl =
            "{{title}} - S{{season}} - E{{episode}} {{videoFormat}}.{{releaseGroup}}{{fileExt}}";
        let res = parse_media_specs_with_templates(
            "葬送的芙莉莲 - S1 - E5 1080p.VCB-Studio.mkv",
            "episode",
            "",
            split_tpl,
        );
        assert_eq!(res.matched_by, "tv_template");
        assert_eq!(res.title, "葬送的芙莉莲");
        assert_eq!(res.season_episode, "S01E05");
        assert_eq!(res.specs.resolution, "1080p");
        assert_eq!(res.specs.release_group, "VCB-Studio");

        // Minimal template without specs or year still matches when season and episode compose.
        let minimal_tpl = "{{title}} {{season}} {{episode}}{{fileExt}}";
        let minimal =
            parse_media_specs_with_templates("One Piece s2 EP105.strm", "episode", "", minimal_tpl);
        assert_eq!(minimal.matched_by, "tv_template");
        assert_eq!(minimal.title, "One Piece");
        assert_eq!(minimal.season_episode, "S02E105");

        let ep_only_tpl = "{{title}} - {{episode}}{{fileExt}}";
        let ep_only =
            parse_media_specs_with_templates("OVA Special - E9.mkv", "episode", "", ep_only_tpl);
        assert_eq!(ep_only.matched_by, "tv_template");
        assert_eq!(ep_only.season_episode, "E09");

        let season_only_tpl = "{{title}} Season {{season}}{{fileExt}}";
        let season_only = parse_media_specs_with_templates(
            "Arc Pack Season 3.mkv",
            "episode",
            "",
            season_only_tpl,
        );
        assert_eq!(season_only.matched_by, "tv_template");
        assert_eq!(season_only.season_episode, "S03");
    }

    #[test]
    fn test_mp_template_handles_if_elif_else_alternation_and_duplicate_captures() {
        let branch_tpl = "{% if cn_title %}CN_{{title}}{% elif(en_title) %}EN_{{en_title}}{% else %}ALT_{{original_title}}{% endif %} ({{year}}) {{videoFormat}}{% if releaseGroup %}.{{releaseGroup}}{% elif(team) %}-{{team}}{% else %}.PROPER{% endif %}{{fileExt}}";

        let branch_if = parse_media_specs_with_templates(
            "CN_沙丘 (2024) 2160p.WiKi.mkv",
            "movie",
            branch_tpl,
            "",
        );
        assert_eq!(branch_if.matched_by, "movie_template");
        assert_eq!(branch_if.title, "沙丘");
        assert_eq!(branch_if.year, "2024");
        assert_eq!(branch_if.specs.resolution, "2160p");
        assert_eq!(branch_if.specs.release_group, "WiKi");

        let branch_elif = parse_media_specs_with_templates(
            "EN_Dune (2024) 1080p-VCB-Studio.mkv",
            "movie",
            branch_tpl,
            "",
        );
        assert_eq!(branch_elif.matched_by, "movie_template");
        assert_eq!(branch_elif.title, "Dune");
        assert_eq!(branch_elif.specs.resolution, "1080p");
        assert_eq!(branch_elif.specs.release_group, "VCB-Studio");

        let branch_else = parse_media_specs_with_templates(
            "ALT_Dune Part Two (2024) 1080p.PROPER.mkv",
            "movie",
            branch_tpl,
            "",
        );
        assert_eq!(branch_else.matched_by, "movie_template");
        assert_eq!(branch_else.title, "Dune Part Two");
        assert_eq!(branch_else.specs.resolution, "1080p");
        assert_eq!(branch_else.specs.release_group, "");

        // Required alternation with else does not match when every branch is omitted.
        assert!(try_apply_template(branch_tpl, " (2024) 1080p.PROPER").is_none());

        // Optional alternation without else still matches when omitted.
        let opt_elif_tpl = "{{title}} ({{year}}){% if resourceType %}.{{resourceType}}{% elif(videoCodec) %}-{{videoCodec}}{% endif %}{{fileExt}}";
        let omitted =
            parse_media_specs_with_templates("Interstellar (2014).mkv", "movie", opt_elif_tpl, "");
        assert_eq!(omitted.matched_by, "movie_template");
        assert_eq!(omitted.title, "Interstellar");
        assert_eq!(omitted.year, "2014");

        // Empty branch inside if/else stays valid and acts as optional.
        let empty_branch_tpl =
            "{{title}} ({{year}}) {{videoFormat}}{% if raw %}{% else %}.{{releaseGroup}}{% endif %}{{fileExt}}";
        let with_group = parse_media_specs_with_templates(
            "Interstellar (2014) 2160p.WiKi.mkv",
            "movie",
            empty_branch_tpl,
            "",
        );
        assert_eq!(with_group.matched_by, "movie_template");
        assert_eq!(with_group.specs.release_group, "WiKi");

        let without_group = parse_media_specs_with_templates(
            "Interstellar (2014) 2160p.mkv",
            "movie",
            empty_branch_tpl,
            "",
        );
        assert_eq!(without_group.matched_by, "movie_template");
        assert_eq!(without_group.specs.release_group, "");
    }
}
