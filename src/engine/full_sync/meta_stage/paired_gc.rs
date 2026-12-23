use crate::metadata::{is_paired_to_stem, is_subtitle_file};
use std::path::{Path, PathBuf};

pub(in crate::engine::full_sync) fn is_doomed_by_paired_strm_gc(
    dst: &Path,
    planned_delete_strms: &[PathBuf],
    protect_subs: bool,
) -> bool {
    if planned_delete_strms.is_empty() {
        return false;
    }
    let (Some(dst_parent), Some(dst_fname)) =
        (dst.parent(), dst.file_name().and_then(|name| name.to_str()))
    else {
        return false;
    };
    if protect_subs && is_subtitle_file(dst_fname) {
        return false;
    }
    planned_delete_strms.iter().any(|strm_path| {
        let Some(strm_parent) = strm_path.parent() else {
            return false;
        };
        if !crate::path_utils::path_eq(dst_parent, strm_parent) {
            return false;
        }
        strm_path
            .file_stem()
            .and_then(|stem| stem.to_str())
            .is_some_and(|stem| is_paired_to_stem(dst_fname, stem))
    })
}

#[cfg(test)]
mod tests {
    use super::is_doomed_by_paired_strm_gc;
    use std::path::{Path, PathBuf};

    #[test]
    fn test_is_doomed_by_paired_strm_gc_matches_same_dir_stem_and_respects_protect_subs() {
        let deleted = vec![PathBuf::from("/media/movies/Movie (2024).strm")];

        assert!(!is_doomed_by_paired_strm_gc(
            Path::new("/media/movies/Movie (2024).nfo"),
            &[],
            false
        ));
        assert!(is_doomed_by_paired_strm_gc(
            Path::new("/media/movies/Movie (2024).nfo"),
            &deleted,
            true
        ));
        assert!(!is_doomed_by_paired_strm_gc(
            Path::new("/media/movies/Movie (2024).en.srt"),
            &deleted,
            true
        ));
        assert!(is_doomed_by_paired_strm_gc(
            Path::new("/media/movies/Movie (2024).en.srt"),
            &deleted,
            false
        ));
        assert!(!is_doomed_by_paired_strm_gc(
            Path::new("/media/other/Movie (2024).nfo"),
            &deleted,
            false
        ));
    }
}
