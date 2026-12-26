use super::nodes::strip_jinja_trim_markers;
use std::borrow::Cow;

fn find_last_path_slash_outside_jinja(input: &str) -> Option<usize> {
    let bytes = input.as_bytes();
    let mut i = 0;
    let mut closing: Option<&[u8]> = None;
    let mut last_slash = None;
    while i < bytes.len() {
        if let Some(end_delim) = closing {
            if bytes[i..].starts_with(end_delim) {
                closing = None;
                i += end_delim.len();
                continue;
            }
            i += 1;
            continue;
        }
        if bytes[i..].starts_with(b"{{") {
            closing = Some(b"}}");
            i += 2;
        } else if bytes[i..].starts_with(b"{%") {
            closing = Some(b"%}");
            i += 2;
        } else if bytes[i..].starts_with(b"{#") {
            closing = Some(b"#}");
            i += 2;
        } else {
            if bytes[i] == b'/' {
                last_slash = Some(i);
            }
            i += 1;
        }
    }
    last_slash
}

fn is_file_ext_expr(expr: &str) -> bool {
    let base = expr
        .split('|')
        .next()
        .unwrap_or(expr)
        .split('.')
        .next()
        .unwrap_or(expr)
        .trim();
    base.bytes()
        .filter(u8::is_ascii_alphanumeric)
        .map(|b| b.to_ascii_lowercase())
        .eq(*b"fileext")
}

fn strip_trailing_file_ext_var(input: &str) -> &str {
    let trimmed = input.trim_end();
    if let Some(before_close) = trimmed.strip_suffix("}}") {
        if let Some(open_pos) = before_close.rfind("{{") {
            let expr = strip_jinja_trim_markers(&before_close[open_pos + 2..]);
            if is_file_ext_expr(expr) {
                return before_close[..open_pos].trim();
            }
        }
    }
    trimmed
}

/// Extracts the filename stem portion (after the last `/` outside Jinja2 delimiters,
/// excluding trailing `{{fileExt}}`) from a MoviePilot/NEO Jinja2 rename template.
pub(in super::super) fn extract_filename_template(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let normalized: Cow<'_, str> = if trimmed.contains('\\') {
        Cow::Owned(trimmed.replace('\\', "/"))
    } else {
        Cow::Borrowed(trimmed)
    };
    let last_seg = find_last_path_slash_outside_jinja(&normalized)
        .map_or(normalized.as_ref(), |pos| normalized[pos + 1..].trim());
    strip_trailing_file_ext_var(last_seg).trim().to_string()
}
