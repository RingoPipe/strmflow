pub(crate) fn escape_telegram_html(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len() + 8);
    for ch in raw.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            _ => out.push(ch),
        }
    }
    out
}

pub(crate) fn escape_telegram_markdown_v2(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len() + 16);
    for ch in raw.chars() {
        match ch {
            '\\' | '_' | '*' | '[' | ']' | '(' | ')' | '~' | '`' | '>' | '#' | '+' | '-' | '='
            | '|' | '{' | '}' | '.' | '!' => {
                out.push('\\');
                out.push(ch);
            }
            _ => out.push(ch),
        }
    }
    out
}

pub(crate) fn escape_telegram_markdown_v2_code(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len() + 4);
    for ch in raw.chars() {
        if ch == '\\' || ch == '`' {
            out.push('\\');
        }
        out.push(ch);
    }
    out
}

pub(super) fn escape_rich_markdown_inline(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len() + 8);
    for ch in raw.chars() {
        match ch {
            '|' | '`' => {
                out.push('\\');
                out.push(ch);
            }
            _ => out.push(ch),
        }
    }
    out
}

pub(crate) fn strip_telegram_html(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut i = 0usize;
    while i < raw.len() {
        let rest = &raw[i..];
        if let Some(after_lt) = rest.strip_prefix('<') {
            if let Some(gt_rel) = after_lt.find('>') {
                if !after_lt[..gt_rel].contains('<') {
                    i += 1 + gt_rel + 1;
                    continue;
                }
            }
            out.push('<');
            i += 1;
            continue;
        }
        if rest.starts_with('&') {
            if rest.starts_with("&amp;") {
                out.push('&');
                i += 5;
                continue;
            }
            if rest.starts_with("&lt;") {
                out.push('<');
                i += 4;
                continue;
            }
            if rest.starts_with("&gt;") {
                out.push('>');
                i += 4;
                continue;
            }
            if rest.starts_with("&quot;") {
                out.push('"');
                i += 6;
                continue;
            }
        }
        let Some(ch) = rest.chars().next() else {
            break;
        };
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

pub(crate) fn strip_telegram_markdown_v2(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let chars: Vec<char> = raw.chars().collect();
    let mut i = 0usize;
    while i < chars.len() {
        if chars[i] == '\\' && i + 1 < chars.len() {
            out.push(chars[i + 1]);
            i += 2;
            continue;
        }
        if chars[i] == '*' && i + 2 < chars.len() && chars[i + 1] == '*' && chars[i + 2] == '>' {
            i += 3;
            continue;
        }
        if chars[i] == '|' && i + 1 < chars.len() && chars[i + 1] == '|' {
            i += 2;
            continue;
        }
        if chars[i] == '>' && (out.is_empty() || out.ends_with('\n')) {
            i += 1;
            continue;
        }
        if matches!(chars[i], '*' | '_' | '`' | '~') {
            i += 1;
            continue;
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}

pub(super) fn format_tg_time_html(unix_ts: i64, display: &str) -> String {
    format!(
        "<tg-time unix=\"{}\" format=\"dT\">{}</tg-time>",
        unix_ts,
        escape_telegram_html(display)
    )
}

pub(super) fn format_tg_time_markdown_v2(unix_ts: i64, display: &str) -> String {
    format!(
        "![{}](tg://time?unix={}&format=dT)",
        escape_telegram_markdown_v2(display),
        unix_ts
    )
}
