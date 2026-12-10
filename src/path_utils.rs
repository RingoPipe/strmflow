use anyhow::Result;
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
