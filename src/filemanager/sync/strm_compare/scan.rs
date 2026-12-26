use crate::filemanager::blocking::check_blocking_fs_cancelled;
use crate::filemanager::security::{
    check_symlink_confined_for_data_dir, path_to_display_slash, LocalConfinementContext,
};
use crate::filemanager::types::{FmCompareMissingItem, FmCompareOrphanItem};
use crate::models::CloudNode;
use crate::path_utils::PathLookupSet;
use crate::strm::{file_ext_lower, ScopedRootValidator};
use anyhow::Result;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use walkdir::WalkDir;

pub(super) fn scan_expected_cloud_strms(
    local_strm_dir: &Path,
    data_dir: Option<&Path>,
    allowed_roots: &[PathBuf],
    sub: Vec<(CloudNode, String)>,
    strm_exts: &HashSet<String>,
    min_bytes: i64,
    cancel: &AtomicBool,
) -> Result<(PathLookupSet, Vec<FmCompareMissingItem>, usize)> {
    let mut validator = ScopedRootValidator::with_guards(
        local_strm_dir,
        Some(allowed_roots.to_vec()),
        data_dir.map(Path::to_path_buf),
    )?;
    let mut expected_rel_strms = PathLookupSet::new();
    let mut missing_local: Vec<FmCompareMissingItem> = Vec::new();
    let mut matched_count = 0usize;

    for (node, rel_path) in sub {
        check_blocking_fs_cancelled(cancel, "STRM 差异对比")?;
        if node.is_dir {
            continue;
        }
        let ext = file_ext_lower(&node.name);
        if !strm_exts.contains(&ext) || (node.size > 0 && node.size < min_bytes) {
            continue;
        }
        let sp = match validator.target_strm_path(&rel_path) {
            Ok(p) => p,
            Err(e) => {
                tracing::warn!(
                    rel = %rel_path,
                    error = %e,
                    "Skipping unsafe STRM path during folder compare"
                );
                continue;
            }
        };
        let strm_rel = sp
            .strip_prefix(local_strm_dir)
            .map(|p| p.to_string_lossy().replace('\\', "/"))
            .unwrap_or_else(|_| rel_path.clone());
        if !expected_rel_strms.insert(&strm_rel) {
            continue;
        }
        if sp.exists() {
            matched_count += 1;
        } else if missing_local.len() < 500 {
            missing_local.push(FmCompareMissingItem {
                node_id: node.id,
                rel_path,
                size: node.size,
            });
        }
    }
    Ok((expected_rel_strms, missing_local, matched_count))
}

pub(super) fn scan_orphan_local_strms(
    local_strm_dir: &Path,
    data_dir: Option<&Path>,
    allowed_roots: &[PathBuf],
    expected_rel_strms: &PathLookupSet,
    cancel: &AtomicBool,
) -> Result<Vec<FmCompareOrphanItem>> {
    let mut orphan_local = Vec::new();
    if !local_strm_dir.exists() {
        return Ok(orphan_local);
    }
    let confinement = LocalConfinementContext::new(data_dir, allowed_roots.to_vec());
    let walker = WalkDir::new(local_strm_dir)
        .follow_links(false)
        .into_iter()
        .filter_entry(|entry| {
            if entry.depth() == 0 {
                return true;
            }
            if entry.file_type().is_symlink() {
                return false;
            }
            confinement.is_canonical_path_allowed(entry.path())
        });
    for entry in walker.flatten() {
        check_blocking_fs_cancelled(cancel, "STRM 差异对比")?;
        let p = entry.path();
        if check_symlink_confined_for_data_dir(data_dir, p, allowed_roots).is_err()
            || !entry.file_type().is_file()
            || file_ext_lower(&entry.file_name().to_string_lossy()) != ".strm"
        {
            continue;
        }
        if let Ok(rel) = p.strip_prefix(local_strm_dir) {
            let rel_s = rel.to_string_lossy().replace('\\', "/");
            if !expected_rel_strms.contains(&rel_s) && orphan_local.len() < 500 {
                orphan_local.push(FmCompareOrphanItem {
                    local_path: path_to_display_slash(p),
                    rel_path: rel_s,
                });
            }
        }
    }
    Ok(orphan_local)
}
