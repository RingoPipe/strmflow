use super::escaping::{
    escape_telegram_html, escape_telegram_markdown_v2, escape_telegram_markdown_v2_code,
};
use super::sync_details::wrap_markdown_v2_blockquote;
use regex::Regex;
use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;

pub(super) fn var_token_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"\{\{\s*([a-zA-Z0-9_]+)\s*\}\}").expect("valid var regex"))
}

/// Evaluates nested `{{#if var}}...{{else}}...{{/if}}` control blocks cleanly.
pub(super) fn resolve_if_blocks(template: &str, vars: &HashMap<&str, String>) -> String {
    fn eval_range(src: &str, vars: &HashMap<&str, String>) -> String {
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

            out.push_str(&eval_range(chosen, vars));
            pos = close_end;
        }
        out
    }

    eval_range(template, vars)
}

pub(crate) fn render_template_str(
    template: &str,
    vars: &HashMap<&str, String>,
    raw_html_vars: &HashSet<&str>,
) -> String {
    render_template_with_escaper(template, vars, raw_html_vars, escape_telegram_html)
}

pub(super) fn render_template_with_escaper(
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

    collapse_excess_blank_lines(&rendered)
}

pub(super) fn collapse_excess_blank_lines(input: &str) -> String {
    let mut out_lines: Vec<&str> = Vec::new();
    let mut blank_run = 0usize;
    let mut in_pre = false;
    for line in input.lines() {
        let lower = line.to_ascii_lowercase();
        if lower.contains("<pre") {
            in_pre = true;
        }
        if in_pre {
            out_lines.push(line.trim_end());
            blank_run = 0;
            if lower.contains("</pre>") {
                in_pre = false;
            }
            continue;
        }
        if line.trim().is_empty() {
            blank_run += 1;
            if blank_run <= 1 && !out_lines.is_empty() {
                out_lines.push("");
            }
        } else {
            blank_run = 0;
            out_lines.push(line.trim_end());
        }
    }
    while out_lines.last().is_some_and(|l| l.is_empty()) {
        out_lines.pop();
    }
    out_lines.join("\n")
}

/// Converts Rich HTML gracefully into classic Telegram `parse_mode="HTML"` for automatic fallback
/// when `sendRichMessage` is unavailable or rejected by an older gateway.
pub(crate) fn downgrade_rich_html_to_legacy_html(rich_html: &str) -> String {
    static RE_IMG: OnceLock<Regex> = OnceLock::new();
    static RE_BTN_ROW: OnceLock<Regex> = OnceLock::new();
    static RE_BTN: OnceLock<Regex> = OnceLock::new();
    static RE_TABLE: OnceLock<Regex> = OnceLock::new();
    static RE_TR: OnceLock<Regex> = OnceLock::new();
    static RE_TH: OnceLock<Regex> = OnceLock::new();
    static RE_TD: OnceLock<Regex> = OnceLock::new();
    static RE_DETAILS_SUM: OnceLock<Regex> = OnceLock::new();
    static RE_DETAILS_PLAIN: OnceLock<Regex> = OnceLock::new();
    static RE_HEADING: OnceLock<Regex> = OnceLock::new();
    static RE_FOOTER: OnceLock<Regex> = OnceLock::new();
    static RE_P: OnceLock<Regex> = OnceLock::new();
    static RE_BR: OnceLock<Regex> = OnceLock::new();
    static RE_HR: OnceLock<Regex> = OnceLock::new();
    static RE_MARK: OnceLock<Regex> = OnceLock::new();
    static RE_LI: OnceLock<Regex> = OnceLock::new();
    static RE_ALL_TAG: OnceLock<Regex> = OnceLock::new();

    if rich_html.trim().is_empty() {
        return String::new();
    }
    let re_img = RE_IMG.get_or_init(|| Regex::new(r"(?is)<img\b[^>]*>").unwrap());
    let re_btn_row = RE_BTN_ROW
        .get_or_init(|| Regex::new(r"(?is)<tg-button-row\b[^>]*>.*?</tg-button-row>").unwrap());
    let re_btn =
        RE_BTN.get_or_init(|| Regex::new(r"(?is)<tg-button\b[^>]*>(.*?)</tg-button>").unwrap());
    let re_table =
        RE_TABLE.get_or_init(|| Regex::new(r"(?is)<table\b[^>]*>(.*?)</table>").unwrap());
    let re_tr = RE_TR.get_or_init(|| Regex::new(r"(?is)<tr\b[^>]*>(.*?)</tr>").unwrap());
    let re_th = RE_TH.get_or_init(|| Regex::new(r"(?is)<th\b[^>]*>(.*?)</th>").unwrap());
    let re_td = RE_TD.get_or_init(|| Regex::new(r"(?is)<td\b[^>]*>(.*?)</td>").unwrap());
    let re_details_sum = RE_DETAILS_SUM.get_or_init(|| {
        Regex::new(r"(?is)<details\b[^>]*>\s*<summary\b[^>]*>(.*?)</summary>(.*?)</details>")
            .unwrap()
    });
    let re_details_plain = RE_DETAILS_PLAIN
        .get_or_init(|| Regex::new(r"(?is)<details\b[^>]*>(.*?)</details>").unwrap());
    let re_heading =
        RE_HEADING.get_or_init(|| Regex::new(r"(?is)<h[1-6]\b[^>]*>(.*?)</h[1-6]>").unwrap());
    let re_footer =
        RE_FOOTER.get_or_init(|| Regex::new(r"(?is)<footer\b[^>]*>(.*?)</footer>").unwrap());
    let re_p = RE_P.get_or_init(|| Regex::new(r"(?is)<p\b[^>]*>(.*?)</p>").unwrap());
    let re_br = RE_BR.get_or_init(|| Regex::new(r"(?is)<br\s*/?>").unwrap());
    let re_hr = RE_HR.get_or_init(|| Regex::new(r"(?is)<hr\s*/?>").unwrap());
    let re_mark = RE_MARK.get_or_init(|| Regex::new(r"(?is)<mark\b[^>]*>(.*?)</mark>").unwrap());
    let re_li = RE_LI.get_or_init(|| Regex::new(r"(?is)<li\b[^>]*>(.*?)</li>").unwrap());
    let re_all_tag =
        RE_ALL_TAG.get_or_init(|| Regex::new(r"(?is)<(/?)([a-zA-Z0-9-]+)[^>]*>").unwrap());

    let re_comment = {
        static RE_COMMENT: OnceLock<Regex> = OnceLock::new();
        RE_COMMENT.get_or_init(|| Regex::new(r"(?s)<!--.*?-->").unwrap())
    };
    let mut text = re_comment.replace_all(rich_html, "").into_owned();
    text = re_img.replace_all(&text, "").into_owned();
    text = re_btn_row.replace_all(&text, "").into_owned();
    text = re_btn.replace_all(&text, "<b>$1</b>").into_owned();

    text = re_table
        .replace_all(&text, |caps: &regex::Captures| {
            let inner = caps.get(1).map(|m| m.as_str()).unwrap_or("");
            let mut lines: Vec<String> = Vec::new();
            let mut has_headers = false;
            for (idx, tr_cap) in re_tr.captures_iter(inner).enumerate() {
                let row_inner = tr_cap.get(1).map(|m| m.as_str()).unwrap_or("");
                let ths: Vec<&str> = re_th
                    .captures_iter(row_inner)
                    .filter_map(|c| c.get(1).map(|m| m.as_str().trim()))
                    .collect();
                let tds: Vec<&str> = re_td
                    .captures_iter(row_inner)
                    .filter_map(|c| c.get(1).map(|m| m.as_str().trim()))
                    .collect();
                if !ths.is_empty() && tds.is_empty() && idx == 0 {
                    has_headers = true;
                    continue;
                }
                let mut cells: Vec<&str> = Vec::with_capacity(ths.len() + tds.len());
                cells.extend(ths);
                cells.extend(tds);
                if cells.is_empty() {
                    continue;
                }
                match (cells.len(), has_headers) {
                    (2, false) => lines.push(format!("{}：{}", cells[0], cells[1])),
                    (4, false) => lines.push(format!(
                        "{}：{} · {}：{}",
                        cells[0], cells[1], cells[2], cells[3]
                    )),
                    _ => lines.push(cells.join(" · ")),
                }
            }
            format!("{}\n", lines.join("\n"))
        })
        .into_owned();

    text = re_details_sum
        .replace_all(&text, |caps: &regex::Captures| {
            let sum = caps.get(1).map(|m| m.as_str().trim()).unwrap_or("");
            let body = caps.get(2).map(|m| m.as_str().trim()).unwrap_or("");
            format!("<b>{}</b>\n{}\n", sum, body)
        })
        .into_owned();
    text = re_details_plain.replace_all(&text, "$1\n").into_owned();
    text = re_heading.replace_all(&text, "<b>$1</b>\n").into_owned();
    text = re_footer.replace_all(&text, "<i>$1</i>\n").into_owned();
    text = re_mark.replace_all(&text, "<b>$1</b>").into_owned();
    text = re_li.replace_all(&text, "• $1\n").into_owned();
    text = re_p.replace_all(&text, "$1\n").into_owned();
    text = re_br.replace_all(&text, "\n").into_owned();
    text = re_hr.replace_all(&text, "\n").into_owned();

    let mut spoiler_span_depth = 0usize;
    text = re_all_tag
        .replace_all(&text, |caps: &regex::Captures| {
            let raw_tag = caps.get(0).map(|m| m.as_str()).unwrap_or("");
            let is_close = caps.get(1).map(|m| m.as_str() == "/").unwrap_or(false);
            let name = caps
                .get(2)
                .map(|m| m.as_str().to_ascii_lowercase())
                .unwrap_or_default();
            if name == "span" {
                if !is_close {
                    if raw_tag.contains("tg-spoiler") {
                        spoiler_span_depth += 1;
                        return raw_tag.to_string();
                    }
                    return String::new();
                }
                if spoiler_span_depth > 0 {
                    spoiler_span_depth -= 1;
                    return raw_tag.to_string();
                }
                return String::new();
            }
            if matches!(
                name.as_str(),
                "b" | "strong"
                    | "i"
                    | "em"
                    | "u"
                    | "ins"
                    | "s"
                    | "strike"
                    | "del"
                    | "a"
                    | "code"
                    | "pre"
                    | "blockquote"
                    | "tg-spoiler"
                    | "tg-time"
                    | "tg-emoji"
            ) {
                raw_tag.to_string()
            } else {
                String::new()
            }
        })
        .into_owned();

    collapse_excess_blank_lines(&text)
}

/// Converts a custom template that uses standard Telegram HTML tags into valid Telegram MarkdownV2.
pub(crate) fn html_to_telegram_markdown_v2(html: &str) -> String {
    let unescape_entities = |s: &str| {
        s.replace("&quot;", "\"")
            .replace("&gt;", ">")
            .replace("&lt;", "<")
            .replace("&amp;", "&")
    };
    let mut out = String::with_capacity(html.len() + 32);
    let bytes = html.as_bytes();
    let mut i = 0usize;
    let mut in_code = false;
    let mut in_quote = false;
    let mut quote_expandable = false;
    let mut quote_buf = String::new();

    let flush_quote = |buf: &mut String, expandable: bool, target: &mut String| {
        let q_lines: Vec<String> = buf.trim().lines().map(|l| l.to_string()).collect();
        if !q_lines.is_empty() {
            target.push_str(&wrap_markdown_v2_blockquote(&q_lines, expandable));
        }
        buf.clear();
    };

    while i < bytes.len() {
        if bytes[i] == b'<' {
            if let Some(rel_end) = html[i..].find('>') {
                let raw_tag = &html[i..=i + rel_end];
                let lower = raw_tag.to_ascii_lowercase();
                let dest = if in_quote { &mut quote_buf } else { &mut out };
                if lower.starts_with("<blockquote") {
                    in_quote = true;
                    quote_expandable = lower.contains("expandable");
                    quote_buf.clear();
                } else if lower == "</blockquote>" {
                    in_quote = false;
                    flush_quote(&mut quote_buf, quote_expandable, &mut out);
                } else if lower == "<b>"
                    || lower == "</b>"
                    || lower == "<strong>"
                    || lower == "</strong>"
                {
                    dest.push('*');
                } else if lower == "<i>" || lower == "</i>" || lower == "<em>" || lower == "</em>" {
                    dest.push('_');
                } else if lower == "<code>" {
                    in_code = true;
                    dest.push('`');
                } else if lower == "</code>" {
                    in_code = false;
                    dest.push('`');
                } else if lower == "<s>" || lower == "</s>" || lower == "<del>" || lower == "</del>"
                {
                    dest.push('~');
                } else if lower == "<u>" || lower == "</u>" {
                    dest.push_str("__");
                }
                i += rel_end + 1;
                continue;
            }
        }
        let next_tag = html[i..].find('<').map(|p| i + p).unwrap_or(html.len());
        let text_slice = unescape_entities(&html[i..next_tag]);
        let dest = if in_quote { &mut quote_buf } else { &mut out };
        if in_code {
            dest.push_str(&escape_telegram_markdown_v2_code(&text_slice));
        } else {
            dest.push_str(&escape_telegram_markdown_v2(&text_slice));
        }
        i = next_tag;
    }
    if in_quote {
        flush_quote(&mut quote_buf, quote_expandable, &mut out);
    }
    collapse_excess_blank_lines(&out)
}
