use super::super::types::EmbyDeleteOutcome;
use crate::metadata::gc_after_strm_deleted;
use std::path::Path;

pub(super) fn remove_emby_strm_and_gc(
    candidate_exec: &Path,
    canonical_root: &Path,
    enable_gc: bool,
    protect_subs: bool,
    clean_empty: bool,
) -> (EmbyDeleteOutcome, Option<String>) {
    let candidate_io = crate::path_utils::to_windows_io_path(candidate_exec);
    let meta = match std::fs::symlink_metadata(candidate_io.as_ref()) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return (EmbyDeleteOutcome::NotFound, None);
        }
        Err(e) => {
            return (
                EmbyDeleteOutcome::IoError {
                    operation: "symlink_metadata",
                    message: e.to_string(),
                },
                None,
            );
        }
    };
    if meta.file_type().is_symlink() || !meta.is_file() {
        return (EmbyDeleteOutcome::Rejected, None);
    }
    let canonical_strm = match crate::path_utils::canonicalize_clean(candidate_exec) {
        Ok(path) => path,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return (EmbyDeleteOutcome::NotFound, None);
        }
        Err(e) => {
            return (
                EmbyDeleteOutcome::IoError {
                    operation: "canonicalize",
                    message: e.to_string(),
                },
                None,
            );
        }
    };
    let canonical_io = crate::path_utils::to_windows_io_path(&canonical_strm);
    let is_strm = canonical_strm
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("strm"));
    if !is_strm
        || !canonical_io.is_file()
        || !crate::path_utils::path_strictly_within(&canonical_strm, canonical_root)
    {
        return (EmbyDeleteOutcome::Rejected, None);
    }
    match std::fs::remove_file(canonical_io.as_ref()) {
        Ok(()) => {
            let gc_err = if enable_gc {
                gc_after_strm_deleted(
                    canonical_root,
                    &canonical_strm,
                    protect_subs,
                    clean_empty,
                    false,
                )
                .err()
                .map(|err| err.to_string())
            } else {
                None
            };
            (EmbyDeleteOutcome::Deleted(canonical_strm), gc_err)
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => (EmbyDeleteOutcome::NotFound, None),
        Err(e) => (
            EmbyDeleteOutcome::IoError {
                operation: "remove_file",
                message: e.to_string(),
            },
            None,
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::remove_emby_strm_and_gc;
    use crate::engine::emby_delete::EmbyDeleteOutcome;
    use crate::path_utils::canonicalize_clean;

    #[test]
    fn remove_emby_strm_returns_not_found_for_missing_file() {
        let dir = tempfile::tempdir().unwrap();
        let root = canonicalize_clean(dir.path()).unwrap();
        let missing = root.join("missing.strm");

        let (outcome, gc_err) = remove_emby_strm_and_gc(&missing, &root, false, true, false);
        assert_eq!(outcome, EmbyDeleteOutcome::NotFound);
        assert!(gc_err.is_none());
    }

    #[test]
    fn remove_emby_strm_rejects_directory_and_outside_file() {
        let root_dir = tempfile::tempdir().unwrap();
        let outside_dir = tempfile::tempdir().unwrap();
        let root = canonicalize_clean(root_dir.path()).unwrap();
        let subdir = root.join("nested");
        std::fs::create_dir(&subdir).unwrap();

        let (dir_outcome, _) = remove_emby_strm_and_gc(&subdir, &root, false, true, false);
        assert_eq!(dir_outcome, EmbyDeleteOutcome::Rejected);

        let outside_file = outside_dir.path().join("movie.strm");
        std::fs::write(&outside_file, "http://example.com/movie.mkv").unwrap();
        let (outside_outcome, _) =
            remove_emby_strm_and_gc(&outside_file, &root, false, true, false);
        assert_eq!(outside_outcome, EmbyDeleteOutcome::Rejected);
        assert!(outside_file.exists());
    }

    #[cfg(unix)]
    #[test]
    fn remove_emby_strm_rejects_symlink_target() {
        let dir = tempfile::tempdir().unwrap();
        let root = canonicalize_clean(dir.path()).unwrap();
        let real_file = root.join("real.strm");
        let link_file = root.join("link.strm");
        std::fs::write(&real_file, "http://example.com/real.mkv").unwrap();
        std::os::unix::fs::symlink(&real_file, &link_file).unwrap();

        let (outcome, gc_err) = remove_emby_strm_and_gc(&link_file, &root, false, true, false);
        assert_eq!(outcome, EmbyDeleteOutcome::Rejected);
        assert!(gc_err.is_none());
        assert!(real_file.exists());
    }

    #[test]
    fn remove_emby_strm_deletes_confined_file_and_runs_optional_gc() {
        let dir = tempfile::tempdir().unwrap();
        let root = canonicalize_clean(dir.path()).unwrap();
        let show_dir = root.join("show");
        std::fs::create_dir(&show_dir).unwrap();
        let strm_file = show_dir.join("ep1.strm");
        let nfo_file = show_dir.join("ep1.nfo");
        std::fs::write(&strm_file, "http://example.com/ep1.mkv").unwrap();
        std::fs::write(&nfo_file, "<episodedetails/>").unwrap();

        let (outcome, gc_err) = remove_emby_strm_and_gc(&strm_file, &root, true, true, true);
        assert_eq!(outcome, EmbyDeleteOutcome::Deleted(strm_file.clone()));
        assert!(gc_err.is_none());
        assert!(!strm_file.exists());
        assert!(!nfo_file.exists());
        assert!(!show_dir.exists());
    }

    #[test]
    fn remove_emby_strm_rejects_non_strm_regular_file() {
        let dir = tempfile::tempdir().unwrap();
        let root = canonicalize_clean(dir.path()).unwrap();
        let nfo_file = root.join("movie.nfo");
        std::fs::write(&nfo_file, "<movie/>").unwrap();

        let (outcome, gc_err) = remove_emby_strm_and_gc(&nfo_file, &root, true, true, true);
        assert_eq!(outcome, EmbyDeleteOutcome::Rejected);
        assert!(gc_err.is_none());
        assert!(nfo_file.exists());
    }
}
