fn parse_ascii_u64(raw: &str) -> Option<u64> {
    if raw.is_empty() || !raw.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    raw.parse().ok()
}

pub(in crate::filemanager::download) fn parse_single_byte_range(
    raw: &str,
    total_size: u64,
) -> Option<(u64, u64)> {
    if total_size == 0 {
        return None;
    }
    let spec = raw.trim().strip_prefix("bytes=")?.trim();
    if spec.is_empty() || spec.contains(',') {
        return None;
    }
    let (start_s, end_s) = spec.split_once('-')?;
    let start_s = start_s.trim();
    let end_s = end_s.trim();
    if start_s.is_empty() {
        let suffix = parse_ascii_u64(end_s)?;
        if suffix == 0 {
            return None;
        }
        let start = total_size.saturating_sub(suffix);
        return Some((start, total_size - 1));
    }
    let start = parse_ascii_u64(start_s)?;
    if start >= total_size {
        return None;
    }
    let end = if end_s.is_empty() {
        total_size - 1
    } else {
        let parsed = parse_ascii_u64(end_s)?;
        parsed.min(total_size - 1)
    };
    if end < start {
        return None;
    }
    Some((start, end))
}

pub(in crate::filemanager::download) fn sanitize_passthrough_range(raw: &str) -> Option<&str> {
    let trimmed = raw.trim();
    let spec = trimmed.strip_prefix("bytes=")?;
    if spec.is_empty() || spec.contains(',') || spec.len() > 48 {
        return None;
    }
    let (start_str, end_str) = spec.split_once('-')?;
    if end_str.contains('-') {
        return None;
    }
    if start_str.is_empty() {
        let suffix = parse_ascii_u64(end_str)?;
        if suffix == 0 {
            return None;
        }
        return Some(trimmed);
    }
    let start = parse_ascii_u64(start_str)?;
    if !end_str.is_empty() {
        let end = parse_ascii_u64(end_str)?;
        if end < start {
            return None;
        }
    }
    Some(trimmed)
}
