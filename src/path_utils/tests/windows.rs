use super::super::windows_io::{format_windows_io_path_str, WINDOWS_LONG_PATH_THRESHOLD_UTF16};
use super::super::*;
use std::borrow::Cow;
use std::path::{Path, PathBuf};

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

#[test]
fn test_format_windows_io_path_str_drive_unc_mixed_and_verbatim() {
    // Short drive and UNC paths below 240 UTF-16 code units stay unchanged.
    let short_drive = r"C:\Media\Anime\Episode 01.strm";
    assert!(matches!(
        format_windows_io_path_str(short_drive),
        Cow::Borrowed(s) if s == short_drive
    ));
    let short_unc = r"\\nas\media\Anime\Episode 01.strm";
    assert!(matches!(
        format_windows_io_path_str(short_unc),
        Cow::Borrowed(s) if s == short_unc
    ));

    // Drive path at or above 240 UTF-16 code units gets normalized and prefixed with `\\?\`.
    let deep_seg = "a".repeat(60);
    let long_drive = format!(
        "D:/Media/{}/{}/{}/{}/Episode.strm",
        deep_seg, deep_seg, deep_seg, deep_seg
    );
    assert!(long_drive.encode_utf16().count() >= WINDOWS_LONG_PATH_THRESHOLD_UTF16);
    assert_eq!(
        format_windows_io_path_str(&long_drive),
        format!(
            r"\\?\D:\Media\{}\{}\{}\{}\Episode.strm",
            deep_seg, deep_seg, deep_seg, deep_seg
        )
    );

    // Mixed slashes and `.` / `..` segments are normalized before prepending `\\?\`.
    let mixed_long = format!(
        r"D:\Media/{}/./skip\../{}/{}/{}/Ep.strm",
        deep_seg, deep_seg, deep_seg, deep_seg
    );
    assert_eq!(
        format_windows_io_path_str(&mixed_long),
        format!(
            r"\\?\D:\Media\{}\{}\{}\{}\Ep.strm",
            deep_seg, deep_seg, deep_seg, deep_seg
        )
    );

    // UNC path at or above 240 UTF-16 code units converts to `\\?\UNC\server\share\...`.
    let long_unc = format!(
        r"\\nas-host\media-share\{}/{}/{}/{}/Show.strm",
        deep_seg, deep_seg, deep_seg, deep_seg
    );
    assert!(long_unc.encode_utf16().count() >= WINDOWS_LONG_PATH_THRESHOLD_UTF16);
    assert_eq!(
        format_windows_io_path_str(&long_unc),
        format!(
            r"\\?\UNC\nas-host\media-share\{}\{}\{}\{}\Show.strm",
            deep_seg, deep_seg, deep_seg, deep_seg
        )
    );

    let slash_unc = format!(
        "//nas-host/media-share/{}/{}/{}/{}/Show.strm",
        deep_seg, deep_seg, deep_seg, deep_seg
    );
    assert_eq!(
        format_windows_io_path_str(&slash_unc),
        format!(
            r"\\?\UNC\nas-host\media-share\{}\{}\{}\{}\Show.strm",
            deep_seg, deep_seg, deep_seg, deep_seg
        )
    );

    // Already-verbatim paths preserve their verbatim root and normalize mixed slashes.
    let verbatim_clean = r"\\?\C:\Short\Path.strm";
    assert!(matches!(
        format_windows_io_path_str(verbatim_clean),
        Cow::Borrowed(s) if s == verbatim_clean
    ));
    assert_eq!(
        format_windows_io_path_str("//?/C:/Short/Sub/../Path.strm"),
        r"\\?\C:\Short\Path.strm"
    );
    assert_eq!(
        format_windows_io_path_str("//?/unc/nas/share/dir/file.strm"),
        r"\\?\UNC\nas\share\dir\file.strm"
    );

    // Win32 device paths and Unix paths are left untouched.
    assert!(matches!(
        format_windows_io_path_str(r"\\.\pipe\strmflow"),
        Cow::Borrowed(r"\\.\pipe\strmflow")
    ));
    let unix_long = format!(
        "/media/{}/{}/{}/{}/ep.strm",
        deep_seg, deep_seg, deep_seg, deep_seg
    );
    assert!(matches!(
        format_windows_io_path_str(&unix_long),
        Cow::Borrowed(_)
    ));
}

#[test]
fn test_to_windows_io_path_platform_behavior_and_compact_token() {
    let token = compact_temp_token();
    assert_eq!(token.len(), 10);
    assert!(token
        .bytes()
        .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')));

    let deep_seg = "s".repeat(65);
    let long_drive = PathBuf::from(format!(
        r"C:\Media\{}\{}\{}\{}\Ep.strm",
        deep_seg, deep_seg, deep_seg, deep_seg
    ));
    #[cfg(not(windows))]
    assert!(matches!(to_windows_io_path(&long_drive), Cow::Borrowed(_)));
    #[cfg(windows)]
    assert!(to_windows_io_path(&long_drive)
        .to_string_lossy()
        .starts_with(r"\\?\C:\"));
}

#[test]
fn test_sanitize_windows_local_segment_ntfs_chars_trailing_and_dos_names() {
    assert_eq!(
        sanitize_windows_local_segment(r#"A:B*C?D"E<F>G|H"#),
        "A\u{FF1A}B\u{FF0A}C\u{FF1F}D\u{FF02}E\u{FF1C}F\u{FF1E}G\u{FF5C}H"
    );
    assert_eq!(
        sanitize_windows_local_segment("A: Movie"),
        "A\u{FF1A} Movie"
    );
    assert_eq!(
        sanitize_windows_local_segment("Mission: Impossible"),
        "Mission\u{FF1A} Impossible"
    );
    assert_eq!(sanitize_windows_local_segment("Who?"), "Who\u{FF1F}");
    assert_eq!(sanitize_windows_local_segment("Mr."), "Mr\u{FF0E}");
    assert_eq!(
        sanitize_windows_local_segment("Mr..."),
        "Mr\u{FF0E}\u{FF0E}\u{FF0E}"
    );
    assert_eq!(sanitize_windows_local_segment("Title "), "Title\u{2420}");
    assert_eq!(
        sanitize_windows_local_segment("Title. "),
        "Title\u{FF0E}\u{2420}"
    );
    assert_eq!(
        sanitize_windows_local_segment("Title ."),
        "Title\u{2420}\u{FF0E}"
    );

    let reserved_bases = [
        "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
        "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
    ];
    for base in reserved_bases {
        assert!(is_windows_reserved_device_name(base));
        assert_eq!(sanitize_windows_local_segment(base), format!("_{}", base));

        let lower_ext = format!("{}.mkv", base.to_ascii_lowercase());
        assert!(is_windows_reserved_device_name(&lower_ext));
        assert_eq!(
            sanitize_windows_local_segment(&lower_ext),
            format!("_{}", lower_ext)
        );
    }
    assert_eq!(sanitize_windows_local_segment("NUL.txt"), "_NUL.txt");
    assert_eq!(sanitize_windows_local_segment("lpt1.mkv"), "_lpt1.mkv");
    assert_eq!(sanitize_windows_local_segment("CON .mkv"), "_CON .mkv");
    assert_eq!(sanitize_windows_local_segment("COM0"), "COM0");
    assert_eq!(sanitize_windows_local_segment("COM10"), "COM10");
    assert_eq!(sanitize_windows_local_segment("CONSOLE"), "CONSOLE");

    // Idempotency: sanitizing an already-sanitized segment yields the exact same output.
    for sample in [
        "A: Movie",
        "Mission: Impossible?",
        "Mr.",
        "Title ",
        "CON",
        "NUL.txt",
        "lpt1.mkv",
    ] {
        let once = sanitize_windows_local_segment(sample);
        let twice = sanitize_windows_local_segment(&once);
        assert_eq!(once, twice, "must be idempotent for '{}'", sample);
        assert!(
            segment_needs_windows_sanitize_fallback(&once),
            "fallback detector must flag '{}'",
            once
        );
    }
    assert!(!segment_needs_windows_sanitize_fallback("NormalFolder"));
    assert!(!segment_needs_windows_sanitize_fallback("_NormalFolder"));

    // Platform-dispatched helper leaves Unix/macOS segments unchanged.
    #[cfg(not(windows))]
    {
        assert_eq!(sanitize_local_segment("A: Movie"), "A: Movie");
        assert_eq!(sanitize_local_segment("CON.mkv"), "CON.mkv");
    }
    #[cfg(windows)]
    {
        assert_eq!(sanitize_local_segment("A: Movie"), "A\u{FF1A} Movie");
        assert_eq!(sanitize_local_segment("CON.mkv"), "_CON.mkv");
    }
}

#[test]
fn test_windows_unc_device_prefixes_verbatim_edge_cases_and_multibyte_sanitize() {
    for unc in [
        r"\\?\UNC\nas\share",
        r"\\.\UNC\nas\share",
        "//?/UNC/nas/share",
        "//./UNC/nas/share",
        "//?/unc/nas/share",
    ] {
        assert!(
            has_windows_unc_device_prefix(unc),
            "expected UNC device prefix for {:?}",
            unc
        );
    }
    for non_unc in ["", "short", "中文路径名", r"\\?\C:\Media", "//nas/share"] {
        assert!(
            !has_windows_unc_device_prefix(non_unc),
            "unexpected UNC device prefix for {:?}",
            non_unc
        );
    }

    assert_eq!(
        strip_windows_verbatim_prefix_str(r"\\.\UNC\nas\share"),
        r"\\nas\share"
    );
    assert_eq!(
        strip_windows_verbatim_prefix_str("//./UNC/nas/share"),
        "//nas/share"
    );
    assert_eq!(strip_windows_verbatim_prefix_str(""), "");
    assert_eq!(
        strip_windows_verbatim_prefix_str("/plain/unix/path"),
        "/plain/unix/path"
    );

    // format_windows_io_path_str edge cases: empty, device path, malformed UNC, non-drive verbatim, and root clamping.
    assert!(matches!(format_windows_io_path_str(""), Cow::Borrowed("")));
    assert!(matches!(
        format_windows_io_path_str("//./pipe/strmflow"),
        Cow::Borrowed("//./pipe/strmflow")
    ));
    assert!(matches!(
        format_windows_io_path_str(r"\\?\UNC\onlyserver"),
        Cow::Borrowed(r"\\?\UNC\onlyserver")
    ));
    assert!(matches!(
        format_windows_io_path_str(r"\\onlyserver"),
        Cow::Borrowed(r"\\onlyserver")
    ));
    assert_eq!(
        format_windows_io_path_str(r"\\?\Volume{1234}\a\..\b"),
        r"\\?\Volume{1234}\b"
    );
    assert_eq!(format_windows_io_path_str("//?/C:/"), r"\\?\C:\");
    assert_eq!(format_windows_io_path_str("//?/C:/../../a"), r"\\?\C:\a");

    // canonicalize_clean propagates NotFound for missing paths.
    let tmp = tempfile::tempdir().unwrap();
    let missing = tmp.path().join("definitely_missing_entry");
    assert_eq!(
        canonicalize_clean(&missing).unwrap_err().kind(),
        std::io::ErrorKind::NotFound
    );

    // Multi-byte UTF-8 and short names do not panic or false-positive in reserved device checks.
    for non_reserved in [
        "", "A", "CO", "COM0", "LPT0", "COM10", "LPT10", "中", "中1", "🎬",
    ] {
        assert!(
            !is_windows_reserved_device_name(non_reserved),
            "unexpected reserved device match for {:?}",
            non_reserved
        );
    }
    assert_eq!(
        sanitize_windows_local_rel_path(r"/A: B//Mr.\CON.mkv/"),
        "/A\u{FF1A} B//Mr\u{FF0E}/_CON.mkv/"
    );
}

#[test]
fn test_sanitize_edge_cases_utf8_prefix_boundary_and_exact_utf16_threshold() {
    // Empty, dot-only, space-only, multi-dot reserved, and trailing-space-before-dot reserved names.
    assert_eq!(sanitize_windows_local_segment(""), "");
    assert_eq!(sanitize_windows_local_segment("."), "\u{FF0E}");
    assert_eq!(sanitize_windows_local_segment(".."), "\u{FF0E}\u{FF0E}");
    assert_eq!(
        sanitize_windows_local_segment("   "),
        "\u{2420}\u{2420}\u{2420}"
    );
    assert_eq!(sanitize_windows_local_segment("CON."), "CON\u{FF0E}");
    assert_eq!(sanitize_windows_local_segment("CON "), "CON\u{2420}");
    assert_eq!(sanitize_windows_local_segment("CON.tar.gz"), "_CON.tar.gz");
    assert_eq!(
        sanitize_windows_local_segment("LPT9   .txt"),
        "_LPT9   .txt"
    );
    assert_eq!(sanitize_windows_local_rel_path(""), "");

    // Fallback detector triggers for every mapped character and reserved prefix, and stays false otherwise.
    for flagged in [
        "a\u{FF1A}b",
        "a\u{FF0A}b",
        "a\u{FF1F}b",
        "a\u{FF02}b",
        "a\u{FF1C}b",
        "a\u{FF1E}b",
        "a\u{FF5C}b",
        "a\u{FF0E}",
        "a\u{2420}",
        "_con",
        "_lpt9.mkv",
    ] {
        assert!(
            segment_needs_windows_sanitize_fallback(flagged),
            "expected fallback for {:?}",
            flagged
        );
    }
    for unflagged in ["", "_", "_COM0", "_CONSOLE", "_LPT10", "plain.mkv"] {
        assert!(
            !segment_needs_windows_sanitize_fallback(unflagged),
            "unexpected fallback for {:?}",
            unflagged
        );
    }

    // Exact 8-byte UNC prefixes and multi-byte UTF-8 straddling byte index 8 never panic.
    for exact_unc in [r"\\?\UNC\", r"\\.\UNC\", "//?/UNC/", "//./UNC/"] {
        assert!(has_windows_unc_device_prefix(exact_unc));
    }
    let multibyte_at_8 = r"\\?\中文路径";
    assert!(!has_windows_unc_device_prefix(multibyte_at_8));
    assert_eq!(
        strip_windows_verbatim_prefix_str(multibyte_at_8),
        "中文路径"
    );

    // Exact UTF-16 threshold boundary (239 stays Borrowed, 240 becomes Owned) including surrogate pairs.
    let drive_prefix = r"C:\";
    let drive_239 = format!(
        "{}{}",
        drive_prefix,
        "a".repeat(WINDOWS_LONG_PATH_THRESHOLD_UTF16 - 1 - drive_prefix.len())
    );
    assert_eq!(
        drive_239.encode_utf16().count(),
        WINDOWS_LONG_PATH_THRESHOLD_UTF16 - 1
    );
    assert!(matches!(
        format_windows_io_path_str(&drive_239),
        Cow::Borrowed(_)
    ));

    let drive_240 = format!("{}a", drive_239);
    assert_eq!(
        drive_240.encode_utf16().count(),
        WINDOWS_LONG_PATH_THRESHOLD_UTF16
    );
    assert_eq!(
        format_windows_io_path_str(&drive_240),
        format!(r"\\?\{}", drive_240)
    );

    // Emoji occupies 2 UTF-16 code units, pushing a 238-unit path to exactly 240.
    let drive_238 = format!(
        "{}{}",
        drive_prefix,
        "a".repeat(WINDOWS_LONG_PATH_THRESHOLD_UTF16 - 2 - drive_prefix.len())
    );
    let drive_surrogate_240 = format!("{}🎬", drive_238);
    assert_eq!(
        drive_surrogate_240.encode_utf16().count(),
        WINDOWS_LONG_PATH_THRESHOLD_UTF16
    );
    assert!(matches!(
        format_windows_io_path_str(&drive_surrogate_240),
        Cow::Owned(_)
    ));

    // Canonical verbatim UNC stays Borrowed, and `..` traversal clamps at share root.
    let canon_unc = r"\\?\UNC\nas\share\dir\file.strm";
    assert!(matches!(
        format_windows_io_path_str(canon_unc),
        Cow::Borrowed(s) if s == canon_unc
    ));
    assert_eq!(
        format_windows_io_path_str("//?/UNC/nas/share/../../a/./b"),
        r"\\?\UNC\nas\share\a\b"
    );
    assert_eq!(
        format_windows_io_path_str("//?/UNC/nas/share"),
        r"\\?\UNC\nas\share"
    );
}

#[test]
fn test_sanitize_windows_local_segment_maps_ascii_control_chars_idempotently() {
    let sanitized = sanitize_windows_local_segment("Ep\t01\nPart\x00A\x1f");
    assert_eq!(sanitized, "Ep\u{2409}01\u{240A}Part\u{2400}A\u{241F}");
    assert_eq!(sanitize_windows_local_segment(&sanitized), sanitized);
    assert!(segment_needs_windows_sanitize_fallback(&sanitized));
    assert!(!sanitized.chars().any(|c| c.is_control()));
}
