use super::super::blocking::{
    check_blocking_fs_cancelled, run_blocking_fs, run_blocking_fs_cancellable, BlockingFsTier,
};
use super::super::security::{
    collect_allowed_local_roots, is_path_within_allowed_roots, is_protected_system_path,
    resolve_allowed_existing_mutation_path_with_roots, resolve_allowed_existing_path_with_roots,
    validate_single_name, ACCESS_DENIED_PREFIX,
};
use super::super::types::{FmBatchRenameItemInput, FmBatchRenamePreviewRow, FmOpResult};
use crate::engine::SyncCoordinator;
use anyhow::{anyhow, bail, Result};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

fn resolve_sibling_target_path(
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

struct StagedLocalRename {
    src: PathBuf,
    tmp: PathBuf,
    final_dst: PathBuf,
    old_name: String,
    new_name: String,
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
            if dst == src {
                return Ok(());
            }
            if std::fs::symlink_metadata(&dst).is_ok() {
                bail!("目标名称 '{}' 已存在", new_name);
            }
            std::fs::rename(&src, &dst)?;
            Ok(())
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
                if let Ok(rd) = std::fs::read_dir(&p) {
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

fn validate_local_batch_items(
    coord: &SyncCoordinator,
    all_items: &[FmBatchRenamePreviewRow],
    allowed_roots: &[PathBuf],
    cancel: &AtomicBool,
) -> Result<Vec<StagedLocalRename>> {
    for row in all_items {
        check_blocking_fs_cancelled(cancel, "本地批量重命名")?;
        let _ = resolve_allowed_existing_path_with_roots(coord, &row.id, allowed_roots)?;
    }
    let mut validated = Vec::new();
    for row in all_items
        .iter()
        .filter(|r| r.changed && r.conflict.is_none())
    {
        check_blocking_fs_cancelled(cancel, "本地批量重命名")?;
        let src = resolve_allowed_existing_mutation_path_with_roots(coord, &row.id, allowed_roots)?
            .entry_path;
        if is_protected_system_path(&src) {
            bail!(
                "{}禁止重命名受保护的系统路径 '{}'",
                ACCESS_DENIED_PREFIX,
                row.old_name
            );
        }
        let parent = src.parent().ok_or_else(|| anyhow!("无法获取父目录"))?;
        let clean_new = validate_single_name(&row.new_name)?;
        let final_dst = resolve_sibling_target_path(coord, parent, &clean_new, allowed_roots)?;
        let tmp_name = format!(".__sf_tmp_{}_{}", uuid::Uuid::new_v4().simple(), clean_new);
        let tmp = resolve_sibling_target_path(coord, parent, &tmp_name, allowed_roots)?;
        validated.push(StagedLocalRename {
            src,
            tmp,
            final_dst,
            old_name: row.old_name.clone(),
            new_name: clean_new,
        });
    }
    Ok(validated)
}

fn stage_local_temp_renames(
    validated: Vec<StagedLocalRename>,
    out: &mut FmOpResult,
) -> Vec<StagedLocalRename> {
    let mut staged = Vec::new();
    for item in validated {
        match std::fs::rename(&item.src, &item.tmp) {
            Ok(_) => staged.push(item),
            Err(e) => {
                out.failed += 1;
                out.errors
                    .push(format!("{} -> {}: {}", item.old_name, item.new_name, e));
            }
        }
    }
    staged
}

fn record_collision_with_rollback(item: &StagedLocalRename, out: &mut FmOpResult) {
    out.failed += 1;
    if std::fs::symlink_metadata(&item.src).is_ok() {
        out.errors
            .push(format!("目标已存在，跳过 '{}'", item.new_name));
        return;
    }
    match std::fs::rename(&item.tmp, &item.src) {
        Ok(_) => out
            .errors
            .push(format!("目标已存在，已回滚 '{}'", item.old_name)),
        Err(rb_err) => out.errors.push(format!(
            "目标已存在，跳过 '{}'（回滚失败: {}）",
            item.new_name, rb_err
        )),
    }
}

fn record_rename_error_with_rollback(
    item: &StagedLocalRename,
    err: std::io::Error,
    out: &mut FmOpResult,
) {
    out.failed += 1;
    if std::fs::symlink_metadata(&item.src).is_ok() {
        out.errors
            .push(format!("{} -> {}: {}", item.old_name, item.new_name, err));
        return;
    }
    match std::fs::rename(&item.tmp, &item.src) {
        Ok(_) => out.errors.push(format!(
            "{} -> {}: {}（已回滚至 '{}'）",
            item.old_name, item.new_name, err, item.old_name
        )),
        Err(rb_err) => out.errors.push(format!(
            "{} -> {}: {}（回滚失败: {}）",
            item.old_name, item.new_name, err, rb_err
        )),
    }
}

fn commit_staged_local_renames(staged: Vec<StagedLocalRename>, out: &mut FmOpResult) {
    for item in staged {
        if std::fs::symlink_metadata(&item.final_dst).is_ok() {
            record_collision_with_rollback(&item, out);
            continue;
        }
        match std::fs::rename(&item.tmp, &item.final_dst) {
            Ok(_) => {
                out.succeeded += 1;
                out.messages
                    .push(format!("{} -> {}", item.old_name, item.new_name));
            }
            Err(e) => record_rename_error_with_rollback(&item, e, out),
        }
    }
}

pub(super) async fn execute_local_batch_rename(
    coord: &SyncCoordinator,
    items: &[FmBatchRenamePreviewRow],
    mut out: FmOpResult,
) -> Result<FmOpResult> {
    let allowed_roots = collect_allowed_local_roots(coord).await?;
    let coord_c = coord.clone();
    let all_items = items.to_vec();
    run_blocking_fs_cancellable(
        coord,
        BlockingFsTier::Bulk,
        "本地批量重命名",
        move |cancel| -> Result<FmOpResult> {
            let validated =
                validate_local_batch_items(&coord_c, &all_items, &allowed_roots, &cancel)?;
            // Two-phase temp rename to safely handle cyclic shifts like E01 -> E02, E02 -> E03
            let staged = stage_local_temp_renames(validated, &mut out);
            commit_staged_local_renames(staged, &mut out);
            Ok(out)
        },
    )
    .await
}
