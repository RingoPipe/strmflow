use super::super::atomic_io::non_empty_parent;
use super::super::*;
use std::path::Path;

#[test]
fn test_non_empty_parent_and_unique_sibling_tmp_path_for_bare_relative_path() {
    let bare = Path::new("foo.strm");
    assert_eq!(non_empty_parent(bare), None);
    let tmp = unique_sibling_tmp_path(bare);
    assert_eq!(tmp.parent(), Some(Path::new(".")));
    let name = tmp.file_name().unwrap().to_string_lossy();
    assert!(name.starts_with(ATOMIC_TMP_FILE_PREFIX));
    assert!(name.ends_with(ATOMIC_TMP_FILE_SUFFIX));
    assert_eq!(name.len(), 19, "compact temp filename must be 19 chars");
}

#[cfg(windows)]
#[test]
fn test_windows_long_path_atomic_write_copy_and_canonicalize() {
    let dir = tempfile::tempdir().unwrap();
    let mut deep = dir.path().to_path_buf();
    for i in 0..6 {
        deep.push(format!("segment_{}_{}", i, "x".repeat(42)));
    }
    let target = deep.join("episode_long_path_test.nfo");
    assert!(
        target.to_string_lossy().encode_utf16().count() > 260,
        "target path must exceed MAX_PATH: {}",
        target.display()
    );

    atomic_write_file(&target, b"<nfo>long-path</nfo>").unwrap();
    assert_eq!(
        std::fs::read(to_windows_io_path(&target)).unwrap(),
        b"<nfo>long-path</nfo>"
    );

    let canon = canonicalize_clean(&target).unwrap();
    assert!(!canon.to_string_lossy().starts_with(r"\\?\"));

    let copied = deep.join("episode_long_path_copy.nfo");
    atomic_copy_file(&target, &copied, None).unwrap();
    assert_eq!(
        std::fs::read(to_windows_io_path(&copied)).unwrap(),
        b"<nfo>long-path</nfo>"
    );
}

#[test]
fn test_atomic_write_file_synced_writes_and_replaces_cleanly() {
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("nested").join("journal.json");

    atomic_write_file_synced(&target, b"{\"v\":1}").unwrap();
    assert_eq!(std::fs::read(&target).unwrap(), b"{\"v\":1}");

    atomic_write_file_synced(&target, b"{\"v\":2}").unwrap();
    assert_eq!(std::fs::read(&target).unwrap(), b"{\"v\":2}");

    let leftovers: Vec<_> = std::fs::read_dir(target.parent().unwrap())
        .unwrap()
        .flatten()
        .filter(|e| {
            e.file_name()
                .to_string_lossy()
                .starts_with(ATOMIC_TMP_FILE_PREFIX)
        })
        .collect();
    assert!(leftovers.is_empty());
}

#[cfg(unix)]
#[test]
fn test_create_dir_all_and_atomic_io_inherit_ancestor_unix_permissions() {
    use std::os::unix::fs::{lchown, MetadataExt, PermissionsExt};

    let tmp = tempfile::tempdir().unwrap();
    let library_777 = tmp.path().join("Anime777");
    std::fs::create_dir(&library_777).unwrap();
    std::fs::set_permissions(&library_777, std::fs::Permissions::from_mode(0o777)).unwrap();

    let nested_season = library_777.join("ShowA").join("Season 4");
    create_dir_all_inheriting_perms(&nested_season).unwrap();
    assert_eq!(
        std::fs::metadata(library_777.join("ShowA"))
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o777
    );
    assert_eq!(
        std::fs::metadata(&nested_season)
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o777
    );

    let strm = nested_season.join("Ep01.strm");
    atomic_write_file(&strm, b"/Y/Anime/ShowA/Season 4/Ep01.mkv").unwrap();
    assert_eq!(
        std::fs::metadata(&strm).unwrap().permissions().mode() & 0o777,
        0o666
    );

    let copied = nested_season.join("Ep01.nfo");
    atomic_copy_file(&strm, &copied, None).unwrap();
    assert_eq!(
        std::fs::metadata(&copied).unwrap().permissions().mode() & 0o777,
        0o666
    );

    let no_clobber = nested_season.join("Ep01-thumb.jpg");
    atomic_copy_file_no_clobber(&strm, &no_clobber).unwrap();
    assert_eq!(
        std::fs::metadata(&no_clobber).unwrap().permissions().mode() & 0o777,
        0o666
    );

    let library_2775 = tmp.path().join("Movies2775");
    std::fs::create_dir(&library_2775).unwrap();
    std::fs::set_permissions(&library_2775, std::fs::Permissions::from_mode(0o2775)).unwrap();

    let movie_dir = library_2775.join("Dune (2021)");
    create_dir_all_inheriting_perms(&movie_dir).unwrap();
    let movie_mode = std::fs::metadata(&movie_dir).unwrap().permissions().mode();
    assert_eq!(movie_mode & 0o777, 0o775);
    assert_eq!(movie_mode & 0o2000, 0o2000);

    let movie_strm = movie_dir.join("Dune.strm");
    atomic_write_file(&movie_strm, b"/Y/Movies/Dune.mkv").unwrap();
    assert_eq!(
        std::fs::metadata(&movie_strm).unwrap().permissions().mode() & 0o777,
        0o664
    );

    // When running as root (e.g. Docker PUID=0), newly created dirs and files also inherit
    // a non-root ancestor's uid:gid so media servers like Emby keep full write access.
    if std::fs::metadata(&library_777).unwrap().uid() == 0 {
        let emby_root = tmp.path().join("EmbyOwned");
        std::fs::create_dir(&emby_root).unwrap();
        lchown(&emby_root, Some(999), Some(996)).unwrap();
        std::fs::set_permissions(&emby_root, std::fs::Permissions::from_mode(0o755)).unwrap();

        let child_file = emby_root
            .join("NewShow")
            .join("Season 1")
            .join("S01E01.strm");
        atomic_write_file(&child_file, b"/Y/NewShow/S01E01.mkv").unwrap();

        let show_meta = std::fs::metadata(emby_root.join("NewShow")).unwrap();
        assert_eq!((show_meta.uid(), show_meta.gid()), (999, 996));
        let season_meta = std::fs::metadata(child_file.parent().unwrap()).unwrap();
        assert_eq!((season_meta.uid(), season_meta.gid()), (999, 996));
        let file_meta = std::fs::metadata(&child_file).unwrap();
        assert_eq!((file_meta.uid(), file_meta.gid()), (999, 996));
    }
}
