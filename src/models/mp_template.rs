use super::media::{
    extract_language_from_text, parse_media_specs, parse_specs_from_text, ParsedMediaSpecs,
};
use regex::{Regex, RegexBuilder};
use serde::Serialize;
use std::collections::HashSet;
use std::path::Path;

const MAX_TEMPLATE_LEN: usize = 1024;
const MAX_COMPILED_REGEX_BYTES: usize = 256 * 1024;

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
    Optional(Vec<TemplateNode>),
}

/// Extracts the filename stem portion (after the last `/`, excluding trailing `{{fileExt}}`)
/// from a MoviePilot/NEO Jinja2 rename template.
fn extract_filename_template(raw: &str) -> String {
    let normalized = raw.trim().replace('\\', "/");
    if normalized.is_empty() {
        return String::new();
    }
    let last_seg = normalized.rsplit('/').next().unwrap_or(&normalized).trim();
    let mut out = last_seg.to_string();
    for suffix in [
        "{{fileExt}}",
        "{{ fileExt }}",
        "{{file_ext}}",
        "{{ file_ext }}",
    ] {
        if let Some(stripped) = out.strip_suffix(suffix) {
            out = stripped.to_string();
            break;
        }
    }
    out.trim().to_string()
}

fn parse_template_nodes(input: &str) -> Vec<TemplateNode> {
    let mut stack: Vec<Vec<TemplateNode>> = vec![Vec::new()];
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
            if let Some(top) = stack.last_mut() {
                top.push(TemplateNode::Literal(rest.to_string()));
            }
            break;
        };
        if pos > 0 {
            if let Some(top) = stack.last_mut() {
                top.push(TemplateNode::Literal(rest[..pos].to_string()));
            }
            rest = &rest[pos..];
        }
        if rest.starts_with("{{") {
            let Some(end) = rest.find("}}") else {
                if let Some(top) = stack.last_mut() {
                    top.push(TemplateNode::Literal(rest.to_string()));
                }
                break;
            };
            let expr = rest[2..end].trim();
            let var_name = expr
                .split('|')
                .next()
                .unwrap_or(expr)
                .split('.')
                .next()
                .unwrap_or(expr)
                .trim();
            if !var_name.is_empty() {
                if let Some(top) = stack.last_mut() {
                    top.push(TemplateNode::Var(var_name.to_string()));
                }
            }
            rest = &rest[end + 2..];
        } else if rest.starts_with("{%") {
            let Some(end) = rest.find("%}") else {
                if let Some(top) = stack.last_mut() {
                    top.push(TemplateNode::Literal(rest.to_string()));
                }
                break;
            };
            let tag = rest[2..end].trim();
            let low = tag.to_ascii_lowercase();
            if low.starts_with("if ") || low.starts_with("if(") {
                stack.push(Vec::new());
            } else if low.starts_with("elif ") || low == "else" {
                // Keep primary branch optional and discard alternative branch text inside the same block.
                if stack.len() > 1 {
                    let branch = stack.pop().unwrap_or_default();
                    if let Some(parent) = stack.last_mut() {
                        if !branch.is_empty() {
                            parent.push(TemplateNode::Optional(branch));
                        }
                    }
                    stack.push(Vec::new());
                }
            } else if low.starts_with("endif") && stack.len() > 1 {
                let branch = stack.pop().unwrap_or_default();
                if let Some(parent) = stack.last_mut() {
                    if !branch.is_empty() {
                        parent.push(TemplateNode::Optional(branch));
                    }
                }
            }
            rest = &rest[end + 2..];
        }
    }
    while stack.len() > 1 {
        let dangling = stack.pop().unwrap_or_default();
        if let Some(parent) = stack.last_mut() {
            if !dangling.is_empty() {
                parent.push(TemplateNode::Optional(dangling));
            }
        }
    }
    stack.pop().unwrap_or_default()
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
        "resourcetype" | "edition" | "source" => Some("resource_type"),
        "videocodec" | "videoencode" => Some("video_codec"),
        "audiocodec" | "audioencode" => Some("audio_codec"),
        "effect" | "resourceeffect" | "hdr" => Some("effect"),
        "releasegroup" | "resourceteam" | "group" => Some("release_group"),
        "language" | "lang" | "subtitle" => Some("language"),
        "customization" | "custom" => Some("customization"),
        "part" | "tmdbid" | "imdbid" | "fileext" => Some("ignored"),
        _ => None,
    }
}

fn pattern_for_var(canon: &str, preceded_by_dot: bool) -> &'static str {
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
            r"(?i:(?:uhd[\s._-]*)?blu[\s._-]*ray(?:[\s._-]*remux)?|remux|bdrip|web[\s._-]*dl|webrip|hdtv|dvdrip|hq|rip)"
        }
        "video_codec" => {
            r"(?i:av1|hevc|h\.?265|x265|avc|h\.?264|x264|vp9|vc-?1|10bit|8bit|12bit)(?:[\s._-]*(?i:10bit|8bit|12bit|hdr10\+?|hdr|dv|dovi))?"
        }
        "audio_codec" => {
            r"(?i:truehd(?:[\s._-]*(?:7\.1|5\.1|2\.0))?(?:[\s._-]*atmos)?|dts[\s._-]*hd[\s._-]*ma|dts[\s._-]*x|ddp(?:[\s._-]*(?:7\.1|5\.1|2\.0))?(?:[\s._-]*atmos)?|e-?ac-?3|ac-?3|dd5\.1|flac|aac|opus|dts|lpcm|pcm)"
        }
        "effect" => {
            r"(?i:dolby[\s._-]*vision|dovi|dv|hdr10\+?|hlg|hdr|10bit|12bit|sdr)(?:[\s._-]*(?i:hdr10\+?|hdr|dv|dovi|10bit|12bit))?"
        }
        "language" => {
            r"(?:简繁日|简繁英|简繁|简日|繁日|简英|繁英|中英|中日|国粤|国日|国语|粤语|简中|繁中|简体|繁体|中字)(?:双语|双字|内封|内嵌|外挂|软字幕|硬字幕|字幕)?|(?i:chs&cht|chs_cht|jpsc|jptc|chs|cht|sc|tc|jpn)"
        }
        "release_group" => {
            if preceded_by_dot {
                r"[^./\\\[\]()]{2,48}"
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

fn emit_nodes(
    nodes: &[TemplateNode],
    used_groups: &mut HashSet<&'static str>,
    out: &mut String,
    last_char: &mut Option<char>,
) {
    for node in nodes {
        match node {
            TemplateNode::Literal(lit) => {
                if let Some(c) = lit.chars().last() {
                    *last_char = Some(c);
                }
                out.push_str(&regex::escape(lit));
            }
            TemplateNode::Var(raw_name) => {
                let canon = canonical_var_key(raw_name).unwrap_or("ignored");
                let preceded_by_dot = matches!(*last_char, Some('.'));
                let pat = pattern_for_var(canon, preceded_by_dot);
                if canon != "ignored" && used_groups.insert(canon) {
                    out.push_str(&format!("(?P<{}>{})", canon, pat));
                } else {
                    out.push_str(&format!("(?:{})", pat));
                }
                *last_char = None;
            }
            TemplateNode::Optional(children) => {
                out.push_str("(?:");
                let mut inner_last = *last_char;
                emit_nodes(children, used_groups, out, &mut inner_last);
                out.push_str(")?");
            }
        }
    }
}

fn compile_filename_template(raw: &str) -> Option<Regex> {
    let filename_tpl = extract_filename_template(raw);
    if filename_tpl.is_empty() || filename_tpl.len() > MAX_TEMPLATE_LEN {
        return None;
    }
    let nodes = parse_template_nodes(&filename_tpl);
    if nodes.is_empty() {
        return None;
    }
    let mut used_groups = HashSet::new();
    let mut pattern = String::from("^");
    let mut last_char = None;
    emit_nodes(&nodes, &mut used_groups, &mut pattern, &mut last_char);
    pattern.push('$');

    RegexBuilder::new(&pattern)
        .size_limit(MAX_COMPILED_REGEX_BYTES)
        .build()
        .ok()
}

fn extract_stem(path_or_name: &str) -> &str {
    let file_name = path_or_name
        .trim()
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(path_or_name.trim());
    Path::new(file_name)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or(file_name)
        .trim()
}

fn try_apply_template(
    template: &str,
    stem: &str,
) -> Option<(ParsedMediaSpecs, String, String, String)> {
    let re = compile_filename_template(template)?;
    let caps = re.captures(stem)?;

    let cap_str = |name: &str| -> String {
        caps.name(name)
            .map(|m| m.as_str().trim().to_string())
            .unwrap_or_default()
    };

    let title = cap_str("title");
    let year = cap_str("year");
    let season_episode = cap_str("season_episode").to_ascii_uppercase();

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
    if !raw_custom.is_empty() {
        if specs.language.is_empty() {
            let lang = extract_language_from_text(&raw_custom);
            if !lang.is_empty() {
                specs.language = lang;
            }
        }
        specs.merge_fallback(parse_specs_from_text(&raw_custom, false));
    }

    let raw_group = cap_str("release_group");
    if !raw_group.is_empty() {
        specs.release_group = raw_group;
    }

    if specs.is_empty() && title.is_empty() {
        return None;
    }

    Some((specs, title, year, season_episode))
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

    let prefer_tv = media_kind.eq_ignore_ascii_case("episode")
        || media_kind.eq_ignore_ascii_case("series")
        || media_kind.eq_ignore_ascii_case("tv")
        || stem.to_ascii_uppercase().contains("S0")
        || stem.to_ascii_uppercase().contains("S1");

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
        if let Some((mut specs, title, year, season_episode)) = try_apply_template(tpl, stem) {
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
}
