use std::path::Path;

pub(super) fn unwrap_quoted_path(raw: &str) -> &str {
    let trimmed = raw.trim();
    if trimmed.len() >= 2
        && ((trimmed.starts_with('"') && trimmed.ends_with('"'))
            || (trimmed.starts_with('\'') && trimmed.ends_with('\'')))
    {
        trimmed[1..trimmed.len() - 1].trim()
    } else {
        trimmed
    }
}

pub(super) fn strip_trailing_slashes(path: &str) -> String {
    let trimmed = path.trim();
    if trimmed == "/" || trimmed == "\\" {
        return trimmed.to_string();
    }
    if trimmed.len() == 3
        && trimmed.as_bytes()[1] == b':'
        && matches!(trimmed.as_bytes()[2], b'/' | b'\\')
    {
        return trimmed.to_string();
    }
    let stripped = trimmed.trim_end_matches(['/', '\\']);
    if stripped.is_empty() && trimmed.starts_with('/') {
        "/".to_string()
    } else {
        stripped.to_string()
    }
}

pub(super) fn normalize_match_path(path: &str) -> String {
    let replaced = path.trim().replace('\\', "/");
    let mut collapsed = String::with_capacity(replaced.len());
    let mut prev_slash = false;
    for ch in replaced.chars() {
        if ch == '/' {
            if !prev_slash {
                collapsed.push('/');
            }
            prev_slash = true;
        } else {
            collapsed.push(ch);
            prev_slash = false;
        }
    }
    strip_trailing_slashes(&collapsed)
}

pub(super) fn strip_normalized_prefix<'a>(
    norm_path: &'a str,
    norm_prefix: &str,
) -> Option<&'a str> {
    if norm_prefix.is_empty() {
        return None;
    }
    if norm_path == norm_prefix {
        return Some("");
    }
    if norm_prefix == "/" {
        return norm_path.strip_prefix('/');
    }
    norm_path
        .strip_prefix(norm_prefix)
        .and_then(|rest| rest.strip_prefix('/'))
}

fn rewrite_video_ext_to_strm(rel: &str, strm_exts: &str) -> String {
    let Some(dot_idx) = rel.rfind('.') else {
        return rel.to_string();
    };
    let last_slash = rel.rfind(['/', '\\']);
    if last_slash.is_some_and(|slash_idx| dot_idx <= slash_idx + 1) {
        return rel.to_string();
    }
    let ext = &rel[dot_idx..];
    if ext.eq_ignore_ascii_case(".strm") {
        return rel.to_string();
    }
    let matches_video = strm_exts.split([';', ',']).any(|raw_ext| {
        let trimmed = raw_ext.trim();
        if trimmed.is_empty() {
            return false;
        }
        if trimmed.starts_with('.') {
            ext.eq_ignore_ascii_case(trimmed)
        } else {
            ext[1..].eq_ignore_ascii_case(trimmed)
        }
    });
    if matches_video {
        format!("{}.strm", &rel[..dot_idx])
    } else {
        rel.to_string()
    }
}

pub(super) fn join_strm_target(
    strm_root: &Path,
    task_strm_output_dir: &str,
    rel: &str,
    strm_exts: &str,
) -> String {
    let base_trimmed = task_strm_output_dir.trim();
    let use_backslash = base_trimmed.contains('\\')
        && !base_trimmed.contains('/')
        && !base_trimmed.starts_with('/');
    let sep = if use_backslash { "\\" } else { "/" };
    let root_raw = strm_root.to_string_lossy();
    let root_norm = if use_backslash {
        root_raw.replace('/', "\\")
    } else {
        root_raw.replace('\\', "/")
    };
    let root_clean = strip_trailing_slashes(&root_norm);
    let rel_clean = rel.trim_matches(['/', '\\']);
    if rel_clean.is_empty() {
        return root_clean;
    }
    let rewritten_rel = rewrite_video_ext_to_strm(rel_clean, strm_exts);
    let rel_joined = if use_backslash {
        rewritten_rel.replace('/', "\\")
    } else {
        rewritten_rel.replace('\\', "/")
    };
    if root_clean == "/" || root_clean.ends_with(['/', '\\']) {
        format!("{}{}", root_clean, rel_joined)
    } else {
        format!("{}{}{}", root_clean, sep, rel_joined)
    }
}

pub(in crate::api::integrations) fn is_http_url(input: &str) -> bool {
    input
        .get(..7)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case("http://"))
        || input
            .get(..8)
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case("https://"))
}
