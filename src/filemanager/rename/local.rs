use super::super::security::{
    collect_allowed_local_roots, is_path_within_allowed_roots, is_protected_system_path,
    resolve_allowed_existing_mutation_path_with_roots, resolve_allowed_existing_path_with_roots,
    validate_single_name, ACCESS_DENIED_PREFIX,
};
use super::super::types::{FmBatchRenameItemInput, FmBatchRenamePreviewRow, FmOpResult};
use crate::engine::SyncCoordinator;
use anyhow::{anyhow, bail, Result};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

const RENAME_JOURNAL_DIR_NAME: &str = "rename_journals";
const RENAME_JOURNAL_FILE_PREFIX: &str = "batch_";
const RENAME_JOURNAL_FILE_SUFFIX: &str = ".json";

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
    crate::path_utils::atomic_write_file(&journal_path, &bytes)?;
    Ok(journal_path)
}

fn remove_local_rename_journal(journal_path: &Path) {
    match std::fs::remove_file(journal_path) {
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

/// Best-effort startup rollback replay for stranded `.__sf_tmp_*` batch-rename entries.
/// Renames `tmp` back to `src` only when `tmp` exists and `src` is missing, and never deletes
/// user files or `.__sf_tmp_*` entries on collision or error.
pub fn recover_local_batch_rename_journals(data_dir: &Path) -> RenameJournalRecoveryReport {
    let mut report = RenameJournalRecoveryReport::default();
    let journal_dir = data_dir.join(RENAME_JOURNAL_DIR_NAME);
    let rd = match std::fs::read_dir(&journal_dir) {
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
        let raw = match std::fs::read(&journal_path) {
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
            let tmp_exists = std::fs::symlink_metadata(&item.tmp).is_ok();
            if !tmp_exists {
                continue;
            }
            if std::fs::symlink_metadata(&item.src).is_ok() {
                tracing::warn!(
                    tmp = %item.tmp.display(),
                    src = %item.src.display(),
                    "Skipping batch-rename journal rollback because source path already exists"
                );
                report.collisions += 1;
                all_resolved = false;
                continue;
            }
            match std::fs::rename(&item.tmp, &item.src) {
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

pub(super) async fn rename_local_item(
    coord: &SyncCoordinator,
    item_id: &str,
    new_name: String,
) -> Result<()> {
    let allowed_roots = collect_allowed_local_roots(coord).await?;
    let coord_c = coord.clone();
    let item_id = item_id.to_string();
    tokio::task::spawn_blocking(move || -> Result<()> {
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
    })
    .await
    .map_err(|e| anyhow!("本地重命名任务异常: {}", e))?
}

pub(super) async fn collect_local_siblings(
    coord: &SyncCoordinator,
    items: &[FmBatchRenameItemInput],
    parent_ids: HashSet<String>,
) -> Result<HashMap<String, HashSet<String>>> {
    let allowed_roots = collect_allowed_local_roots(coord).await?;
    let coord_c = coord.clone();
    let items_c = items.to_vec();
    tokio::task::spawn_blocking(move || -> Result<_> {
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
    })
    .await
    .map_err(|e| anyhow!("批量重命名预览任务异常: {}", e))?
}

fn validate_local_batch_items(
    coord: &SyncCoordinator,
    all_items: &[FmBatchRenamePreviewRow],
    allowed_roots: &[PathBuf],
) -> Result<Vec<StagedLocalRename>> {
    for row in all_items {
        let _ = resolve_allowed_existing_path_with_roots(coord, &row.id, allowed_roots)?;
    }
    let mut validated = Vec::new();
    for row in all_items
        .iter()
        .filter(|r| r.changed && r.conflict.is_none())
    {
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
    tokio::task::spawn_blocking(move || -> Result<FmOpResult> {
        let validated = validate_local_batch_items(&coord_c, &all_items, &allowed_roots)?;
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
        commit_staged_local_renames(staged, &mut out);
        if let Some(path) = journal_path {
            remove_local_rename_journal(&path);
        }
        Ok(out)
    })
    .await
    .map_err(|e| anyhow!("本地批量重命名任务异常: {}", e))?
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
}
