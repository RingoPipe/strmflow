use super::super::*;
use std::borrow::Cow;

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
fn test_classify_slash_path_root_and_absolute_path_str() {
    assert_eq!(
        classify_slash_path_root("/"),
        SlashPathRoot::Posix { rest: "" }
    );
    assert_eq!(
        classify_slash_path_root("/Media/Movies"),
        SlashPathRoot::Posix {
            rest: "Media/Movies"
        }
    );
    assert_eq!(
        classify_slash_path_root("//Media"),
        SlashPathRoot::Posix { rest: "Media" }
    );
    assert_eq!(
        classify_slash_path_root("///server/share"),
        SlashPathRoot::Posix {
            rest: "server/share"
        }
    );
    assert_eq!(
        classify_slash_path_root("C:/"),
        SlashPathRoot::WindowsDrive {
            drive: "C:",
            rest: ""
        }
    );
    assert_eq!(
        classify_slash_path_root("C:///Media/Anime"),
        SlashPathRoot::WindowsDrive {
            drive: "C:",
            rest: "Media/Anime"
        }
    );
    assert_eq!(
        classify_slash_path_root("C:"),
        SlashPathRoot::WindowsDriveRelative {
            drive: "C:",
            rest: ""
        }
    );
    assert_eq!(
        classify_slash_path_root("C:foo/bar"),
        SlashPathRoot::WindowsDriveRelative {
            drive: "C:",
            rest: "foo/bar"
        }
    );
    assert_eq!(
        classify_slash_path_root("//server/share"),
        SlashPathRoot::Unc {
            root: "//server/share",
            server: "server",
            share: "share",
            rest: ""
        }
    );
    assert_eq!(
        classify_slash_path_root("//server/share/Movies/Anime"),
        SlashPathRoot::Unc {
            root: "//server/share",
            server: "server",
            share: "share",
            rest: "Movies/Anime"
        }
    );
    assert_eq!(
        classify_slash_path_root("Re:Zero"),
        SlashPathRoot::Relative { rest: "Re:Zero" }
    );

    assert!(is_absolute_path_str("/strm"));
    assert!(is_absolute_path_str("C:/strm"));
    assert!(is_absolute_path_str(r"C:\strm"));
    assert!(is_absolute_path_str(r"\\server\share\strm"));
    assert!(is_absolute_path_str(r"\\?\C:\strm"));
    assert!(is_absolute_path_str(r"\\.\C:\strm"));
    assert!(!is_absolute_path_str("Re:Zero"));
    assert!(!is_absolute_path_str("Season 1: Special"));
    assert!(!is_absolute_path_str("C:foo"));
    assert!(!is_absolute_path_str(""));
}

#[test]
fn test_posix_parent_dir_cross_platform_rules() {
    assert_eq!(posix_parent_dir(""), "/");
    assert_eq!(posix_parent_dir("/"), "/");
    assert_eq!(posix_parent_dir("///"), "/");
    assert_eq!(posix_parent_dir("/Media"), "/");
    assert_eq!(posix_parent_dir("/Media/"), "/");
    assert_eq!(posix_parent_dir("/Media/Anime/ep1.mkv"), "/Media/Anime");
    assert_eq!(posix_parent_dir(r"\Media\Anime\ep1.mkv"), "/Media/Anime");
    assert_eq!(posix_parent_dir("Re:Zero/S01/ep1.mkv"), "Re:Zero/S01");
    assert_eq!(posix_parent_dir("Re:Zero"), "");
    assert_eq!(posix_parent_dir("C:foo"), "");
    assert_eq!(posix_parent_dir("C:foo/bar"), "C:foo");
    assert_eq!(posix_parent_dir("/a//b//"), "/a");
    assert_eq!(posix_parent_dir("/a/."), "/");
    assert_eq!(posix_parent_dir("a/b/."), "a");
}

#[test]
fn test_windows_drive_root_preservation_and_ancestor_set() {
    assert_eq!(norm_slash_path(r"C:\"), "C:/");
    assert_eq!(norm_slash_path("C:/"), "C:/");
    assert_eq!(norm_slash_path(r"C:\\\"), "C:/");
    assert_eq!(norm_slash_path("C:"), "C:");
    assert!(matches!(norm_slash_path_cow("C:/"), Cow::Borrowed("C:/")));
    assert!(matches!(norm_slash_path_cow("C:///"), Cow::Borrowed("C:/")));

    assert_eq!(parent_slash_path(r"C:\"), "C:/");
    assert_eq!(parent_slash_path("C:/"), "C:/");
    assert_eq!(parent_slash_path("C:/Media"), "C:/");
    assert_eq!(parent_slash_path(r"C:\Media\Anime\"), "C:/Media");
    assert_eq!(parent_slash_path("//server/share"), "//server/share");
    assert_eq!(parent_slash_path("//server/share/Movies"), "//server/share");
    assert_eq!(
        parent_slash_path("//server/share/Movies/Anime"),
        "//server/share/Movies"
    );

    assert!(is_strict_descendant_path("C:/Media", "C:/"));
    assert!(is_strict_descendant_path(r"C:\Media\Anime", r"C:\"));
    assert!(!is_strict_descendant_path("C:/", "C:/"));
    assert!(!is_strict_descendant_path("D:/Media", "C:/"));
    assert!(!is_strict_descendant_path("C:Media", "C:/"));
    assert!(!is_strict_descendant_path("C:/Media", "C:"));

    let mut drive_set = AncestorPrefixSet::new();
    drive_set.insert(r"C:\");
    assert!(!drive_set.has_strict_ancestor("C:/"));
    assert!(drive_set.has_ancestor_or_self("C:/"));
    assert!(drive_set.has_ancestor_or_self(r"C:\"));
    assert!(drive_set.has_strict_ancestor("C:/Media"));
    assert!(drive_set.has_strict_ancestor(r"C:\Media\Anime\Ep1.strm"));
    assert!(!drive_set.has_strict_ancestor("C:Media"));
    assert!(!drive_set.has_strict_ancestor("D:/Media"));

    let mut drive_rel_set = AncestorPrefixSet::new();
    drive_rel_set.insert("C:");
    assert!(!drive_rel_set.has_strict_ancestor("C:/Media"));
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
fn test_slash_root_classification_parent_and_descendant_boundaries() {
    assert_eq!(
        classify_slash_path_root(""),
        SlashPathRoot::Relative { rest: "" }
    );
    assert_eq!(
        classify_slash_path_root("//"),
        SlashPathRoot::Posix { rest: "" }
    );
    assert_eq!(
        classify_slash_path_root("//server/"),
        SlashPathRoot::Posix { rest: "server/" }
    );
    assert_eq!(
        classify_slash_path_root("//server//share"),
        SlashPathRoot::Posix {
            rest: "server//share"
        }
    );
    assert_eq!(
        classify_slash_path_root("//server/share///a/b"),
        SlashPathRoot::Unc {
            root: "//server/share",
            server: "server",
            share: "share",
            rest: "a/b"
        }
    );
    assert_eq!(
        classify_slash_path_root("a:/foo"),
        SlashPathRoot::WindowsDrive {
            drive: "a:",
            rest: "foo"
        }
    );
    assert_eq!(
        classify_slash_path_root("1:/foo"),
        SlashPathRoot::Relative { rest: "1:/foo" }
    );

    assert!(is_absolute_path_str("  /strm  "));
    assert!(is_absolute_path_str("c:/strm"));
    assert!(is_absolute_path_str("//?/UNC/nas/share/dir"));
    assert!(is_absolute_path_str(r"\\.\UNC\nas\share\dir"));
    assert!(!is_absolute_path_str("   "));
    assert!(!is_absolute_path_str("1:/foo"));

    assert_eq!(parent_slash_path("a/b/c"), "a/b");
    assert_eq!(parent_slash_path("C:foo/bar"), "C:foo");
    assert_eq!(parent_slash_path("C:foo"), "");
    assert_eq!(parent_slash_path("//server/share/"), "//server/share");

    assert_eq!(posix_parent_dir("/a/b/./."), "/a");
    assert_eq!(posix_parent_dir("/."), "/");
    assert_eq!(posix_parent_dir("."), "");

    assert!(is_strict_descendant_normalized("C:/Media", "C:/"));
    assert!(!is_strict_descendant_normalized("C:/Media", "C:"));
    assert!(is_strict_descendant_normalized("foo/bar", "foo/"));

    // Relative-root AncestorPrefixSet treats slash-only paths as root and deduplicates inserts.
    let mut rel_root = AncestorPrefixSet::new_relative_root();
    rel_root.insert("///");
    rel_root.insert("");
    assert!(rel_root.has_ancestor_or_self(""));
    assert!(rel_root.has_strict_ancestor("Show/Ep1"));

    let mut rel_nested = AncestorPrefixSet::new_relative_root();
    rel_nested.insert("/Anime/Show/");
    rel_nested.insert(r"\Anime\Show\");
    assert!(rel_nested.has_ancestor_or_self("Anime/Show"));
    assert!(rel_nested.has_strict_ancestor(r"\Anime\Show\S01"));
}

#[test]
fn test_slash_parent_descendant_and_ancestor_set_additional_edges() {
    assert_eq!(parent_slash_path("   "), "/");
    assert_eq!(parent_slash_path("C:"), "");
    assert_eq!(parent_slash_path("C:/a/b"), "C:/a");

    assert!(is_strict_descendant_normalized("foo/bar", "foo"));
    assert!(!is_strict_descendant_normalized("foo2/bar", "foo"));
    assert!(is_strict_descendant_normalized("C:/Media/Show", "C:/Media"));
    assert!(!is_strict_descendant_normalized(
        "C:/Media2/Show",
        "C:/Media"
    ));

    // Duplicate inserts and Windows drive subfolder matching in standard mode.
    let mut std_set = AncestorPrefixSet::new();
    std_set.insert("C:/Media");
    std_set.insert(r"C:\Media\");
    assert!(std_set.has_ancestor_or_self("C:/Media"));
    assert!(std_set.has_strict_ancestor("C:/Media/Anime/Ep1.strm"));
    assert!(!std_set.has_strict_ancestor("C:/Media2/Anime"));
    assert!(!std_set.has_strict_ancestor("C:/"));

    // Standard "/" root does not match relative paths via has_ancestor_or_self.
    let mut root_set = AncestorPrefixSet::new();
    root_set.insert("/");
    assert!(!root_set.has_ancestor_or_self("Media/Anime"));

    // Relative-root set treats backslash-only strings as root.
    let mut bs_rel_root = AncestorPrefixSet::new_relative_root();
    bs_rel_root.insert(r"\\\");
    assert!(bs_rel_root.has_ancestor_or_self(""));
    assert!(bs_rel_root.has_strict_ancestor("Movies/A.mkv"));

    // Repeated interior slashes do not leave trailing slashes in parent_slash_path.
    assert_eq!(parent_slash_path("/a//b"), "/a");
    assert_eq!(parent_slash_path("///a"), "/");
    assert_eq!(parent_slash_path("C:/a//b"), "C:/a");
    assert_eq!(parent_slash_path("C:///a"), "C:/");
    assert_eq!(
        parent_slash_path("//server/share//Movies"),
        "//server/share"
    );
    assert_eq!(
        parent_slash_path("//server/share/Movies//Anime"),
        "//server/share/Movies"
    );
    assert_eq!(parent_slash_path("rel//leaf"), "rel");
}
