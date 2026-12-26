use crate::filemanager::blocking::check_blocking_fs_cancelled;
use crate::filemanager::rename::VIDEO_EXTS;
use crate::filemanager::security::{check_symlink_confined_for_data_dir, LocalConfinementContext};
use crate::strm::file_ext_lower;
use anyhow::Result;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use walkdir::WalkDir;

pub(super) struct LocalMediaTreeIndex {
    pub(super) dirs_with_media: HashSet<PathBuf>,
    pub(super) dirs_with_descendant_media: HashSet<PathBuf>,
    pub(super) all_files: Vec<PathBuf>,
    pub(super) all_dirs: Vec<PathBuf>,
}

fn mark_ancestors_with_media(
    root: &Path,
    parent: &Path,
    dirs_with_descendant_media: &mut HashSet<PathBuf>,
) {
    let mut cur = parent.to_path_buf();
    while cur.starts_with(root) {
        dirs_with_descendant_media.insert(cur.clone());
        match cur.parent() {
            Some(pp) if pp != cur => cur = pp.to_path_buf(),
            _ => break,
        }
    }
}

pub(super) fn index_local_media_tree(
    root: &Path,
    data_dir: Option<&Path>,
    allowed_roots: &[PathBuf],
    errors: &mut Vec<String>,
    cancel: &AtomicBool,
) -> Result<LocalMediaTreeIndex> {
    let mut index = LocalMediaTreeIndex {
        dirs_with_media: HashSet::new(),
        dirs_with_descendant_media: HashSet::new(),
        all_files: Vec::new(),
        all_dirs: Vec::new(),
    };

    let confinement = LocalConfinementContext::new(data_dir, allowed_roots.to_vec());
    let walker = WalkDir::new(root)
        .follow_links(false)
        .into_iter()
        .filter_entry(|entry| {
            if entry.depth() == 0 || entry.file_type().is_symlink() {
                return true;
            }
            confinement.is_canonical_path_allowed(entry.path())
        });
    for entry in walker.flatten() {
        check_blocking_fs_cancelled(cancel, "本地目录整理")?;
        let p = entry.path().to_path_buf();
        if let Err(e) = check_symlink_confined_for_data_dir(data_dir, &p, allowed_roots) {
            errors.push(e.to_string());
            continue;
        }
        if entry.path_is_symlink() {
            // Never follow or delete symlinks during local organize
            continue;
        }
        if entry.file_type().is_dir() {
            if p != root {
                index.all_dirs.push(p);
            }
            continue;
        }
        if !entry.file_type().is_file() {
            continue;
        }
        let fname = entry.file_name().to_string_lossy();
        let ext = file_ext_lower(&fname);
        if ext == ".strm" || VIDEO_EXTS.contains(&ext.as_str()) {
            if let Some(parent) = p.parent() {
                index.dirs_with_media.insert(parent.to_path_buf());
                mark_ancestors_with_media(root, parent, &mut index.dirs_with_descendant_media);
            }
        }
        index.all_files.push(p);
    }

    Ok(index)
}

#[cfg(test)]
mod tests {
    use super::index_local_media_tree;
    use std::sync::atomic::AtomicBool;

    #[test]
    fn test_index_local_media_tree_filters_nested_data_dir() {
        let tmp = tempfile::tempdir().unwrap();
        let media_dir = tmp.path().join("media");
        let nested_data_dir = media_dir.join(".strmflow-data");
        std::fs::create_dir_all(nested_data_dir.join("empty_internal")).unwrap();
        std::fs::write(nested_data_dir.join("sentinel.zero"), b"").unwrap();
        std::fs::write(media_dir.join("junk.zero"), b"").unwrap();

        let canon_media = crate::path_utils::canonicalize_clean(&media_dir).unwrap();
        let canon_data = crate::path_utils::canonicalize_clean(&nested_data_dir).unwrap();
        let mut errors = Vec::new();
        let cancel = AtomicBool::new(false);
        let idx = index_local_media_tree(
            &canon_media,
            Some(&canon_data),
            std::slice::from_ref(&canon_media),
            &mut errors,
            &cancel,
        )
        .unwrap();
        assert!(idx.all_files.iter().all(|f| !f.starts_with(&canon_data)));
        assert!(idx.all_dirs.iter().all(|d| !d.starts_with(&canon_data)));
        assert!(idx
            .all_files
            .iter()
            .any(|f| f.file_name().and_then(|n| n.to_str()) == Some("junk.zero")));
    }
}
