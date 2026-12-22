mod batch;
mod journal;

#[cfg(test)]
mod tests;

pub(super) use batch::execute_local_batch_rename;
pub use journal::{recover_local_batch_rename_journals, RenameJournalRecoveryReport};

use crate::engine::SyncCoordinator;
use crate::filemanager::blocking::{run_blocking_fs, BlockingFsTier};
use crate::filemanager::security::{
    collect_allowed_local_roots, is_path_within_allowed_roots, is_protected_system_path,
    resolve_allowed_existing_mutation_path_with_roots, resolve_allowed_existing_path_with_roots,
    validate_single_name, ACCESS_DENIED_PREFIX,
};
use crate::filemanager::types::FmBatchRenameItemInput;
use crate::path_utils::to_windows_io_path;
use anyhow::{anyhow, bail, Result};
use journal::compact_local_rename_tmp_name;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

pub(super) struct StagedLocalRename {
    pub(super) src: PathBuf,
    pub(super) tmp: PathBuf,
    pub(super) final_dst: PathBuf,
    pub(super) old_name: String,
    pub(super) new_name: String,
}

pub(super) fn resolve_sibling_target_path(
    coord: &SyncCoordinator,
    parent: &Path,
    entry_name: &str,
    allowed_roots: &[PathBuf],
) -> Result<PathBuf> {
    let clean_name = validate_single_name(entry_name)?;
    let dst = parent.join(&clean_name);
    if !is_path_within_allowed_roots(coord, &dst, allowed_roots) {
        bail!(
            "{}目标路径 '{}' 不在允许的本地根目录范围内",
            ACCESS_DENIED_PREFIX,
            dst.display()
        );
    }
    Ok(dst)
}

fn rename_local_path_pair(
    src: &Path,
    dst: &Path,
    new_name: &str,
    is_case_only: bool,
) -> Result<()> {
    if dst == src {
        return Ok(());
    }
    if is_case_only {
        let parent = src.parent().ok_or_else(|| anyhow!("无法获取父目录"))?;
        let mut tmp = parent.join(compact_local_rename_tmp_name());
        while std::fs::symlink_metadata(to_windows_io_path(&tmp)).is_ok() {
            tmp = parent.join(compact_local_rename_tmp_name());
        }
        std::fs::rename(to_windows_io_path(src), to_windows_io_path(&tmp))?;
        if std::fs::symlink_metadata(to_windows_io_path(dst)).is_ok() {
            let _ = std::fs::rename(to_windows_io_path(&tmp), to_windows_io_path(src));
            bail!("目标名称 '{}' 已存在", new_name);
        }
        if let Err(err) = std::fs::rename(to_windows_io_path(&tmp), to_windows_io_path(dst)) {
            let _ = std::fs::rename(to_windows_io_path(&tmp), to_windows_io_path(src));
            return Err(err.into());
        }
        return Ok(());
    }
    if std::fs::symlink_metadata(to_windows_io_path(dst)).is_ok() {
        bail!("目标名称 '{}' 已存在", new_name);
    }
    std::fs::rename(to_windows_io_path(src), to_windows_io_path(dst))?;
    Ok(())
}

pub(super) async fn rename_local_item(
    coord: &SyncCoordinator,
    item_id: &str,
    new_name: String,
) -> Result<()> {
    let allowed_roots = collect_allowed_local_roots(coord).await?;
    let coord_c = coord.clone();
    let item_id = item_id.to_string();
    run_blocking_fs(
        coord,
        BlockingFsTier::Interactive,
        "本地重命名",
        move || -> Result<()> {
            let src = resolve_allowed_existing_mutation_path_with_roots(
                &coord_c,
                item_id.trim(),
                &allowed_roots,
            )?
            .entry_path;
            if is_protected_system_path(&src) {
                bail!("{}禁止重命名受保护的系统路径", ACCESS_DENIED_PREFIX);
            }
            let parent = src.parent().ok_or_else(|| anyhow!("无法获取父目录"))?;
            let dst = resolve_sibling_target_path(&coord_c, parent, &new_name, &allowed_roots)?;
            let is_case_only = crate::path_utils::path_eq(&src, &dst);
            rename_local_path_pair(&src, &dst, &new_name, is_case_only)
        },
    )
    .await
}

pub(super) async fn collect_local_siblings(
    coord: &SyncCoordinator,
    items: &[FmBatchRenameItemInput],
    parent_ids: HashSet<String>,
) -> Result<HashMap<String, HashSet<String>>> {
    let allowed_roots = collect_allowed_local_roots(coord).await?;
    let coord_c = coord.clone();
    let items_c = items.to_vec();
    run_blocking_fs(
        coord,
        BlockingFsTier::Interactive,
        "批量重命名预览",
        move || -> Result<_> {
            let mut map: HashMap<String, HashSet<String>> = HashMap::new();
            for it in &items_c {
                if !it.id.trim().is_empty() {
                    let _ = resolve_allowed_existing_path_with_roots(
                        &coord_c,
                        it.id.trim(),
                        &allowed_roots,
                    )?;
                }
            }
            for pid in parent_ids {
                let p = resolve_allowed_existing_path_with_roots(&coord_c, &pid, &allowed_roots)?;
                let mut set = HashSet::new();
                if let Ok(rd) = std::fs::read_dir(to_windows_io_path(&p)) {
                    for ent in rd.flatten() {
                        set.insert(ent.file_name().to_string_lossy().to_string());
                    }
                }
                map.insert(pid, set);
            }
            Ok(map)
        },
    )
    .await
}
