use std::collections::HashSet;

pub(in crate::filemanager::download) fn sanitize_archive_base_name(raw: &str) -> String {
    let cleaned: String = raw
        .trim()
        .chars()
        .map(|c| {
            if matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') || c.is_control() {
                '_'
            } else {
                c
            }
        })
        .collect();
    let truncated: String = cleaned.trim_matches(['.', ' ']).chars().take(80).collect();
    let trimmed = truncated.trim_end_matches(['.', ' ']);
    if trimmed.is_empty() {
        "strmflow-download".to_string()
    } else {
        trimmed.to_string()
    }
}

pub(in crate::filemanager::download) fn sanitize_entry_rel_path(raw: &str) -> String {
    const MAX_ARCHIVE_PATH_BYTES: usize = 1024;
    let mut parts: Vec<String> = Vec::new();
    for seg in raw.split(['/', '\\']) {
        let clean: String = seg.chars().filter(|c| !c.is_control()).collect();
        let mut s = clean.trim();
        while s.len() >= 2 && s.as_bytes()[0].is_ascii_alphabetic() && s.as_bytes()[1] == b':' {
            s = s[2..].trim_start_matches(['/', '\\']).trim();
        }
        if s.is_empty() || s == "." || s == ".." {
            continue;
        }
        parts.push(s.to_string());
    }
    if parts.is_empty() {
        return "file".to_string();
    }
    let mut joined = parts.join("/");
    if joined.len() > MAX_ARCHIVE_PATH_BYTES {
        let leaf = parts.last().map(String::as_str).unwrap_or("file");
        let mut leaf_trimmed = String::new();
        for ch in leaf.chars() {
            if leaf_trimmed.len() + ch.len_utf8() > 240 {
                break;
            }
            leaf_trimmed.push(ch);
        }
        joined = if leaf_trimmed.is_empty() {
            "file".to_string()
        } else {
            leaf_trimmed
        };
    }
    joined
}

pub(in crate::filemanager::download) fn deduplicate_entry_path(
    candidate: String,
    used: &mut HashSet<String>,
) -> String {
    if used.insert(candidate.clone()) {
        return candidate;
    }
    let (prefix, file_part) = match candidate.rsplit_once('/') {
        Some((p, f)) => (Some(p), f),
        None => (None, candidate.as_str()),
    };
    let (stem, ext) = match file_part.rsplit_once('.') {
        Some((s, e)) if !s.is_empty() => (s, Some(e)),
        _ => (file_part, None),
    };
    for idx in 2..=9999 {
        let next_name = match ext {
            Some(e) => format!("{} ({}).{}", stem, idx, e),
            None => format!("{} ({})", stem, idx),
        };
        let full = match prefix {
            Some(p) => format!("{}/{}", p, next_name),
            None => next_name,
        };
        if used.insert(full.clone()) {
            return full;
        }
    }
    candidate
}
