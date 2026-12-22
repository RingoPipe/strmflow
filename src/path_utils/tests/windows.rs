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
