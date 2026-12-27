fn split_long_markdown_v2_line(line: &str, first_limit: usize, next_limit: usize) -> Vec<String> {
    let mut parts = Vec::new();
    let mut rest = line;
    while !rest.is_empty() {
        let limit = if parts.is_empty() {
            first_limit.max(1)
        } else {
            next_limit.max(1)
        };
        if rest.chars().count() <= limit {
            parts.push(rest.to_string());
            break;
        }
        let mut split_at = rest
            .char_indices()
            .nth(limit)
            .map(|(idx, _)| idx)
            .unwrap_or(rest.len());
        // Avoid splitting right after an unescaped trailing backslash (`\x` escape pair).
        let prefix = &rest[..split_at];
        let trailing_backslashes = prefix.chars().rev().take_while(|&c| c == '\\').count();
        if trailing_backslashes % 2 == 1 {
            if split_at > 1 {
                split_at -= 1;
            } else if let Some(escaped_ch) = rest[split_at..].chars().next() {
                split_at += escaped_ch.len_utf8();
            }
        }
        if split_at == 0 {
            split_at = rest
                .chars()
                .next()
                .map(char::len_utf8)
                .unwrap_or(rest.len());
        }
        parts.push(rest[..split_at].to_string());
        rest = &rest[split_at..];
    }
    parts
}

/// Splits MarkdownV2 text safely along line boundaries without severing escape pairs.
pub(crate) fn split_telegram_markdown_v2_chunks(
    md: &str,
    first_limit: usize,
    next_limit: usize,
) -> Vec<String> {
    let first_limit = first_limit.max(1);
    let next_limit = next_limit.max(1);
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
        if line_chars > limit {
            if !current.is_empty() {
                chunks.push(std::mem::take(&mut current));
            }
            let part_first_limit = if chunks.is_empty() {
                first_limit
            } else {
                next_limit
            };
            chunks.extend(split_long_markdown_v2_line(
                line,
                part_first_limit,
                next_limit,
            ));
            continue;
        }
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
