use super::helpers::{read_strm_first_line, MAX_STRM_PREVIEW_BYTES};
use super::list::list_local_directory_blocking;
use super::search::search_local_files_blocking;
use crate::filemanager::blocking::is_blocking_fs_timeout_error;
use crate::filemanager::security::canonicalize_clean;
use std::sync::atomic::AtomicBool;

#[test]
fn test_read_strm_first_line_normal_and_bounded() {
    let tmp = tempfile::tempdir().unwrap();

    let normal = tmp.path().join("normal.strm");
    std::fs::write(&normal, "  https://example.com/movie.mkv  \nsecond-line\n").unwrap();
    assert_eq!(
        read_strm_first_line(&normal).as_deref(),
        Some("https://example.com/movie.mkv")
    );

    let crlf = tmp.path().join("crlf.strm");
    std::fs::write(&crlf, "https://example.com/ep01.mkv\r\nignored\r\n").unwrap();
    assert_eq!(
        read_strm_first_line(&crlf).as_deref(),
        Some("https://example.com/ep01.mkv")
    );

    let empty = tmp.path().join("empty.strm");
    std::fs::write(&empty, "").unwrap();
    assert_eq!(read_strm_first_line(&empty), None);

    let blank_first = tmp.path().join("blank_first.strm");
    std::fs::write(&blank_first, "   \nhttps://example.com/second.mkv\n").unwrap();
    assert_eq!(read_strm_first_line(&blank_first), None);

    // Multi-megabyte file without newline must be capped at MAX_STRM_PREVIEW_BYTES
    let huge = tmp.path().join("huge.strm");
    let huge_payload = "a".repeat(2 * 1024 * 1024);
    std::fs::write(&huge, &huge_payload).unwrap();
    let bounded = read_strm_first_line(&huge).unwrap();
    assert_eq!(bounded.len(), MAX_STRM_PREVIEW_BYTES as usize);
    assert!(bounded.bytes().all(|b| b == b'a'));

    // Multi-byte UTF-8 sequence split at the 4 KiB boundary still returns a valid prefix
    let utf8_split = tmp.path().join("utf8_split.strm");
    let mut utf8_payload = "x".repeat(MAX_STRM_PREVIEW_BYTES as usize - 1);
    utf8_payload.push_str("电影测试");
    std::fs::write(&utf8_split, &utf8_payload).unwrap();
    let split_res = read_strm_first_line(&utf8_split).unwrap();
    assert_eq!(split_res.len(), MAX_STRM_PREVIEW_BYTES as usize - 1);

    let invalid_utf8 = tmp.path().join("binary.strm");
    std::fs::write(&invalid_utf8, [0xff, 0xfe, 0x00, 0x01]).unwrap();
    assert_eq!(read_strm_first_line(&invalid_utf8), None);
}

#[test]
fn test_list_and_search_exclude_nested_data_dir_and_bad_symlinks() {
    let tmp = tempfile::tempdir().unwrap();
    let allowed_root = tmp.path().join("allowed");
    let nested_data_dir = allowed_root.join("data_internal");
    let outside_dir = tmp.path().join("outside");
    let z_dir = allowed_root.join("ZDir");
    let a_dir = allowed_root.join("aDir");
    std::fs::create_dir_all(&nested_data_dir).unwrap();
    std::fs::create_dir_all(&outside_dir).unwrap();
    std::fs::create_dir_all(&z_dir).unwrap();
    std::fs::create_dir_all(&a_dir).unwrap();

    let alpha_file = allowed_root.join("alpha.mkv");
    let beta_file = allowed_root.join("Beta.mkv");
    let clip_strm = allowed_root.join("clip.strm");
    let nested_db_file = nested_data_dir.join("secret_db.txt");
    let outside_secret = outside_dir.join("outside_secret.mkv");

    std::fs::write(&alpha_file, "video-a").unwrap();
    std::fs::write(&beta_file, "video-b").unwrap();
    std::fs::write(&clip_strm, "https://example.com/clip.mkv\nextra\n").unwrap();
    std::fs::write(&nested_db_file, "internal-db").unwrap();
    std::fs::write(&outside_secret, "top-secret").unwrap();

    #[cfg(unix)]
    {
        use std::os::unix::fs::symlink;

        symlink(&alpha_file, allowed_root.join("good_link.mkv")).unwrap();
        symlink(&outside_secret, allowed_root.join("escape_link.mkv")).unwrap();
        symlink(
            outside_dir.join("nonexistent.mkv"),
            allowed_root.join("dangling_link.mkv"),
        )
        .unwrap();
        symlink(&nested_db_file, allowed_root.join("data_link.txt")).unwrap();
    }

    let canon_allowed = canonicalize_clean(&allowed_root).unwrap();
    let allowed_roots = vec![canon_allowed.clone()];

    let no_cancel = AtomicBool::new(false);
    let list_resp = list_local_directory_blocking(
        Some(&nested_data_dir),
        &allowed_root.to_string_lossy(),
        allowed_roots.clone(),
        &no_cancel,
    )
    .unwrap();

    let names: Vec<&str> = list_resp.entries.iter().map(|e| e.name.as_str()).collect();
    assert!(!names.contains(&"data_internal"));
    assert!(!names.contains(&"escape_link.mkv"));
    assert!(!names.contains(&"dangling_link.mkv"));
    assert!(!names.contains(&"data_link.txt"));

    // Directories sorted case-insensitively before files
    assert_eq!(&names[..2], &["aDir", "ZDir"]);
    assert!(names.contains(&"alpha.mkv"));
    assert!(names.contains(&"Beta.mkv"));
    assert!(names.contains(&"clip.strm"));
    #[cfg(unix)]
    assert!(names.contains(&"good_link.mkv"));

    let strm_entry = list_resp
        .entries
        .iter()
        .find(|e| e.name == "clip.strm")
        .unwrap();
    assert_eq!(
        strm_entry.strm_target.as_deref(),
        Some("https://example.com/clip.mkv")
    );

    // Search must prune nested data_dir and exclude escaping/dangling/data symlinks
    let secret_search = search_local_files_blocking(
        Some(&nested_data_dir),
        &allowed_root.to_string_lossy(),
        "secret".to_string(),
        "all",
        50,
        allowed_roots.clone(),
        &no_cancel,
    )
    .unwrap();
    assert!(secret_search.entries.is_empty());

    let data_search = search_local_files_blocking(
        Some(&nested_data_dir),
        &allowed_root.to_string_lossy(),
        "data".to_string(),
        "all",
        50,
        allowed_roots.clone(),
        &no_cancel,
    )
    .unwrap();
    assert!(data_search.entries.is_empty());

    #[cfg(unix)]
    {
        let link_search = search_local_files_blocking(
            Some(&nested_data_dir),
            &allowed_root.to_string_lossy(),
            "link".to_string(),
            "all",
            50,
            allowed_roots.clone(),
            &no_cancel,
        )
        .unwrap();
        let link_names: Vec<&str> = link_search
            .entries
            .iter()
            .map(|e| e.name.as_str())
            .collect();
        assert_eq!(link_names, vec!["good_link.mkv"]);
    }

    // Kind filter runs before returning results
    let video_search = search_local_files_blocking(
        Some(&nested_data_dir),
        &allowed_root.to_string_lossy(),
        "alpha".to_string(),
        "video",
        50,
        allowed_roots.clone(),
        &no_cancel,
    )
    .unwrap();
    assert_eq!(video_search.entries.len(), 1);
    assert_eq!(video_search.entries[0].name, "alpha.mkv");

    let dir_search = search_local_files_blocking(
        Some(&nested_data_dir),
        &allowed_root.to_string_lossy(),
        "alpha".to_string(),
        "dir",
        50,
        allowed_roots.clone(),
        &no_cancel,
    )
    .unwrap();
    assert!(dir_search.entries.is_empty());

    let cancelled = AtomicBool::new(true);
    let cancel_err = search_local_files_blocking(
        Some(&nested_data_dir),
        &allowed_root.to_string_lossy(),
        "alpha".to_string(),
        "all",
        50,
        allowed_roots,
        &cancelled,
    )
    .unwrap_err();
    assert!(
        is_blocking_fs_timeout_error(&cancel_err.to_string()),
        "expected timeout cancellation error, got: {}",
        cancel_err
    );
}

#[test]
fn test_list_local_directory_blocking_aborts_when_cancelled() {
    let tmp = tempfile::tempdir().unwrap();
    let allowed_root = tmp.path().join("media");
    std::fs::create_dir_all(&allowed_root).unwrap();
    std::fs::write(allowed_root.join("alpha.mkv"), b"video").unwrap();

    let canon_allowed = canonicalize_clean(&allowed_root).unwrap();
    let cancelled = AtomicBool::new(true);
    let err = list_local_directory_blocking(
        None,
        &allowed_root.to_string_lossy(),
        vec![canon_allowed],
        &cancelled,
    )
    .unwrap_err();
    assert!(
        is_blocking_fs_timeout_error(&err.to_string()),
        "expected timeout cancellation error, got: {}",
        err
    );
}

#[test]
fn test_build_local_breadcrumbs_posix_and_relative_paths() {
    use super::helpers::build_local_breadcrumbs;
    use std::path::Path;

    let root_crumbs = build_local_breadcrumbs(Path::new("/"));
    assert_eq!(root_crumbs.len(), 1);
    assert_eq!(root_crumbs[0].path, "/");

    let nested = build_local_breadcrumbs(Path::new("/Media/Movies/SciFi"));
    assert_eq!(nested.len(), 4);
    assert_eq!(nested[0].path, "/");
    assert_eq!(nested[1].path, "/Media");
    assert_eq!(nested[2].name, "Movies");
    assert_eq!(nested[3].path, "/Media/Movies/SciFi");

    let rel = build_local_breadcrumbs(Path::new("movies/anime"));
    assert_eq!(rel.len(), 2);
    assert_eq!(rel[0].path, "movies/");
    assert_eq!(rel[1].path, "movies/anime");
}

#[test]
fn test_list_local_directory_blocking_empty_path_fallback_and_non_dir_rejection() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("media");
    std::fs::create_dir_all(&root).unwrap();
    let file_path = root.join("clip.mkv");
    std::fs::write(&file_path, b"video").unwrap();

    let canon_root = canonicalize_clean(&root).unwrap();
    let no_cancel = AtomicBool::new(false);

    let no_roots_err = list_local_directory_blocking(None, "", vec![], &no_cancel).unwrap_err();
    assert!(
        crate::filemanager::security::is_access_denied_error(&no_roots_err.to_string()),
        "expected access denied for empty roots, got: {}",
        no_roots_err
    );

    let fallback =
        list_local_directory_blocking(None, "", vec![canon_root.clone()], &no_cancel).unwrap();
    assert_eq!(fallback.medium, "local");
    assert_eq!(fallback.source, "local");
    if !std::path::Path::new("/Media").exists() {
        assert_eq!(fallback.entries.len(), 1);
        assert_eq!(fallback.entries[0].name, "clip.mkv");
    }

    let file_err = list_local_directory_blocking(
        None,
        &file_path.to_string_lossy(),
        vec![canon_root],
        &no_cancel,
    )
    .unwrap_err();
    assert!(file_err.to_string().contains("不是目录"));
}

#[test]
fn test_search_local_files_blocking_kind_filters_limit_truncation_and_non_dir() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("search_root");
    let sub_dir = root.join("match_dir");
    std::fs::create_dir_all(&sub_dir).unwrap();
    std::fs::write(sub_dir.join("match_movie.mkv"), b"vid").unwrap();
    std::fs::write(sub_dir.join("match_stream.strm"), b"/mnt/movie.mkv").unwrap();
    std::fs::write(
        sub_dir.join("match_sub.srt"),
        b"1\n00:00:00,000 --> 00:00:01,000\nhi\n",
    )
    .unwrap();
    std::fs::write(sub_dir.join("match_poster.jpg"), b"jpg").unwrap();
    std::fs::write(sub_dir.join("match_info.nfo"), b"<movie/>").unwrap();

    let canon_root = canonicalize_clean(&root).unwrap();
    let roots = vec![canon_root];
    let no_cancel = AtomicBool::new(false);
    let root_s = root.to_string_lossy().to_string();

    for (kind, expected_name) in [
        ("dir", "match_dir"),
        ("video", "match_movie.mkv"),
        ("strm", "match_stream.strm"),
        ("subtitle", "match_sub.srt"),
        ("image", "match_poster.jpg"),
        ("meta", "match_info.nfo"),
    ] {
        let resp = search_local_files_blocking(
            None,
            &root_s,
            "match_".to_string(),
            kind,
            50,
            roots.clone(),
            &no_cancel,
        )
        .unwrap();
        assert_eq!(
            resp.entries.len(),
            1,
            "kind={} expected 1 match, got {:?}",
            kind,
            resp.entries
        );
        assert_eq!(resp.entries[0].name, expected_name);
        assert!(!resp.truncated);
    }

    let limited = search_local_files_blocking(
        None,
        &root_s,
        "match_".to_string(),
        "all",
        2,
        roots.clone(),
        &no_cancel,
    )
    .unwrap();
    assert_eq!(limited.entries.len(), 2);
    assert!(limited.truncated);

    let file_err = search_local_files_blocking(
        None,
        &sub_dir.join("match_movie.mkv").to_string_lossy(),
        "match_".to_string(),
        "all",
        10,
        roots,
        &no_cancel,
    )
    .unwrap_err();
    assert!(file_err.to_string().contains("不是目录"));
}

#[test]
fn test_list_local_directory_blocking_empty_and_large_sorted_listings() {
    let tmp = tempfile::tempdir().unwrap();
    let empty_dir = tmp.path().join("empty");
    let large_dir = tmp.path().join("large");
    std::fs::create_dir_all(&empty_dir).unwrap();
    std::fs::create_dir_all(&large_dir).unwrap();

    let canon_root = crate::filemanager::security::canonicalize_clean(tmp.path()).unwrap();
    let roots = vec![canon_root];
    let no_cancel = AtomicBool::new(false);

    let empty_resp = list_local_directory_blocking(
        None,
        &empty_dir.to_string_lossy(),
        roots.clone(),
        &no_cancel,
    )
    .unwrap();
    assert!(empty_resp.entries.is_empty());
    assert!(!empty_resp.breadcrumbs.is_empty());

    for idx in 0..120 {
        std::fs::create_dir_all(large_dir.join(format!("Dir_{idx:03}"))).unwrap();
        std::fs::write(large_dir.join(format!("file_{idx:03}.mkv")), b"x").unwrap();
    }
    std::fs::create_dir_all(large_dir.join("alpha_dir")).unwrap();
    std::fs::write(large_dir.join("Alpha_file.strm"), b"https://example.com/a").unwrap();

    let large_resp =
        list_local_directory_blocking(None, &large_dir.to_string_lossy(), roots, &no_cancel)
            .unwrap();
    assert_eq!(large_resp.entries.len(), 242);

    let first_file_idx = large_resp
        .entries
        .iter()
        .position(|e| !e.is_dir)
        .expect("should contain files");
    assert_eq!(first_file_idx, 121);
    assert!(large_resp.entries[..first_file_idx]
        .iter()
        .all(|e| e.is_dir));
    assert!(large_resp.entries[first_file_idx..]
        .iter()
        .all(|e| !e.is_dir));
    assert_eq!(large_resp.entries[0].name, "alpha_dir");
    assert_eq!(large_resp.entries[first_file_idx].name, "Alpha_file.strm");
    assert_eq!(
        large_resp.entries[first_file_idx].strm_target.as_deref(),
        Some("https://example.com/a")
    );
}

#[tokio::test]
async fn test_collect_local_storage_media_preserves_windows_drive_root_and_deduplicates() {
    use super::media::collect_local_storage_media;
    use crate::db::Database;
    use crate::engine::SyncCoordinator;
    use crate::gdrive::GoogleDriveHub;
    use crate::integrations::IntegrationDispatcher;
    use crate::models::{AppConfig, FileManagerRoot};

    let tmp = tempfile::tempdir().unwrap();
    let db = Database::open(&tmp.path().join("media_test.db")).unwrap();
    let coord = SyncCoordinator::new(
        db,
        GoogleDriveHub::new("", 4.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    )
    .with_disk_logging_disabled();

    let cfg = AppConfig {
        file_manager_roots: vec![
            FileManagerRoot {
                id: "win-root".into(),
                name: "WinRoot".into(),
                path: r"C:\".into(),
            },
            FileManagerRoot {
                id: "win-root-dup".into(),
                name: "WinRootDup".into(),
                path: r"C:\\\".into(),
            },
            FileManagerRoot {
                id: "posix-sub".into(),
                name: "PosixSub".into(),
                path: "/srv/media///".into(),
            },
        ],
        ..Default::default()
    };

    let media = collect_local_storage_media(&coord, cfg, Vec::new())
        .await
        .unwrap();
    let win_items: Vec<_> = media
        .iter()
        .filter(|m| m.id.starts_with("win-root"))
        .collect();
    assert_eq!(win_items.len(), 1);
    assert_eq!(win_items[0].root_path, r"C:\");

    let posix_item = media.iter().find(|m| m.id == "posix-sub").unwrap();
    assert_eq!(posix_item.root_path, "/srv/media");
}
