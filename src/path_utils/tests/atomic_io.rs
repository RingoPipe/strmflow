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

#[test]
fn test_atomic_write_copy_and_replace_error_and_cancellation_paths() {
    let dir = tempfile::tempdir().unwrap();

    // Empty write and overwrite succeed cleanly.
    let empty_target = dir.path().join("empty.strm");
    atomic_write_file(&empty_target, b"").unwrap();
    assert_eq!(std::fs::read(&empty_target).unwrap(), b"");
    atomic_write_file(&empty_target, b"updated").unwrap();
    assert_eq!(std::fs::read(&empty_target).unwrap(), b"updated");

    // Writing over an existing directory fails and cleans up sibling temp files.
    let dir_target = dir.path().join("existing_dir");
    std::fs::create_dir(&dir_target).unwrap();
    assert!(atomic_write_file(&dir_target, b"payload").is_err());
    let leftovers: Vec<_> = std::fs::read_dir(dir.path())
        .unwrap()
        .flatten()
        .filter(|e| {
            e.file_name()
                .to_string_lossy()
                .starts_with(ATOMIC_TMP_FILE_PREFIX)
        })
        .collect();
    assert!(leftovers.is_empty());

    // Multi-chunk atomic_copy_file copies full payload and overwrites existing destination.
    let src = dir.path().join("large.bin");
    let payload: Vec<u8> = (0..(ATOMIC_COPY_CHUNK_BYTES + 1234))
        .map(|i| (i % 251) as u8)
        .collect();
    std::fs::write(&src, &payload).unwrap();

    let dst = dir.path().join("sub").join("copied.bin");
    atomic_copy_file(&src, &dst, None).unwrap();
    assert_eq!(std::fs::read(&dst).unwrap(), payload);

    // Pre-cancelled JobControl aborts before touching disk.
    let ctrl = crate::job_control::JobControl::new();
    ctrl.cancel();
    let cancelled_dst = dir.path().join("cancelled.bin");
    let cancel_err = atomic_copy_file(&src, &cancelled_dst, Some(&ctrl))
        .unwrap_err()
        .to_string();
    assert!(cancel_err.contains("任务已取消"));
    assert!(!cancelled_dst.exists());

    // Missing source returns error without leaving temp files.
    let missing_src = dir.path().join("does_not_exist.bin");
    assert!(atomic_copy_file(&missing_src, &dir.path().join("out.bin"), None).is_err());

    // replace_file_atomically error paths.
    assert!(replace_file_atomically(&missing_src, &empty_target).is_err());
    let staged = dir.path().join("staged.tmp");
    std::fs::write(&staged, b"staged-data").unwrap();
    assert!(replace_file_atomically(&staged, &dir_target).is_err());
    replace_file_atomically(&staged, &empty_target).unwrap();
    assert_eq!(std::fs::read(&empty_target).unwrap(), b"staged-data");
}

#[test]
fn test_atomic_copy_no_clobber_and_cancellable_edge_cases() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("multi_chunk.bin");
    let payload: Vec<u8> = (0..(ATOMIC_COPY_CHUNK_BYTES * 2 + 17))
        .map(|i| (i % 199) as u8)
        .collect();
    std::fs::write(&src, &payload).unwrap();

    // Existing destination file is never overwritten.
    let existing = dir.path().join("existing.bin");
    std::fs::write(&existing, b"original").unwrap();
    let err = atomic_copy_file_no_clobber(&src, &existing).unwrap_err();
    assert_eq!(err.kind(), std::io::ErrorKind::AlreadyExists);
    assert_eq!(std::fs::read(&existing).unwrap(), b"original");

    // Existing dangling symlink at destination is rejected without following.
    #[cfg(unix)]
    {
        let dangling = dir.path().join("dangling.bin");
        std::os::unix::fs::symlink(dir.path().join("missing_target"), &dangling).unwrap();
        let sym_err = atomic_copy_file_no_clobber(&src, &dangling).unwrap_err();
        assert_eq!(sym_err.kind(), std::io::ErrorKind::AlreadyExists);
    }

    // Immediate cancellation before copy starts.
    let pre_cancel_dst = dir.path().join("pre_cancel.bin");
    let pre_err =
        atomic_copy_file_no_clobber_cancellable(&src, &pre_cancel_dst, || true).unwrap_err();
    assert_eq!(pre_err.kind(), std::io::ErrorKind::Interrupted);
    assert!(!pre_cancel_dst.exists());

    // Mid-copy cancellation on the second chunk cleans up temp file.
    let mid_cancel_dst = dir.path().join("mid_cancel.bin");
    let mut checks = 0usize;
    let mid_err = atomic_copy_file_no_clobber_cancellable(&src, &mid_cancel_dst, || {
        checks += 1;
        checks >= 3
    })
    .unwrap_err();
    assert_eq!(mid_err.kind(), std::io::ErrorKind::Interrupted);
    assert!(!mid_cancel_dst.exists());

    // Post-read, pre-promote cancellation cleans up temp file.
    let small_src = dir.path().join("small.bin");
    std::fs::write(&small_src, b"hello").unwrap();
    let post_cancel_dst = dir.path().join("post_cancel.bin");
    let mut small_checks = 0usize;
    let post_err = atomic_copy_file_no_clobber_cancellable(&small_src, &post_cancel_dst, || {
        small_checks += 1;
        small_checks >= 4
    })
    .unwrap_err();
    assert_eq!(post_err.kind(), std::io::ErrorKind::Interrupted);
    assert!(!post_cancel_dst.exists());

    let leftovers: Vec<_> = std::fs::read_dir(dir.path())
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

#[tokio::test]
async fn test_perms_helpers_empty_existing_blocker_and_async_wrapper() {
    let dir = tempfile::tempdir().unwrap();

    // Empty path and already-existing directory are no-op successes.
    create_dir_all_inheriting_perms(Path::new("")).unwrap();
    create_dir_all_inheriting_perms(dir.path()).unwrap();

    // Regular file blocking directory creation returns an error.
    let blocker = dir.path().join("blocker_file");
    std::fs::write(&blocker, b"x").unwrap();
    assert!(create_dir_all_inheriting_perms(&blocker).is_err());
    assert!(create_dir_all_inheriting_perms(&blocker.join("child")).is_err());

    // Async directory creation wrapper creates nested directories cleanly.
    let async_dir = dir.path().join("async_a").join("async_b");
    create_dir_all_inheriting_perms_async(&async_dir)
        .await
        .unwrap();
    assert!(async_dir.is_dir());

    // sync_file_path_perms_from_parent and sync_dir_perms_from_parent handle missing/mismatched paths safely.
    let missing = dir.path().join("missing");
    sync_dir_perms_from_parent(&missing, dir.path());
    sync_dir_perms_from_parent(&blocker, dir.path());
    sync_file_path_perms_from_parent(&missing, dir.path());
    sync_file_path_perms_from_parent(&async_dir, dir.path());

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;

        let parent_775 = dir.path().join("p775");
        std::fs::create_dir(&parent_775).unwrap();
        std::fs::set_permissions(&parent_775, std::fs::Permissions::from_mode(0o775)).unwrap();

        let staged_file = parent_775.join("staged.txt");
        std::fs::write(&staged_file, b"ok").unwrap();
        std::fs::set_permissions(&staged_file, std::fs::Permissions::from_mode(0o600)).unwrap();
        sync_file_path_perms_from_parent(&staged_file, &parent_775);
        assert_eq!(
            std::fs::metadata(&staged_file)
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o664
        );

        let sym_file = parent_775.join("sym_staged.txt");
        std::os::unix::fs::symlink(&staged_file, &sym_file).unwrap();
        sync_file_path_perms_from_parent(&sym_file, &parent_775);
        sync_dir_perms_from_parent(&sym_file, &parent_775);
    }
}

#[test]
fn test_atomic_io_zero_byte_copies_error_cleanup_and_missing_parent_perms() {
    let dir = tempfile::tempdir().unwrap();

    // 0-byte atomic_copy_file and atomic_copy_file_no_clobber succeed cleanly.
    let empty_src = dir.path().join("zero.bin");
    std::fs::write(&empty_src, b"").unwrap();
    let empty_copy = dir.path().join("zero_copy.bin");
    atomic_copy_file(&empty_src, &empty_copy, None).unwrap();
    assert_eq!(std::fs::read(&empty_copy).unwrap(), b"");

    let empty_nc = dir.path().join("zero_nc.bin");
    atomic_copy_file_no_clobber(&empty_src, &empty_nc).unwrap();
    assert_eq!(std::fs::read(&empty_nc).unwrap(), b"");

    // Missing source in atomic_copy_file_no_clobber returns NotFound and leaves no temp files.
    let missing_src = dir.path().join("nope.bin");
    let nc_err =
        atomic_copy_file_no_clobber(&missing_src, &dir.path().join("out_nc.bin")).unwrap_err();
    assert_eq!(nc_err.kind(), std::io::ErrorKind::NotFound);

    // atomic_write_file_synced over a directory fails and cleans up sibling temp files.
    let blocker_dir = dir.path().join("synced_dir");
    std::fs::create_dir(&blocker_dir).unwrap();
    assert!(atomic_write_file_synced(&blocker_dir, b"data").is_err());

    let leftovers: Vec<_> = std::fs::read_dir(dir.path())
        .unwrap()
        .flatten()
        .filter(|e| {
            e.file_name()
                .to_string_lossy()
                .starts_with(ATOMIC_TMP_FILE_PREFIX)
        })
        .collect();
    assert!(leftovers.is_empty());

    // Permission sync helpers safely ignore nonexistent parents.
    let missing_parent = dir.path().join("no_such_parent");
    sync_dir_perms_from_parent(&blocker_dir, &missing_parent);
    sync_file_path_perms_from_parent(&empty_src, &missing_parent);
    if let Ok(file) = std::fs::File::open(&empty_src) {
        sync_file_perms_from_parent(&file, &missing_parent);
    }

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;

        // Private 0o700 ancestor creates nested directories without loosening permissions to 0o777.
        let private_root = dir.path().join("private_700");
        std::fs::create_dir(&private_root).unwrap();
        std::fs::set_permissions(&private_root, std::fs::Permissions::from_mode(0o700)).unwrap();

        let nested = private_root.join("child").join("grandchild");
        create_dir_all_inheriting_perms(&nested).unwrap();
        let mode = std::fs::metadata(&nested).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode & 0o700, 0o700);
    }
}
