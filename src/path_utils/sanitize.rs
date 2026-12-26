use std::borrow::Cow;

/// Returns `true` if `seg` is a Windows reserved DOS device name
/// (`CON`, `PRN`, `AUX`, `NUL`, `COM1`-`COM9`, `LPT1`-`LPT9`), case-insensitively,
/// either bare or followed by an extension (e.g. `CON`, `NUL.txt`, `lpt1.mkv`).
pub fn is_windows_reserved_device_name(seg: &str) -> bool {
    let stem = seg.split('.').next().unwrap_or("").trim_end_matches(' ');
    if stem.is_empty() || stem.len() > 4 {
        return false;
    }
    let bytes = stem.as_bytes();
    match bytes.len() {
        3 => {
            stem.eq_ignore_ascii_case("CON")
                || stem.eq_ignore_ascii_case("PRN")
                || stem.eq_ignore_ascii_case("AUX")
                || stem.eq_ignore_ascii_case("NUL")
        }
        4 => {
            (b'1'..=b'9').contains(&bytes[3])
                && (stem[..3].eq_ignore_ascii_case("COM") || stem[..3].eq_ignore_ascii_case("LPT"))
        }
        _ => false,
    }
}

/// Sanitizes a single path segment for Windows NTFS local filesystems:
/// - Maps NTFS-illegal characters (`:*?"<>|`) to Rclone-compatible full-width Unicode equivalents
/// - Replaces trailing `.` with `\u{FF0E}` and trailing `' '` with `\u{2420}` so Win32 never strips them
/// - Neutralizes Windows reserved DOS device names by prefixing `_`
pub fn sanitize_windows_local_segment(seg: &str) -> String {
    let mut out = String::with_capacity(seg.len());
    for ch in seg.chars() {
        match ch {
            '\x00'..='\x1F' => {
                // Map NTFS-illegal ASCII control characters to Rclone-compatible Control Pictures
                if let Some(mapped) = char::from_u32(0x2400 + u32::from(ch)) {
                    out.push(mapped);
                }
            }
            ':' => out.push('\u{FF1A}'),
            '*' => out.push('\u{FF0A}'),
            '?' => out.push('\u{FF1F}'),
            '"' => out.push('\u{FF02}'),
            '<' => out.push('\u{FF1C}'),
            '>' => out.push('\u{FF1E}'),
            '|' => out.push('\u{FF5C}'),
            c => out.push(c),
        }
    }

    let trimmed_len = out.trim_end_matches(['.', ' ']).len();
    if trimmed_len < out.len() {
        let trailing: String = out[trimmed_len..]
            .chars()
            .map(|c| if c == '.' { '\u{FF0E}' } else { '\u{2420}' })
            .collect();
        out.truncate(trimmed_len);
        out.push_str(&trailing);
    }

    if is_windows_reserved_device_name(&out) {
        out.insert(0, '_');
    }

    out
}

/// Applies platform-specific local filesystem segment sanitization.
/// On Windows, transforms NTFS-illegal characters, trailing dots/spaces, and reserved DOS device names.
/// On Linux and macOS, returns `seg` unchanged.
pub fn sanitize_local_segment(seg: &str) -> Cow<'_, str> {
    #[cfg(windows)]
    {
        let sanitized = sanitize_windows_local_segment(seg);
        if sanitized == seg {
            Cow::Borrowed(seg)
        } else {
            Cow::Owned(sanitized)
        }
    }
    #[cfg(not(windows))]
    {
        Cow::Borrowed(seg)
    }
}

/// Sanitizes each slash-separated segment of a relative path for Windows NTFS local filesystems.
pub fn sanitize_windows_local_rel_path(rel: &str) -> String {
    let mut out = String::with_capacity(rel.len());
    for (idx, seg) in rel.split(['/', '\\']).enumerate() {
        if idx > 0 {
            out.push('/');
        }
        if !seg.is_empty() {
            out.push_str(&sanitize_windows_local_segment(seg));
        }
    }
    out
}

/// Returns `true` if `seg` could be the output of Windows local-segment sanitization
/// and therefore needs fallback matching against unsanitized Drive node names.
pub fn segment_needs_windows_sanitize_fallback(seg: &str) -> bool {
    seg.chars().any(|c| ('\u{2400}'..='\u{241F}').contains(&c))
        || seg.contains([
            '\u{FF1A}', '\u{FF0A}', '\u{FF1F}', '\u{FF02}', '\u{FF1C}', '\u{FF1E}', '\u{FF5C}',
            '\u{FF0E}', '\u{2420}',
        ])
        || seg
            .strip_prefix('_')
            .is_some_and(is_windows_reserved_device_name)
}
