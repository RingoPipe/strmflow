use super::super::ast::{extract_filename_template, nodes_mention_var, parse_template_nodes};
use crate::models::media::{parse_specs_from_text, ParsedMediaSpecs};
use regex::Regex;
use std::sync::OnceLock;

/// Anchor-guided template fallback: when a real filename has missing un-guarded fields or
/// extra unmodeled tech tags (e.g. `.x265` not listed in the template), anchor on `SxxExx` or
/// `(YYYY)` per the template's kind and let the span-residual parser extract specs and group from
/// the post-anchor tail without splitting `-`/`.`/`@` inside `title` or `release_group`.
pub(in super::super) fn try_anchor_guided_template(
    template: &str,
    stem: &str,
) -> Option<(ParsedMediaSpecs, String, String, String)> {
    static RE_SE: OnceLock<Regex> = OnceLock::new();
    static RE_YEAR_PAREN: OnceLock<Regex> = OnceLock::new();

    let filename_tpl = extract_filename_template(template);
    if filename_tpl.is_empty() {
        return None;
    }
    let nodes = parse_template_nodes(&filename_tpl);

    if nodes_mention_var(&nodes, "season_episode")
        || (nodes_mention_var(&nodes, "season") && nodes_mention_var(&nodes, "episode"))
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

    if nodes_mention_var(&nodes, "year") {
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
