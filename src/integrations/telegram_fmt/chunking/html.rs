use super::tags::{
    close_tags_suffix, is_html_entity_start, is_html_tag_start, reopen_tags_prefix,
    update_tag_stack_for_segment, OpenHtmlTag,
};

fn find_initial_split_point(remaining: &str, budget: usize) -> usize {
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
        } else if ch == '&' && !in_tag && !in_entity && is_html_entity_start(&remaining[byte_idx..])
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

    match last_newline_byte {
        Some(nl) if nl >= last_safe_byte / 2 => nl,
        _ if last_safe_byte > 0 => last_safe_byte,
        _ if in_tag => remaining
            .find('>')
            .map(|idx| idx + 1)
            .unwrap_or(remaining.len()),
        _ if in_entity => remaining
            .find(';')
            .map(|idx| idx + 1)
            .unwrap_or(remaining.len()),
        _ => remaining
            .char_indices()
            .nth(budget.min(remaining.chars().count()))
            .map(|(idx, _)| idx)
            .unwrap_or(remaining.len()),
    }
}

fn find_prev_safe_split_point(remaining: &str, split_at: usize) -> usize {
    remaining[..split_at]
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
        .unwrap_or(0)
}

/// Splits a Telegram HTML string into balanced chunks without breaking tags or entities.
pub(crate) fn split_telegram_html_chunks(
    html: &str,
    first_limit: usize,
    next_limit: usize,
) -> Vec<String> {
    let first_limit = first_limit.max(1);
    let next_limit = next_limit.max(1);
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
        let min_budget = limit.clamp(1, 40);
        let budget = limit
            .saturating_sub(prefix.chars().count() + reserve_close)
            .max(min_budget);

        if remaining.chars().count() <= budget {
            let mut seg_stack = active_stack.clone();
            update_tag_stack_for_segment(remaining, &mut seg_stack);
            let chunk = format!("{}{}{}", prefix, remaining, close_tags_suffix(&seg_stack));
            chunks.push(chunk);
            break;
        }

        let mut split_at = find_initial_split_point(remaining, budget);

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
            let prev_char_start = find_prev_safe_split_point(remaining, split_at);
            if prev_char_start == 0 || prev_char_start >= split_at {
                break;
            }
            split_at = prev_char_start;
            next_stack = active_stack.clone();
            update_tag_stack_for_segment(remaining[..split_at].trim_end(), &mut next_stack);
            suffix = close_tags_suffix(&next_stack);
        }

        if split_at == 0 {
            split_at = remaining
                .chars()
                .next()
                .map(char::len_utf8)
                .unwrap_or(remaining.len());
        }

        let piece = remaining[..split_at].trim_end();
        if !piece.is_empty() {
            let chunk = format!("{}{}{}", prefix, piece, suffix);
            chunks.push(chunk);
        }
        active_stack = next_stack;
        remaining = remaining[split_at..].trim_start_matches('\n');
    }

    chunks
}
