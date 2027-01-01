use super::gc::clean_folder_public_assets;
use super::matcher::{
    has_surviving_main_strm, is_stream_tech_cache, is_subtitle_file, FOLDER_PUBLIC_FILES,
    FOLDER_PUBLIC_SUBDIRS,
};
use crate::path_utils::{
    canonicalize_clean, path_eq, path_eq_or_starts_with, path_strictly_within, to_windows_io_path,
};
use crate::strm::file_ext_lower;
use anyhow::Result;
use std::collections::HashSet;
use std::path::{Component, Path, PathBuf};
use walkdir::WalkDir;

const MAX_SUBTREE_WALK_DEPTH: usize = 64;

fn has_parent_dir_component(path: &Path) -> bool {
    path.components().any(|c| matches!(c, Component::ParentDir))
}

fn has_symlink_component_under_root(target: &Path, strm_root: &Path) -> bool {
    let Ok(rel) = target.strip_prefix(strm_root) else {
        return true;
    };
    let mut cur = strm_root.to_path_buf();
    for comp in rel.components() {
        match comp {
            Component::Normal(seg) => {
                cur.push(seg);
                let io_cur = to_windows_io_path(&cur);
                match std::fs::symlink_metadata(io_cur.as_ref()) {
                    Ok(meta) if meta.file_type().is_symlink() => return true,
                    Ok(_) => {}
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => break,
                    Err(_) => return true,
                }
            }
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => return true,
        }
    }
    false
}

fn is_confined_dir_under_root(target_folder: &Path, strm_root: &Path) -> bool {
    if has_parent_dir_component(target_folder) || !path_eq_or_starts_with(target_folder, strm_root)
    {
        return false;
    }
    if has_symlink_component_under_root(target_folder, strm_root) {
        return false;
    }
    let Ok(canon_root) = canonicalize_clean(strm_root) else {
        return false;
    };
    let Ok(canon_target) = canonicalize_clean(target_folder) else {
        return false;
    };
    path_eq_or_starts_with(&canon_target, &canon_root)
}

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
    if !is_confined_dir_under_root(target_folder, strm_root) {
        return Ok(res);
    }
    let io_target = to_windows_io_path(target_folder);
    let Ok(target_meta) = std::fs::symlink_metadata(io_target.as_ref()) else {
        return Ok(res);
    };
    if target_meta.file_type().is_symlink() || !target_meta.is_dir() {
        return Ok(res);
    }

    let is_root_itself = path_eq(target_folder, strm_root);
    let mut strm_files = Vec::new();
    let mut managed_meta_files = Vec::new();
    let mut unmanaged_files = Vec::new();
    let mut saw_walk_error = false;

    for entry_res in WalkDir::new(io_target.as_ref()).max_depth(MAX_SUBTREE_WALK_DEPTH) {
        let Ok(entry) = entry_res else {
            saw_walk_error = true;
            continue;
        };
        let p = entry.path();
        let ft = entry.file_type();
        if ft.is_symlink() {
            // Treat symlinks as unmanaged so fastpath remove_dir_all never silently deletes them.
            unmanaged_files.push(p.to_path_buf());
            continue;
        }
        if ft.is_dir() && entry.depth() >= MAX_SUBTREE_WALK_DEPTH {
            // Depth ceiling reached; disable fastpath so uninspected deeper subtrees are never wiped.
            saw_walk_error = true;
            continue;
        }
        if !ft.is_file() {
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
            || p.ancestors()
                .take_while(|a| !path_eq(a, target_folder))
                .any(|a| {
                    a.file_name()
                        .and_then(|n| n.to_str())
                        .is_some_and(|n| FOLDER_PUBLIC_SUBDIRS.contains(&n.to_lowercase().as_str()))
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

    if allow_fastpath && !is_root_itself && !saw_walk_error && unmanaged_files.is_empty() {
        res.used_direct_fastpath = true;
        if !dry_run {
            std::fs::remove_dir_all(io_target.as_ref())?;
            // Also check Tier 5 show-root parent if `target_folder` was a season directory.
            if let Some(show_root) = target_folder.parent() {
                if path_strictly_within(show_root, strm_root) && !has_surviving_main_strm(show_root)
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
            let _ = std::fs::remove_file(to_windows_io_path(p));
        }
        // Prune empty subdirectories bottom-up
        let mut dirs: Vec<PathBuf> = WalkDir::new(io_target.as_ref())
            .max_depth(MAX_SUBTREE_WALK_DEPTH)
            .into_iter()
            .flatten()
            .filter(|e| e.file_type().is_dir() && !path_eq(e.path(), strm_root))
            .map(|e| e.path().to_path_buf())
            .collect();
        dirs.sort_by_key(|b| std::cmp::Reverse(b.components().count()));
        for d in dirs {
            let io_d = to_windows_io_path(&d);
            if let Ok(mut rd) = std::fs::read_dir(io_d.as_ref()) {
                if rd.next().is_none() {
                    let _ = std::fs::remove_dir(io_d.as_ref());
                }
            }
        }
    }
    Ok(res)
}

/// Async wrapper around [`smart_delete_local_folder_subtree`] that offloads `WalkDir` subtree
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
    .map_err(|e| anyhow::anyhow!("本地目录智能删除异步任务异常: {e}"))?
}
