#[derive(Debug, Clone)]
pub(super) struct OpenHtmlTag {
    pub(super) name: String,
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

pub(super) fn update_tag_stack_for_segment(segment: &str, stack: &mut Vec<OpenHtmlTag>) {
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

fn close_tags_suffix(stack: &[OpenHtmlTag]) -> String {
    stack
        .iter()
        .rev()
        .map(|t| format!("</{}>", t.name))
        .collect()
}

fn reopen_tags_prefix(stack: &[OpenHtmlTag]) -> String {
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

fn is_html_tag_start(s: &str) -> bool {
    let Some(after_lt) = s.strip_prefix('<') else {
        return false;
    };
    let Some(gt_rel) = after_lt.find('>') else {
        return false;
    };
    !after_lt[..gt_rel].contains('<')
}

fn is_html_entity_start(s: &str) -> bool {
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

/// Splits a Telegram HTML string into balanced chunks without breaking tags or entities.
pub(crate) fn split_telegram_html_chunks(
    html: &str,
    first_limit: usize,
    next_limit: usize,
) -> Vec<String> {
    let trimmed = html.trim();
    if trimmed.is_empty() {
        return vec![String::new()];
    }
    if trimmed.chars().count() <= first_limit {
        return vec![trimmed.to_string()];
    }

    let mut chunks: Vec<String> = Vec::new();
    let mut remaining = trimmed;
    let mut active_stack: Vec<OpenHtmlTag> = Vec::new();

    while !remaining.is_empty() {
        let limit = if chunks.is_empty() {
            first_limit
        } else {
            next_limit
        };
        let prefix = reopen_tags_prefix(&active_stack);
        let reserve_close = active_stack.iter().map(|t| t.name.len() + 3).sum::<usize>() + 32;
        let budget = limit
            .saturating_sub(prefix.chars().count() + reserve_close)
            .max(40);

        if remaining.chars().count() <= budget {
            let mut seg_stack = active_stack.clone();
            update_tag_stack_for_segment(remaining, &mut seg_stack);
            let chunk = format!("{}{}{}", prefix, remaining, close_tags_suffix(&seg_stack));
            chunks.push(chunk);
            break;
        }

        let mut in_tag = false;
        let mut in_entity = false;
        let mut last_newline_byte: Option<usize> = None;
        let mut last_safe_byte = 0usize;

        for (byte_idx, ch) in remaining.char_indices().take(budget) {
            if ch == '<' && !in_tag && is_html_tag_start(&remaining[byte_idx..]) {
                in_tag = true;
                in_entity = false;
            } else if ch == '>' && in_tag {
                in_tag = false;
            } else if ch == '&'
                && !in_tag
                && !in_entity
                && is_html_entity_start(&remaining[byte_idx..])
            {
                in_entity = true;
            } else if ch == ';' && in_entity {
                in_entity = false;
            }
            let next_byte = byte_idx + ch.len_utf8();
            if !in_tag && !in_entity {
                last_safe_byte = next_byte;
                if ch == '\n' {
                    last_newline_byte = Some(next_byte);
                }
            }
        }

        let mut split_at = match last_newline_byte {
            Some(nl) if nl >= last_safe_byte / 2 => nl,
            _ if last_safe_byte > 0 => last_safe_byte,
            _ => remaining
                .char_indices()
                .nth(budget.min(remaining.chars().count()))
                .map(|(idx, _)| idx)
                .unwrap_or(remaining.len()),
        };

        let mut next_stack = active_stack.clone();
        update_tag_stack_for_segment(remaining[..split_at].trim_end(), &mut next_stack);
        let mut suffix = close_tags_suffix(&next_stack);
        let prefix_chars = prefix.chars().count();
        while prefix_chars
            + remaining[..split_at].trim_end().chars().count()
            + suffix.chars().count()
            > limit
            && split_at > 1
        {
            let prev_char_start = remaining[..split_at]
                .char_indices()
                .rev()
                .find(|&(idx, _)| {
                    let sub = &remaining[..idx];
                    let last_lt = sub.rfind('<');
                    let last_gt = sub.rfind('>');
                    let inside_tag = match (last_lt, last_gt) {
                        (Some(lt), Some(gt)) => lt > gt && is_html_tag_start(&remaining[lt..]),
                        (Some(lt), None) => is_html_tag_start(&remaining[lt..]),
                        _ => false,
                    };
                    if inside_tag {
                        return false;
                    }
                    let last_amp = sub.rfind('&');
                    let last_semi = sub.rfind(';');
                    let inside_entity = match (last_amp, last_semi) {
                        (Some(amp), Some(semi)) => {
                            amp > semi
                                && idx.saturating_sub(amp) <= 12
                                && is_html_entity_start(&remaining[amp..])
                        }
                        (Some(amp), None) => {
                            idx.saturating_sub(amp) <= 12 && is_html_entity_start(&remaining[amp..])
                        }
                        _ => false,
                    };
                    !inside_entity
                })
                .map(|(idx, _)| idx)
                .unwrap_or(0);
            if prev_char_start == 0 || prev_char_start >= split_at {
                break;
            }
            split_at = prev_char_start;
            next_stack = active_stack.clone();
            update_tag_stack_for_segment(remaining[..split_at].trim_end(), &mut next_stack);
            suffix = close_tags_suffix(&next_stack);
        }

        let piece = remaining[..split_at].trim_end();
        let chunk = format!("{}{}{}", prefix, piece, suffix);
        chunks.push(chunk);
        active_stack = next_stack;
        remaining = remaining[split_at..].trim_start_matches('\n');
    }

    chunks
}

/// Splits MarkdownV2 text safely along line boundaries without severing escape pairs.
pub(crate) fn split_telegram_markdown_v2_chunks(
    md: &str,
    first_limit: usize,
    next_limit: usize,
) -> Vec<String> {
    let trimmed = md.trim();
    if trimmed.is_empty() {
        return vec![String::new()];
    }
    if trimmed.chars().count() <= first_limit {
        return vec![trimmed.to_string()];
    }
    let mut chunks: Vec<String> = Vec::new();
    let mut current = String::new();
    for line in trimmed.lines() {
        let limit = if chunks.is_empty() {
            first_limit
        } else {
            next_limit
        };
        let line_chars = line.chars().count();
        let cur_chars = current.chars().count();
        if !current.is_empty() && cur_chars + 1 + line_chars > limit {
            chunks.push(current);
            current = line.to_string();
        } else {
            if !current.is_empty() {
                current.push('\n');
            }
            current.push_str(line);
        }
    }
    if !current.is_empty() {
        chunks.push(current);
    }
    chunks
}
