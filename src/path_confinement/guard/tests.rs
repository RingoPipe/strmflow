use super::{
    default_log_dir_canonical, has_parent_dir_component, is_access_denied_error,
    is_ancestor_of_data_dir_path, is_in_data_dir_lexical, is_in_data_dir_path,
    is_protected_canonical_path, is_protected_system_path, is_protected_system_path_lexical,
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

#[test]
fn test_strip_trailing_separators_and_lexical_normalize_edge_cases() {
    assert_eq!(strip_trailing_separators(Path::new("")), PathBuf::new());
    assert_eq!(
        strip_trailing_separators(Path::new(r"\\\")),
        PathBuf::from(r"\")
    );
    assert_eq!(
        strip_trailing_separators(Path::new("/a/b/././")),
        PathBuf::from("/a/b")
    );
    assert_eq!(
        strip_trailing_separators(Path::new("C:")),
        PathBuf::from("C:")
    );
    assert_eq!(
        strip_trailing_separators(Path::new(r"C:\dir\")),
        PathBuf::from(r"C:\dir")
    );
    assert_eq!(
        strip_trailing_separators(Path::new("//?/C:/")),
        PathBuf::from("//?/C:/")
    );

    // Relative paths preserve leading parent-dir traversal; absolute paths clamp at root.
    assert_eq!(
        lexical_normalize(Path::new("../a/./b/../c")),
        PathBuf::from("../a/c")
    );
    assert_eq!(
        lexical_normalize(Path::new("/../../etc/passwd")),
        PathBuf::from("/etc/passwd")
    );
    assert_eq!(lexical_normalize(Path::new("")), PathBuf::new());

    // Whitespace-padded dot names are rejected; valid unicode names pass.
    assert!(validate_single_name(" . ").is_err());
    assert!(validate_single_name(" .. ").is_err());
    assert_eq!(
        validate_single_name("  动画 第01集.strm  ").unwrap(),
        "动画 第01集.strm"
    );

    let default_logs =
        default_log_dir_canonical().expect("default_log_dir_canonical should resolve");
    assert!(default_logs.ends_with("logs"));
}

#[cfg(unix)]
#[test]
fn test_strip_trailing_separators_non_utf8_and_is_direct_symlink() {
    use super::is_direct_symlink;
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;
    use std::os::unix::fs::symlink;

    let non_utf8 = Path::new(OsStr::from_bytes(b"/tmp/bad\xffname///"));
    assert_eq!(
        strip_trailing_separators(non_utf8),
        PathBuf::from(OsStr::from_bytes(b"/tmp/bad\xffname"))
    );
    let non_utf8_slashes = Path::new(OsStr::from_bytes(b"///"));
    assert_eq!(
        strip_trailing_separators(non_utf8_slashes),
        PathBuf::from("/")
    );

    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("real_dir");
    let file = tmp.path().join("real_file.txt");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(&file, b"ok").unwrap();

    let dir_link = tmp.path().join("dir_link");
    let file_link = tmp.path().join("file_link");
    let dangling_link = tmp.path().join("dangling_link");
    symlink(&dir, &dir_link).unwrap();
    symlink(&file, &file_link).unwrap();
    symlink(tmp.path().join("missing"), &dangling_link).unwrap();

    assert!(!is_direct_symlink(&dir));
    assert!(!is_direct_symlink(&file));
    assert!(!is_direct_symlink(&tmp.path().join("nonexistent")));
    assert!(is_direct_symlink(&dir_link));
    assert!(is_direct_symlink(Path::new(&format!(
        "{}/",
        dir_link.display()
    ))));
    assert!(is_direct_symlink(&file_link));
    assert!(is_direct_symlink(&dangling_link));
}

#[test]
fn test_protected_system_paths_and_data_dir_edge_cases() {
    for blocked in [
        "/bin/sh",
        "/proc/self",
        "/sys/kernel",
        "/tmp/../etc/passwd",
        r"C:\Windows. \System32",
        r"C:\Program Files (x86)\App",
        r"C:\ProgramData\Secret",
        r"C:\System Volume Information\data",
        r"C:\$Recycle.Bin\item",
        r"\\?\C:\Windows\System32",
        "//server",
        "//server/share/sub/..",
    ] {
        assert!(
            is_protected_system_path_lexical(Path::new(blocked)),
            "expected lexical check to block {:?}",
            blocked
        );
        assert!(
            is_protected_canonical_path(Path::new(blocked)),
            "expected canonical check to block {:?}",
            blocked
        );
    }

    assert!(is_protected_system_path(Path::new("/etc")));
    assert!(is_protected_system_path(Path::new("/")));
    assert!(is_protected_system_path(Path::new("")));

    let tmp = tempfile::tempdir().unwrap();
    let safe_dir = tmp.path().join("media");
    std::fs::create_dir_all(&safe_dir).unwrap();
    assert!(!is_protected_system_path(&safe_dir));

    // Empty data_dir or empty target path must never falsely match.
    assert!(!is_in_data_dir_lexical(None, &safe_dir));
    assert!(!is_in_data_dir_lexical(Some(Path::new("")), &safe_dir));
    assert!(!is_in_data_dir_path(Some(Path::new("")), &safe_dir));
    assert!(!is_ancestor_of_data_dir_path(None, &safe_dir));
    assert!(!is_ancestor_of_data_dir_path(
        Some(Path::new("")),
        &safe_dir
    ));
    assert!(!is_ancestor_of_data_dir_path(
        Some(&safe_dir),
        Path::new("")
    ));
    assert!(!overlaps_data_dir_path(None, &safe_dir));
    assert!(!overlaps_data_dir_path(Some(Path::new("")), &safe_dir));
    assert!(!overlaps_data_dir_path(Some(&safe_dir), Path::new("")));
}

#[test]
fn test_windows_unc_traversal_and_data_dir_sibling_prefix_boundaries() {
    for blocked in [
        r"\\?\UNC\server\share",
        r"C:\Media\..\Windows\System32",
        "C:/Media/..",
        r"C:\windows\system32",
        r"C:\PROGRAM FILES\App",
        "C:/ProgramData.../sub",
        "C:/Windows   /sub",
    ] {
        assert!(
            is_protected_system_path_lexical(Path::new(blocked)),
            "expected {:?} to be protected",
            blocked
        );
    }

    for allowed in [
        r"\\?\UNC\server\share\media",
        "C:/Windows/../Media",
        "///triple/slash/media",
    ] {
        assert!(
            !is_protected_system_path_lexical(Path::new(allowed)),
            "expected {:?} to be allowed",
            allowed
        );
    }

    // Sibling prefix collision (/data vs /data2) must not falsely match data_dir checks.
    let tmp = tempfile::tempdir().unwrap();
    let data_dir = tmp.path().join("data");
    let data_sibling = tmp.path().join("data2");
    std::fs::create_dir_all(&data_dir).unwrap();
    std::fs::create_dir_all(&data_sibling).unwrap();

    assert!(!is_in_data_dir_lexical(Some(&data_dir), &data_sibling));
    assert!(!is_in_data_dir_path(Some(&data_dir), &data_sibling));
    assert!(!is_ancestor_of_data_dir_path(
        Some(&data_dir),
        &data_sibling
    ));
    assert!(!overlaps_data_dir_path(Some(&data_dir), &data_sibling));
}

#[cfg(unix)]
#[test]
fn test_symlinks_to_protected_paths_and_data_dir_detected_canonically() {
    use std::os::unix::fs::symlink;

    let tmp = tempfile::tempdir().unwrap();
    let etc_link = tmp.path().join("etc_link");
    symlink("/etc", &etc_link).unwrap();

    // Lexical check does not touch the filesystem, while canonical check resolves the symlink.
    assert!(!is_protected_system_path_lexical(&etc_link));
    assert!(is_protected_system_path(&etc_link));
    assert!(is_protected_system_path(&etc_link.join("nonexistent_sub")));

    let data_parent = tmp.path().join("app");
    let data_dir = data_parent.join("data");
    std::fs::create_dir_all(&data_dir).unwrap();

    let link_to_data = tmp.path().join("link_to_data");
    let link_to_parent = tmp.path().join("link_to_parent");
    symlink(&data_dir, &link_to_data).unwrap();
    symlink(&data_parent, &link_to_parent).unwrap();

    assert!(overlaps_data_dir_path(Some(&data_dir), &link_to_data));
    assert!(overlaps_data_dir_path(
        Some(&data_dir),
        &link_to_data.join("future.db")
    ));
    assert!(is_ancestor_of_data_dir_path(
        Some(&data_dir),
        &link_to_parent
    ));
    assert!(overlaps_data_dir_path(Some(&data_dir), &link_to_parent));
}

#[test]
fn test_hardening_lexical_normalize_windows_namespaces_and_bidi_controls() {
    assert_eq!(
        lexical_normalize(Path::new("../../etc/passwd")),
        PathBuf::from("../../etc/passwd")
    );
    assert_eq!(
        lexical_normalize(Path::new("a/../../b")),
        PathBuf::from("../b")
    );
    assert_eq!(
        lexical_normalize(Path::new("../../../")),
        PathBuf::from("../../..")
    );

    assert_eq!(
        strip_trailing_separators(Path::new(r"\\.\C:\")),
        PathBuf::from(r"\\.\C:\")
    );
    assert_eq!(
        strip_trailing_separators(Path::new("//./C:/")),
        PathBuf::from("//./C:/")
    );

    for blocked in [
        r"\??\C:\Windows\System32",
        "/??/C:/Windows",
        r"\\?\GLOBALROOT\Device\HarddiskVolume1\Windows",
        r"\\.\GLOBALROOT\Device\HarddiskVolume1",
        r"\\?\Global\C:\Windows\System32",
        r"\\.\Global\pipe\docker_engine",
        r"\\?\Global\GLOBALROOT\Device\HarddiskVolume1",
        r"\\?\Device\HarddiskVolume1",
        r"\\.\HarddiskVolume1",
        r"\\.\COM1",
        r"\\?\UNC",
        r"\\?\Volume{01234567-89ab-cdef-0123-456789abcdef}\Windows",
        r"\\.\PhysicalDrive0",
        r"\\.\pipe\docker_engine",
        "//./pipe/docker_engine",
        r"\\.\C:\Media\strm\Anime",
        r"\\.\UNC\nas\media\strm\movies",
        "//./C:/Media/strm",
        r"\\.\UNC\..\C:\Windows\System32",
        r"\\.\C:\..\Global\C:\Windows\System32",
        "//?/C:/../Global/C:/Windows/System32",
        "//?/UNC/../C:/Windows/System32",
        r"\\?\C:\..\Global\C:\Windows\System32",
        r"\\?\UNC\..\C:\Windows\System32",
        r"\\.\C:\..\pipe\docker_engine",
        r"\\.\C:\..\PhysicalDrive0",
        r"\\.\C:\..\GLOBALROOT\Device\HarddiskVolume1",
        r"\\.\UNC\\server\share",
        r"\\?\UNC\\server\share",
        "//?/UNC//server/share",
        r"\\?\UNC\",
        "//?/UNC/",
    ] {
        assert!(
            is_protected_system_path_lexical(Path::new(blocked)),
            "expected Windows device/NT namespace to be blocked: {:?}",
            blocked
        );
        assert!(
            is_protected_system_path(Path::new(blocked)),
            "expected Windows device/NT namespace to be blocked by full check: {:?}",
            blocked
        );
    }

    for bad_name in [
        "movie\nforged.mkv",
        "movie\rforged.mkv",
        "movie\x1b[31m.mkv",
        "movie\u{202E}vkm.exe",
        "movie\u{2066}hidden.mkv",
    ] {
        assert!(
            validate_single_name(bad_name).is_err(),
            "expected validate_single_name to reject {:?}",
            bad_name
        );
    }

    let tmp = tempfile::tempdir().unwrap();
    let mut validator = crate::path_confinement::ScopedRootValidator::new(tmp.path()).unwrap();
    for bad_rel in [
        "C:",
        "C:/Windows/win.ini",
        r"D:\secret.txt",
        "dir/file\nline.mkv",
        "dir/\x07bell.mkv",
    ] {
        assert!(
            validator.safe_join_with_mode(bad_rel, true).is_err(),
            "expected windows-mode safe_join to reject {:?}",
            bad_rel
        );
    }
    assert!(validator
        .safe_join_with_mode("A: Movie/ep.mkv", true)
        .is_ok());
    assert!(validator
        .safe_join_with_mode("dir/file\nline.mkv", false)
        .is_err());
    assert!(validator
        .safe_join_with_mode("dir/\r\n.mkv", false)
        .is_err());
}
