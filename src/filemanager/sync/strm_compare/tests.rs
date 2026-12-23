use super::scan::scan_orphan_local_strms;
use crate::path_utils::{PathLookupMode, PathLookupSet};
use std::collections::HashSet;
use std::sync::atomic::AtomicBool;

#[test]
fn test_scan_orphan_local_strms_case_modes_and_display_preservation() {
    let tmp = tempfile::tempdir().unwrap();
    let strm_root = crate::path_utils::canonicalize_clean(tmp.path()).unwrap();
    let show_dir = strm_root.join("movies").join("sci-fi");
    std::fs::create_dir_all(&show_dir).unwrap();

    let live_strm = show_dir.join("Dune.strm");
    let trailing_strm = show_dir.join("Arrival.strm");
    let orphan_strm = show_dir.join("TrueOrphan_DisplayCase.strm");
    std::fs::write(&live_strm, b"/mnt/Dune.mkv").unwrap();
    std::fs::write(&trailing_strm, b"/mnt/Arrival.mkv").unwrap();
    std::fs::write(&orphan_strm, b"/mnt/TrueOrphan.mkv").unwrap();

    let allowed_roots = vec![strm_root.clone()];
    let cancel = AtomicBool::new(false);

    // Windows mode matches case mismatches, verbatim-prefixed keys, and trailing dots/spaces.
    let mut win_expected = PathLookupSet::with_mode(PathLookupMode::WindowsCaseInsensitive);
    win_expected.insert(r"\\?\Movies\Sci-Fi\dune.strm");
    win_expected.insert("Movies. /Sci-Fi/arrival.strm ");
    let win_orphans =
        scan_orphan_local_strms(&strm_root, None, &allowed_roots, &win_expected, &cancel).unwrap();
    assert_eq!(win_orphans.len(), 1);
    assert_eq!(
        win_orphans[0].rel_path,
        "movies/sci-fi/TrueOrphan_DisplayCase.strm"
    );
    assert_eq!(
        win_orphans[0].local_path,
        orphan_strm.to_string_lossy().replace('\\', "/")
    );

    // macOS mode matches case mismatches and verbatim prefixes, but not trailing dots/spaces.
    let mut mac_expected = PathLookupSet::with_mode(PathLookupMode::CaseInsensitive);
    mac_expected.insert("Movies/Sci-Fi/dune.strm");
    mac_expected.insert("Movies. /Sci-Fi/arrival.strm ");
    let mac_orphans =
        scan_orphan_local_strms(&strm_root, None, &allowed_roots, &mac_expected, &cancel).unwrap();
    let mac_rel_paths: HashSet<&str> = mac_orphans.iter().map(|i| i.rel_path.as_str()).collect();
    assert_eq!(
        mac_rel_paths,
        [
            "movies/sci-fi/Arrival.strm",
            "movies/sci-fi/TrueOrphan_DisplayCase.strm",
        ]
        .into_iter()
        .collect()
    );

    // Linux/Unix mode keeps strict case sensitivity so case-mismatched paths are reported.
    let mut unix_expected = PathLookupSet::with_mode(PathLookupMode::CaseSensitive);
    unix_expected.insert("Movies/Sci-Fi/dune.strm");
    unix_expected.insert("Movies. /Sci-Fi/arrival.strm ");
    let unix_orphans =
        scan_orphan_local_strms(&strm_root, None, &allowed_roots, &unix_expected, &cancel).unwrap();
    assert_eq!(unix_orphans.len(), 3);
}
