use super::super::escaping::{escape_telegram_markdown_v2, escape_telegram_markdown_v2_code};
use super::super::sync_details::wrap_markdown_v2_blockquote;
use super::whitespace::collapse_excess_blank_lines;

fn unescape_html_entities(s: &str) -> String {
    s.replace("&quot;", "\"")
        .replace("&gt;", ">")
        .replace("&lt;", "<")
        .replace("&amp;", "&")
}

fn flush_markdown_v2_quote(buf: &mut String, expandable: bool, target: &mut String) {
    let q_lines: Vec<String> = buf.trim().lines().map(|l| l.to_string()).collect();
    if !q_lines.is_empty() {
        target.push_str(&wrap_markdown_v2_blockquote(&q_lines, expandable));
    }
    buf.clear();
}

/// Converts a custom template that uses standard Telegram HTML tags into valid Telegram MarkdownV2.
pub(crate) fn html_to_telegram_markdown_v2(html: &str) -> String {
    let mut out = String::with_capacity(html.len() + 32);
    let bytes = html.as_bytes();
    let mut i = 0usize;
    let mut in_code = false;
    let mut in_quote = false;
    let mut quote_expandable = false;
    let mut quote_buf = String::new();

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
                    flush_markdown_v2_quote(&mut quote_buf, quote_expandable, &mut out);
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
        let next_tag = if bytes[i] == b'<' {
            html[i + 1..]
                .find('<')
                .map(|p| i + 1 + p)
                .unwrap_or(html.len())
        } else {
            html[i..].find('<').map(|p| i + p).unwrap_or(html.len())
        };
        let text_slice = unescape_html_entities(&html[i..next_tag]);
        let dest = if in_quote { &mut quote_buf } else { &mut out };
        if in_code {
            dest.push_str(&escape_telegram_markdown_v2_code(&text_slice));
        } else {
            dest.push_str(&escape_telegram_markdown_v2(&text_slice));
        }
        i = next_tag;
    }
    if in_quote {
        flush_markdown_v2_quote(&mut quote_buf, quote_expandable, &mut out);
    }
    collapse_excess_blank_lines(&out)
}
