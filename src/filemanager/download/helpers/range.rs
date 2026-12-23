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
        let suffix: u64 = end_s.parse().ok()?;
        if suffix == 0 {
            return None;
        }
        let start = total_size.saturating_sub(suffix);
        return Some((start, total_size - 1));
    }
    let start: u64 = start_s.parse().ok()?;
    if start >= total_size {
        return None;
    }
    let end = if end_s.is_empty() {
        total_size - 1
    } else {
        let parsed: u64 = end_s.parse().ok()?;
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
        let suffix: u64 = end_str.parse().ok()?;
        if suffix == 0 {
            return None;
        }
        return Some(trimmed);
    }
    let start: u64 = start_str.parse().ok()?;
    if !end_str.is_empty() {
        let end: u64 = end_str.parse().ok()?;
        if end < start {
            return None;
        }
    }
    Some(trimmed)
}
