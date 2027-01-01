use super::super::escaping::escape_telegram_html;
use super::whitespace::collapse_excess_blank_lines;
use regex::Regex;
use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;

pub(in super::super) fn var_token_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"\{\{\s*([a-zA-Z0-9_]+)\s*\}\}").expect("valid var regex"))
}

const MAX_IF_DEPTH: usize = 32;
pub(crate) const MAX_RENDERED_TEMPLATE_CHARS: usize = 65_536;

fn truncate_to_char_limit(s: &str, max_chars: usize) -> &str {
    match s.char_indices().nth(max_chars) {
        Some((byte_idx, _)) => &s[..byte_idx],
        None => s,
    }
}

/// Evaluates nested `{{#if var}}...{{else}}...{{/if}}` control blocks cleanly.
pub(in super::super) fn resolve_if_blocks(template: &str, vars: &HashMap<&str, String>) -> String {
    fn eval_range(src: &str, vars: &HashMap<&str, String>, depth_budget: usize) -> String {
        if depth_budget == 0 {
            return src.to_string();
        }
        let mut out = String::with_capacity(src.len());
        let mut pos = 0usize;
        while pos < src.len() {
            let Some(rel_open) = src[pos..].find("{{#if ") else {
                out.push_str(&src[pos..]);
                break;
            };
            let open_start = pos + rel_open;
            out.push_str(&src[pos..open_start]);
            let Some(rel_head_end) = src[open_start..].find("}}") else {
                out.push_str(&src[open_start..]);
                break;
            };
            let var_name = src[open_start + 6..open_start + rel_head_end].trim();
            let body_start = open_start + rel_head_end + 2;

            let mut depth = 1usize;
            let mut scan = body_start;
            let mut else_pos: Option<(usize, usize)> = None;
            let mut close_pos: Option<(usize, usize)> = None;

            while scan < src.len() {
                let Some(rel_tok) = src[scan..].find("{{") else {
                    break;
                };
                let tok_start = scan + rel_tok;
                let Some(rel_tok_end) = src[tok_start + 2..].find("}}") else {
                    break;
                };
                let tok_end = tok_start + 2 + rel_tok_end + 2;
                let inner = src[tok_start + 2..tok_start + 2 + rel_tok_end].trim();

                if inner.starts_with("#if ") {
                    depth += 1;
                } else if inner == "else" && depth == 1 && else_pos.is_none() {
                    else_pos = Some((tok_start, tok_end));
                } else if inner == "/if" {
                    depth -= 1;
                    if depth == 0 {
                        close_pos = Some((tok_start, tok_end));
                        break;
                    }
                }
                scan = tok_end;
            }

            let Some((close_start, close_end)) = close_pos else {
                out.push_str(&src[open_start..]);
                break;
            };

            let truthy = vars
                .get(var_name)
                .map(|v| !v.trim().is_empty())
                .unwrap_or(false);

            let chosen = match else_pos {
                Some((e_start, e_end)) => {
                    if truthy {
                        &src[body_start..e_start]
                    } else {
                        &src[e_end..close_start]
                    }
                }
                None => {
                    if truthy {
                        &src[body_start..close_start]
                    } else {
                        ""
                    }
                }
            };

            out.push_str(&eval_range(chosen, vars, depth_budget - 1));
            pos = close_end;
        }
        out
    }

    eval_range(template, vars, MAX_IF_DEPTH)
}

pub(crate) fn render_template_str(
    template: &str,
    vars: &HashMap<&str, String>,
    raw_html_vars: &HashSet<&str>,
) -> String {
    render_template_with_escaper(template, vars, raw_html_vars, escape_telegram_html)
}

pub(in super::super) fn render_template_with_escaper(
    template: &str,
    vars: &HashMap<&str, String>,
    raw_vars: &HashSet<&str>,
    escaper: fn(&str) -> String,
) -> String {
    let resolved_ifs = resolve_if_blocks(template, vars);

    let rendered = var_token_regex().replace_all(&resolved_ifs, |caps: &regex::Captures| {
        let key = caps.get(1).map(|m| m.as_str()).unwrap_or("");
        let Some(val) = vars.get(key) else {
            return String::new();
        };
        if raw_vars.contains(key) {
            val.clone()
        } else {
            escaper(val)
        }
    });

    let collapsed = collapse_excess_blank_lines(&rendered);
    truncate_to_char_limit(&collapsed, MAX_RENDERED_TEMPLATE_CHARS).to_string()
}
