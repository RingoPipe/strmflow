pub(super) fn is_rich_allowed_tag(tag: &str) -> bool {
    matches!(
        tag,
        "p" | "b"
            | "strong"
            | "i"
            | "em"
            | "u"
            | "ins"
            | "s"
            | "strike"
            | "del"
            | "code"
            | "pre"
            | "a"
            | "br"
            | "hr"
            | "img"
            | "table"
            | "thead"
            | "tbody"
            | "tfoot"
            | "tr"
            | "th"
            | "td"
            | "caption"
            | "details"
            | "summary"
            | "blockquote"
            | "ul"
            | "ol"
            | "li"
            | "dl"
            | "dt"
            | "dd"
            | "mark"
            | "footer"
            | "span"
            | "div"
            | "small"
            | "sub"
            | "sup"
            | "kbd"
            | "input"
            | "h1"
            | "h2"
            | "h3"
            | "h4"
            | "h5"
            | "h6"
            | "tg-time"
            | "tg-spoiler"
            | "tg-emoji"
            | "tg-button-row"
            | "tg-button"
    )
}

pub(super) fn is_standard_allowed_tag(tag: &str) -> bool {
    matches!(
        tag,
        "b" | "strong"
            | "i"
            | "em"
            | "u"
            | "ins"
            | "s"
            | "strike"
            | "del"
            | "span"
            | "tg-spoiler"
            | "a"
            | "tg-emoji"
            | "tg-time"
            | "code"
            | "pre"
            | "blockquote"
    )
}

pub(super) fn is_void_tag(tag: &str) -> bool {
    matches!(tag, "br" | "hr" | "img" | "input")
}

pub(super) fn is_rich_block_tag(tag: &str) -> bool {
    matches!(
        tag,
        "table"
            | "p"
            | "h1"
            | "h2"
            | "h3"
            | "h4"
            | "h5"
            | "h6"
            | "blockquote"
            | "pre"
            | "ul"
            | "ol"
            | "dl"
            | "details"
            | "hr"
            | "footer"
            | "tg-button-row"
    )
}

pub(super) fn is_heading_tag(tag: &str) -> bool {
    matches!(tag, "h1" | "h2" | "h3" | "h4" | "h5" | "h6")
}

pub(super) fn is_rich_only_hint_tag(tag: &str) -> bool {
    matches!(
        tag,
        "table"
            | "tr"
            | "td"
            | "th"
            | "details"
            | "summary"
            | "p"
            | "hr"
            | "br"
            | "mark"
            | "footer"
            | "h1"
            | "h2"
            | "h3"
    )
}

pub(super) fn extract_attr_value(attrs: &str, name: &str) -> Option<String> {
    let bytes = attrs.as_bytes();
    let target = name.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        let name_start = i;
        while i < bytes.len()
            && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'-' || bytes[i] == b'_')
        {
            i += 1;
        }
        if i == name_start {
            if i < bytes.len() {
                i += 1;
            }
            continue;
        }
        let attr_name = &bytes[name_start..i];
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() || bytes[i] != b'=' {
            continue;
        }
        i += 1;
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        let value = if i < bytes.len() && (bytes[i] == b'"' || bytes[i] == b'\'') {
            let quote = bytes[i];
            i += 1;
            let val_start = i;
            while i < bytes.len() && bytes[i] != quote {
                i += 1;
            }
            let val = attrs[val_start..i].to_string();
            if i < bytes.len() {
                i += 1;
            }
            val
        } else {
            let val_start = i;
            while i < bytes.len() && !bytes[i].is_ascii_whitespace() && bytes[i] != b'>' {
                i += 1;
            }
            attrs[val_start..i].to_string()
        };
        if attr_name.eq_ignore_ascii_case(target) {
            return Some(value);
        }
    }
    None
}

pub(super) fn is_safe_href(raw: &str) -> bool {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return true;
    }
    if trimmed.chars().any(char::is_control) {
        return false;
    }
    if trimmed.starts_with("{{") {
        return true;
    }
    let lower = trimmed.to_ascii_lowercase();
    lower.starts_with("http://")
        || lower.starts_with("https://")
        || lower.starts_with("tg://")
        || lower.starts_with("mailto:")
}
