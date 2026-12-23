use super::normalize::norm_slash_path_cow;
use super::root::is_windows_drive_prefix_str;
use std::borrow::Cow;
use std::collections::HashSet;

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
