use super::super::matcher::{is_ignored_aux_dirname, tracked_read_dir};
use anyhow::Result;
use std::collections::HashSet;
use std::path::{Path, PathBuf};

pub(super) struct SingleDirScan {
    pub(super) surviving_strms_in_dir: Vec<String>,
    pub(super) entries: Vec<(PathBuf, String, bool)>,
    pub(super) non_ignored_subdirs: Vec<PathBuf>,
}

pub(super) struct BatchDirScan {
    pub(super) surviving_strms_in_dir: HashSet<String>,
    pub(super) entries: Vec<(PathBuf, String, bool)>,
    pub(super) non_ignored_subdirs: Vec<PathBuf>,
}

pub(super) fn scan_parent_dir_for_single_gc(
    parent_dir: &Path,
    deleted_strm_path: &Path,
) -> Result<SingleDirScan> {
    let mut surviving_strms_in_dir: Vec<String> = Vec::new();
    let mut entries: Vec<(PathBuf, String, bool)> = Vec::new();
    let mut non_ignored_subdirs: Vec<PathBuf> = Vec::new();
    for entry in tracked_read_dir(parent_dir)? {
        let entry = entry?;
        let p = entry.path();
        if p == deleted_strm_path {
            continue;
        }
        let is_dir = entry.file_type().map(|ft| ft.is_dir()).unwrap_or(false);
        let fname = entry.file_name().to_string_lossy().to_string();
        if !is_dir
            && p.extension()
                .and_then(|e| e.to_str())
                .map(|e| e.eq_ignore_ascii_case("strm"))
                .unwrap_or(false)
        {
            if let Some(st) = p.file_stem().and_then(|s| s.to_str()) {
                surviving_strms_in_dir.push(st.to_string());
            }
        } else if is_dir && !is_ignored_aux_dirname(&fname.to_lowercase()) {
            non_ignored_subdirs.push(p.clone());
        }
        entries.push((p, fname, is_dir));
    }
    Ok(SingleDirScan {
        surviving_strms_in_dir,
        entries,
        non_ignored_subdirs,
    })
}

pub(super) fn scan_parent_dir_for_batch_gc(
    parent_dir: &Path,
    deleted_paths_in_dir: &HashSet<&Path>,
) -> Result<BatchDirScan> {
    let mut surviving_strms_in_dir: HashSet<String> = HashSet::new();
    let mut entries: Vec<(PathBuf, String, bool)> = Vec::new();
    let mut non_ignored_subdirs: Vec<PathBuf> = Vec::new();
    for entry in tracked_read_dir(parent_dir)? {
        let entry = entry?;
        let p = entry.path();
        if deleted_paths_in_dir.contains(p.as_path()) {
            continue;
        }
        let is_dir = entry.file_type().map(|ft| ft.is_dir()).unwrap_or(false);
        let fname = entry.file_name().to_string_lossy().to_string();
        if !is_dir
            && p.extension()
                .and_then(|e| e.to_str())
                .map(|e| e.eq_ignore_ascii_case("strm"))
                .unwrap_or(false)
        {
            if let Some(st) = p.file_stem().and_then(|s| s.to_str()) {
                surviving_strms_in_dir.insert(st.to_string());
            }
        } else if is_dir && !is_ignored_aux_dirname(&fname.to_lowercase()) {
            non_ignored_subdirs.push(p.clone());
        }
        entries.push((p, fname, is_dir));
    }
    Ok(BatchDirScan {
        surviving_strms_in_dir,
        entries,
        non_ignored_subdirs,
    })
}
