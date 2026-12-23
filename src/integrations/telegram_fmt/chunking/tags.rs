#[derive(Debug, Clone)]
pub(in crate::integrations::telegram_fmt) struct OpenHtmlTag {
    pub(in crate::integrations::telegram_fmt) name: String,
    open_raw: String,
}

fn parse_html_tag_name(raw_tag: &str) -> Option<(bool, String)> {
    let inner = raw_tag.strip_prefix('<')?.strip_suffix('>')?.trim();
    if inner.is_empty() || inner.ends_with('/') {
        return None;
    }
    let (is_close, rest) = if let Some(r) = inner.strip_prefix('/') {
        (true, r.trim())
    } else {
        (false, inner)
    };
    let name: String = rest
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric() || *c == '-')
        .collect::<String>()
        .to_ascii_lowercase();
    if name.is_empty() || matches!(name.as_str(), "hr" | "br" | "img" | "input") {
        None
    } else {
        Some((is_close, name))
    }
}

pub(in crate::integrations::telegram_fmt) fn update_tag_stack_for_segment(
    segment: &str,
    stack: &mut Vec<OpenHtmlTag>,
) {
    let bytes = segment.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'<' && is_html_tag_start(&segment[i..]) {
            if let Some(rel_end) = segment[i..].find('>') {
                let raw_tag = &segment[i..=i + rel_end];
                if let Some((is_close, name)) = parse_html_tag_name(raw_tag) {
                    if is_close {
                        if let Some(pos) = stack.iter().rposition(|t| t.name == name) {
                            stack.truncate(pos);
                        }
                    } else {
                        stack.push(OpenHtmlTag {
                            name,
                            open_raw: raw_tag.to_string(),
                        });
                    }
                }
                i += rel_end + 1;
                continue;
            }
        }
        i += 1;
    }
}

pub(super) fn close_tags_suffix(stack: &[OpenHtmlTag]) -> String {
    stack
        .iter()
        .rev()
        .map(|t| format!("</{}>", t.name))
        .collect()
}

pub(super) fn reopen_tags_prefix(stack: &[OpenHtmlTag]) -> String {
    let has_summary = stack.iter().any(|t| t.name == "summary");
    let mut out = String::new();
    for t in stack {
        out.push_str(&t.open_raw);
        if t.name == "details" && !has_summary {
            out.push_str("<summary>续</summary>");
        }
    }
    out
}

pub(super) fn is_html_tag_start(s: &str) -> bool {
    let Some(after_lt) = s.strip_prefix('<') else {
        return false;
    };
    let Some(gt_rel) = after_lt.find('>') else {
        return false;
    };
    !after_lt[..gt_rel].contains('<')
}

pub(super) fn is_html_entity_start(s: &str) -> bool {
    let Some(after_amp) = s.strip_prefix('&') else {
        return false;
    };
    let bytes = after_amp.as_bytes();
    let max_scan = bytes.len().min(12);
    for (offset, &b) in bytes[..max_scan].iter().enumerate() {
        if b == b';' {
            return offset > 0;
        }
        if !(b.is_ascii_alphanumeric() || b == b'#') {
            return false;
        }
    }
    false
}
