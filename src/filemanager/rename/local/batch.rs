use super::journal::{
    compact_local_rename_tmp_name, remove_local_rename_journal, write_local_rename_journal,
};
use super::{resolve_sibling_target_path, StagedLocalRename};
use crate::engine::SyncCoordinator;
use crate::filemanager::blocking::{
    check_blocking_fs_cancelled, run_blocking_fs_cancellable, BlockingFsTier,
};
use crate::filemanager::security::{
    collect_allowed_local_roots, is_protected_system_path,
    resolve_allowed_existing_mutation_path_with_roots, resolve_allowed_existing_path_with_roots,
    validate_single_name, ACCESS_DENIED_PREFIX,
};
use crate::filemanager::types::{FmBatchRenamePreviewRow, FmOpResult};
use crate::path_utils::to_windows_io_path;
use anyhow::{anyhow, bail, Result};
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;

fn normalized_local_path_key(path: &std::path::Path) -> String {
    #[cfg(any(windows, target_os = "macos"))]
    {
        path.to_string_lossy().to_lowercase()
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        path.to_string_lossy().into_owned()
    }
}

fn validate_local_batch_items(
    coord: &SyncCoordinator,
    all_items: &[FmBatchRenamePreviewRow],
    allowed_roots: &[PathBuf],
    cancel: &AtomicBool,
) -> Result<Vec<StagedLocalRename>> {
    for row in all_items {
        check_blocking_fs_cancelled(cancel, "本地批量重命名")?;
        let _ = resolve_allowed_existing_path_with_roots(coord, row.id.trim(), allowed_roots)?;
    }
    let mut validated = Vec::new();
    let mut used_tmp_names: HashSet<String> = HashSet::new();
    let mut seen_srcs: HashSet<String> = HashSet::new();
    let mut seen_dsts: HashSet<String> = HashSet::new();
    for row in all_items
        .iter()
        .filter(|r| r.changed && r.conflict.is_none())
    {
        check_blocking_fs_cancelled(cancel, "本地批量重命名")?;
        let src =
            resolve_allowed_existing_mutation_path_with_roots(coord, row.id.trim(), allowed_roots)?
                .entry_path;
        if is_protected_system_path(&src) {
            bail!(
                "{}禁止重命名受保护的系统路径 '{}'",
                ACCESS_DENIED_PREFIX,
                row.old_name
            );
        }
        if !seen_srcs.insert(normalized_local_path_key(&src)) {
            bail!("批量重命名包含重复源路径 '{}'", row.old_name);
        }
        let parent = src.parent().ok_or_else(|| anyhow!("无法获取父目录"))?;
        let clean_new = validate_single_name(&row.new_name)?;
        let final_dst = resolve_sibling_target_path(coord, parent, &clean_new, allowed_roots)?;
        if !seen_dsts.insert(normalized_local_path_key(&final_dst)) {
            bail!("批量重命名包含重复目标名称 '{}'", clean_new);
        }
        let tmp = loop {
            let tmp_name = compact_local_rename_tmp_name();
            if !used_tmp_names.insert(tmp_name.clone()) {
                continue;
            }
            let candidate = resolve_sibling_target_path(coord, parent, &tmp_name, allowed_roots)?;
            if std::fs::symlink_metadata(to_windows_io_path(&candidate)).is_ok() {
                continue;
            }
            break candidate;
        };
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

pub(super) fn stage_local_temp_renames(
    validated: Vec<StagedLocalRename>,
    out: &mut FmOpResult,
) -> Vec<StagedLocalRename> {
    let mut staged = Vec::new();
    for item in validated {
        match std::fs::rename(to_windows_io_path(&item.src), to_windows_io_path(&item.tmp)) {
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

fn record_collision_with_rollback(item: &StagedLocalRename, out: &mut FmOpResult) -> bool {
    out.failed += 1;
    if std::fs::symlink_metadata(to_windows_io_path(&item.src)).is_ok() {
        out.errors
            .push(format!("目标已存在，跳过 '{}'", item.new_name));
        return false;
    }
    match std::fs::rename(to_windows_io_path(&item.tmp), to_windows_io_path(&item.src)) {
        Ok(_) => {
            out.errors
                .push(format!("目标已存在，已回滚 '{}'", item.old_name));
            true
        }
        Err(rb_err) => {
            out.errors.push(format!(
                "目标已存在，跳过 '{}'（回滚失败: {}）",
                item.new_name, rb_err
            ));
            false
        }
    }
}

fn record_rename_error_with_rollback(
    item: &StagedLocalRename,
    err: std::io::Error,
    out: &mut FmOpResult,
) -> bool {
    out.failed += 1;
    if std::fs::symlink_metadata(to_windows_io_path(&item.src)).is_ok() {
        out.errors
            .push(format!("{} -> {}: {}", item.old_name, item.new_name, err));
        return false;
    }
    match std::fs::rename(to_windows_io_path(&item.tmp), to_windows_io_path(&item.src)) {
        Ok(_) => {
            out.errors.push(format!(
                "{} -> {}: {}（已回滚至 '{}'）",
                item.old_name, item.new_name, err, item.old_name
            ));
            true
        }
        Err(rb_err) => {
            out.errors.push(format!(
                "{} -> {}: {}（回滚失败: {}）",
                item.old_name, item.new_name, err, rb_err
            ));
            false
        }
    }
}

pub(super) fn commit_staged_local_renames(
    staged: &[StagedLocalRename],
    out: &mut FmOpResult,
) -> bool {
    let mut all_resolved = true;
    for item in staged {
        if std::fs::symlink_metadata(to_windows_io_path(&item.final_dst)).is_ok() {
            if !record_collision_with_rollback(item, out) {
                all_resolved = false;
            }
            continue;
        }
        match std::fs::rename(
            to_windows_io_path(&item.tmp),
            to_windows_io_path(&item.final_dst),
        ) {
            Ok(_) => {
                out.succeeded += 1;
                out.messages
                    .push(format!("{} -> {}", item.old_name, item.new_name));
            }
            Err(e) => {
                if !record_rename_error_with_rollback(item, e, out) {
                    all_resolved = false;
                }
            }
        }
    }
    all_resolved
}

pub(super) fn has_remaining_staged_tmp_entries(staged: &[StagedLocalRename]) -> bool {
    staged.iter().any(|item| {
        !matches!(
            std::fs::symlink_metadata(to_windows_io_path(&item.tmp)),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound
        )
    })
}

pub(in crate::filemanager::rename) async fn execute_local_batch_rename(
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
            let journal_path = if !validated.is_empty() {
                match coord_c.db.data_dir() {
                    Some(data_dir) => Some(write_local_rename_journal(data_dir, &validated)?),
                    None => None,
                }
            } else {
                None
            };
            // Two-phase temp rename to safely handle cyclic shifts like E01 -> E02, E02 -> E03
            let staged = stage_local_temp_renames(validated, &mut out);
            let all_resolved = commit_staged_local_renames(&staged, &mut out);
            if let Some(path) = journal_path {
                if all_resolved && !has_remaining_staged_tmp_entries(&staged) {
                    remove_local_rename_journal(&path);
                } else {
                    tracing::warn!(
                        path = %path.display(),
                        "Retaining local batch-rename journal because staged temp entries remain"
                    );
                }
            }
            Ok(out)
        },
    )
    .await
}
