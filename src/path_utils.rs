use anyhow::Result;
use std::path::{Path, PathBuf};

/// Safely joins a relative path under `base`, rejecting traversal (`..`), current-dir (`.`),
/// absolute/root/prefix components, NUL bytes, and symlink escapes.
pub fn join_rel_path(base: &Path, rel: &str) -> Result<PathBuf> {
    crate::strm::safe_join_under_root(base, rel)
}

/// Normalizes slashes to `/` and trims trailing slashes (preserving `"/"` for root).
pub fn norm_slash_path(p: &str) -> String {
    let raw = p.trim().replace('\\', "/");
    if raw.is_empty() {
        return String::new();
    }
    let trimmed = raw.trim_end_matches('/');
    if trimmed.is_empty() {
        "/".to_string()
    } else {
        trimmed.to_string()
    }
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

/// Returns `true` if `child` is strictly underneath `ancestor` after slash normalization.
pub fn is_strict_descendant_path(child: &str, ancestor: &str) -> bool {
    let c = norm_slash_path(child);
    let a = norm_slash_path(ancestor);
    if c.is_empty() || a.is_empty() || c == a {
        return false;
    }
    if a == "/" {
        return c.starts_with('/') && c.len() > 1;
    }
    c.starts_with(&format!("{}/", a))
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
}
