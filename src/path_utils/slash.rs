use super::windows_io::strip_windows_verbatim_prefix_str;
use std::borrow::Cow;
use std::collections::HashSet;

fn is_windows_drive_prefix_str(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() == 2 && b[0].is_ascii_alphabetic() && b[1] == b':'
}

/// Structural root classification for a forward-slash-normalized path string.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SlashPathRoot<'a> {
    /// POSIX root `/` with the remainder after all leading slashes.
    Posix { rest: &'a str },
    /// Windows drive root such as `C:/` or `C:/Media` (`drive` is `"C:"`, `rest` is after leading slashes).
    WindowsDrive { drive: &'a str, rest: &'a str },
    /// Windows drive-relative path such as `C:` or `C:foo/bar`.
    WindowsDriveRelative { drive: &'a str, rest: &'a str },
    /// Windows UNC root such as `//server/share` or `//server/share/Movies`.
    Unc {
        root: &'a str,
        server: &'a str,
        share: &'a str,
        rest: &'a str,
    },
    /// Relative path with no root prefix (e.g. `Movies/2024`, `Re:Zero`, `""`).
    Relative { rest: &'a str },
}

/// Classifies the root of a forward-slash path string into POSIX root, Windows drive root,
/// Windows drive-relative, UNC (`//server/share`), or relative.
pub fn classify_slash_path_root(path: &str) -> SlashPathRoot<'_> {
    if let Some(after_unc) = path.strip_prefix("//") {
        if !after_unc.starts_with('/') {
            if let Some(server_end) = after_unc.find('/') {
                let server = &after_unc[..server_end];
                let after_server = &after_unc[server_end + 1..];
                if !server.is_empty() && !after_server.starts_with('/') {
                    let (share, rest) = match after_server.find('/') {
                        Some(share_end) => (
                            &after_server[..share_end],
                            after_server[share_end + 1..].trim_start_matches('/'),
                        ),
                        None => (after_server, ""),
                    };
                    if !share.is_empty() {
                        let root_len = 2 + server.len() + 1 + share.len();
                        return SlashPathRoot::Unc {
                            root: &path[..root_len],
                            server,
                            share,
                            rest,
                        };
                    }
                }
            }
        }
        return SlashPathRoot::Posix {
            rest: path.trim_start_matches('/'),
        };
    }

    if path.starts_with('/') {
        return SlashPathRoot::Posix {
            rest: path.trim_start_matches('/'),
        };
    }

    let bytes = path.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        let drive = &path[..2];
        let after = &path[2..];
        if let Some(after_slash) = after.strip_prefix('/') {
            return SlashPathRoot::WindowsDrive {
                drive,
                rest: after_slash.trim_start_matches('/'),
            };
        }
        return SlashPathRoot::WindowsDriveRelative { drive, rest: after };
    }

    SlashPathRoot::Relative { rest: path }
}

/// Returns `true` if `raw` represents an absolute POSIX, Windows drive-rooted, or UNC path
/// (after stripping any Windows verbatim/device prefix and normalizing backslashes).
/// Relative names containing colons (e.g. `Re:Zero`) and drive-relative paths (`C:foo`) return `false`.
pub fn is_absolute_path_str(raw: &str) -> bool {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return false;
    }
    let stripped = strip_windows_verbatim_prefix_str(trimmed);
    let slash_path = if stripped.as_bytes().contains(&b'\\') {
        Cow::Owned(stripped.replace('\\', "/"))
    } else {
        Cow::Borrowed(stripped.as_str())
    };
    matches!(
        classify_slash_path_root(&slash_path),
        SlashPathRoot::Posix { .. }
            | SlashPathRoot::WindowsDrive { .. }
            | SlashPathRoot::Unc { .. }
    )
}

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
    let norm = norm_slash_path(p);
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
                Some(idx) => norm[..idx].to_string(),
                None => String::new(),
            }
        }
        SlashPathRoot::WindowsDrive { drive, rest } => {
            if rest.is_empty() {
                return format!("{}/", drive);
            }
            match norm.rfind('/') {
                Some(idx) if idx <= 2 => format!("{}/", drive),
                Some(idx) => norm[..idx].to_string(),
                None => format!("{}/", drive),
            }
        }
        SlashPathRoot::Unc { root, rest, .. } => {
            if rest.is_empty() {
                return root.to_string();
            }
            match norm.rfind('/') {
                Some(idx) if idx >= root.len() => norm[..idx].to_string(),
                _ => root.to_string(),
            }
        }
        SlashPathRoot::WindowsDriveRelative { .. } | SlashPathRoot::Relative { .. } => {
            match norm.rfind('/') {
                Some(idx) => norm[..idx].to_string(),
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

/// Normalizes slashes to `/` and trims only leading/trailing `/` while preserving
/// segment whitespace (e.g. Google Drive folder names with leading or trailing spaces).
fn norm_relative_slash_path_cow(p: &str) -> Cow<'_, str> {
    if !p.as_bytes().contains(&b'\\') {
        return Cow::Borrowed(p.trim_matches('/'));
    }
    let replaced = p.replace('\\', "/");
    let trimmed = replaced.trim_matches('/');
    if trimmed.is_empty() {
        Cow::Borrowed("")
    } else if trimmed.len() == replaced.len() {
        Cow::Owned(replaced)
    } else {
        Cow::Owned(trimmed.to_string())
    }
}

/// Hash-indexed set of normalized directory ancestors for `O(depth)` prefix pruning.
///
/// Supports standard slash-rooted paths (root `"/"`) and Rclone relative paths (root `""`).
#[derive(Debug, Clone, Default)]
pub struct AncestorPrefixSet {
    ancestors: HashSet<String>,
    has_root: bool,
    relative_root: bool,
}

impl AncestorPrefixSet {
    /// Creates an ancestor set for standard slash-rooted paths where `"/"` is the root.
    pub fn new() -> Self {
        Self::default()
    }

    /// Creates an ancestor set for Rclone relative paths where `""` is the root.
    pub fn new_relative_root() -> Self {
        Self {
            ancestors: HashSet::new(),
            has_root: false,
            relative_root: true,
        }
    }

    /// Returns `true` if no ancestors (including the root) have been inserted.
    pub fn is_empty(&self) -> bool {
        !self.has_root && self.ancestors.is_empty()
    }

    /// Normalizes and records `path` as an ancestor prefix.
    pub fn insert(&mut self, path: &str) {
        if self.relative_root {
            let rel = norm_relative_slash_path_cow(path);
            if rel.is_empty() {
                self.has_root = true;
            } else if !self.ancestors.contains(rel.as_ref()) {
                self.ancestors.insert(rel.into_owned());
            }
            return;
        }
        let norm = norm_slash_path_cow(path);
        if norm.is_empty() {
            return;
        }
        if norm == "/" {
            self.has_root = true;
        } else if !self.ancestors.contains(norm.as_ref()) {
            self.ancestors.insert(norm.into_owned());
        }
    }

    /// Returns `true` if any inserted ancestor is a strict ancestor of `path`.
    pub fn has_strict_ancestor(&self, path: &str) -> bool {
        if self.is_empty() {
            return false;
        }
        if self.relative_root {
            let rel = norm_relative_slash_path_cow(path);
            if rel.is_empty() {
                return false;
            }
            if self.has_root {
                return true;
            }
            return self.probe_slash_prefixes(&rel);
        }
        let norm = norm_slash_path_cow(path);
        self.has_strict_ancestor_norm(&norm)
    }

    /// Returns `true` if `path` itself or any strict ancestor of `path` is in the set.
    pub fn has_ancestor_or_self(&self, path: &str) -> bool {
        if self.is_empty() {
            return false;
        }
        if self.relative_root {
            let rel = norm_relative_slash_path_cow(path);
            if rel.is_empty() {
                return self.has_root;
            }
            if self.has_root || self.ancestors.contains(rel.as_ref()) {
                return true;
            }
            return self.probe_slash_prefixes(&rel);
        }
        let norm = norm_slash_path_cow(path);
        if norm.is_empty() {
            return false;
        }
        if norm == "/" {
            return self.has_root;
        }
        if self.ancestors.contains(norm.as_ref()) {
            return true;
        }
        self.has_strict_ancestor_norm(&norm)
    }

    fn has_strict_ancestor_norm(&self, norm: &str) -> bool {
        if norm.is_empty() {
            return false;
        }
        if self.has_root && norm.starts_with('/') && norm.len() > 1 {
            return true;
        }
        self.probe_slash_prefixes(norm)
    }

    fn probe_slash_prefixes(&self, s: &str) -> bool {
        if self.ancestors.is_empty() {
            return false;
        }
        for (idx, &b) in s.as_bytes().iter().enumerate() {
            if b != b'/' || idx == 0 {
                continue;
            }
            if !self.relative_root && idx == 2 && is_windows_drive_prefix_str(&s[..2]) {
                if s.len() > 3 && self.ancestors.contains(&s[..3]) {
                    return true;
                }
                continue;
            }
            if self.ancestors.contains(&s[..idx]) {
                return true;
            }
        }
        false
    }
}
