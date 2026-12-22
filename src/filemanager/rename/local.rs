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
use crate::path_utils::{compact_temp_token, to_windows_io_path};
use anyhow::{anyhow, bail, Result};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

const RENAME_JOURNAL_DIR_NAME: &str = "rename_journals";
const RENAME_JOURNAL_FILE_PREFIX: &str = "batch_";
const RENAME_JOURNAL_FILE_SUFFIX: &str = ".json";
const LOCAL_RENAME_TMP_PREFIX: &str = ".__sf_tmp_";

fn compact_local_rename_tmp_name() -> String {
    format!("{}{}", LOCAL_RENAME_TMP_PREFIX, compact_temp_token())
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct LocalRenameJournalEntry {
    src: PathBuf,
    tmp: PathBuf,
    final_dst: PathBuf,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct LocalRenameJournal {
    version: u32,
    created_at: String,
    entries: Vec<LocalRenameJournalEntry>,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct RenameJournalRecoveryReport {
    pub rolled_back: usize,
    pub collisions: usize,
    pub errors: usize,
    pub journals_cleaned: usize,
}

fn write_local_rename_journal(data_dir: &Path, items: &[StagedLocalRename]) -> Result<PathBuf> {
    let journal_path = data_dir.join(RENAME_JOURNAL_DIR_NAME).join(format!(
        "{}{}{}",
        RENAME_JOURNAL_FILE_PREFIX,
        uuid::Uuid::new_v4().simple(),
        RENAME_JOURNAL_FILE_SUFFIX
    ));
    let journal = LocalRenameJournal {
        version: 1,
        created_at: chrono::Utc::now().to_rfc3339(),
        entries: items
            .iter()
            .map(|item| LocalRenameJournalEntry {
                src: item.src.clone(),
                tmp: item.tmp.clone(),
                final_dst: item.final_dst.clone(),
            })
            .collect(),
    };
    let bytes = serde_json::to_vec(&journal)?;
    crate::path_utils::atomic_write_file_synced(&journal_path, &bytes)?;
    Ok(journal_path)
}

fn remove_local_rename_journal(journal_path: &Path) {
    match std::fs::remove_file(to_windows_io_path(journal_path)) {
        Ok(()) => {}
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
        Err(err) => {
            tracing::warn!(
                path = %journal_path.display(),
                error = %err,
                "Failed to remove completed local batch-rename journal"
            );
        }
    }
}

fn has_dot_or_parent_components(path: &Path) -> bool {
    path.components().any(|c| {
        matches!(
            c,
            std::path::Component::CurDir | std::path::Component::ParentDir
        )
    })
}

fn validate_journal_entry_for_recovery(
    item: &LocalRenameJournalEntry,
) -> std::result::Result<(), &'static str> {
    if has_dot_or_parent_components(&item.tmp) || has_dot_or_parent_components(&item.src) {
        return Err("path contains relative dot or parent traversal components");
    }
    let tmp_name = item.tmp.file_name().ok_or("missing tmp filename")?;
    if !tmp_name
        .to_string_lossy()
        .starts_with(LOCAL_RENAME_TMP_PREFIX)
    {
        return Err("tmp filename does not start with .__sf_tmp_");
    }
    if item.src.file_name().is_none() {
        return Err("missing src filename");
    }
    let tmp_parent = item
        .tmp
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .ok_or("missing tmp parent directory")?;
    let src_parent = item
        .src
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .ok_or("missing src parent directory")?;
    if tmp_parent != src_parent {
        return Err("tmp and src do not share the exact same parent directory");
    }
    if is_protected_system_path(&item.tmp) || is_protected_system_path(&item.src) {
        return Err("entry targets a protected system path");
    }
    Ok(())
}

/// Best-effort startup rollback replay for stranded `.__sf_tmp_*` batch-rename entries.
/// Renames `tmp` back to `src` only after validating entry invariants and confirming `tmp`
/// exists while `src` is specifically `NotFound`, never deleting user files or `.__sf_tmp_*`
/// entries on collision or error.
pub fn recover_local_batch_rename_journals(data_dir: &Path) -> RenameJournalRecoveryReport {
    let mut report = RenameJournalRecoveryReport::default();
    let journal_dir = data_dir.join(RENAME_JOURNAL_DIR_NAME);
    let rd = match std::fs::read_dir(to_windows_io_path(&journal_dir)) {
        Ok(rd) => rd,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return report,
        Err(err) => {
            tracing::warn!(
                path = %journal_dir.display(),
                error = %err,
                "Failed to read local batch-rename journal directory on startup"
            );
            report.errors += 1;
            return report;
        }
    };

    for entry in rd.flatten() {
        if !entry.file_type().is_ok_and(|ft| ft.is_file()) {
            continue;
        }
        let name = entry.file_name();
        let name_str = name.to_string_lossy();
        if !name_str.starts_with(RENAME_JOURNAL_FILE_PREFIX)
            || !name_str.ends_with(RENAME_JOURNAL_FILE_SUFFIX)
        {
            continue;
        }
        let journal_path = entry.path();
        let raw = match std::fs::read(to_windows_io_path(&journal_path)) {
            Ok(bytes) => bytes,
            Err(err) => {
                tracing::warn!(
                    path = %journal_path.display(),
                    error = %err,
                    "Failed to read local batch-rename journal on startup"
                );
                report.errors += 1;
                continue;
            }
        };
        let journal: LocalRenameJournal = match serde_json::from_slice(&raw) {
            Ok(parsed) => parsed,
            Err(err) => {
                tracing::warn!(
                    path = %journal_path.display(),
                    error = %err,
                    "Failed to parse local batch-rename journal on startup"
                );
                report.errors += 1;
                continue;
            }
        };

        let mut all_resolved = true;
        for item in &journal.entries {
            if let Err(reason) = validate_journal_entry_for_recovery(item) {
                tracing::warn!(
                    journal = %journal_path.display(),
                    tmp = %item.tmp.display(),
                    src = %item.src.display(),
                    reason,
                    "Rejecting invalid local batch-rename journal entry on startup"
                );
                report.errors += 1;
                all_resolved = false;
                continue;
            }
            match std::fs::symlink_metadata(to_windows_io_path(&item.tmp)) {
                Ok(_) => {}
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => continue,
                Err(err) => {
                    tracing::warn!(
                        tmp = %item.tmp.display(),
                        error = %err,
                        "Failed to inspect batch-rename temp entry on startup"
                    );
                    report.errors += 1;
                    all_resolved = false;
                    continue;
                }
            }
            match std::fs::symlink_metadata(to_windows_io_path(&item.src)) {
                Ok(_) => {
                    tracing::warn!(
                        tmp = %item.tmp.display(),
                        src = %item.src.display(),
                        "Skipping batch-rename journal rollback because source path already exists"
                    );
                    report.collisions += 1;
                    all_resolved = false;
                    continue;
                }
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
                Err(err) => {
                    tracing::warn!(
                        tmp = %item.tmp.display(),
                        src = %item.src.display(),
                        error = %err,
                        "Skipping batch-rename journal rollback because source path metadata check failed"
                    );
                    report.errors += 1;
                    all_resolved = false;
                    continue;
                }
            }
            match std::fs::rename(to_windows_io_path(&item.tmp), to_windows_io_path(&item.src)) {
                Ok(()) => {
                    tracing::info!(
                        tmp = %item.tmp.display(),
                        src = %item.src.display(),
                        "Rolled back stranded local batch-rename temp file on startup"
                    );
                    report.rolled_back += 1;
                }
                Err(err) => {
                    tracing::warn!(
                        tmp = %item.tmp.display(),
                        src = %item.src.display(),
                        error = %err,
                        "Failed to roll back stranded local batch-rename temp file on startup"
                    );
                    report.errors += 1;
                    all_resolved = false;
                }
            }
        }

        if all_resolved {
            remove_local_rename_journal(&journal_path);
            report.journals_cleaned += 1;
        }
    }

    report
}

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
    let mut used_tmp_names: HashSet<String> = HashSet::new();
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
        let mut tmp_name = compact_local_rename_tmp_name();
        while !used_tmp_names.insert(tmp_name.clone()) {
            tmp_name = compact_local_rename_tmp_name();
        }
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

fn commit_staged_local_renames(staged: &[StagedLocalRename], out: &mut FmOpResult) -> bool {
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

fn has_remaining_staged_tmp_entries(staged: &[StagedLocalRename]) -> bool {
    staged.iter().any(|item| {
        !matches!(
            std::fs::symlink_metadata(to_windows_io_path(&item.tmp)),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound
        )
    })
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_recover_local_batch_rename_journals_rolls_back_stranded_tmp() {
        let tmp = tempfile::tempdir().unwrap();
        let data_dir = tmp.path().join("data");
        let media_dir = tmp.path().join("media");
        std::fs::create_dir_all(&data_dir).unwrap();
        std::fs::create_dir_all(&media_dir).unwrap();

        let src_path = media_dir.join("ep01.mkv");
        let tmp_path = media_dir.join(".__sf_tmp_deadbeef_S01E01.mkv");
        let final_dst = media_dir.join("S01E01.mkv");
        std::fs::write(&tmp_path, b"VIDEO_DATA").unwrap();

        let journal_path = write_local_rename_journal(
            &data_dir,
            &[StagedLocalRename {
                src: src_path.clone(),
                tmp: tmp_path.clone(),
                final_dst,
                old_name: "ep01.mkv".into(),
                new_name: "S01E01.mkv".into(),
            }],
        )
        .unwrap();
        assert!(journal_path.exists());

        let report = recover_local_batch_rename_journals(&data_dir);
        assert_eq!(report.rolled_back, 1);
        assert_eq!(report.collisions, 0);
        assert_eq!(report.errors, 0);
        assert_eq!(report.journals_cleaned, 1);
        assert!(!tmp_path.exists());
        assert_eq!(std::fs::read(&src_path).unwrap(), b"VIDEO_DATA");
        assert!(!journal_path.exists());
    }

    #[test]
    fn test_recover_local_batch_rename_journals_preserves_files_on_collision() {
        let tmp = tempfile::tempdir().unwrap();
        let data_dir = tmp.path().join("data");
        let media_dir = tmp.path().join("media");
        std::fs::create_dir_all(&data_dir).unwrap();
        std::fs::create_dir_all(&media_dir).unwrap();

        let src_path = media_dir.join("ep02.mkv");
        let tmp_path = media_dir.join(".__sf_tmp_cafebabe_S01E02.mkv");
        let final_dst = media_dir.join("S01E02.mkv");
        std::fs::write(&src_path, b"EXISTING_SRC").unwrap();
        std::fs::write(&tmp_path, b"STRANDED_TMP").unwrap();

        let journal_path = write_local_rename_journal(
            &data_dir,
            &[StagedLocalRename {
                src: src_path.clone(),
                tmp: tmp_path.clone(),
                final_dst,
                old_name: "ep02.mkv".into(),
                new_name: "S01E02.mkv".into(),
            }],
        )
        .unwrap();

        let report = recover_local_batch_rename_journals(&data_dir);
        assert_eq!(report.rolled_back, 0);
        assert_eq!(report.collisions, 1);
        assert_eq!(report.errors, 0);
        assert_eq!(report.journals_cleaned, 0);
        assert_eq!(std::fs::read(&src_path).unwrap(), b"EXISTING_SRC");
        assert_eq!(std::fs::read(&tmp_path).unwrap(), b"STRANDED_TMP");
        assert!(journal_path.exists());
    }

    #[test]
    fn test_recover_local_batch_rename_journals_rejects_unvalidated_entries() {
        let tmp = tempfile::tempdir().unwrap();
        let data_dir = tmp.path().join("data");
        let dir_a = tmp.path().join("dir_a");
        let dir_b = tmp.path().join("dir_b");
        std::fs::create_dir_all(data_dir.join(RENAME_JOURNAL_DIR_NAME)).unwrap();
        std::fs::create_dir_all(&dir_a).unwrap();
        std::fs::create_dir_all(&dir_b).unwrap();

        let non_tmp_file = dir_a.join("user_file.mkv");
        let target_a = dir_a.join("restored_a.mkv");
        std::fs::write(&non_tmp_file, b"USER").unwrap();

        let cross_dir_tmp = dir_a.join(".__sf_tmp_deadbeef_cross.mkv");
        let cross_dir_src = dir_b.join("cross.mkv");
        std::fs::write(&cross_dir_tmp, b"CROSS").unwrap();

        let protected_tmp = PathBuf::from("/etc/.__sf_tmp_deadbeef_shadow");
        let protected_src = PathBuf::from("/etc/shadow_target");

        let journal = LocalRenameJournal {
            version: 1,
            created_at: chrono::Utc::now().to_rfc3339(),
            entries: vec![
                LocalRenameJournalEntry {
                    src: target_a.clone(),
                    tmp: non_tmp_file.clone(),
                    final_dst: dir_a.join("final_a.mkv"),
                },
                LocalRenameJournalEntry {
                    src: cross_dir_src.clone(),
                    tmp: cross_dir_tmp.clone(),
                    final_dst: dir_b.join("final_cross.mkv"),
                },
                LocalRenameJournalEntry {
                    src: protected_src,
                    tmp: protected_tmp,
                    final_dst: PathBuf::from("/etc/final_shadow"),
                },
            ],
        };
        let journal_path = data_dir
            .join(RENAME_JOURNAL_DIR_NAME)
            .join("batch_unvalidated.json");
        std::fs::write(&journal_path, serde_json::to_vec(&journal).unwrap()).unwrap();

        let report = recover_local_batch_rename_journals(&data_dir);
        assert_eq!(report.rolled_back, 0);
        assert_eq!(report.collisions, 0);
        assert_eq!(report.errors, 3);
        assert_eq!(report.journals_cleaned, 0);
        assert!(non_tmp_file.exists());
        assert!(!target_a.exists());
        assert!(cross_dir_tmp.exists());
        assert!(!cross_dir_src.exists());
        assert!(journal_path.exists());
    }

    #[test]
    fn test_commit_staged_local_renames_detects_unresolved_tmp_after_failed_rollback() {
        let tmp = tempfile::tempdir().unwrap();
        let media_dir = tmp.path().join("media");
        std::fs::create_dir_all(&media_dir).unwrap();

        let src_path = media_dir.join("ep01.mkv");
        let tmp_path = media_dir.join(".__sf_tmp_deadbeef_S01E01.mkv");
        let final_dst = media_dir.join("S01E01.mkv");
        std::fs::write(&src_path, b"BLOCKING_SRC").unwrap();
        std::fs::write(&tmp_path, b"STAGED_DATA").unwrap();
        std::fs::write(&final_dst, b"EXISTING_FINAL").unwrap();

        let staged = vec![StagedLocalRename {
            src: src_path,
            tmp: tmp_path.clone(),
            final_dst,
            old_name: "ep01.mkv".into(),
            new_name: "S01E01.mkv".into(),
        }];
        let mut out = FmOpResult {
            succeeded: 0,
            failed: 0,
            messages: Vec::new(),
            errors: Vec::new(),
        };
        let all_resolved = commit_staged_local_renames(&staged, &mut out);
        assert!(!all_resolved);
        assert!(has_remaining_staged_tmp_entries(&staged));
        assert!(tmp_path.exists());
        assert_eq!(out.failed, 1);
    }

    #[test]
    fn test_compact_local_rename_tmp_name_format() {
        let name = compact_local_rename_tmp_name();
        assert!(name.starts_with(LOCAL_RENAME_TMP_PREFIX));
        assert_eq!(name.len(), 20, "staged temp name must be 20 chars");
        let hex = &name[LOCAL_RENAME_TMP_PREFIX.len()..];
        assert!(hex.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')));
    }

    #[test]
    fn test_rename_local_path_pair_case_only_two_step_and_collision_rejection() {
        let tmp = tempfile::tempdir().unwrap();
        let src = tmp.path().join("movie.strm");
        let dst_case = tmp.path().join("Movie.strm");
        std::fs::write(&src, b"STRM_CONTENT").unwrap();

        // Exact same path is a no-op.
        rename_local_path_pair(&src, &src, "movie.strm", true).unwrap();
        assert!(src.exists());

        // Case-only rename executes via two-step temporary rename.
        rename_local_path_pair(&src, &dst_case, "Movie.strm", true).unwrap();
        assert!(dst_case.exists());
        assert_eq!(std::fs::read(&dst_case).unwrap(), b"STRM_CONTENT");

        // Distinct existing target file is still rejected.
        let other = tmp.path().join("other.strm");
        std::fs::write(&other, b"OTHER").unwrap();
        let err = rename_local_path_pair(&dst_case, &other, "other.strm", false).unwrap_err();
        assert!(err.to_string().contains("已存在"));
        assert_eq!(std::fs::read(&other).unwrap(), b"OTHER");

        // Case-only branch also rejects an existing distinct destination and rolls back src.
        let err_case = rename_local_path_pair(&dst_case, &other, "other.strm", true).unwrap_err();
        assert!(err_case.to_string().contains("已存在"));
        assert_eq!(std::fs::read(&dst_case).unwrap(), b"STRM_CONTENT");
        assert_eq!(std::fs::read(&other).unwrap(), b"OTHER");
    }

    #[cfg(windows)]
    #[test]
    fn test_windows_long_path_staged_local_rename_roundtrip() {
        let tmp = tempfile::tempdir().unwrap();
        let mut deep = tmp.path().to_path_buf();
        for i in 0..6 {
            deep.push(format!("rename_dir_{}_{}", i, "r".repeat(42)));
        }
        std::fs::create_dir_all(to_windows_io_path(&deep)).unwrap();

        let src_path = deep.join("original_long_episode_name.mkv");
        let tmp_path = deep.join(compact_local_rename_tmp_name());
        let final_dst = deep.join("renamed_long_episode_name.mkv");
        assert!(final_dst.to_string_lossy().encode_utf16().count() > 260);
        std::fs::write(to_windows_io_path(&src_path), b"EPISODE").unwrap();

        let mut out = FmOpResult {
            succeeded: 0,
            failed: 0,
            messages: Vec::new(),
            errors: Vec::new(),
        };
        let staged = stage_local_temp_renames(
            vec![StagedLocalRename {
                src: src_path.clone(),
                tmp: tmp_path.clone(),
                final_dst: final_dst.clone(),
                old_name: "original_long_episode_name.mkv".into(),
                new_name: "renamed_long_episode_name.mkv".into(),
            }],
            &mut out,
        );
        assert_eq!(staged.len(), 1);
        assert!(commit_staged_local_renames(&staged, &mut out));
        assert_eq!(out.succeeded, 1);
        assert_eq!(out.failed, 0);
        assert_eq!(
            std::fs::read(to_windows_io_path(&final_dst)).unwrap(),
            b"EPISODE"
        );
    }
}
