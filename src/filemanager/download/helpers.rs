use super::{ArchiveSourceEntry, FmArchiveFormat, ZIP64_THRESHOLD_BYTES};
use std::collections::HashSet;
use std::path::Path;

pub(super) fn is_precompressed_media_ext(path: &str) -> bool {
    let ext = Path::new(path)
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    matches!(
        ext.as_str(),
        "mkv"
            | "mp4"
            | "m4v"
            | "ts"
            | "m2ts"
            | "webm"
            | "mov"
            | "avi"
            | "flv"
            | "wmv"
            | "mp3"
            | "aac"
            | "flac"
            | "m4a"
            | "opus"
            | "ogg"
            | "jpg"
            | "jpeg"
            | "png"
            | "webp"
            | "gif"
            | "avif"
            | "zip"
            | "rar"
            | "7z"
            | "gz"
            | "xz"
            | "zst"
    )
}

pub(super) fn round_up_512(n: u64) -> u64 {
    let rem = n % 512;
    if rem == 0 {
        n
    } else {
        n.saturating_add(512 - rem)
    }
}

pub(super) fn should_use_zip64(entries: &[ArchiveSourceEntry]) -> bool {
    if entries.len() >= u16::MAX as usize {
        return true;
    }
    let mut est: u64 = 22;
    for entry in entries {
        let (name_len, size) = match entry {
            ArchiveSourceEntry::Local {
                archive_path, size, ..
            }
            | ArchiveSourceEntry::Cloud {
                archive_path, size, ..
            } => (archive_path.len() as u64, *size),
        };
        if size >= u32::MAX as u64 {
            return true;
        }
        est = est
            .saturating_add(30)
            .saturating_add(name_len)
            .saturating_add(size)
            .saturating_add(16)
            .saturating_add(46)
            .saturating_add(name_len);
        if est >= ZIP64_THRESHOLD_BYTES {
            return true;
        }
    }
    false
}

pub(super) fn compute_exact_archive_size(
    format: FmArchiveFormat,
    entries: &[ArchiveSourceEntry],
    use_zip64: bool,
) -> Option<u64> {
    match format {
        FmArchiveFormat::ZipStore => {
            let mut total: u64 = if use_zip64 { 98 } else { 22 };
            let per_entry_fixed: u64 = if use_zip64 { 148 } else { 92 };
            for entry in entries {
                let (name_len, size) = match entry {
                    ArchiveSourceEntry::Local {
                        archive_path, size, ..
                    }
                    | ArchiveSourceEntry::Cloud {
                        archive_path, size, ..
                    } => (archive_path.len() as u64, *size),
                };
                total = total
                    .checked_add(per_entry_fixed)?
                    .checked_add(name_len)?
                    .checked_add(name_len)?
                    .checked_add(size)?;
            }
            Some(total)
        }
        FmArchiveFormat::Tar => {
            let mut total: u64 = 1024;
            for entry in entries {
                let (name_len, size) = match entry {
                    ArchiveSourceEntry::Local {
                        archive_path, size, ..
                    }
                    | ArchiveSourceEntry::Cloud {
                        archive_path, size, ..
                    } => (archive_path.len() as u64, *size),
                };
                if name_len > 100 {
                    total = total
                        .checked_add(512)?
                        .checked_add(round_up_512(name_len.checked_add(1)?))?;
                }
                total = total.checked_add(512)?.checked_add(round_up_512(size))?;
            }
            Some(total)
        }
        FmArchiveFormat::Zip | FmArchiveFormat::TarGz => None,
    }
}

pub(super) fn parse_single_byte_range(raw: &str, total_size: u64) -> Option<(u64, u64)> {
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

pub(super) fn sanitize_passthrough_range(raw: &str) -> Option<&str> {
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

pub(super) fn sanitize_archive_base_name(raw: &str) -> String {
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
    let trimmed = cleaned.trim_matches(|c| c == '.' || c == ' ');
    if trimmed.is_empty() {
        "strmflow-download".to_string()
    } else {
        trimmed.chars().take(80).collect()
    }
}

pub(super) fn sanitize_entry_rel_path(raw: &str) -> String {
    const MAX_ARCHIVE_PATH_BYTES: usize = 1024;
    let norm = raw.replace('\\', "/");
    let mut parts: Vec<String> = Vec::new();
    for seg in norm.split('/') {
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

pub(super) fn deduplicate_entry_path(candidate: String, used: &mut HashSet<String>) -> String {
    if used.insert(candidate.clone()) {
        return candidate;
    }
    let (prefix, file_part) = match candidate.rsplit_once('/') {
        Some((p, f)) => (Some(p), f),
        None => (None, candidate.as_str()),
    };
    let (stem, ext) = match file_part.rsplit_once('.') {
        Some((s, e)) if !s.is_empty() => (s, format!(".{}", e)),
        _ => (file_part, String::new()),
    };
    for idx in 2..=9999 {
        let next_name = format!("{} ({}){}", stem, idx, ext);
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
