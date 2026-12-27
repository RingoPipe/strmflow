use super::super::compare::{path_eq_case_insensitive, path_strictly_within_case_insensitive};
use super::super::*;
use std::path::Path;

#[test]
fn test_path_comparison_helpers_verbatim_and_case_behavior() {
    // Verbatim prefixes are stripped before component comparison on all platforms.
    assert!(path_eq(
        Path::new(r"\\?\C:\Media\strm"),
        Path::new(r"C:\Media\strm")
    ));
    assert!(path_eq(
        Path::new("//?/C:/Media/strm"),
        Path::new("C:/Media/strm")
    ));
    assert!(path_eq(
        Path::new(r"\\?\UNC\nas\media\strm"),
        Path::new(r"\\nas\media\strm")
    ));
    assert!(path_eq_or_starts_with(
        Path::new(r"\\?\/media/strm/show.mkv"),
        Path::new("/media/strm")
    ));
    assert!(path_strictly_within(
        Path::new(r"\\?\/media/strm/show.mkv"),
        Path::new("/media/strm")
    ));
    assert!(!path_strictly_within(
        Path::new(r"\\?\/media/strm"),
        Path::new("/media/strm")
    ));

    // Empty prefix/ancestor edge cases.
    assert!(path_eq_or_starts_with(Path::new(""), Path::new("")));
    assert!(!path_eq_or_starts_with(Path::new("/media"), Path::new("")));
    assert!(!path_strictly_within(Path::new(""), Path::new("")));
    assert!(!path_strictly_within(Path::new("/media"), Path::new("")));

    // Sibling prefix must never match.
    assert!(!path_eq_or_starts_with(
        Path::new("/media2/show"),
        Path::new("/media")
    ));
    assert!(!path_strictly_within(
        Path::new("/media2/show"),
        Path::new("/media")
    ));
    assert!(path_strictly_within(
        Path::new("/media/show"),
        Path::new("/")
    ));
    assert!(!path_strictly_within(Path::new("/"), Path::new("/")));

    // Case-insensitive helpers handle differing casing, verbatim prefixes, and trailing dots/spaces.
    assert!(path_eq_or_starts_with_case_insensitive(
        Path::new(r"\\?\/app/data/strmflow.db"),
        Path::new("/App/Data"),
        true
    ));
    assert!(path_eq_case_insensitive(
        Path::new(r"\\?\/app/data"),
        Path::new("/App/Data"),
        false
    ));
    assert!(!path_eq_case_insensitive(
        Path::new("/app/data/strmflow.db"),
        Path::new("/App/Data"),
        false
    ));
    assert!(path_strictly_within_case_insensitive(
        Path::new("/app/data/strmflow.db"),
        Path::new("/App/Data"),
        true
    ));
    assert!(!path_strictly_within_case_insensitive(
        Path::new("/app/data"),
        Path::new("/App/Data"),
        true
    ));
    assert!(path_strictly_within_case_insensitive(
        Path::new("/app/data. /strmflow.db"),
        Path::new("/App/Data"),
        true
    ));
    assert!(!path_strictly_within_case_insensitive(
        Path::new("/app/data. /strmflow.db"),
        Path::new("/App/Data"),
        false
    ));

    // Platform-specific case sensitivity.
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        assert!(!path_eq(Path::new("/App/Data"), Path::new("/app/data")));
        assert!(!path_eq_or_starts_with(
            Path::new("/app/data/strmflow.db"),
            Path::new("/App/Data")
        ));
        assert!(!path_strictly_within(
            Path::new("/app/data/strmflow.db"),
            Path::new("/App/Data")
        ));
    }

    #[cfg(any(windows, target_os = "macos"))]
    {
        assert!(path_eq(Path::new("/App/Data"), Path::new("/app/data")));
        assert!(path_eq_or_starts_with(
            Path::new("/app/data/strmflow.db"),
            Path::new("/App/Data")
        ));
        assert!(path_strictly_within(
            Path::new("/app/data/strmflow.db"),
            Path::new("/App/Data")
        ));
    }

    #[cfg(windows)]
    {
        assert!(path_eq(
            Path::new(r"\\?\C:\App\data"),
            Path::new(r"c:\app\data")
        ));
        assert!(path_strictly_within(
            Path::new(r"c:\app\data\strmflow.db"),
            Path::new(r"C:\App\data")
        ));
        assert!(path_strictly_within(
            Path::new(r"\\?\C:\Media\strm\NewShow"),
            Path::new(r"c:\media\strm")
        ));
    }
}

#[test]
fn test_path_lookup_key_for_mode_rules() {
    // Case-insensitive modes fold folder and filename case; Unix mode stays case-sensitive.
    let upper = Path::new("/Media/Anime/Season 1/Episode 01.STRM");
    let lower = Path::new("/media/anime/season 1/episode 01.strm");
    assert_eq!(
        path_lookup_key_for_mode(upper, PathLookupMode::WindowsCaseInsensitive),
        path_lookup_key_for_mode(lower, PathLookupMode::WindowsCaseInsensitive)
    );
    assert_eq!(
        path_lookup_key_for_mode(upper, PathLookupMode::CaseInsensitive),
        path_lookup_key_for_mode(lower, PathLookupMode::CaseInsensitive)
    );
    assert_ne!(
        path_lookup_key_for_mode(upper, PathLookupMode::CaseSensitive),
        path_lookup_key_for_mode(lower, PathLookupMode::CaseSensitive)
    );

    // Windows verbatim and UNC prefixes are normalized away across all modes.
    assert_eq!(
        path_lookup_key_for_mode(
            Path::new(r"\\?\C:\Media\Show\Ep1.strm"),
            PathLookupMode::WindowsCaseInsensitive
        ),
        path_lookup_key_for_mode(
            Path::new("c:/media/show/ep1.strm"),
            PathLookupMode::WindowsCaseInsensitive
        )
    );
    assert_eq!(
        path_lookup_key_for_mode(
            Path::new(r"\\?\UNC\NAS\Media\Show\Ep1.strm"),
            PathLookupMode::WindowsCaseInsensitive
        ),
        path_lookup_key_for_mode(
            Path::new("//nas/media/show/ep1.strm"),
            PathLookupMode::WindowsCaseInsensitive
        )
    );
    assert_eq!(
        path_lookup_key_for_mode(
            Path::new(r"\\?\/media/Show/Ep1.strm"),
            PathLookupMode::CaseSensitive
        ),
        path_lookup_key_for_mode(
            Path::new("/media/Show/Ep1.strm"),
            PathLookupMode::CaseSensitive
        )
    );

    // Trailing dots and spaces on path segments are trimmed only in Windows mode.
    let trailing = Path::new("/Media/Show. /Ep1.strm ");
    let clean = Path::new("/media/show/ep1.strm");
    assert_eq!(
        path_lookup_key_for_mode(trailing, PathLookupMode::WindowsCaseInsensitive),
        path_lookup_key_for_mode(clean, PathLookupMode::WindowsCaseInsensitive)
    );
    assert_ne!(
        path_lookup_key_for_mode(trailing, PathLookupMode::CaseInsensitive),
        path_lookup_key_for_mode(clean, PathLookupMode::CaseInsensitive)
    );
    assert_ne!(
        path_lookup_key_for_mode(trailing, PathLookupMode::CaseSensitive),
        path_lookup_key_for_mode(clean, PathLookupMode::CaseSensitive)
    );
}

#[test]
fn test_path_lookup_set_membership_and_platform_default() {
    let mut win_set = PathLookupSet::with_mode(PathLookupMode::WindowsCaseInsensitive);
    assert!(win_set.is_empty());
    assert!(win_set.insert(r"\\?\C:\Library\Movies. \Inception.strm"));
    assert!(!win_set.insert("c:/library/movies/inception.strm"));
    assert_eq!(win_set.len(), 1);
    assert!(win_set.contains(r"C:\LIBRARY\MOVIES\INCEPTION.STRM"));
    assert!(win_set.contains("c:/library/movies. /inception.strm "));
    assert!(!win_set.contains("c:/library/movies/interstellar.strm"));

    let mut win_extra = PathLookupSet::with_mode(PathLookupMode::WindowsCaseInsensitive);
    win_extra.insert("C:/Library/TV/Pilot.strm");
    win_set.extend_from(win_extra);
    assert_eq!(win_set.len(), 2);
    assert!(win_set.contains(r"c:\library\tv\pilot.strm"));

    let mut mac_set = PathLookupSet::with_mode(PathLookupMode::CaseInsensitive);
    assert!(mac_set.insert("/Volumes/Media/Show/Ep1.strm"));
    assert!(mac_set.contains("/volumes/media/show/ep1.strm"));
    assert!(!mac_set.contains("/volumes/media/show. /ep1.strm"));

    let mut unix_set = PathLookupSet::with_mode(PathLookupMode::CaseSensitive);
    assert!(unix_set.insert("/srv/Media/Show/Ep1.strm"));
    assert!(unix_set.contains("/srv/Media/Show/Ep1.strm"));
    assert!(!unix_set.contains("/srv/media/show/ep1.strm"));

    let default_key_a = path_lookup_key(Path::new("/App/Data/Show.strm"));
    let default_key_b = path_lookup_key(Path::new("/app/data/show.strm"));
    #[cfg(any(windows, target_os = "macos"))]
    assert_eq!(default_key_a, default_key_b);
    #[cfg(not(any(windows, target_os = "macos")))]
    assert_ne!(default_key_a, default_key_b);
}

#[test]
fn test_component_eq_case_insensitive_and_lookup_set_traits() {
    use std::path::Component;

    assert!(component_eq_case_insensitive(
        Component::RootDir,
        Component::RootDir,
        false
    ));
    assert!(component_eq_case_insensitive(
        Component::CurDir,
        Component::CurDir,
        false
    ));
    assert!(component_eq_case_insensitive(
        Component::ParentDir,
        Component::ParentDir,
        false
    ));
    assert!(!component_eq_case_insensitive(
        Component::CurDir,
        Component::ParentDir,
        false
    ));
    assert!(!component_eq_case_insensitive(
        Component::RootDir,
        Component::Normal(std::ffi::OsStr::new("root")),
        false
    ));

    // Empty prefix / ancestor and candidate shorter than prefix boundaries.
    assert!(path_eq_or_starts_with_case_insensitive(
        Path::new(""),
        Path::new(""),
        false
    ));
    assert!(!path_eq_or_starts_with_case_insensitive(
        Path::new("/media"),
        Path::new(""),
        false
    ));
    assert!(!path_eq_or_starts_with_case_insensitive(
        Path::new("/media"),
        Path::new("/media/sub"),
        false
    ));
    assert!(!path_strictly_within_case_insensitive(
        Path::new("/media"),
        Path::new(""),
        false
    ));
    assert!(!path_strictly_within_case_insensitive(
        Path::new("/media"),
        Path::new("/media/sub"),
        false
    ));

    // PathLookupSet Default, mode(), FromIterator, Extend, and CurDir/ParentDir components.
    let mut default_set = PathLookupSet::default();
    assert_eq!(default_set.mode(), PathLookupMode::platform_default());
    assert!(default_set.is_empty());
    default_set.extend([Path::new("./a/../b"), Path::new("./a/../b")]);
    assert_eq!(default_set.len(), 1);
    assert!(default_set.contains(Path::new("./a/../b")));
    assert!(!default_set.contains(Path::new("a/b")));

    let collected: PathLookupSet = [Path::new("/x/y"), Path::new("/x/z")].into_iter().collect();
    assert_eq!(collected.len(), 2);
    assert!(collected.contains("/x/y"));
    assert!(collected.contains("/x/z"));
}

#[test]
fn test_compare_unicode_case_folding_empty_root_keys_and_set_dedup() {
    // Unicode case folding and length mismatch in path_eq_case_insensitive.
    assert!(path_eq_case_insensitive(
        Path::new("/Media/ÜBER/Ep1.mkv"),
        Path::new("/media/über/ep1.mkv"),
        false
    ));
    assert!(!path_eq_case_insensitive(
        Path::new("/app"),
        Path::new("/app/data"),
        false
    ));
    assert!(path_eq_case_insensitive(
        Path::new("/app/data. "),
        Path::new("/APP/DATA"),
        true
    ));
    assert!(!path_eq_case_insensitive(
        Path::new("/app/data. "),
        Path::new("/APP/DATA"),
        false
    ));
    assert!(!component_eq_case_insensitive(
        std::path::Component::Normal(std::ffi::OsStr::new("alpha")),
        std::path::Component::Normal(std::ffi::OsStr::new("beta")),
        true
    ));

    // Empty and root paths produce consistent, distinct lookup keys across all modes.
    for mode in [
        PathLookupMode::CaseSensitive,
        PathLookupMode::CaseInsensitive,
        PathLookupMode::WindowsCaseInsensitive,
    ] {
        let empty_a = path_lookup_key_for_mode(Path::new(""), mode);
        let empty_b = path_lookup_key_for_mode(Path::new(""), mode);
        let root = path_lookup_key_for_mode(Path::new("/"), mode);
        assert_eq!(empty_a, empty_b);
        assert_ne!(empty_a, root);
    }

    // Merging overlapping PathLookupSet instances deduplicates normalized keys.
    let mut left = PathLookupSet::with_mode(PathLookupMode::CaseInsensitive);
    left.insert("/Media/Show/Ep1.strm");
    let mut right = PathLookupSet::with_mode(PathLookupMode::CaseInsensitive);
    right.insert("/media/show/ep1.strm");
    right.insert("/media/show/ep2.strm");
    left.extend_from(right);
    assert_eq!(left.len(), 2);
    assert!(left.contains("/MEDIA/SHOW/EP1.STRM"));
    assert!(left.contains("/MEDIA/SHOW/EP2.STRM"));
}

#[test]
fn test_prefix_confusion_and_reserved_name_security_invariants() {
    // Prefix confusion (/data/foo vs /data/foobar) must be rejected across all containment helpers.
    for (candidate, root) in [
        ("/data/foobar", "/data/foo"),
        ("/data/foobar/file.strm", "/data/foo"),
        ("/DATA/FOOBAR/file.strm", "/data/foo"),
        (r"\\?\/data/foobar/file.strm", "/data/foo"),
    ] {
        assert!(!path_eq_or_starts_with(
            Path::new(candidate),
            Path::new(root)
        ));
        assert!(!path_strictly_within(Path::new(candidate), Path::new(root)));
        assert!(!path_eq_or_starts_with_case_insensitive(
            Path::new(candidate),
            Path::new(root),
            true
        ));
        assert!(!path_strictly_within_case_insensitive(
            Path::new(candidate),
            Path::new(root),
            true
        ));
        assert!(!is_strict_descendant_path(candidate, root));
    }

    // Windows reserved DOS device names are neutralized with leading '_' even with spaces/extensions.
    for reserved in ["CON", "prn.txt", "Aux.mkv", "NUL", "COM1 .strm", "lpt9.nfo"] {
        assert!(
            is_windows_reserved_device_name(reserved),
            "expected reserved device name: {}",
            reserved
        );
        let sanitized = sanitize_windows_local_segment(reserved);
        assert!(
            sanitized.starts_with('_'),
            "expected leading '_' for sanitized {:?}",
            sanitized
        );
    }
}
