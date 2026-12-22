use super::super::blocking::{check_blocking_fs_cancelled, run_blocking_fs, BlockingFsTier};
use super::{
    check_symlink_confined_for_data_dir, is_path_within_allowed_roots_for_data_dir,
    path_to_display_slash, resolve_allowed_existing_mutation_path_with_roots_for_data_dir,
    resolve_allowed_existing_path_with_roots_for_data_dir,
    resolve_allowed_target_path_with_roots_for_data_dir, validate_configured_local_root,
    ResolvedLocalMutationPath, ACCESS_DENIED_PREFIX,
};
use crate::engine::SyncCoordinator;
use crate::path_utils::path_eq;
use anyhow::{bail, Result};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use walkdir::WalkDir;

pub async fn collect_allowed_local_roots(coord: &SyncCoordinator) -> Result<Vec<PathBuf>> {
    let cfg = coord.db.load_config()?;
    let tasks = coord.db.list_tasks().await?;
    let coord_c = coord.clone();

    run_blocking_fs(
        coord,
        BlockingFsTier::Interactive,
        "收集允许本地根目录",
        move || -> Result<Vec<PathBuf>> {
            let mut candidates: Vec<String> = Vec::new();
            for r in &cfg.file_manager_roots {
                if !r.path.trim().is_empty() {
                    candidates.push(r.path.trim().to_string());
                }
            }
            if Path::new("/Media").exists() {
                candidates.push("/Media".to_string());
            }
            for t in &tasks {
                if !t.strm_output_dir.trim().is_empty() {
                    candidates.push(t.strm_output_dir.trim().to_string());
                }
                if !t.local_mount_root.trim().is_empty() {
                    candidates.push(t.local_mount_root.trim().to_string());
                }
            }
            if !cfg.strm_defaults.default_strm_output_root.trim().is_empty() {
                candidates.push(
                    cfg.strm_defaults
                        .default_strm_output_root
                        .trim()
                        .to_string(),
                );
            }

            let mut roots: Vec<PathBuf> = Vec::new();
            let mut seen: HashSet<PathBuf> = HashSet::new();
            for raw in candidates {
                let Ok(resolved) = validate_configured_local_root(&coord_c, &raw, false) else {
                    continue;
                };
                if seen.insert(resolved.clone()) {
                    roots.push(resolved);
                }
            }
            Ok(roots)
        },
    )
    .await
}

pub async fn init_local_root(coord: &SyncCoordinator, raw_path: &str) -> Result<String> {
    let trimmed = raw_path.trim().to_string();
    if trimmed.is_empty() {
        bail!("目录路径不能为空");
    }
    let coord_c = coord.clone();
    let trimmed_c = trimmed.clone();
    let resolved = run_blocking_fs(
        coord,
        BlockingFsTier::Interactive,
        "校验初始化根目录",
        move || validate_configured_local_root(&coord_c, &trimmed_c, false),
    )
    .await?;
    let allowed = collect_allowed_local_roots(coord).await?;
    if !allowed.iter().any(|root| path_eq(root, &resolved)) {
        bail!(
            "{}仅允许初始化已配置的本地根目录: '{}'",
            ACCESS_DENIED_PREFIX,
            trimmed
        );
    }
    crate::path_utils::create_dir_all_inheriting_perms_async(&resolved).await?;
    Ok(path_to_display_slash(&resolved))
}

pub(in crate::filemanager) fn is_path_within_allowed_roots(
    coord: &SyncCoordinator,
    canonical_path: &Path,
    allowed_roots: &[PathBuf],
) -> bool {
    is_path_within_allowed_roots_for_data_dir(coord.db.data_dir(), canonical_path, allowed_roots)
}

pub(in crate::filemanager) fn resolve_allowed_existing_path_with_roots(
    coord: &SyncCoordinator,
    raw_path: &str,
    allowed_roots: &[PathBuf],
) -> Result<PathBuf> {
    resolve_allowed_existing_path_with_roots_for_data_dir(
        coord.db.data_dir(),
        raw_path,
        allowed_roots,
    )
}

pub(in crate::filemanager) fn resolve_allowed_existing_mutation_path_with_roots(
    coord: &SyncCoordinator,
    raw_path: &str,
    allowed_roots: &[PathBuf],
) -> Result<ResolvedLocalMutationPath> {
    resolve_allowed_existing_mutation_path_with_roots_for_data_dir(
        coord.db.data_dir(),
        raw_path,
        allowed_roots,
    )
}

pub async fn resolve_allowed_existing_path(
    coord: &SyncCoordinator,
    raw_path: &str,
) -> Result<PathBuf> {
    let allowed_roots = collect_allowed_local_roots(coord).await?;
    let coord_c = coord.clone();
    let raw_owned = raw_path.to_string();
    run_blocking_fs(
        coord,
        BlockingFsTier::Interactive,
        "校验本地路径",
        move || resolve_allowed_existing_path_with_roots(&coord_c, &raw_owned, &allowed_roots),
    )
    .await
}

pub(in crate::filemanager) fn resolve_allowed_target_path_with_roots(
    coord: &SyncCoordinator,
    raw_path: &str,
    allowed_roots: &[PathBuf],
) -> Result<PathBuf> {
    resolve_allowed_target_path_with_roots_for_data_dir(
        coord.db.data_dir(),
        raw_path,
        allowed_roots,
    )
}

pub async fn resolve_allowed_target_path(
    coord: &SyncCoordinator,
    raw_path: &str,
) -> Result<PathBuf> {
    let allowed_roots = collect_allowed_local_roots(coord).await?;
    let coord_c = coord.clone();
    let raw_owned = raw_path.to_string();
    run_blocking_fs(
        coord,
        BlockingFsTier::Interactive,
        "校验本地目标路径",
        move || resolve_allowed_target_path_with_roots(&coord_c, &raw_owned, &allowed_roots),
    )
    .await
}

pub(in crate::filemanager) fn check_symlink_confined(
    coord: &SyncCoordinator,
    p: &Path,
    allowed_roots: &[PathBuf],
) -> Result<bool> {
    check_symlink_confined_for_data_dir(coord.db.data_dir(), p, allowed_roots)
}

pub(in crate::filemanager) fn ensure_tree_has_no_escaping_symlinks_cancellable(
    coord: &SyncCoordinator,
    root: &Path,
    allowed_roots: &[PathBuf],
    cancel: &AtomicBool,
) -> Result<()> {
    for entry in WalkDir::new(root).follow_links(false) {
        check_blocking_fs_cancelled(cancel, "目录符号链接安全扫描")?;
        let entry = entry?;
        let _ = check_symlink_confined(coord, entry.path(), allowed_roots)?;
    }
    Ok(())
}
