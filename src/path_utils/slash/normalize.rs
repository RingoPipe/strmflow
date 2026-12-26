use super::root::{classify_slash_path_root, is_windows_drive_prefix_str, SlashPathRoot};
use std::borrow::Cow;

/// Returns the parent directory of `path` using pure POSIX `/` separator semantics
/// regardless of the host operating system.
pub fn posix_parent_dir(path: &str) -> String {
    let replaced: Cow<'_, str> = if path.as_bytes().contains(&b'\\') {
        Cow::Owned(path.replace('\\', "/"))
    } else {
        Cow::Borrowed(path)
    };
    let mut s = replaced.as_ref().trim_end_matches('/');
    while let Some(prefix) = s.strip_suffix("/.") {
        s = prefix.trim_end_matches('/');
    }
    if s.is_empty() {
        return "/".to_string();
    }
    match s.rfind('/') {
        Some(idx) => {
            let parent = s[..idx].trim_end_matches('/');
            if parent.is_empty() {
                "/".to_string()
            } else {
                parent.to_string()
            }
        }
        None => String::new(),
    }
}

/// Normalizes slashes to `/` and trims whitespace and trailing slashes (preserving `"/"` for POSIX
/// root and `"C:/"` for Windows drive roots) without allocating when `p` contains no backslashes.
pub fn norm_slash_path_cow(p: &str) -> Cow<'_, str> {
    let raw = p.trim();
    if raw.is_empty() {
        return Cow::Borrowed("");
    }
    if !raw.as_bytes().contains(&b'\\') {
        let trimmed = raw.trim_end_matches('/');
        if trimmed.is_empty() {
            return Cow::Borrowed("/");
        }
        if is_windows_drive_prefix_str(trimmed) && raw.len() > trimmed.len() {
            return Cow::Borrowed(&raw[..3]);
        }
        return Cow::Borrowed(trimmed);
    }
    let mut replaced = raw.replace('\\', "/");
    let trimmed_len = replaced.trim_end_matches('/').len();
    if trimmed_len == 0 {
        return Cow::Borrowed("/");
    }
    if trimmed_len == 2 && replaced.len() > 2 && is_windows_drive_prefix_str(&replaced[..2]) {
        replaced.truncate(3);
        return Cow::Owned(replaced);
    }
    replaced.truncate(trimmed_len);
    Cow::Owned(replaced)
}

/// Normalizes slashes to `/` and trims trailing slashes (preserving `"/"` for POSIX root
/// and `"C:/"` for Windows drive roots).
pub fn norm_slash_path(p: &str) -> String {
    norm_slash_path_cow(p).into_owned()
}

/// Returns the parent directory of a slash-normalized path while preserving POSIX `/`,
/// Windows drive roots (`C:/`), and UNC roots (`//server/share`).
pub fn parent_slash_path(p: &str) -> String {
    let norm = norm_slash_path_cow(p);
    if norm.is_empty() {
        return "/".to_string();
    }
    match classify_slash_path_root(&norm) {
        SlashPathRoot::Posix { .. } => {
            if norm == "/" {
                return "/".to_string();
            }
            match norm.rfind('/') {
                Some(0) => "/".to_string(),
                Some(idx) => {
                    let parent = norm[..idx].trim_end_matches('/');
                    if parent.is_empty() {
                        "/".to_string()
                    } else {
                        parent.to_string()
                    }
                }
                None => String::new(),
            }
        }
        SlashPathRoot::WindowsDrive { drive, rest } => {
            if rest.is_empty() {
                return format!("{}/", drive);
            }
            match norm.rfind('/') {
                Some(idx) if idx <= 2 => format!("{}/", drive),
                Some(idx) => {
                    let parent = norm[..idx].trim_end_matches('/');
                    if parent.len() <= 2 {
                        format!("{}/", drive)
                    } else {
                        parent.to_string()
                    }
                }
                None => format!("{}/", drive),
            }
        }
        SlashPathRoot::Unc { root, rest, .. } => {
            if rest.is_empty() {
                return root.to_string();
            }
            match norm.rfind('/') {
                Some(idx) if idx >= root.len() => {
                    let parent = norm[..idx].trim_end_matches('/');
                    if parent.len() < root.len() {
                        root.to_string()
                    } else {
                        parent.to_string()
                    }
                }
                _ => root.to_string(),
            }
        }
        SlashPathRoot::WindowsDriveRelative { .. } | SlashPathRoot::Relative { .. } => {
            match norm.rfind('/') {
                Some(idx) => norm[..idx].trim_end_matches('/').to_string(),
                None => String::new(),
            }
        }
    }
}

/// Returns `true` if already-normalized `child` is strictly underneath already-normalized `ancestor`.
pub fn is_strict_descendant_normalized(child: &str, ancestor: &str) -> bool {
    if child.is_empty() || ancestor.is_empty() || child == ancestor {
        return false;
    }
    if ancestor == "/" {
        return child.starts_with('/') && child.len() > 1;
    }
    if is_windows_drive_prefix_str(ancestor) {
        return false;
    }
    if ancestor.ends_with('/') {
        return child.len() > ancestor.len() && child.starts_with(ancestor);
    }
    child.len() > ancestor.len()
        && child.starts_with(ancestor)
        && child.as_bytes()[ancestor.len()] == b'/'
}

/// Returns `true` if `child` is strictly underneath `ancestor` after slash normalization.
pub fn is_strict_descendant_path(child: &str, ancestor: &str) -> bool {
    let c = norm_slash_path_cow(child);
    let a = norm_slash_path_cow(ancestor);
    is_strict_descendant_normalized(&c, &a)
}
