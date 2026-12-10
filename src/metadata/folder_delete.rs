use super::gc::clean_folder_public_assets;
use super::matcher::{
    has_surviving_main_strm, is_stream_tech_cache, is_subtitle_file, FOLDER_PUBLIC_FILES,
    FOLDER_PUBLIC_SUBDIRS,
};
use crate::strm::file_ext_lower;
use anyhow::Result;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use walkdir::WalkDir;

#[derive(Debug, Clone, Default)]
pub struct SmartFolderDeleteResult {
    pub used_direct_fastpath: bool,
    pub deleted_strm_count: usize,
    pub deleted_meta_count: usize,
    pub spared_unmanaged_count: usize,
}

/// Whole-folder deletion with a direct `remove_dir_all` fast path.
/// Inspects the local subtree before deleting:
/// - If `allow_fastpath` is enabled and no unmanaged user files (such as local `.mkv` videos)
///   or protected subtitles exist inside, removes `target_folder` in a single `remove_dir_all` call.
/// - Otherwise selectively removes managed `.strm` and metadata files while preserving unmanaged/protected files.
pub fn smart_delete_local_folder_subtree(
    strm_root: &Path,
    target_folder: &Path,
    managed_meta_exts: &HashSet<String>,
    protect_subtitles: bool,
    allow_fastpath: bool,
    dry_run: bool,
) -> Result<SmartFolderDeleteResult> {
    let mut res = SmartFolderDeleteResult::default();
    if !target_folder.exists() || !target_folder.starts_with(strm_root) {
        return Ok(res);
    }

    let is_root_itself = target_folder == strm_root;
    let mut strm_files = Vec::new();
    let mut managed_meta_files = Vec::new();
    let mut unmanaged_files = Vec::new();

    for entry in WalkDir::new(target_folder).into_iter().flatten() {
        let p = entry.path();
        if !entry.file_type().is_file() {
            continue;
        }
        let fname = entry.file_name().to_string_lossy();
        let lower = fname.to_lowercase();
        let ext = file_ext_lower(&fname);

        if ext == ".strm" {
            strm_files.push(p.to_path_buf());
        } else if protect_subtitles && is_subtitle_file(&fname) {
            unmanaged_files.push(p.to_path_buf());
        } else if managed_meta_exts.contains(&ext)
            || is_stream_tech_cache(&fname)
            || FOLDER_PUBLIC_FILES.contains(&lower.as_str())
            || p.ancestors().any(|a| {
                a != target_folder
                    && a.file_name()
                        .and_then(|n| n.to_str())
                        .map(|n| FOLDER_PUBLIC_SUBDIRS.contains(&n.to_lowercase().as_str()))
                        .unwrap_or(false)
            })
        {
            managed_meta_files.push(p.to_path_buf());
        } else {
            // Preserve unmanaged local files (e.g. local `.mkv` videos or `.keep` markers).
            unmanaged_files.push(p.to_path_buf());
        }
    }

    res.deleted_strm_count = strm_files.len();
    res.deleted_meta_count = managed_meta_files.len();
    res.spared_unmanaged_count = unmanaged_files.len();

    if allow_fastpath && !is_root_itself && unmanaged_files.is_empty() {
        res.used_direct_fastpath = true;
        if !dry_run {
            std::fs::remove_dir_all(target_folder)?;
            // Also check Tier 5 show-root parent if `target_folder` was a season directory.
            if let Some(show_root) = target_folder.parent() {
                if show_root != strm_root
                    && show_root.starts_with(strm_root)
                    && !has_surviving_main_strm(show_root)
                {
                    let mut extra = Vec::new();
                    let _ = clean_folder_public_assets(
                        show_root,
                        protect_subtitles,
                        true,
                        false,
                        &mut extra,
                    );
                    res.deleted_meta_count += extra.len();
                }
            }
        }
        return Ok(res);
    }

    // Selective sweep fallback preserving unmanaged and protected files.
    if !dry_run {
        for p in strm_files.iter().chain(managed_meta_files.iter()) {
            let _ = std::fs::remove_file(p);
        }
        // Prune empty subdirectories bottom-up
        let mut dirs: Vec<PathBuf> = WalkDir::new(target_folder)
            .into_iter()
            .flatten()
            .filter(|e| e.file_type().is_dir() && e.path() != strm_root)
            .map(|e| e.path().to_path_buf())
            .collect();
        dirs.sort_by_key(|b| std::cmp::Reverse(b.components().count()));
        for d in dirs {
            if let Ok(mut rd) = std::fs::read_dir(&d) {
                if rd.next().is_none() {
                    let _ = std::fs::remove_dir(&d);
                }
            }
        }
    }
    Ok(res)
}

/// Async wrapper around [`smart_delete_local_folder_subtree`] that offloads WalkDir subtree
/// inspection and deletion onto Tokio's blocking thread pool.
pub async fn smart_delete_local_folder_subtree_async(
    strm_root: PathBuf,
    target_folder: PathBuf,
    managed_meta_exts: HashSet<String>,
    protect_subtitles: bool,
    allow_fastpath: bool,
    dry_run: bool,
) -> Result<SmartFolderDeleteResult> {
    tokio::task::spawn_blocking(move || {
        smart_delete_local_folder_subtree(
            &strm_root,
            &target_folder,
            &managed_meta_exts,
            protect_subtitles,
            allow_fastpath,
            dry_run,
        )
    })
    .await
    .map_err(|e| anyhow::anyhow!("本地目录智能删除异步任务异常: {}", e))?
}
