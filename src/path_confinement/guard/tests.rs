use super::{
    has_parent_dir_component, is_access_denied_error, is_ancestor_of_data_dir_path,
    is_in_data_dir_lexical, is_in_data_dir_path, is_protected_system_path_lexical,
    lexical_normalize, overlaps_data_dir_path, path_to_display_slash, strip_trailing_separators,
    validate_single_name, ACCESS_DENIED_PREFIX,
};
use std::path::{Path, PathBuf};

#[test]
fn test_validate_single_name_and_access_denied_prefix() {
    assert_eq!(
        validate_single_name("  movie.strm  ").unwrap(),
        "movie.strm"
    );
    for bad in ["", "   ", ".", "..", "a/b", r"a\b", "bad\0name"] {
        assert!(
            validate_single_name(bad).is_err(),
            "expected validate_single_name to reject {:?}",
            bad
        );
    }

    assert!(is_access_denied_error(&format!(
        "{}denied",
        ACCESS_DENIED_PREFIX
    )));
    assert!(!is_access_denied_error("other error"));
}

#[test]
fn test_strip_trailing_separators_and_normalization() {
    assert_eq!(
        strip_trailing_separators(Path::new("/a/b///")),
        PathBuf::from("/a/b")
    );
    assert_eq!(
        strip_trailing_separators(Path::new("/a/b/.")),
        PathBuf::from("/a/b")
    );
    assert_eq!(
        strip_trailing_separators(Path::new("///")),
        PathBuf::from("/")
    );
    assert_eq!(
        strip_trailing_separators(Path::new(r"C:\")),
        PathBuf::from(r"C:\")
    );
    assert_eq!(
        strip_trailing_separators(Path::new("C:/")),
        PathBuf::from("C:/")
    );
    assert_eq!(
        strip_trailing_separators(Path::new(r"\\?\C:\")),
        PathBuf::from(r"\\?\C:\")
    );
    assert_eq!(
        lexical_normalize(Path::new("/media/./anime/../movies")),
        PathBuf::from("/media/movies")
    );
    assert_eq!(
        path_to_display_slash(Path::new(r"C:\media\anime")),
        "C:/media/anime"
    );
    assert!(has_parent_dir_component("foo/../bar"));
    assert!(has_parent_dir_component(r"foo\..\bar"));
    assert!(!has_parent_dir_component("foo/bar"));
}

#[test]
fn test_protected_system_path_lexical_unix_and_windows() {
    for blocked in [
        "",
        "/",
        "/etc",
        "/etc/passwd",
        "/usr/local/bin",
        "C:",
        "C:relative",
        "C:/",
        r"C:\Windows\System32",
        r"C:\Program Files\App",
        r"\\server\share",
        "//server/share",
    ] {
        assert!(
            is_protected_system_path_lexical(Path::new(blocked)),
            "expected '{}' to be protected",
            blocked
        );
    }

    for allowed in [
        "/media/movies",
        r"D:\Media\Anime",
        r"\\server\share\media",
        "//server/share/media",
    ] {
        assert!(
            !is_protected_system_path_lexical(Path::new(allowed)),
            "expected '{}' not to be protected",
            allowed
        );
    }
}

#[test]
fn test_data_dir_containment_and_overlap_helpers() {
    let tmp = tempfile::tempdir().unwrap();
    let data_dir = tmp.path().join("data");
    let nested = data_dir.join("db.sqlite");
    let sibling = tmp.path().join("media");
    std::fs::create_dir_all(&data_dir).unwrap();
    std::fs::create_dir_all(&sibling).unwrap();

    assert!(is_in_data_dir_lexical(Some(&data_dir), &nested));
    assert!(is_in_data_dir_path(Some(&data_dir), &nested));
    assert!(!is_in_data_dir_lexical(Some(&data_dir), &sibling));
    assert!(!is_in_data_dir_path(None, &nested));

    assert!(is_ancestor_of_data_dir_path(Some(&data_dir), tmp.path()));
    assert!(!is_ancestor_of_data_dir_path(Some(&data_dir), &data_dir));
    assert!(overlaps_data_dir_path(Some(&data_dir), tmp.path()));
    assert!(overlaps_data_dir_path(Some(&data_dir), &nested));
    assert!(!overlaps_data_dir_path(Some(&data_dir), &sibling));
}
