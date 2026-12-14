use anyhow::Result;
use std::borrow::Cow;
use std::collections::HashSet;
use std::path::{Path, PathBuf};

/// Strips Windows extended-length verbatim and Win32 device prefixes
/// (`\\?\`, `\\?\UNC\`, `//?/`, `//?/UNC/`, `\\.\`, `\\.\UNC\`, `//./`, `//./UNC/`)
/// so canonicalized paths work consistently in containment checks, breadcrumbs, and JSON output.
pub fn strip_windows_verbatim_prefix_str(raw: &str) -> String {
    if raw
        .get(..8)
        .is_some_and(|p| p.eq_ignore_ascii_case(r"\\?\UNC\") || p.eq_ignore_ascii_case(r"\\.\UNC\"))
    {
        return format!(r"\\{}", &raw[8..]);
    }
    if raw
        .get(..8)
        .is_some_and(|p| p.eq_ignore_ascii_case("//?/UNC/") || p.eq_ignore_ascii_case("//./UNC/"))
    {
        return format!("//{}", &raw[8..]);
    }
    if let Some(rest) = raw
        .strip_prefix(r"\\?\")
        .or_else(|| raw.strip_prefix("//?/"))
        .or_else(|| raw.strip_prefix(r"\\.\"))
        .or_else(|| raw.strip_prefix("//./"))
    {
        return rest.to_string();
    }
    raw.to_string()
}

/// Strips Windows extended-length verbatim and Win32 device prefixes from a `Path`.
pub fn strip_windows_verbatim_prefix(p: &Path) -> PathBuf {
    let s = p.to_string_lossy();
    let stripped = strip_windows_verbatim_prefix_str(&s);
    if stripped.len() == s.len() {
        p.to_path_buf()
    } else {
        PathBuf::from(stripped)
    }
}

/// Canonicalizes `p` and strips any Windows verbatim or device prefix from the result.
pub fn canonicalize_clean(p: &Path) -> std::io::Result<PathBuf> {
    std::fs::canonicalize(p).map(|c| strip_windows_verbatim_prefix(&c))
}

/// Safely joins a relative path under `base`, rejecting traversal (`..`), current-dir (`.`),
/// absolute/root/prefix components, NUL bytes, and symlink escapes.
pub fn join_rel_path(base: &Path, rel: &str) -> Result<PathBuf> {
    crate::strm::safe_join_under_root(base, rel)
}

/// Normalizes slashes to `/` and trims whitespace and trailing slashes (preserving `"/"` for root)
/// without allocating when `p` contains no backslashes.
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
        return Cow::Borrowed(trimmed);
    }
    let mut replaced = raw.replace('\\', "/");
    let trimmed_len = replaced.trim_end_matches('/').len();
    if trimmed_len == 0 {
        return Cow::Borrowed("/");
    }
    replaced.truncate(trimmed_len);
    Cow::Owned(replaced)
}

/// Normalizes slashes to `/` and trims trailing slashes (preserving `"/"` for root).
pub fn norm_slash_path(p: &str) -> String {
    norm_slash_path_cow(p).into_owned()
}

/// Returns the parent directory of a slash-normalized path.
pub fn parent_slash_path(p: &str) -> String {
    let norm = norm_slash_path(p);
    if norm.is_empty() || norm == "/" {
        return "/".to_string();
    }
    match norm.rfind('/') {
        Some(0) => "/".to_string(),
        Some(idx) => norm[..idx].to_string(),
        None => String::new(),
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
            if b == b'/' && idx > 0 && self.ancestors.contains(&s[..idx]) {
                return true;
            }
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_norm_slash_path() {
        assert_eq!(norm_slash_path(""), "");
        assert_eq!(norm_slash_path("   "), "");
        assert_eq!(norm_slash_path("/"), "/");
        assert_eq!(norm_slash_path("///"), "/");
        assert_eq!(
            norm_slash_path(r"\\Media\Anime\Season 1\"),
            "//Media/Anime/Season 1"
        );
        assert_eq!(norm_slash_path("/Media/Movies/"), "/Media/Movies");
        assert_eq!(norm_slash_path("Movies/2024/"), "Movies/2024");
    }

    #[test]
    fn test_parent_slash_path() {
        assert_eq!(parent_slash_path(""), "/");
        assert_eq!(parent_slash_path("/"), "/");
        assert_eq!(parent_slash_path("/Media"), "/");
        assert_eq!(parent_slash_path("/Media/Anime/S01"), "/Media/Anime");
        assert_eq!(parent_slash_path(r"\Media\Anime\S01\"), "/Media/Anime");
        assert_eq!(parent_slash_path("relative_leaf"), "");
    }

    #[test]
    fn test_is_strict_descendant_path() {
        assert!(is_strict_descendant_path("/Media/Anime/Ep1.strm", "/Media"));
        assert!(is_strict_descendant_path("/Media/Anime", "/"));
        assert!(!is_strict_descendant_path("/", "/"));
        assert!(!is_strict_descendant_path("/Media", "/Media"));
        assert!(!is_strict_descendant_path("/Media2/Anime", "/Media"));
        assert!(!is_strict_descendant_path("", "/Media"));
        assert!(!is_strict_descendant_path("/Media/Anime", ""));
        assert!(is_strict_descendant_path(
            r"\\Media\Anime\Season 1\",
            r"\\Media\Anime"
        ));
        assert!(is_strict_descendant_path("//Media/Anime/S01", "//Media"));
        assert!(is_strict_descendant_path("//Media/Anime", "/"));
        assert!(!is_strict_descendant_path("Media/Anime", "/"));
        assert!(!is_strict_descendant_path("/Media/", r"\Media\"));
    }

    #[test]
    fn test_norm_slash_path_cow_zero_alloc_and_backslashes() {
        assert!(matches!(norm_slash_path_cow(""), Cow::Borrowed("")));
        assert!(matches!(norm_slash_path_cow("   "), Cow::Borrowed("")));
        assert!(matches!(norm_slash_path_cow("/"), Cow::Borrowed("/")));
        assert!(matches!(norm_slash_path_cow("///"), Cow::Borrowed("/")));
        assert!(matches!(
            norm_slash_path_cow(" /Media/Movies/ "),
            Cow::Borrowed("/Media/Movies")
        ));
        assert!(matches!(
            norm_slash_path_cow("Movies/2024/"),
            Cow::Borrowed("Movies/2024")
        ));
        assert!(matches!(norm_slash_path_cow(r"\"), Cow::Borrowed("/")));
        assert!(matches!(norm_slash_path_cow(r"\\\"), Cow::Borrowed("/")));
        assert_eq!(
            norm_slash_path_cow(r"\\Media\Anime\Season 1\").as_ref(),
            "//Media/Anime/Season 1"
        );
    }

    #[test]
    fn test_is_strict_descendant_normalized_edge_cases() {
        assert!(is_strict_descendant_normalized("/Media/Anime", "/Media"));
        assert!(is_strict_descendant_normalized("/Media", "/"));
        assert!(is_strict_descendant_normalized("//Media/Anime", "/"));
        assert!(is_strict_descendant_normalized("//Media/Anime", "//Media"));
        assert!(!is_strict_descendant_normalized("/", "/"));
        assert!(!is_strict_descendant_normalized("/Media", "/Media"));
        assert!(!is_strict_descendant_normalized("/Media2/Anime", "/Media"));
        assert!(!is_strict_descendant_normalized("Media/Anime", "/"));
        assert!(!is_strict_descendant_normalized("", "/Media"));
        assert!(!is_strict_descendant_normalized("/Media", ""));
    }

    #[test]
    fn test_ancestor_prefix_set_standard_edge_cases() {
        let mut set = AncestorPrefixSet::new();
        assert!(set.is_empty());
        assert!(!set.has_strict_ancestor("/Media/Anime"));
        assert!(!set.has_ancestor_or_self("/Media/Anime"));

        // Empty and whitespace inserts are ignored in standard slash-rooted mode.
        set.insert("");
        set.insert("   ");
        assert!(set.is_empty());

        set.insert("/Media/");
        set.insert(r"\\Nas\Share\Anime\");
        assert!(!set.is_empty());

        assert!(set.has_strict_ancestor("/Media/Anime/Ep1.strm"));
        assert!(set.has_strict_ancestor(r"\Media\Anime\Ep1.strm"));
        assert!(!set.has_strict_ancestor("/Media"));
        assert!(!set.has_strict_ancestor("/Media/"));
        assert!(set.has_ancestor_or_self("/Media"));
        assert!(set.has_ancestor_or_self("/Media/"));
        assert!(set.has_ancestor_or_self("/Media/Anime/Ep1.strm"));

        // Sibling prefix must not collide.
        assert!(!set.has_strict_ancestor("/Media2/Anime"));
        assert!(!set.has_ancestor_or_self("/Media2/Anime"));

        // UNC prefix handling.
        assert!(set.has_strict_ancestor("//Nas/Share/Anime/S01/E01.strm"));
        assert!(!set.has_strict_ancestor("//Nas/Share/Anime"));
        assert!(set.has_ancestor_or_self("//Nas/Share/Anime"));
        assert!(!set.has_strict_ancestor("//Nas/Share/Anime2/S01"));

        // Root "/" covers all rooted descendants, not "/" itself or relative paths.
        let mut root_set = AncestorPrefixSet::new();
        root_set.insert("/");
        assert!(!root_set.is_empty());
        assert!(!root_set.has_strict_ancestor("/"));
        assert!(root_set.has_ancestor_or_self("/"));
        assert!(root_set.has_strict_ancestor("/Media"));
        assert!(root_set.has_strict_ancestor("//Nas/Share"));
        assert!(!root_set.has_strict_ancestor("Media/Anime"));
        assert!(!root_set.has_strict_ancestor(""));
        assert!(!root_set.has_ancestor_or_self(""));
    }

    #[test]
    fn test_ancestor_prefix_set_relative_root_edge_cases() {
        let mut set = AncestorPrefixSet::new_relative_root();
        assert!(set.is_empty());

        set.insert("Anime/Show");
        assert!(!set.has_strict_ancestor("Anime/Show"));
        assert!(set.has_ancestor_or_self("Anime/Show"));
        assert!(set.has_strict_ancestor("Anime/Show/Season 1"));
        assert!(set.has_ancestor_or_self("Anime/Show/Season 1"));
        assert!(!set.has_strict_ancestor("Anime/Show2/Season 1"));
        assert!(!set.has_ancestor_or_self("Anime/Show2/Season 1"));
        assert!(!set.has_strict_ancestor(""));
        assert!(!set.has_ancestor_or_self(""));

        let mut root_set = AncestorPrefixSet::new_relative_root();
        root_set.insert("");
        assert!(!root_set.is_empty());
        assert!(!root_set.has_strict_ancestor(""));
        assert!(root_set.has_ancestor_or_self(""));
        assert!(root_set.has_strict_ancestor("Anime"));
        assert!(root_set.has_strict_ancestor("Anime/Show"));
        assert!(root_set.has_ancestor_or_self("Anime/Show"));

        // Google Drive folder names with leading/trailing spaces must preserve whitespace.
        let mut trailing_space = AncestorPrefixSet::new_relative_root();
        trailing_space.insert("Anime/Show ");
        assert!(!trailing_space.has_strict_ancestor("Anime/Show/Season 1"));
        assert!(!trailing_space.has_ancestor_or_self("Anime/Show"));
        assert!(trailing_space.has_ancestor_or_self("Anime/Show "));
        assert!(trailing_space.has_strict_ancestor("Anime/Show /Season 1"));
        assert!(trailing_space.has_strict_ancestor(r"\Anime\Show \Season 1"));

        let mut space_segment = AncestorPrefixSet::new_relative_root();
        space_segment.insert("Anime/ ");
        assert!(!space_segment.has_strict_ancestor("Anime/Show"));
        assert!(!space_segment.has_ancestor_or_self("Anime"));
        assert!(space_segment.has_ancestor_or_self("Anime/ "));
        assert!(space_segment.has_strict_ancestor("Anime/ /Season 1"));

        let mut root_like_space = AncestorPrefixSet::new_relative_root();
        root_like_space.insert(" / ");
        assert!(!root_like_space.has_strict_ancestor("Anime/Show"));
        assert!(!root_like_space.has_ancestor_or_self(""));
        assert!(root_like_space.has_ancestor_or_self(" / "));
        assert!(root_like_space.has_strict_ancestor(" / /Child"));
        assert!(root_like_space.has_strict_ancestor(r" \ \Child"));
    }

    #[test]
    fn test_join_rel_path_valid_and_rejects_traversal() {
        let tmp = tempfile::TempDir::new().unwrap();
        let base = tmp.path();

        let ok = join_rel_path(base, "Anime/Season 1/poster.jpg").unwrap();
        assert_eq!(ok, base.join("Anime").join("Season 1").join("poster.jpg"));

        for bad in [
            "",
            "/",
            "../escape",
            "a/../../escape",
            "./local",
            "bad\0name",
        ] {
            assert!(
                join_rel_path(base, bad).is_err(),
                "expected join_rel_path to reject {:?}",
                bad
            );
        }
    }

    #[test]
    fn test_strip_windows_verbatim_prefix_and_canonicalize_clean() {
        assert_eq!(
            strip_windows_verbatim_prefix_str(r"\\?\C:\Media\strm"),
            r"C:\Media\strm"
        );
        assert_eq!(
            strip_windows_verbatim_prefix_str("//?/C:/Media/strm"),
            "C:/Media/strm"
        );
        assert_eq!(
            strip_windows_verbatim_prefix_str(r"\\.\C:\Media\strm"),
            r"C:\Media\strm"
        );
        assert_eq!(
            strip_windows_verbatim_prefix_str("//./C:/Media/strm"),
            "C:/Media/strm"
        );
        assert_eq!(
            strip_windows_verbatim_prefix_str(r"\\?\UNC\nas\media\strm"),
            r"\\nas\media\strm"
        );
        assert_eq!(
            strip_windows_verbatim_prefix_str("//?/UNC/nas/media/strm"),
            "//nas/media/strm"
        );

        let tmp = tempfile::TempDir::new().unwrap();
        let canon = canonicalize_clean(tmp.path()).unwrap();
        let canon_str = canon.to_string_lossy();
        assert!(!canon_str.starts_with(r"\\?\"));
        assert!(!canon_str.starts_with("//?/"));
        assert_eq!(
            strip_windows_verbatim_prefix(Path::new(&format!(r"\\?\{}", canon_str))),
            canon
        );
        assert_eq!(
            strip_windows_verbatim_prefix(Path::new(&format!("//?/{}", canon_str))),
            canon
        );
    }
}
